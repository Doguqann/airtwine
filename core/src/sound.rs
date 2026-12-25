//! What the computer plays, heard on the phone.
//!
//! The phone opens a stream and the sound lasts until it closes it. The samples travel beside the
//! stream in small numbered packets, so that a lost one holds up none of the others: the phone asks
//! for it again while there is still time. Compressed sound does the same, and a packet also brings
//! the one before it along once some got lost. Sound for a phone that does not know the packets goes
//! through the stream.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

use bytes::Bytes;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::broadcast::{self, error::RecvError},
    time::sleep,
};
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::{
    carrier::{Carrier, Incoming, Outgoing},
    node::{Event, Inner, PeerState},
    opus::{Decoder, Encoder, LONG, SHORT},
    proto::Sound,
    wire,
};

/// Samples per second and channel.
pub const SOUND_RATE: u32 = 48_000;
/// How many pieces may wait. The computer makes about a hundred per second.
const WAITING: usize = 16;
/// The same on the phone, where they are shorter.
const HEARD: usize = 64;
/// Of one piece. Far more than a tenth of a second.
const MAX_PIECE: usize = 64 * 1024;
/// Two channels with two bytes each.
const FRAME: usize = 4;
/// Of the samples in one packet. Usually two packets make up what Windows hands out at once.
const MAX_SOUND: usize = 1280;
/// Less room than this for the samples is not worth it.
const LEAST_SOUND: usize = 480;
/// So many packets can be asked for again.
const KEPT: usize = 64;
/// At once.
const MAX_LOST: usize = 32;

/// The first byte of a packet. The session follows, in four bytes like all numbers here.
const SOUND: u8 = b'S';
/// Compressed. After the header come two bytes for its length, the packet itself and perhaps the one
/// before it.
const SMALL: u8 = b'O';
const LOST: u8 = b'N';
const ASK_TIME: u8 = b'T';
const TIME: u8 = b't';
/// Kind, session, number, first or not, time and volume.
const HEADER: usize = 1 + 4 + 4 + 1 + 8 + 4;

/// How long every compressed packet brings the one before it along after one got lost.
const CAREFUL: Duration = Duration::from_secs(20);
/// Then something else plays in place of a compressed packet.
const PATIENCE: Duration = Duration::from_millis(80);
/// Asking for it again takes that long at least.
const AGAIN: Duration = Duration::from_millis(30);
/// More of them in a row are left out.
const MAX_CONCEALED: u32 = 5;

/// In units of 100 ns, from any moment on.
fn clock() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    (START.elapsed().as_nanos() / 100) as u64
}

fn length_of(frames: usize) -> u64 {
    frames as u64 * 10_000_000 / u64::from(SOUND_RATE)
}

/// Something that the computer just played.
pub struct Played {
    /// 16 bits left and right, [`SOUND_RATE`] times per second, the low byte first.
    pub samples: Vec<u8>,
    /// How long ago the first of them was played.
    pub age: Duration,
    /// There was a pause before it.
    pub first: bool,
    /// How loud the computer is, up to 1. The samples do not contain it.
    pub volume: f32,
}

#[derive(Clone)]
struct Piece {
    samples: Bytes,
    time: u64,
    first: bool,
    volume: f32,
}

/// The side of the computer.
pub(crate) struct Stage(broadcast::Sender<Piece>);

impl Default for Stage {
    fn default() -> Self {
        // It has to run before the first sound that it dates.
        clock();
        Self(broadcast::channel(WAITING).0)
    }
}

impl Stage {
    pub fn play(&self, played: Played) {
        let time = clock().saturating_sub((played.age.as_nanos() / 100) as u64);
        for (at, samples) in Bytes::from(played.samples).chunks(MAX_PIECE).enumerate() {
            // Fails only when nobody listens.
            let _ = self.0.send(Piece {
                samples: Bytes::copy_from_slice(samples),
                time: time + length_of(at * MAX_PIECE / FRAME),
                first: played.first && at == 0,
                volume: played.volume,
            });
        }
    }

    pub fn listeners(&self) -> usize {
        self.0.receiver_count()
    }
}

/// The packets for one phone.
struct Packets {
    session: [u8; 4],
    count: u32,
    kept: VecDeque<(u32, Bytes)>,
    /// The compressed one before.
    last: Vec<u8>,
    /// Until then the way loses packets.
    careful: Option<Instant>,
}

