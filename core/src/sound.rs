//! What the computer plays, heard on the phone.
//!
//! The phone opens a stream and the computer writes into it until the phone closes it. Only the
//! newest sound counts: what comes too late is left out instead of making the rest late, too.

use std::sync::Arc;

use bytes::Bytes;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{Mutex, broadcast},
};
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::{
    carrier::{Incoming, Outgoing},
    node::{Event, Inner, PeerState},
    opus::{Decoder, Encoder},
    proto::Sound,
    wire,
};

/// Samples per second and channel.
pub const SOUND_RATE: u32 = 48_000;
/// How many pieces may wait. The computer makes about a hundred per second.
const WAITING: usize = 16;
/// Of one piece. Far more than a tenth of a second.
const MAX_PIECE: usize = 64 * 1024;
/// Two channels with two bytes each.
const FRAME: usize = 4;

/// The side of the computer.
pub(crate) struct Stage(broadcast::Sender<Bytes>);

impl Default for Stage {
    fn default() -> Self {
        Self(broadcast::channel(WAITING).0)
    }
}

impl Stage {
    pub fn play(&self, sound: Vec<u8>) {
        for piece in Bytes::from(sound).chunks(MAX_PIECE) {
            // Fails only when nobody listens.
            let _ = self.0.send(Bytes::copy_from_slice(piece));
        }
    }

    pub fn listeners(&self) -> usize {
        self.0.receiver_count()
    }
}

/// Runs on the computer until the phone has heard enough.
pub(crate) async fn send(
    inner: &Inner,
    peer: &Arc<PeerState>,
    mut send: Outgoing,
    mut recv: Incoming,
    compressed: bool,
) {
    let id = peer.id;
    let mut encoder = compressed.then(Encoder::new).flatten();
    let mut pieces = inner.stage.0.subscribe();
    inner.emit(Event::Listening { id, on: true });
    loop {
        let piece = tokio::select! {
            piece = pieces.recv() => piece,
            // It says nothing more, so this is the end.
            _ = recv.read_u8() => break,
            () = peer.removed.cancelled() => break,
        };
        // Taking the permission back works at once, too.
        if !inner.may_control(id) {
            break;
        }
        match piece {
            Ok(samples) => {
                let sounds = match &mut encoder {
                    Some(encoder) => encoder.encode(&samples),
                    None => vec![Sound {
                        samples: samples.into(),
                        packet: Vec::new(),
                    }],
                };
                let mut sent = Ok(());
                for sound in &sounds {
                    sent = sent.and(wire::write(&mut send, sound).await);
                }
                if sent.is_err() {
                    break;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
    let _ = send.shutdown().await;
    drop(pieces);
    inner.emit(Event::Listening { id, on: false });
}

/// The side of the phone. Dropping it ends the sound.
pub struct Listener {
    pieces: Mutex<broadcast::Receiver<Bytes>>,
    _stop: DropGuard,
}

impl Listener {
    pub(crate) fn new(inner: &Inner, mut send: Outgoing, mut recv: Incoming) -> Self {
        let (into, pieces) = broadcast::channel(WAITING);
        let stop = CancellationToken::new();
        let stopped = stop.clone();
        inner.spawn(async move {
            let mut decoder = None;
            loop {
                let sound = tokio::select! {
                    sound = wire::read_patiently::<Sound>(&mut recv) => sound,
                    () = stopped.cancelled() => break,
                };
                let Ok(Sound {
                    mut samples,
                    packet,
                }) = sound
                else {
                    break;
                };
                if !packet.is_empty() {
                    if decoder.is_none() {
                        decoder = Decoder::new();
                    }
                    let Some(decoder) = &mut decoder else { break };
                    samples = decoder.decode(&packet);
                }
                if samples.len() % FRAME == 0 && samples.len() <= MAX_PIECE {
                    let _ = into.send(samples.into());
                }
            }
            let _ = send.shutdown().await;
        });
        Self {
            pieces: Mutex::new(pieces),
            _stop: stop.drop_guard(),
        }
    }

    /// 48,000 times per second left and right, 16 bits each, the low byte first. `None` at the end.
    pub async fn next(&self) -> Option<Bytes> {
        let mut pieces = self.pieces.lock().await;
        loop {
            match pieces.recv().await {
                Ok(piece) => return Some(piece),
                // Too slow: goes on with what plays now.
                Err(broadcast::error::RecvError::Lagged(_)) => *pieces = pieces.resubscribe(),
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}
