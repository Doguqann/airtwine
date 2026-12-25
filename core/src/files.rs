//! Files from one device to the other. A broken link only pauses them.
//!
//! After the offer is answered the content follows in pieces: a 4-byte length and that many bytes.
//! Length 0 ends the file and is followed by the BLAKE3 hash of all of it.

use std::{
    collections::{HashMap, VecDeque},
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use anyhow::Context;
use blake3::{Hash, Hasher};
use bytes::Bytes;
use iroh::EndpointId;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{Notify, mpsc},
    task::{JoinHandle, spawn_blocking},
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    carrier::{Incoming, Outgoing, Priority, RouteKind},
    names,
    node::{Event, Inner, PeerState, Session},
    proto::{Answer, Body, FileCancelled, FileOffer, FileReady, Message, Refusal, Reply},
    wire,
};

const PIECE: usize = 256 * 1024;
const MAX_PIECE: usize = 1024 * 1024;
/// Pieces that may wait between the disk and the network.
const AHEAD: usize = 4;
/// Above this the person decides whether a relay server may carry the file.
pub(crate) const RELAY_LIMIT: u64 = 25 * 1024 * 1024;
/// A direct route is often found a moment after the link comes up.
const ROUTE_GRACE: Duration = Duration::from_secs(5);
const REPORT_EVERY: Duration = Duration::from_millis(200);
/// How long an interrupted download waits for the sender before it counts as failed.
const GIVE_UP: Duration = Duration::from_secs(600);
const KEEP_PARTS: Duration = Duration::from_secs(7 * 86_400);
pub(crate) const PART_PREFIX: &str = ".airtwine-";