impl Packets {
    fn new(session: u32) -> Self {
        Self {
            session: session.to_be_bytes(),
            count: 0,
            kept: VecDeque::new(),
            last: Vec::new(),
            careful: None,
        }
    }

    fn begin(&self, kind: u8, first: bool, time: u64, volume: f32, room: usize) -> Vec<u8> {
        let mut packet = Vec::with_capacity(HEADER + room);
        packet.push(kind);
        packet.extend(self.session);
        packet.extend(self.count.to_be_bytes());
        packet.push(first.into());
        packet.extend(time.to_be_bytes());
        packet.extend(volume.to_be_bytes());
        packet
    }

    fn throw(&mut self, carrier: &dyn Carrier, packet: Vec<u8>) {
        let packet = Bytes::from(packet);
        carrier.throw(packet.clone());
        if self.kept.len() == KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back((self.count, packet));
        self.count = self.count.wrapping_add(1);
    }

    fn send_small(&mut self, carrier: &dyn Carrier, sound: Sound, volume: f32) {
        let small = sound.packet;
        let both = 2 + small.len() + self.last.len();
        let mut packet = self.begin(SMALL, sound.first, sound.time, volume, both);
        packet.extend((small.len() as u16).to_be_bytes());
        packet.extend(&small);
        let careful = self.careful.is_some_and(|until| Instant::now() < until);
        if careful && HEADER + both <= carrier.room() {
            packet.extend(&self.last);
        }
        self.last = small;
        self.throw(carrier, packet);
    }

    fn send(&mut self, carrier: &dyn Carrier, piece: &Piece) {
        let room = carrier.room().saturating_sub(HEADER);
        let room = room.clamp(LEAST_SOUND, MAX_SOUND) / FRAME * FRAME;
        let frames = piece.samples.len() / FRAME;
        let size = frames.div_ceil(piece.samples.len().div_ceil(room).max(1));
        for (at, samples) in piece.samples.chunks(size.max(1) * FRAME).enumerate() {
            let first = piece.first && at == 0;
            let time = piece.time + length_of(at * size);
            let mut packet = self.begin(SOUND, first, time, piece.volume, samples.len());
            packet.extend(samples);
            self.throw(carrier, packet);
        }
    }

    /// A question of the phone: for lost packets, or for the time here.
    fn answer(&mut self, carrier: &dyn Carrier, question: &[u8]) {
        let Some((kind, said)) = opened(question, self.session) else {
            return;
        };
        match kind {
            LOST => {
                self.careful = Some(Instant::now() + CAREFUL);
                for lost in said.as_chunks::<4>().0.iter().take(MAX_LOST) {
                    let lost = u32::from_be_bytes(*lost);
                    if let Some((_, packet)) = self.kept.iter().find(|(kept, _)| *kept == lost) {
                        carrier.throw(packet.clone());
                    }
                }
            }
            ASK_TIME if said.len() == 8 => {
                let mut answer = vec![TIME];
                answer.extend(self.session);
                answer.extend(said);
                answer.extend(clock().to_be_bytes());
                carrier.throw(answer.into());
            }
            _ => {}
        }
    }
}

/// The kind and what is in it, if it belongs to this session.
fn opened(packet: &[u8], session: [u8; 4]) -> Option<(u8, &[u8])> {
    let (kind, rest) = packet.split_first()?;
    let (of, said) = rest.split_first_chunk::<4>()?;
    (*of == session).then_some((*kind, said))
}

/// Runs on the computer until the phone has heard enough. `session` is 0 when the phone does not
/// know the packets.
pub(crate) async fn send(
    inner: &Inner,
    peer: &Arc<PeerState>,
    carrier: &dyn Carrier,
    (mut send, mut recv): (Outgoing, Incoming),
    compressed: bool,
    session: u32,
) {
    let id = peer.id;
    let beside = session != 0 && carrier.room() >= HEADER + LEAST_SOUND;
    let length = if beside { SHORT } else { LONG };
    let mut encoder = compressed.then(|| Encoder::new(length)).flatten();
    let mut packets = Packets::new(session);
    let mut questions = carrier.caught();
    let mut pieces = inner.stage.0.subscribe();
    inner.emit(Event::Listening { id, on: true });
    loop {
        let piece = tokio::select! {
            piece = pieces.recv() => piece,
            question = questions.recv() => {
                match question {
                    Ok(question) => packets.answer(carrier, &question),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => break,
                }
                continue;
            }
            // It says nothing more, so this is the end.
            _ = recv.read_u8() => break,
            () = peer.removed.cancelled() => break,
        };
        // Taking the permission back works at once, too.
        if !inner.may_control(id) {
            break;
        }
        let piece = match piece {
            Ok(piece) => piece,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => break,
        };
        if beside && encoder.is_none() {
            packets.send(carrier, &piece);
            continue;
        }
        let sounds = match &mut encoder {
            Some(encoder) => {
                let before = length_of(encoder.waiting());
                let time = piece.time.saturating_sub(before);
                let small = encoder.encode(&piece.samples).into_iter().enumerate();
                small
                    .map(|(at, packet)| Sound {
                        packet,
                        time: time + length_of(at * length),
                        ..Sound::default()
                    })
                    .collect()
            }
            None => vec![Sound {
                samples: piece.samples.into(),
                time: piece.time,
                ..Sound::default()
            }],
        };
        let mut sent = Ok(());
        for (at, mut sound) in sounds.into_iter().enumerate() {
            sound.first = piece.first && at == 0;
            if beside {
                packets.send_small(carrier, sound, piece.volume);
                continue;
            }
            sound.volume = Some(piece.volume);
            sent = sent.and(wire::write(&mut send, &sound).await);
        }
        if sent.is_err() {
            break;
        }
    }
    let _ = send.shutdown().await;
    drop(pieces);
    inner.emit(Event::Listening { id, on: false });
}

/// One piece of what the computer plays, as it reaches the phone.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// One more than the piece before it. They can come in any order, and some never.
    pub number: u32,
    /// There was a pause before it.
    pub first: bool,
    /// When the first sample was played, as in [`Listener::clock`]. 0 when it is not known.
    pub time: u64,
    /// See [`Played::volume`].
    pub volume: f32,
    /// See [`Played::samples`].
    pub samples: Bytes,
}

/// A compressed packet on the phone.
#[derive(Clone, Debug, PartialEq)]
struct Small {
    first: bool,
    time: u64,
    volume: f32,
    packet: Bytes,
}

impl Small {
    /// With its number, and with the packet before it if that came along.
    fn read(said: &[u8]) -> Option<(u32, Self, Option<Self>)> {
        let Heard {
            number,
            first,
            time,
            volume,
            samples: said,
        } = Heard::split(said)?;
        let (length, rest) = said.split_first_chunk::<2>()?;
        let length = usize::from(u16::from_be_bytes(*length));
        let (packet, before) = rest.split_at_checked(length)?;
        if packet.is_empty() {
            return None;
        }
        let one = |first, time, packet: &[u8]| Self {
            first,
            time,
            volume,
            packet: Bytes::copy_from_slice(packet),
        };
        // It says nothing about a pause, so after one it is not used.
        let before = (!before.is_empty() && !first)
            .then(|| one(false, time.saturating_sub(length_of(SHORT)), before));
        Some((number, one(first, time, packet), before))
    }
}

/// Brings the compressed packets into order, because each one builds on the one before it.
#[derive(Default)]
struct Row {
    decoder: Option<Decoder>,
    next: Option<u32>,
    early: BTreeMap<u32, Small>,
    /// Since when one is missing.
    gap: Option<Instant>,
    asked: Option<Instant>,
    /// The number of the next piece that comes out, and when and how loud it should be.
    out: u32,
    time: u64,
    volume: f32,
}

impl Row {
    fn put(
        &mut self,
        number: u32,
        small: Small,
        before: Option<Small>,
        now: Instant,
    ) -> Vec<Heard> {
        let next = *self.next.get_or_insert(number);
        if number.saturating_sub(next) > KEPT as u32 {
            // Too much is gone to wait for it.
            self.early.clear();
            self.next = Some(number);
            self.gap = None;
        }
        let next = self.next.unwrap_or(number);
        if let Some(before) = before
            && number > next
        {
            self.early.entry(number - 1).or_insert(before);
        }
        if number >= next {
            self.early.insert(number, small);
        }
        let mut heard = self.follow();
        if self.early.is_empty() {
            self.gap = None;
        } else if now.duration_since(*self.gap.get_or_insert(now)) > PATIENCE {
            self.conceal(&mut heard);
            heard.extend(self.follow());
            self.gap = (!self.early.is_empty()).then_some(now);
        }
        heard
    }