/// Something to send. The host opens it, so that Android can hand over files without a path.
pub struct FileSource {
    pub file: File,
    pub name: String,
    pub size: u64,
    /// Milliseconds since 1970, 0 when unknown.
    pub modified: u64,
    /// A picture that belongs in the clipboard of the other device.
    pub clipboard: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transfer {
    pub id: u64,
    pub peer: EndpointId,
    pub name: String,
    pub size: u64,
    pub done: u64,
    pub incoming: bool,
    /// Not a file that anyone wants to see in a list.
    pub clipboard: bool,
    pub state: TransferState,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TransferState {
    /// For its turn or for the other device to come back.
    Waiting,
    /// Large, and only a relay server connects the two devices right now.
    NeedsConsent,
    Running,
    /// `path` is set where the file arrived.
    Finished {
        path: Option<PathBuf>,
    },
    Failed(Failure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Cancelled,
    /// Usually a full disk on the receiving side.
    NotSaved,
    Corrupt,
    /// The file changed or disappeared while it was being sent.
    Unreadable,
    /// The sender did not come back.
    Lost,
    Refused,
}

impl From<Refusal> for Failure {
    fn from(why: Refusal) -> Self {
        match why {
            Refusal::Cancelled => Self::Cancelled,
            Refusal::NotSaved => Self::NotSaved,
            Refusal::Corrupt => Self::Corrupt,
            _ => Self::Refused,
        }
    }
}

pub(crate) struct Files {
    folder: Mutex<PathBuf>,
    clipboard: PathBuf,
    running: Mutex<HashMap<u64, Arc<Handle>>>,
    /// Downloads by the name of their partial file.
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    /// Downloads that ended and what to answer if the sender did not hear about it.
    over: Mutex<VecDeque<(EndpointId, u64, Reply)>>,
}

#[derive(Default)]
struct Handle {
    cancelled: CancellationToken,
    relay_allowed: Notify,
}

struct Slot {
    id: u64,
    peer: EndpointId,
    /// The number that the sender gave it.
    transfer: AtomicU64,
    handle: Arc<Handle>,
    /// Held while the partial file is open. The next attempt waits for it.
    busy: Arc<tokio::sync::Mutex<()>>,
    /// Counts attempts, so that an old timeout does not end a new one.
    attempts: AtomicU64,
}

/// Why one attempt to send ended early.
enum Stop {
    /// The link broke. Try again once it is back.
    Lost(anyhow::Error),
    Failed(Failure),
}

struct Reporter {
    inner: Arc<Inner>,
    /// The item in the common box, or 0. The box tells about it then.
    shelf: u64,
    transfer: Transfer,
    last: Instant,
}

impl Reporter {
    fn new(inner: &Arc<Inner>, transfer: Transfer, shelf: u64) -> Self {
        let mut new = Self {
            inner: inner.clone(),
            shelf,
            transfer,
            last: Instant::now(),
        };
        new.state(new.transfer.state.clone());
        new
    }

    fn state(&mut self, state: TransferState) {
        self.transfer.state = state;
        self.last = Instant::now();
        if self.shelf == 0 {
            self.inner.emit(Event::Transfer(self.transfer.clone()));
        } else if self.transfer.incoming {
            self.inner.shelf.progress(self.shelf, self.transfer.done);
            self.inner.emit(Event::ShelfChanged);
        }
    }

    fn change(&mut self, state: TransferState) {
        if self.transfer.state != state {
            self.state(state);
        }
    }

    fn progress(&mut self, done: u64) {
        self.transfer.done = done;
        if self.last.elapsed() >= REPORT_EVERY {
            self.state(TransferState::Running);
        }
    }
}

impl Files {
    pub fn new(folder: PathBuf, clipboard: PathBuf) -> Self {
        let old = folder.clone();
        // Leftovers of downloads that never went on.
        std::thread::spawn(move || clean(&old));
        Self {
            folder: Mutex::new(folder),
            clipboard,
            running: Mutex::default(),
            slots: Mutex::default(),
            over: Mutex::default(),
        }
    }

    pub fn set_folder(&self, folder: PathBuf) {
        *self.folder.lock().unwrap() = folder;
    }

    pub fn cancel(&self, id: u64) {
        if let Some(handle) = self.running.lock().unwrap().get(&id) {
            handle.cancelled.cancel();
        }
    }

    pub fn allow_relay(&self, id: u64) {
        if let Some(handle) = self.running.lock().unwrap().get(&id) {
            handle.relay_allowed.notify_one();
        }
    }

    /// The sender will not go on with this one.
    pub fn given_up(&self, peer: EndpointId, transfer: u64) {
        // It may overtake the offer.
        self.remember(peer, transfer, Refusal::Cancelled.into());
        for slot in self.slots.lock().unwrap().values() {
            if slot.peer == peer && slot.transfer.load(Ordering::Relaxed) == transfer {
                slot.handle.cancelled.cancel();
            }
        }
    }

    fn remember(&self, peer: EndpointId, transfer: u64, reply: Reply) {
        let mut over = self.over.lock().unwrap();
        over.push_back((peer, transfer, reply));
        if over.len() > 64 {
            over.pop_front();
        }
    }

    fn register(&self) -> (u64, Arc<Handle>) {
        let (id, handle) = (rand::random(), Arc::new(Handle::default()));
        self.running.lock().unwrap().insert(id, handle.clone());
        (id, handle)
    }

    // ---- Sending ----

    pub fn send(inner: &Arc<Inner>, peer: Arc<PeerState>, source: FileSource) -> u64 {
        Self::send_item(inner, peer, source, 0, String::new())
    }

    /// `shelf` is the item in the common box that it belongs to, or 0. `into` is a shared folder
    /// there, or empty.
    pub fn send_item(
        inner: &Arc<Inner>,
        peer: Arc<PeerState>,
        source: FileSource,
        shelf: u64,
        into: String,
    ) -> u64 {
        let (id, handle) = inner.files.register();
        let mut report = Reporter::new(
            inner,
            Transfer {
                id,
                peer: peer.id,
                name: names::safe(&source.name),
                size: source.size,
                done: 0,
                incoming: false,
                clipboard: source.clipboard,
                state: TransferState::Waiting,
            },
            shelf,
        );
        let inner2 = inner.clone();
        inner.spawn(async move {
            let sent = tokio::select! {
                sent = deliver(&peer, source, into, &handle, &mut report) => sent,
                () = peer.removed.cancelled() => Err(Failure::Refused),
            };
            inner2.files.running.lock().unwrap().remove(&id);
            inner2.shelf.sent(peer.id, shelf);
            let given_up = matches!(sent, Err(Failure::Cancelled | Failure::Unreadable));
            report.state(match sent {
                Ok(()) => TransferState::Finished { path: None },
                Err(why) => TransferState::Failed(why),
            });
            if given_up {
                let body = Body::FileCancelled(FileCancelled { transfer: id });
                let _ = inner2.tell(&peer, body, Some(GIVE_UP)).await;
            }
        });
        id
    }

    // ---- Receiving ----

    pub async fn receive(
        inner: &Arc<Inner>,
        peer: &Arc<PeerState>,
        offer: FileOffer,
        mut send: Outgoing,
        recv: Incoming,
    ) {
        let shelf = offer.shelf;
        if shelf != 0 && !inner.shelf.expects(peer.id, shelf, offer.size) {
            return answer(&mut send, Refusal::Invalid.into()).await;
        }
        Self::take(inner, peer, offer, send, recv).await;
        if shelf != 0 {
            // Also when it was interrupted: whoever has it is asked again.
            inner.item_over(shelf).await;
        }
    }

    async fn take(
        inner: &Arc<Inner>,
        peer: &Arc<PeerState>,
        offer: FileOffer,
        mut send: Outgoing,
        mut recv: Incoming,
    ) {
        let files = &inner.files;
        let over = {
            let over = files.over.lock().unwrap();
            let same = over
                .iter()
                .find(|o| (o.0, o.1) == (peer.id, offer.transfer));
            same.map(|(_, _, reply)| reply.clone())
        };
        if let Some(reply) = over {
            return answer(&mut send, reply).await;
        }
        let into = match offer.into.as_str() {
            "" => None,
            path => {
                let path = path.to_owned();
                match inner.on_disk(move |shared| shared.target(&path)).await {
                    Ok(folder) => Some(folder),
                    Err(why) => return answer(&mut send, why.into()).await,
                }
            }
        };
        let name = names::safe(&offer.name);
        let part = part_name(peer.id, &offer);
        let slot = files.slot(&part, peer.id, offer.transfer);
        let attempt = slot.attempts.fetch_add(1, Ordering::Relaxed) + 1;
        // The attempt before this one may still be finishing its last write.
        let busy = timeout(Duration::from_secs(10), slot.busy.clone().lock_owned()).await;
        let Ok(busy) = busy else {
            return answer(&mut send, Refusal::NotSaved.into()).await;
        };
        let mut report = Reporter::new(
            inner,
            Transfer {
                id: slot.id,
                peer: peer.id,
                name: name.clone(),
                size: offer.size,
                done: 0,
                incoming: true,
                clipboard: offer.clipboard,
                state: TransferState::Waiting,
            },
            offer.shelf,
        );
        let folder = if offer.shelf != 0 {
            inner.shelf.folder_of(offer.shelf)
        } else if offer.clipboard {
            files.clipboard.clone()
        } else {
            files.folder.lock().unwrap().clone()
        };
        let part = folder.join(part);
        // What is not complete yet stays out of the way until then.
        let folder = into.unwrap_or(folder);
        let got = tokio::select! {
            got = download(&part, &offer, busy, &mut send, &mut recv, &mut report) => got,
            () = slot.handle.cancelled.cancelled() => Err(Stop::Failed(Failure::Cancelled)),
        };
        let result = match got {
            Ok(()) => {
                let from = part.clone();
                let moved = spawn_blocking(move || publish(&from, &folder, &name, offer.modified));
                match moved.await {
                    Ok(Ok(path)) => Ok(path),
                    other => {
                        tracing::warn!("could not keep the file: {other:?}");
                        Err(Failure::NotSaved)
                    }
                }
            }
            Err(Stop::Failed(why)) => Err(why),
            Err(Stop::Lost(err)) => {
                tracing::debug!("download interrupted: {err:#}");
                report.state(TransferState::Waiting);
                return give_up_later(inner, slot, attempt, report, part);
            }
        };
        files.release(&slot);
        let (reply, state) = match result {
            Ok(path) => {
                files.remember(peer.id, offer.transfer, Reply::done());
                (Reply::done(), TransferState::Finished { path: Some(path) })
            }
            Err(why) => {
                // Cancelled on purpose or useless, so nothing is worth keeping.
                let _ = tokio::fs::remove_file(&part).await;
                let refusal = match why {
                    Failure::Cancelled => Refusal::Cancelled,
                    Failure::Corrupt => Refusal::Corrupt,
                    _ => Refusal::NotSaved,
                };
                (refusal.into(), TransferState::Failed(why))
            }
        };
        report.state(state);
        answer(&mut send, reply).await;
        // Kept open until here: closing it early would hide the answer from the sender.
        drop(recv);
    }

    fn slot(&self, part: &str, peer: EndpointId, transfer: u64) -> Arc<Slot> {
        let mut slots = self.slots.lock().unwrap();
        if let Some(slot) = slots.get(part) {
            slot.transfer.store(transfer, Ordering::Relaxed);
            return slot.clone();
        }
        let (id, handle) = self.register();
        let slot = Arc::new(Slot {
            id,
            peer,
            transfer: transfer.into(),
            handle,
            busy: Arc::default(),
            attempts: AtomicU64::new(0),
        });
        slots.insert(part.to_owned(), slot.clone());
        slot
    }

    fn release(&self, slot: &Arc<Slot>) {
        self.running.lock().unwrap().remove(&slot.id);
        self.slots.lock().unwrap().retain(|_, s| s.id != slot.id);
    }
}

/// The partial file stays, so sending the same file again still goes on where it stopped.
fn give_up_later(
    inner: &Arc<Inner>,
    slot: Arc<Slot>,
    attempt: u64,
    mut report: Reporter,
    part: PathBuf,
) {
    let inner2 = inner.clone();
    inner.spawn(async move {
        let why = tokio::select! {
            () = sleep(GIVE_UP) => Failure::Lost,
            () = slot.handle.cancelled.cancelled() => Failure::Cancelled,
        };
        if slot.attempts.load(Ordering::Relaxed) == attempt {
            inner2.files.release(&slot);
            if why == Failure::Cancelled {
                let transfer = slot.transfer.load(Ordering::Relaxed);
                let refusal = Refusal::Cancelled.into();
                inner2.files.remember(slot.peer, transfer, refusal);
                let _ = tokio::fs::remove_file(&part).await;
            }
            report.state(TransferState::Failed(why));
        }
    });
}

async fn answer(send: &mut Outgoing, reply: Reply) {
    let _ = wire::write(send, &reply).await;
    let _ = send.shutdown().await;
}

async fn deliver(
    peer: &PeerState,
    source: FileSource,
    into: String,
    handle: &Handle,
    report: &mut Reporter,
) -> Result<(), Failure> {
    let offer = FileOffer {
        name: report.transfer.name.clone(),
        size: source.size,
        modified: source.modified,
        transfer: report.transfer.id,
        clipboard: source.clipboard,
        shelf: report.shelf,
        into,
    };
    let file = Arc::new(source.file);
    // Not all at once, that would only make each of them slower.
    let _turn = tokio::select! {
        turn = peer.sending.acquire() => turn,
        () = handle.cancelled.cancelled() => return Err(Failure::Cancelled),
    };
    let mut sessions = peer.session.subscribe();
    let mut relay_allowed = false;
    let mut corrupt = false;
    loop {
        let ready = async {
            loop {
                let session = sessions.wait_for(Option::is_some).await;
                let session = session.ok().and_then(|s| s.clone());
                let Some(session) = session else {
                    std::future::pending().await
                };
                if offer.size <= RELAY_LIMIT || relay_allowed {
                    return session;
                }
                match wait_for_route(&session, handle, report).await {
                    Some(allowed) => {
                        relay_allowed |= allowed;
                        return session;
                    }
                    None => report.change(TransferState::Waiting),
                }
            }
        };
        let session = tokio::select! {
            session = ready => session,
            () = handle.cancelled.cancelled() => return Err(Failure::Cancelled),
        };
        match upload(&session, &file, &offer, handle, report).await {
            Ok(()) => return Ok(()),
            // Worth one more try from the start: the old part may have been damaged.
            Err(Stop::Failed(Failure::Corrupt)) if !corrupt => corrupt = true,
            Err(Stop::Failed(why)) => return Err(why),
            Err(Stop::Lost(err)) => {
                tracing::debug!("upload interrupted: {err:#}");
                report.change(TransferState::Waiting);
                // Usually the link is gone. If it is not, this keeps the loop from spinning.
                tokio::select! {
                    _ = session.carrier.closed() => {}
                    () = sleep(Duration::from_secs(2)) => {}
                    () = handle.cancelled.cancelled() => return Err(Failure::Cancelled),
                }
            }
        }
    }
}

/// `Some(true)` when the person allowed the relay, `Some(false)` when there is a better route and
/// `None` when the link ended.
async fn wait_for_route(session: &Session, handle: &Handle, report: &mut Reporter) -> Option<bool> {
    let start = Instant::now();
    loop {
        if session
            .carrier
            .route()
            .is_some_and(|r| r.kind != RouteKind::Relay)
        {
            return Some(false);
        }
        if start.elapsed() >= ROUTE_GRACE {
            report.change(TransferState::NeedsConsent);
        }
        tokio::select! {
            () = sleep(Duration::from_millis(500)) => {}
            () = handle.relay_allowed.notified() => return Some(true),
            _ = session.carrier.closed() => return None,
        }
    }
}

async fn upload(
    session: &Session,
    file: &Arc<File>,
    offer: &FileOffer,
    handle: &Handle,
    report: &mut Reporter,
) -> Result<(), Stop> {
    let lost = |err: anyhow::Error| Stop::Lost(err);
    let (mut send, mut recv) = session.carrier.open(Priority::Bulk).await.map_err(lost)?;
    let message = Message {
        id: rand::random(),
        body: Some(Body::File(offer.clone())),
    };
    wire::write(&mut send, &message).await.map_err(lost)?;
    let reply = wire::read::<Reply>(&mut recv).await.map_err(lost)?;
    let offset = match reply.accepted() {
        Ok(Answer::FileReady(FileReady { offset })) if offset <= offer.size => offset,
        Ok(Answer::Done(_)) => return Ok(()),
        Ok(_) => return Err(Stop::Failed(Failure::Refused)),
        Err(why) => return Err(Stop::Failed(why.into())),
    };
    report.transfer.done = offset;
    report.state(TransferState::Running);

    let (pieces, mut ready) = mpsc::channel(AHEAD);
    let reader = {
        let (file, size) = (file.clone(), offer.size);
        spawn_blocking(move || read_pieces(&file, offset, size, &pieces))
    };
    let mut done = offset;
    let written = loop {
        let piece = tokio::select! {
            piece = ready.recv() => piece,
            () = handle.cancelled.cancelled() => return Err(Stop::Failed(Failure::Cancelled)),
        };
        let Some(piece): Option<Bytes> = piece else {
            break Ok(());
        };
        let write = async {
            send.write_u32(piece.len() as u32).await?;
            send.write_all(&piece).await
        };
        tokio::select! {
            written = write => if let Err(err) = written { break Err(err) },
            () = handle.cancelled.cancelled() => return Err(Stop::Failed(Failure::Cancelled)),
        }
        done += piece.len() as u64;
        report.progress(done);
    };
    drop(ready);
    // Awaited in every case, because the next attempt uses the same file.
    let hash = reader
        .await
        .unwrap_or_else(|err| Err(io::Error::other(err)));
    if written.is_ok() {
        let hash = hash.map_err(|_| Stop::Failed(Failure::Unreadable))?;
        let end = async {
            send.write_u32(0).await?;
            send.write_all(hash.as_bytes()).await?;
            send.shutdown().await
        };
        let _ = end.await;
    }
    // After a failed write there may still be an answer that says why.
    let patience = Duration::from_secs(if written.is_ok() { 60 } else { 3 });
    let reply = timeout(patience, wire::read_patiently::<Reply>(&mut recv)).await;
    match reply
        .context("no answer")
        .and_then(|reply| reply)
        .map_err(lost)?
        .accepted()
    {
        Ok(_) => {
            report.transfer.done = offer.size;
            Ok(())
        }
        Err(why) => Err(Stop::Failed(why.into())),
    }
}

/// Old phones count in 32 bits, where 4 GB would become nothing.
fn piece_size(left: u64) -> usize {
    left.min(PIECE as u64) as usize
}

/// Runs on its own thread. Ends early when nobody takes the pieces any more.
fn read_pieces(
    mut file: &File,
    offset: u64,
    size: u64,
    pieces: &mpsc::Sender<Bytes>,
) -> io::Result<Hash> {
    let mut hash = Hasher::new();
    file.seek(SeekFrom::Start(0))?;
    let mut at = 0;
    while at < size {
        // The part the other side already has is only hashed.
        let end = if at < offset { offset } else { size };
        let mut piece = vec![0; piece_size(end - at)];
        file.read_exact(&mut piece)?;
        hash.update(&piece);
        at += piece.len() as u64;
        if at > offset && pieces.blocking_send(piece.into()).is_err() {
            return Err(io::ErrorKind::Interrupted.into());
        }
    }
    Ok(hash.finalize())
}

/// Fills the partial file and checks it.
async fn download(
    part: &Path,
    offer: &FileOffer,
    busy: tokio::sync::OwnedMutexGuard<()>,
    send: &mut Outgoing,
    recv: &mut Incoming,
    report: &mut Reporter,
) -> Result<(), Stop> {
    let not_saved = |err: io::Error| {
        tracing::warn!("cannot write the file: {err}");
        Stop::Failed(Failure::NotSaved)
    };
    let opened = {
        let (part, size) = (part.to_owned(), offer.size);
        spawn_blocking(move || open_part(&part, size)).await
    };
    let (file, hash, offset) = opened
        .unwrap_or_else(|err| Err(io::Error::other(err)))
        .map_err(not_saved)?;
    let reply: Reply = Answer::FileReady(FileReady { offset }).into();
    wire::write(send, &reply).await.map_err(Stop::Lost)?;
    report.transfer.done = offset;
    report.state(TransferState::Running);

    let (pieces, ready) = mpsc::channel(AHEAD);
    // Holds `busy` until the last byte is on its way to the disk, even if this task is dropped.
    let writer = spawn_blocking(move || write_pieces(file, hash, ready, busy));
    let arrived = take_pieces(recv, offset, offer.size, &pieces, report).await;
    drop(pieces);
    let written = finish(writer).await.map_err(not_saved);
    let expected = match arrived {
        Ok(hash) => hash,
        // A failed write also ends the reading; the disk is the real reason then.
        Err(stop) => return Err(written.err().unwrap_or(stop)),
    };
    if written? == expected {
        Ok(())
    } else {
        Err(Stop::Failed(Failure::Corrupt))
    }
}

async fn finish(writer: JoinHandle<io::Result<Hash>>) -> io::Result<Hash> {
    writer
        .await
        .unwrap_or_else(|err| Err(io::Error::other(err)))
}

async fn take_pieces(
    recv: &mut Incoming,
    offset: u64,
    size: u64,
    pieces: &mpsc::Sender<Bytes>,
    report: &mut Reporter,
) -> Result<Hash, Stop> {
    let lost = |err: io::Error| Stop::Lost(err.into());
    let mut done = offset;
    loop {
        let length = recv.read_u32().await.map_err(lost)?;
        match length {
            0 if done == size => {
                let mut hash = [0; 32];
                recv.read_exact(&mut hash).await.map_err(lost)?;
                return Ok(hash.into());
            }
            // Shorter or longer than offered.
            0 => return Err(Stop::Failed(Failure::Corrupt)),
            _ if length as usize > MAX_PIECE || done + u64::from(length) > size => {
                return Err(Stop::Failed(Failure::Corrupt));
            }
            _ => {}
        }
        let mut piece = vec![0; length as usize];
        recv.read_exact(&mut piece).await.map_err(lost)?;
        if pieces.send(piece.into()).await.is_err() {
            return Err(Stop::Failed(Failure::NotSaved));
        }
        done += u64::from(length);
        report.progress(done);
    }
}

fn open_part(part: &Path, size: u64) -> io::Result<(File, Hasher, u64)> {
    if let Some(folder) = part.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(part)?;
    if file.metadata()?.len() > size {
        file.set_len(0)?;
    }
    let mut hash = Hasher::new();
    let offset = io::copy(&mut file, &mut hash)?;
    Ok((file, hash, offset))
}

fn write_pieces(
    mut file: File,
    mut hash: Hasher,
    mut pieces: mpsc::Receiver<Bytes>,
    _busy: tokio::sync::OwnedMutexGuard<()>,
) -> io::Result<Hash> {
    while let Some(piece) = pieces.blocking_recv() {
        file.write_all(&piece)?;
        hash.update(&piece);
    }
    Ok(hash.finalize())
}

/// The same file from the same device finds its partial download again.
fn part_name(peer: EndpointId, offer: &FileOffer) -> String {
    let mut hash = Hasher::new();
    hash.update(peer.as_bytes());
    hash.update(&offer.size.to_be_bytes());
    hash.update(&offer.modified.to_be_bytes());
    hash.update(offer.name.as_bytes());
    hash.update(&[offer.clipboard.into()]);
    hash.update(offer.into.as_bytes());
    format!("{PART_PREFIX}{}.part", &hash.finalize().to_hex()[..24])
}

/// Gives the finished file its name without ever replacing another one.
pub(crate) fn publish(
    part: &Path,
    folder: &Path,
    name: &str,
    modified: u64,
) -> io::Result<PathBuf> {
    if modified > 0 {
        let time = SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(modified));
        if let (Some(time), Ok(file)) = (time, OpenOptions::new().write(true).open(part)) {
            let _ = file.set_modified(time);
        }
    }
    for number in 0..10_000 {
        let path = folder.join(match number {
            0 => name.to_owned(),
            _ => names::numbered(name, number),
        });
        // Reserves the name first, because a rename would silently replace an existing file.
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => {
                let moved = match fs::rename(part, &path) {
                    // Such as a memory card.
                    Err(err) if err.kind() == io::ErrorKind::CrossesDevices => {
                        copy_over(part, &path)
                    }
                    moved => moved,
                };
                return match moved {
                    Ok(()) => Ok(path),
                    Err(err) => {
                        let _ = fs::remove_file(&path);
                        Err(err)
                    }
                };
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn copy_over(part: &Path, path: &Path) -> io::Result<()> {
    fs::copy(part, path)?;
    let time = fs::metadata(part).and_then(|info| info.modified());
    if let (Ok(time), Ok(file)) = (time, OpenOptions::new().write(true).open(path)) {
        let _ = file.set_modified(time);
    }
    let _ = fs::remove_file(part);
    Ok(())
}

fn clean(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let ours = name.starts_with(PART_PREFIX) && name.ends_with(".part");
        let old = entry
            .metadata()
            .and_then(|data| data.modified())
            .is_ok_and(|time| time.elapsed().is_ok_and(|age| age > KEEP_PARTS));
        if ours && old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_gigabytes_are_not_nothing() {
        assert_eq!(piece_size(1 << 32), PIECE);
        assert_eq!(piece_size(5), 5);
    }

    #[test]
    fn publishing_never_replaces_a_file() {
        let folder = tempfile::tempdir().unwrap();
        for (number, expected) in ["foto.jpg", "foto (1).jpg", "foto (2).jpg"]
            .iter()
            .enumerate()
        {
            let part = folder.path().join("x.part");
            fs::write(&part, [number as u8]).unwrap();
            let path = publish(&part, folder.path(), "foto.jpg", 1_700_000_000_000).unwrap();
            assert_eq!(path, folder.path().join(expected));
            assert_eq!(fs::read(&path).unwrap(), [number as u8]);
            assert!(!part.exists());
            let time = fs::metadata(&path).unwrap().modified().unwrap();
            assert_eq!(
                time,
                SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
            );
        }
    }

    #[test]
    fn cleaning_touches_only_old_parts() {
        let folder = tempfile::tempdir().unwrap();
        let old = SystemTime::now() - KEEP_PARTS * 2;
        for (name, time) in [
            (".airtwine-1.part", Some(old)),
            (".airtwine-2.part", None),
            ("tatil.part", Some(old)),
            ("foto.jpg", Some(old)),
        ] {
            let file = File::create(folder.path().join(name)).unwrap();
            if let Some(time) = time {
                file.set_modified(time).unwrap();
            }
        }
        clean(folder.path());
        assert!(!folder.path().join(".airtwine-1.part").exists());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3);
    }
}