    fn follow(&mut self) -> Vec<Heard> {
        let mut heard = Vec::new();
        while let Some(next) = self.next
            && let Some(small) = self.early.remove(&next)
        {
            self.next = Some(next.wrapping_add(1));
            self.gap = None;
            self.time = small.time;
            self.volume = small.volume;
            let decoder = self.decoder();
            let samples = decoder.map(|decoder| decoder.decode(&small.packet));
            self.hand_out(small.first, samples, &mut heard);
        }
        heard
    }

    fn conceal(&mut self, heard: &mut Vec<Heard>) {
        let (Some(next), Some((&there, _))) = (self.next, self.early.first_key_value()) else {
            return;
        };
        if there - next <= MAX_CONCEALED {
            for _ in next..there {
                let samples = self.decoder().map(Decoder::conceal);
                self.hand_out(false, samples, heard);
            }
        }
        self.next = Some(there);
    }

    fn decoder(&mut self) -> Option<&mut Decoder> {
        if self.decoder.is_none() {
            self.decoder = Decoder::new();
        }
        self.decoder.as_mut()
    }

    fn hand_out(&mut self, first: bool, samples: Option<Vec<u8>>, heard: &mut Vec<Heard>) {
        let samples = samples.unwrap_or_default();
        let time = self.time;
        self.time += length_of(samples.len() / FRAME);
        if samples.is_empty() {
            return;
        }
        heard.push(Heard {
            number: self.out,
            first,
            time,
            volume: self.volume,
            samples: samples.into(),
        });
        self.out = self.out.wrapping_add(1);
    }

    /// What to ask for again now.
    fn missing(&mut self, now: Instant) -> Vec<u32> {
        let (Some(next), Some((&last, _))) = (self.next, self.early.last_key_value()) else {
            return Vec::new();
        };
        if self.asked.is_some_and(|at| now.duration_since(at) < AGAIN) {
            return Vec::new();
        }
        self.asked = Some(now);
        let missing = (next..last).filter(|number| !self.early.contains_key(number));
        missing.take(MAX_LOST).collect()
    }
}

/// Asks for lost packets.
fn question(session: [u8; 4], numbers: &[u32]) -> Bytes {
    let mut question = vec![LOST];
    question.extend(session);
    for number in numbers.iter().take(MAX_LOST) {
        question.extend(number.to_be_bytes());
    }
    question.into()
}

impl Heard {
    fn read(said: &[u8]) -> Option<Self> {
        Self::split(said).filter(Self::is_whole)
    }

    /// Whatever follows the header is in `samples`.
    fn split(said: &[u8]) -> Option<Self> {
        let (number, said) = said.split_first_chunk::<4>()?;
        let (first, said) = said.split_first()?;
        let (time, said) = said.split_first_chunk::<8>()?;
        let (volume, samples) = said.split_first_chunk::<4>()?;
        Some(Self {
            number: u32::from_be_bytes(*number),
            first: *first != 0,
            time: u64::from_be_bytes(*time),
            volume: loudness(f32::from_be_bytes(*volume)),
            samples: Bytes::copy_from_slice(samples),
        })
    }

    fn is_whole(&self) -> bool {
        self.samples.len().is_multiple_of(FRAME) && self.samples.len() <= MAX_PIECE
    }
}

/// Never louder than the samples, whatever the other side says.
fn loudness(volume: f32) -> f32 {
    if (0.0..=1.0).contains(&volume) {
        volume
    } else {
        1.0
    }
}

/// What has to be added to the clock here to get the one of the computer.
#[derive(Default)]
struct Ahead {
    by: Option<i64>,
    /// The way there and back that this comes from.
    way: u64,
}

impl Ahead {
    /// The quickest answer tells the time best. Clocks drift, so it is not trusted for ever.
    fn learn(&mut self, asked: u64, theirs: u64, now: u64) {
        let Some(way) = now.checked_sub(asked) else {
            return;
        };
        if self.by.is_none() || way <= self.way + 1_000 {
            self.way = way;
            self.by = Some(theirs.wrapping_sub(asked + way / 2) as i64);
        } else {
            self.way += 2_000;
        }
    }
}

/// The side of the phone. Dropping it ends the sound.
pub struct Listener {
    pieces: tokio::sync::Mutex<broadcast::Receiver<Heard>>,
    carrier: Arc<dyn Carrier>,
    session: [u8; 4],
    ahead: Arc<Mutex<Ahead>>,
    stop: CancellationToken,
    _stop: DropGuard,
}

impl Listener {
    pub(crate) fn new(
        inner: &Inner,
        carrier: Arc<dyn Carrier>,
        packets: broadcast::Receiver<Bytes>,
        (send, recv): (Outgoing, Incoming),
        session: u32,
    ) -> Self {
        let (into, pieces) = broadcast::channel(HEARD);
        let stop = CancellationToken::new();
        let session = session.to_be_bytes();
        let ahead = Arc::new(Mutex::new(Ahead::default()));
        inner.spawn(hear_stream(send, recv, into.clone(), stop.clone()));
        inner.spawn(hear_packets(
            carrier.clone(),
            packets,
            session,
            ahead.clone(),
            into,
            stop.clone(),
        ));
        inner.spawn(ask_time(carrier.clone(), session, stop.clone()));
        Self {
            pieces: tokio::sync::Mutex::new(pieces),
            carrier,
            session,
            ahead,
            _stop: stop.clone().drop_guard(),
            stop,
        }
    }

    /// `None` at the end.
    pub async fn next(&self) -> Option<Heard> {
        let mut pieces = self.pieces.lock().await;
        loop {
            match pieces.recv().await {
                Ok(piece) => return Some(piece),
                // Too slow: goes on with what plays now.
                Err(RecvError::Lagged(_)) => *pieces = pieces.resubscribe(),
                Err(RecvError::Closed) => return None,
            }
        }
    }

    /// Like [`Listener::next`], for a thread that has nothing else to do.
    pub fn wait(&self) -> Option<Heard> {
        let mut pieces = self.pieces.blocking_lock();
        loop {
            match pieces.blocking_recv() {
                Ok(piece) => return Some(piece),
                Err(RecvError::Lagged(_)) => *pieces = pieces.resubscribe(),
                Err(RecvError::Closed) => return None,
            }
        }
    }

    /// These never came, but there is still time for them.
    pub fn ask_again(&self, numbers: &[u32]) {
        self.carrier.throw(question(self.session, numbers));
    }

    /// The time on the computer in units of 100 ns, once it is known.
    pub fn clock(&self) -> Option<u64> {
        let by = self.ahead.lock().unwrap().by?;
        Some(clock().wrapping_add_signed(by))
    }

    /// Whoever waits gets `None` soon.
    pub fn end(&self) {
        self.stop.cancel();
    }
}

async fn hear_stream(
    mut send: Outgoing,
    mut recv: Incoming,
    into: broadcast::Sender<Heard>,
    stop: CancellationToken,
) {
    let mut decoder = None;
    let mut number = 0;
    loop {
        let sound = tokio::select! {
            sound = wire::read_patiently::<Sound>(&mut recv) => sound,
            () = stop.cancelled() => break,
        };
        let Ok(mut sound) = sound else { break };
        if !sound.packet.is_empty() {
            if decoder.is_none() {
                decoder = Decoder::new();
            }
            let Some(decoder) = &mut decoder else { break };
            sound.samples = decoder.decode(&sound.packet);
        }
        let heard = Heard {
            number,
            first: sound.first,
            time: sound.time,
            volume: loudness(sound.volume.unwrap_or(1.0)),
            samples: sound.samples.into(),
        };
        if heard.is_whole() {
            number = number.wrapping_add(1);
            let _ = into.send(heard);
        }
    }
    // Without the stream there is no sound beside it either.
    stop.cancel();
    let _ = send.shutdown().await;
}

async fn hear_packets(
    carrier: Arc<dyn Carrier>,
    mut packets: broadcast::Receiver<Bytes>,
    session: [u8; 4],
    ahead: Arc<Mutex<Ahead>>,
    into: broadcast::Sender<Heard>,
    stop: CancellationToken,
) {
    let mut row = Row::default();
    loop {
        let packet = tokio::select! {
            packet = packets.recv() => packet,
            () = stop.cancelled() => return,
        };
        let packet = match packet {
            Ok(packet) => packet,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return,
        };
        match opened(&packet, session) {
            Some((SOUND, said)) => {
                if let Some(heard) = Heard::read(said) {
                    let _ = into.send(heard);
                }
            }
            Some((SMALL, said)) => {
                if let Some((number, small, before)) = Small::read(said) {
                    let now = Instant::now();
                    for heard in row.put(number, small, before, now) {
                        let _ = into.send(heard);
                    }
                    let missing = row.missing(now);
                    if !missing.is_empty() {
                        carrier.throw(question(session, &missing));
                    }
                }
            }
            Some((TIME, said)) => {
                if let ([asked, theirs], []) = said.as_chunks::<8>() {
                    let (asked, theirs) = (u64::from_be_bytes(*asked), u64::from_be_bytes(*theirs));
                    ahead.lock().unwrap().learn(asked, theirs, clock());
                }
            }
            _ => {}
        }
    }
}

/// A few times at once, and then now and again.
async fn ask_time(carrier: Arc<dyn Carrier>, session: [u8; 4], stop: CancellationToken) {
    let mut asked = 0;
    while !stop.is_cancelled() {
        let mut question = vec![ASK_TIME];
        question.extend(session);
        question.extend(clock().to_be_bytes());
        carrier.throw(question.into());
        asked += 1;
        let pause = Duration::from_millis(if asked < 8 { 50 } else { 1000 });
        tokio::select! {
            () = sleep(pause) => {}
            () = stop.cancelled() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quickest_answer_sets_the_clock() {
        let mut ahead = Ahead::default();
        // The other clock is 5,000 behind, and the way takes 100 in each direction.
        ahead.learn(10_000, 5_100, 10_200);
        assert_eq!(ahead.by, Some(-5_000));
        // On the way back it was held up, which says nothing about the clock.
        ahead.learn(20_000, 15_100, 90_000);
        assert_eq!(ahead.by, Some(-5_000));
    }

    /// Twenty compressed packets, the way the phone gets them.
    fn smalls() -> Vec<Small> {
        let mut encoder = Encoder::new(SHORT).unwrap();
        let packets = encoder.encode(&vec![1; 20 * SHORT * FRAME]).into_iter();
        packets
            .enumerate()
            .map(|(at, packet)| Small {
                first: at == 0,
                time: length_of(at * SHORT),
                volume: 1.0,
                packet: packet.into(),
            })
            .collect()
    }

    #[test]
    fn compressed_packets_come_out_in_order() {
        let (all, mut row, now) = (smalls(), Row::default(), Instant::now());
        assert_eq!(row.put(0, all[0].clone(), None, now).len(), 1);
        assert_eq!(row.put(2, all[2].clone(), None, now), []);
        assert_eq!(row.missing(now), [1]);
        // Not again at once.
        assert_eq!(row.missing(now), []);
        let heard = row.put(1, all[1].clone(), None, now);
        let numbers: Vec<_> = heard.iter().map(|one| (one.number, one.time)).collect();
        assert_eq!(numbers, [(1, 100_000), (2, 200_000)]);
        // Twice is once.
        assert_eq!(row.put(1, all[1].clone(), None, now), []);
        // The next one brings the lost one along.
        assert_eq!(
            row.put(4, all[4].clone(), Some(all[3].clone()), now).len(),
            2
        );
    }

    #[test]
    fn a_compressed_packet_that_never_comes_is_replaced() {
        let (all, mut row, now) = (smalls(), Row::default(), Instant::now());
        row.put(0, all[0].clone(), None, now);
        assert_eq!(row.put(2, all[2].clone(), None, now), []);
        let later = now + PATIENCE + Duration::from_millis(1);
        let heard = row.put(3, all[3].clone(), None, later);
        let times: Vec<_> = heard.iter().map(|one| (one.number, one.time)).collect();
        assert_eq!(times, [(1, 100_000), (2, 200_000), (3, 300_000)]);
        assert!(heard.iter().all(|one| one.samples.len() == SHORT * FRAME));
        // After a long outage it goes on with the newest.
        assert_eq!(row.put(500, all[5].clone(), None, later).len(), 1);
    }

    #[test]
    fn a_broken_packet_is_no_sound() {
        // It says that more follows than there is, or that nothing does.
        for length in [0_u16, 9] {
            let mut said = vec![0; HEADER - 5];
            said.extend(length.to_be_bytes());
            said.extend([1; 8]);
            assert_eq!(Small::read(&said), None);
        }
        assert_eq!(Heard::read(&[0; 10]), None);
        // Half a sample.
        assert_eq!(Heard::read(&[0; HEADER - 5 + 3]), None);
        let mut said = vec![0; HEADER - 5 + 4];
        said[13..17].copy_from_slice(&9_f32.to_be_bytes());
        assert_eq!(Heard::read(&said).unwrap().volume, 1.0);
        assert_eq!(opened(b"S\0\0", [0; 4]), None);
        assert_eq!(opened(b"S\0\0\0\x01x", [0; 4]), None);
    }
}
