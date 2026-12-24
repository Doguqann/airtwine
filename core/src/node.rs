//! One device: who it is paired with, the links to them, and what goes over those links.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey, TransportAddr,
    endpoint::{Connection, presets},
};
use iroh_mdns_address_lookup::MdnsAddressLookup;
use tokio::{
    io::AsyncWriteExt,
    sync::{Semaphore, oneshot, watch},
    task::{AbortHandle, JoinSet},
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    carrier::{
        Carrier, CloseCode, Closed, Incoming, IrohCarrier, Outgoing, Priority, Route, RouteKind,
    },
    control::{self, Controller},
    files::{FileSource, Files, Transfer},
    gallery::{Album, Gallery},
    inbox::{Inbox, Letters},
    pairing::{Invitation, Ticket, code},
    proto::{
        Answer, AnswerCall, Battery, Board, Body, Call, Clipboard, DeviceKind, Empty,
        FileCancelled, Focus, Health, Hello, InUse, InputAction, Link, Listen, Listing, Media,
        MediaAction, MediaCommand, Message, MorePhotos, MoreTexts, MoreThreads, NewName, Notice,
        NoticeKey, NoticeReply, Notices, Output, PageId, PairRequest, PhotoId, Photos, Pressed,
        Refusal, Reply, Ring, Run, SendText, SharedPath, ShelfId, Slides, Texts, Threads, VERSION,
        Watch,
    },
    shared::{Shared, SharedFolder},
    shelf::{Shelf, ShelfEntry},
    sound::{self, Listener, Stage},
    wire,
};

const ALPN: &[u8] = b"airtwine/1";
const PAIR_ALPN: &[u8] = b"airtwine/pair/1";

/// Waits between dials. A network change skips the current wait.
const BACKOFF_SECS: [u64; 6] = [1, 2, 5, 10, 30, 60];
/// A link must live this long before the backoff starts over.
const STABLE_AFTER: Duration = Duration::from_secs(30);
const DIAL_TIMEOUT: Duration = Duration::from_secs(20);
const GREETING: Duration = Duration::from_secs(10);
const REQUEST: Duration = Duration::from_secs(10);
/// On a new network iroh first asks every relay for our outside address and only then looks for a
/// path. One relay that does not answer holds that up for 3 s, a new connection takes far less.
const REDIAL_AFTER: Duration = Duration::from_millis(1500);
/// How long the person at the computer has to say yes.
const DECISION: Duration = Duration::from_secs(60);
const MAX_STREAMS: usize = 64;
/// So that a small file does not wait for a large one.
const SENDING: usize = 3;
const MAX_NAME: usize = 64;
const MAX_CLIPBOARD: usize = 1024 * 1024;
const MAX_URL: usize = 8192;
const MAX_ADDRESSES: usize = 4;
const MAX_NOTICE_KEY: usize = 1024;
const MAX_REPLY: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    pub id: EndpointId,
    pub name: String,
    pub kind: DeviceKind,
    /// Whether this device is the one that dials. Exactly one side of a pair does.
    pub dials: bool,
    /// Where it was last seen on the same network. The quickest way back.
    pub addresses: Vec<SocketAddr>,
}

pub struct Config {
    pub secret: [u8; 32],
    pub name: String,
    pub kind: DeviceKind,
    /// Version shown to the other side.
    pub app: String,
    pub downloads: PathBuf,
    /// Pictures for the clipboard go here. The host empties it.
    pub clipboard: PathBuf,
    /// Files in the common box are kept here.
    pub shelf: PathBuf,
    /// The last [`Event::ShelfSaved`], or nothing.
    pub shelf_items: Vec<u8>,
    pub peers: Vec<Peer>,
    /// A port that stays the same makes [`Peer::addresses`] useful after a restart.
    pub port: Option<u16>,
    pub reach: Reach,
}

/// Where a node can be reached from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Everywhere,
    /// Only this computer: no lookup, no relay, no firewall question. For tests.
    Loopback,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Someone has the pairing code. Show `code` and answer with [`Node::answer_pairing`].
    PairingAsked {
        id: EndpointId,
        name: String,
        kind: DeviceKind,
        code: String,
    },
    PairingFailed {
        id: EndpointId,
        why: PairingFailure,
    },
    /// New or changed. Store it and pass it back in [`Config::peers`].
    PeerSaved(Peer),
    PeerRemoved {
        id: EndpointId,
        /// The other side deleted the pairing.
        by_peer: bool,
    },
    /// Also when a new link takes the place of one that still looked fine: the program on the
    /// other side may have been started again and know nothing any more.
    Online {
        id: EndpointId,
        outage: Option<Duration>,
    },
    Offline {
        id: EndpointId,
        reason: String,
    },
    RouteChanged {
        id: EndpointId,
        route: Route,
    },
    Battery {
        id: EndpointId,
        battery: Battery,
    },
    Ring {
        id: EndpointId,
        on: bool,
    },
    Link {
        id: EndpointId,
        url: String,
    },
    Clipboard {
        id: EndpointId,
        text: String,
        /// Nobody asked for it to be sent.
        auto: bool,
    },
    Transfer(Transfer),
    /// New on the phone, or changed.
    Notice {
        id: EndpointId,
        notice: Notice,
    },
    /// All of them. Whatever is not among them is gone.
    Notices {
        id: EndpointId,
        all: Vec<Notice>,
    },
    NoticeGone {
        id: EndpointId,
        key: String,
        time: u64,
    },
    /// Take it away, unless it is newer than `time`.
    DismissNotice {
        id: EndpointId,
        key: String,
        time: u64,
    },
    NoticeReply {
        id: EndpointId,
        key: String,
        text: String,
    },
    NoticeReplyFailed {
        id: EndpointId,
        key: String,
        time: u64,
    },
    /// What plays there now.
    Media {
        id: EndpointId,
        media: Media,
    },
    /// The other side wants this from what plays here.
    MediaCommand {
        id: EndpointId,
        player: String,
        action: MediaAction,
        value: u64,
    },
    /// A call began or ended on the phone.
    Call {
        id: EndpointId,
        call: Call,
    },
    /// Someone at the computer takes or refuses the call.
    AnswerCall {
        id: EndpointId,
        accept: bool,
    },
    /// The phone would like to be mouse and keyboard, see [`Node::allow_control`].
    ControlWanted {
        id: EndpointId,
    },
    /// It is now, until [`Event::ControlEnded`].
    ControlStarted {
        id: EndpointId,
    },
    Input {
        id: EndpointId,
        action: InputAction,
    },
    /// Whatever it holds down has to be let go.
    ControlEnded {
        id: EndpointId,
    },
    /// The buttons that this phone can show.
    Board {
        id: EndpointId,
        board: Board,
    },
    ShowPage {
        id: EndpointId,
        page: String,
    },
    /// Only from a phone that may control.
    Pressed {
        id: EndpointId,
        pressed: Pressed,
    },
    Output {
        id: EndpointId,
        output: Output,
    },
    Stop {
        id: EndpointId,
        run: u64,
    },
    /// The phone looks at how this computer is doing, or stopped to.
    Watch {
        id: EndpointId,
        on: bool,
    },
    Health {
        id: EndpointId,
        health: Health,
    },
    Lock {
        id: EndpointId,
    },
    /// The computer may show old text messages now.
    TextsChanged {
        id: EndpointId,
    },
    /// What to give back in [`Config::shelf_items`]. People keep private things in there.
    ShelfSaved(Vec<u8>),
    /// See [`Node::shelf`]. Also comes while a file is on its way.
    ShelfChanged,
    /// It hears what this computer plays, see [`Node::play`].
    Listening {
        id: EndpointId,
        on: bool,
    },
    Focus {
        id: EndpointId,
        seconds: u32,
    },
    Slides {
        id: EndpointId,
        slides: Slides,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingFailure {
    Unreachable,
    /// Used, expired or simply wrong.
    BadCode,
    Declined,
    NoAnswer,
}

/// Must not block: it runs in the middle of the network code.
pub type OnEvent = Arc<dyn Fn(Event) + Send + Sync>;

#[derive(Debug, Clone, PartialEq)]
pub struct PeerStatus {
    pub peer: Peer,
    pub online: bool,
    pub route: Option<Route>,
    pub battery: Option<Battery>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Ring(bool),
    Link(String),
    Clipboard {
        text: String,
        auto: bool,
    },
    Notice(Notice),
    /// To be sent whenever the other device comes online: single ones are not kept for it.
    Notices(Vec<Notice>),
    NoticeGone {
        key: String,
        time: u64,
    },
    DismissNotice {
        key: String,
        time: u64,
    },
    NoticeReply {
        key: String,
        text: String,
    },
    NoticeReplyFailed {
        key: String,
        time: u64,
    },
    /// Like [`Content::Notices`], to be sent again whenever the other device comes online.
    Media(Media),
    MediaCommand {
        player: String,
        action: MediaAction,
        value: u64,
    },
    Call(Call),
    /// Takes the call of the phone, or refuses it.
    AnswerCall(bool),
    /// To be sent again whenever the phone comes online, like the next one.
    Board(Board),
    ShowPage(String),
    Pressed(Pressed),
    Output(Output),
    Stop(u64),
    Slides(Slides),
    /// To be sent again every few seconds, because the phone may be gone without a word.
    Watch(bool),
    Health(Health),
    Lock,
    TextsChanged,
    /// Seconds without interruptions, 0 to end them.
    Focus(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    Delivered,
    /// Goes out as soon as the other device is back.
    Queued,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("not paired with this device")]
    NotPaired,
    #[error("the device is not connected")]
    Offline,
    #[error("the other device refused: {0:?}")]
    Refused(Refusal),
    #[error("not a web address")]
    BadLink,
    #[error("too long")]
    TooLong,
    #[error("{0}")]
    Failed(String),
}

pub fn new_secret() -> [u8; 32] {
    SecretKey::generate().to_bytes()
}

#[derive(Clone)]
pub(crate) struct Session {
    number: u64,
    pub carrier: Arc<dyn Carrier>,
}

struct Waiting {
    message: Message,
    until: Instant,
}

pub(crate) struct PeerState {
    pub id: EndpointId,
    info: Mutex<Peer>,
    pub session: watch::Sender<Option<Session>>,
    lost_at: Mutex<Option<Instant>>,
    waiting: Mutex<VecDeque<Waiting>>,
    /// Ids of the last messages, because one can arrive twice.
    seen: Mutex<VecDeque<u64>>,
    battery: Mutex<Option<Battery>>,
    /// What it said last with [`Body::InUse`], and what it was told.
    in_use: AtomicBool,
    told_in_use: AtomicBool,
    pub sending: Semaphore,
    dialer: Mutex<Option<AbortHandle>>,
    pub removed: CancellationToken,
}

struct Offer {
    invitation: Invitation,
    /// Set while the person decides.
    asked: Option<(EndpointId, oneshot::Sender<bool>)>,
}

pub(crate) struct Inner {
    endpoint: Endpoint,
    me: Mutex<Hello>,
    on_event: OnEvent,
    peers: Mutex<HashMap<EndpointId, Arc<PeerState>>>,
    offer: Mutex<Option<Offer>>,
    /// Who may be mouse and keyboard.
    controllers: Mutex<HashSet<EndpointId>>,
    battery: Mutex<Option<Battery>>,
    /// Only on a computer.
    in_use: AtomicBool,
    /// So that an older answer never arrives after a newer one.
    telling_use: tokio::sync::Mutex<()>,
    network: watch::Sender<u64>,
    check: Mutex<Option<AbortHandle>>,
    joining: Mutex<Option<AbortHandle>>,
    pub files: Files,
    pub shelf: Shelf,
    shared: Shared,
    album: Album,
    pub stage: Stage,
    letters: Letters,
    /// Remembered, so that hosts can call from any thread.
    runtime: tokio::runtime::Handle,
    stop: CancellationToken,
}

pub struct Node {
    inner: Arc<Inner>,
}

impl Node {
    /// Starts listening and dialling right away.
    pub async fn start(config: Config, on_event: OnEvent) -> anyhow::Result<Self> {
        let secret = SecretKey::from_bytes(&config.secret);
        let endpoint = match (config.reach, config.port) {
            (Reach::Loopback, _) => {
                let builder = Endpoint::builder(presets::Minimal)
                    .relay_mode(RelayMode::Disabled)
                    .clear_ip_transports()
                    .bind_addr((Ipv4Addr::LOCALHOST, config.port.unwrap_or(0)))?;
                listen(builder, secret).await?
            }
            (Reach::Everywhere, None) => listen(Endpoint::builder(presets::N0), secret).await?,
            (Reach::Everywhere, Some(port)) => {
                let fixed = Endpoint::builder(presets::N0)
                    .clear_ip_transports()
                    .bind_addr((Ipv4Addr::UNSPECIFIED, port))?
                    .bind_addr((Ipv6Addr::UNSPECIFIED, port))?;
                match listen(fixed, secret.clone()).await {
                    Ok(endpoint) => endpoint,
                    // Taken by another program. Any port works, it only takes longer to be found.
                    Err(err) => {
                        tracing::warn!("port {port} is not free: {err:#}");
                        listen(Endpoint::builder(presets::N0), secret).await?
                    }
                }
            }
        };
        if config.reach == Reach::Everywhere {
            // Without mDNS the link still works through the public lookup, so this is not fatal.
            match MdnsAddressLookup::builder().build(endpoint.id()) {
                Ok(mdns) => endpoint.address_lookup()?.add(mdns),
                Err(err) => tracing::warn!("no mDNS: {err}"),
            }
        }
        let peers = config.peers.into_iter();
        let inner = Arc::new(Inner {
            endpoint,
            me: Mutex::new(Hello {
                version: VERSION,
                name: short_name(&config.name),
                kind: config.kind.into(),
                app: config.app,
            }),
            on_event,
            peers: Mutex::new(peers.map(|p| (p.id, PeerState::new(p))).collect()),
            offer: Mutex::default(),
            controllers: Mutex::default(),
            battery: Mutex::default(),
            in_use: AtomicBool::default(),
            telling_use: tokio::sync::Mutex::default(),
            network: watch::Sender::new(0),
            check: Mutex::default(),
            joining: Mutex::default(),
            files: Files::new(config.downloads, config.clipboard),
            shelf: Shelf::new(config.shelf, &config.shelf_items),
            shared: Shared::default(),
            album: Album::default(),
            stage: Stage::default(),
            letters: Letters::default(),
            runtime: tokio::runtime::Handle::current(),
            stop: CancellationToken::new(),
        });
        inner.spawn(inner.clone().listen());
        for peer in inner.everyone() {
            inner.dial(&peer);
        }
        Ok(Self { inner })
    }

    pub fn id(&self) -> EndpointId {
        self.inner.endpoint.id()
    }

    pub fn peers(&self) -> Vec<PeerStatus> {
        let mut all: Vec<_> = self.inner.everyone().iter().map(|p| p.status()).collect();
        all.sort_by(|a, b| (&a.peer.name, a.peer.id).cmp(&(&b.peer.name, b.peer.id)));
        all
    }

    pub fn set_name(&self, name: &str) {
        self.inner.me.lock().unwrap().name = short_name(name);
        for peer in self.inner.everyone() {
            if let Some(session) = peer.current() {
                let hello = message(Body::Hello(self.inner.hello()));
                self.inner.spawn(async move {
                    let _ = request(&session, &hello).await;
                });
            }
        }
    }

    /// Where files go from now on. A download that is already running stays where it is.
    pub fn set_downloads(&self, folder: PathBuf) {
        self.inner.files.set_folder(folder);
    }

    /// Opens a new invitation for two minutes. An earlier one stops working.
    pub fn invite(&self) -> Ticket {
        let invitation = Invitation::new();
        let token = invitation.token();
        *self.inner.offer.lock().unwrap() = Some(Offer {
            invitation,
            asked: None,
        });
        Ticket {
            peer: self.inner.endpoint.addr(),
            token,
        }
    }

    pub fn stop_inviting(&self) {
        self.inner.offer.lock().unwrap().take();
    }

    /// The person compared the codes. Anything but the device that asked is ignored.
    pub fn answer_pairing(&self, id: EndpointId, yes: bool) {
        let mut offer = self.inner.offer.lock().unwrap();
        if let Some(open) = offer.as_mut()
            && open.asked.as_ref().is_some_and(|(asked, _)| *asked == id)
            && let Some((_, answer)) = open.asked.take()
        {
            let _ = answer.send(yes);
        }
    }

    /// Returns the code to show. How it ended arrives as an event.
    pub fn pair(&self, ticket: Ticket) -> Result<String, Error> {
        if ticket.peer.id == self.id() {
            return Err(Error::Failed("this is the same device".to_owned()));
        }
        let shown = code(&ticket.token, ticket.peer.id, self.id());
        let inner = self.inner.clone();
        let joining = self.inner.spawn(async move {
            let id = ticket.peer.id;
            match inner.clone().join(ticket).await {
                Ok(peer) => inner.add(peer),
                Err(why) => inner.emit(Event::PairingFailed { id, why }),
            }
        });
        self.stop_pairing();
        *self.inner.joining.lock().unwrap() = Some(joining);
        Ok(shown)
    }

    /// The person changed their mind after [`Node::pair`]. The other device is told.
    pub fn stop_pairing(&self) {
        if let Some(joining) = self.inner.joining.lock().unwrap().take() {
            joining.abort();
        }
    }

    /// Deletes the pairing on both sides, the other one as soon as it notices.
    pub async fn forget(&self, id: EndpointId) -> Result<(), Error> {
        let peer = self.inner.peer(id)?;
        if let Some(session) = peer.current() {
            let goodbye = message(Body::Unpair(Empty {}));
            let _ = timeout(Duration::from_secs(2), request(&session, &goodbye)).await;
        }
        self.inner.remove(&peer, false);
        Ok(())
    }

    /// Android and a waking computer do not tell native code about the network, so the host must.
    pub async fn network_changed(&self, online: bool) {
        self.inner.endpoint.network_change().await;
        let check = online.then(|| {
            self.inner.network.send_modify(|count| *count += 1);
            let inner = self.inner.clone();
            self.inner.spawn(async move { inner.check_links().await })
        });
        if let Some(old) = std::mem::replace(&mut *self.inner.check.lock().unwrap(), check) {
            old.abort();
        }
    }

    /// Everyone connected learns it at once, the others when they connect.
    pub fn set_battery(&self, battery: Battery) {
        let changed = self.inner.battery.lock().unwrap().replace(battery) != Some(battery);
        if changed {
            for peer in self.inner.everyone() {
                if let Some(session) = peer.current() {
                    self.inner.spawn(async move {
                        let _ = request(&session, &message(Body::Battery(battery))).await;
                    });
                }
            }
        }
    }

    /// Whether someone sits at this computer. The phones pass it on to the other computers.
    pub fn set_in_use(&self, on: bool) {
        if self.inner.in_use.swap(on, Ordering::Relaxed) != on {
            self.inner.tell_use();
        }
    }

    /// Whether the person sits at another computer now, as far as a connected phone knows.
    pub fn is_other_in_use(&self) -> bool {
        self.inner.anyone_in_use(None)
    }

    pub async fn send(&self, id: EndpointId, content: Content) -> Result<Sent, Error> {
        let peer = self.inner.peer(id)?;
        let (body, keep) = match content {
            // Ringing an hour later would only startle someone.
            Content::Ring(on) => (Body::Ring(Ring { on }), None),
            Content::Link(url) => {
                let url = web_address(&url).ok_or(Error::BadLink)?;
                (Body::Link(Link { url }), Some(Duration::from_secs(86_400)))
            }
            Content::Clipboard { text, .. } if text.len() > MAX_CLIPBOARD => {
                return Err(Error::TooLong);
            }
            Content::Clipboard { text, auto } => {
                let body = Body::Clipboard(Clipboard { text, auto });
                (body, Some(Duration::from_secs(600)))
            }
            Content::Notice(notice) => (Body::Notice(notice), None),
            Content::Notices(all) => (Body::Notices(Notices { all }), None),
            Content::NoticeGone { key, time } => (Body::NoticeGone(NoticeKey { key, time }), None),
            Content::DismissNotice { key, time } => {
                let body = Body::DismissNotice(NoticeKey { key, time });
                (body, Some(Duration::from_secs(86_400)))
            }
            Content::NoticeReply { text, .. } if text.len() > MAX_REPLY => {
                return Err(Error::TooLong);
            }
            // An answer that goes out hours later says something else than it was meant to.
            Content::NoticeReply { key, text } => {
                (Body::NoticeReply(NoticeReply { key, text }), None)
            }
            Content::NoticeReplyFailed { key, time } => {
                (Body::NoticeReplyFailed(NoticeKey { key, time }), None)
            }
            Content::Media(media) => (Body::Media(media), None),
            Content::MediaCommand {
                player,
                action,
                value,
            } => {
                let action = action.into();
                let command = MediaCommand {
                    player,
                    action,
                    value,
                };
                (Body::MediaCommand(command), None)
            }
            Content::Call(call) => (Body::Call(call), None),
            Content::AnswerCall(accept) => (Body::AnswerCall(AnswerCall { accept }), None),
            Content::Board(board) => (Body::Board(board), None),
            Content::ShowPage(id) => (Body::ShowPage(PageId { id }), None),
            Content::Pressed(pressed) => (Body::Pressed(pressed), None),
            Content::Output(output) => (Body::Output(output), None),
            Content::Stop(run) => (Body::Stop(Run { run }), None),
            Content::Slides(slides) => (Body::Slides(slides), None),
            Content::Watch(on) => (Body::Watch(Watch { on }), None),
            Content::Health(health) => (Body::Health(health), None),
            Content::Lock => (Body::Lock(Empty {}), None),
            Content::TextsChanged => (Body::TextsChanged(Empty {}), None),
            Content::Focus(seconds) => (Body::Focus(Focus { seconds }), None),
        };
        if body.encoded_len() > wire::MAX_MESSAGE - 64 {
            return Err(Error::TooLong);
        }
        self.inner.tell(&peer, body, keep).await
    }

    /// Nobody may until this says so. Taking it back ends what goes on.
    pub fn allow_control(&self, id: EndpointId, yes: bool) {
        let mut controllers = self.inner.controllers.lock().unwrap();
        if yes {
            controllers.insert(id);
        } else {
            controllers.remove(&id);
        }
    }

    /// Makes this device mouse and keyboard of the other one.
    pub async fn control(&self, id: EndpointId) -> Result<Controller, Error> {
        let (send, recv) = self.stream(id, Body::Control(Empty {})).await?;
        Ok(Controller::new(&self.inner, send, recv))
    }

    /// A stream that stays open.
    async fn stream(&self, id: EndpointId, body: Body) -> Result<(Outgoing, Incoming), Error> {
        let peer = self.inner.peer(id)?;
        let session = peer.current().ok_or(Error::Offline)?;
        let asked = timeout(REQUEST, async {
            let (mut send, mut recv) = session.carrier.open(Priority::Input).await?;
            wire::write(&mut send, &message(body)).await?;
            let answer = wire::read::<Reply>(&mut recv).await?.accepted();
            anyhow::Ok((send, recv, answer))
        });
        let (send, recv, answer) = match asked.await {
            Ok(Ok(asked)) => asked,
            Ok(Err(_)) | Err(_) => return Err(Error::Offline),
        };
        answer.map_err(Error::Refused)?;
        Ok((send, recv))
    }

    /// What the other device plays. Fails with [`Refusal::NotAllowed`] until the person there says yes.
    pub async fn listen(&self, id: EndpointId, compressed: bool) -> Result<Listener, Error> {
        let body = Body::Listen(Listen { compressed });
        let (send, recv) = self.stream(id, body).await?;
        Ok(Listener::new(&self.inner, send, recv))
    }

    /// For everyone who listens: 16 bits left and right, [`SOUND_RATE`](crate::SOUND_RATE) times
    /// per second.
    pub fn play(&self, sound: Vec<u8>) {
        self.inner.stage.play(sound);
    }

    pub fn listeners(&self) -> usize {
        self.inner.stage.listeners()
    }

    /// What is in the box that all paired devices have in common.
    pub fn shelf(&self) -> Vec<ShelfEntry> {
        self.inner.shelf.entries()
    }

    pub async fn shelve_note(&self, text: String) -> Result<u64, Error> {
        self.inner.put_note(text).await
    }

    /// Keeps a copy.
    pub async fn shelve_file(&self, source: FileSource) -> Result<u64, Error> {
        self.inner.put_file(source).await
    }

    pub async fn pin_shelved(&self, item: u64, pinned: bool) {
        self.inner.change_item(item, Some(pinned)).await;
    }

    /// Deletes it on all devices.
    pub async fn remove_shelved(&self, item: u64) {
        self.inner.change_item(item, None).await;
    }

    /// Copies a file out of the box, never over another one.
    pub async fn save_shelved(&self, item: u64, folder: PathBuf) -> Result<PathBuf, Error> {
        self.inner.save_item(item, folder).await
    }

    /// Gets a large file that is only on another device.
    pub async fn fetch_shelved(&self, item: u64) -> Result<(), Error> {
        self.inner.get_item(item).await
    }

    /// What every paired phone may look into. Replaces what was said before.
    pub fn share_folders(&self, folders: Vec<SharedFolder>) {
        self.inner.shared.set(folders);
    }

    /// What is in a shared folder of the other device, or which there are when `path` is empty.
    pub async fn list(&self, id: EndpointId, path: String) -> Result<Listing, Error> {
        match self.ask(id, Body::List(SharedPath { path })).await? {
            Answer::Listing(listing) => Ok(listing),
            _ => Err(Error::Refused(Refusal::Unknown)),
        }
    }

    /// Asks the other device to send a file out of a shared folder.
    pub async fn fetch(&self, id: EndpointId, path: String) -> Result<(), Error> {
        self.ask(id, Body::Fetch(SharedPath { path })).await?;
        Ok(())
    }

    /// Gives something in a shared folder of the other device another name.
    pub async fn rename(&self, id: EndpointId, path: String, name: String) -> Result<(), Error> {
        self.ask(id, Body::Rename(NewName { path, name })).await?;
        Ok(())
    }

    /// Moves it to the trash of the other device, or out of there for good.
    pub async fn delete(&self, id: EndpointId, path: String) -> Result<(), Error> {
        self.ask(id, Body::Delete(SharedPath { path })).await?;
        Ok(())
    }

    /// Lets the other device see the pictures of this one. `None` ends that.
    pub fn show_gallery(&self, gallery: Option<Arc<dyn Gallery>>) {
        self.inner.album.set(gallery);
    }

    /// Pictures and videos of the other device, the newest first.
    pub async fn photos(&self, id: EndpointId, skip: u32, count: u32) -> Result<Photos, Error> {
        match self
            .ask(id, Body::MorePhotos(MorePhotos { skip, count }))
            .await?
        {
            Answer::Photos(photos) => Ok(photos),
            _ => Err(Error::Refused(Refusal::Unknown)),
        }
    }

    /// A small JPEG of one of them.
    pub async fn preview(&self, id: EndpointId, photo: u64, side: u32) -> Result<Vec<u8>, Error> {
        match self
            .ask(id, Body::Preview(PhotoId { id: photo, side }))
            .await?
        {
            Answer::Preview(preview) => Ok(preview.jpeg),
            _ => Err(Error::Refused(Refusal::Unknown)),
        }
    }

    /// Asks the other device to send the original.
    pub async fn fetch_photo(&self, id: EndpointId, photo: u64) -> Result<(), Error> {
        self.ask(id, Body::FetchPhoto(PhotoId { id: photo, side: 0 }))
            .await?;
        Ok(())
    }

    /// Lets the other device read and write text messages. `None` ends that.
    pub fn show_inbox(&self, inbox: Option<Arc<dyn Inbox>>) {
        self.inner.letters.set(inbox);
    }

    pub async fn threads(&self, id: EndpointId, wanted: MoreThreads) -> Result<Threads, Error> {
        match self.ask(id, Body::MoreThreads(wanted)).await? {
            Answer::Threads(threads) => Ok(threads),
            _ => Err(Error::Refused(Refusal::Unknown)),
        }
    }

    pub async fn texts(&self, id: EndpointId, wanted: MoreTexts) -> Result<Texts, Error> {
        match self.ask(id, Body::MoreTexts(wanted)).await? {
            Answer::Texts(texts) => Ok(texts),
            _ => Err(Error::Refused(Refusal::Unknown)),
        }
    }

    /// Lets the phone send a text message.
    pub async fn send_text(&self, id: EndpointId, text: SendText) -> Result<(), Error> {
        self.ask(id, Body::SendText(text)).await?;
        Ok(())
    }

    async fn ask(&self, id: EndpointId, body: Body) -> Result<Answer, Error> {
        let session = self.inner.peer(id)?.current().ok_or(Error::Offline)?;
        match request(&session, &message(body)).await {
            Ok(answer) => answer.map_err(Error::Refused),
            Err(err) => {
                tracing::debug!("no answer: {err:#}");
                Err(Error::Offline)
            }
        }
    }

    /// Returns the number that [`Transfer::id`] carries from now on.
    pub fn send_file(&self, id: EndpointId, source: FileSource) -> Result<u64, Error> {
        let peer = self.inner.peer(id)?;
        Ok(Files::send(&self.inner, peer, source))
    }

    pub fn cancel_transfer(&self, transfer: u64) {
        self.inner.files.cancel(transfer);
    }

    /// Lets a large file go through a relay server after all.
    pub fn allow_relay(&self, transfer: u64) {
        self.inner.files.allow_relay(transfer);
    }

    /// Breaks every link, as a bad network would.
    #[doc(hidden)]
    pub fn disconnect_for_tests(&self) {
        for peer in self.inner.everyone() {
            if let Some(session) = peer.current() {
                session.carrier.close(CloseCode::Silent);
            }
        }
    }

    pub async fn close(&self) {
        for peer in self.inner.everyone() {
            if let Some(session) = peer.current() {
                session.carrier.close(CloseCode::Bye);
            }
        }
        self.inner.stop.cancel();
        self.inner.endpoint.close().await;
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.inner.stop.cancel();
    }
}

async fn listen(builder: iroh::endpoint::Builder, secret: SecretKey) -> anyhow::Result<Endpoint> {
    let alpns = vec![ALPN.to_vec(), PAIR_ALPN.to_vec()];
    Ok(builder.secret_key(secret).alpns(alpns).bind().await?)
}

impl PeerState {
    fn new(peer: Peer) -> Arc<Self> {
        Arc::new(Self {
            id: peer.id,
            info: Mutex::new(peer),
            session: watch::Sender::new(None),
            lost_at: Mutex::default(),
            waiting: Mutex::default(),
            seen: Mutex::default(),
            battery: Mutex::default(),
            in_use: AtomicBool::default(),
            told_in_use: AtomicBool::default(),
            sending: Semaphore::new(SENDING),
            dialer: Mutex::default(),
            removed: CancellationToken::new(),
        })
    }

    pub fn current(&self) -> Option<Session> {
        self.session.borrow().clone()
    }

    fn dials(&self) -> bool {
        self.info.lock().unwrap().dials
    }

    fn status(&self) -> PeerStatus {
        let session = self.current();
        PeerStatus {
            peer: self.info.lock().unwrap().clone(),
            online: session.is_some(),
            route: session.and_then(|s| s.carrier.route()),
            battery: *self.battery.lock().unwrap(),
        }
    }

    fn keep(&self, message: Message, time: Duration) {
        let mut waiting = self.waiting.lock().unwrap();
        // Only the last thing copied is still wanted.
        if matches!(message.body, Some(Body::Clipboard(_))) {
            waiting.retain(|old| !matches!(old.message.body, Some(Body::Clipboard(_))));
        }
        waiting.push_back(Waiting {
            message,
            until: Instant::now() + time,
        });
        if waiting.len() > 100 {
            waiting.pop_front();
        }
    }

    /// `true` the first time.
    fn is_new(&self, id: u64) -> bool {
        let mut seen = self.seen.lock().unwrap();
        if seen.contains(&id) {
            return false;
        }
        seen.push_back(id);
        if seen.len() > 128 {
            seen.pop_front();
        }
        true
    }
}

/// How a connection ended.
struct Ended {
    lasted: Duration,
    not_paired: bool,
}

impl Inner {
    pub fn name(&self) -> String {
        self.me.lock().unwrap().name.clone()
    }

    fn hello(&self) -> Hello {
        self.me.lock().unwrap().clone()
    }

    pub fn emit(&self, event: Event) {
        (self.on_event)(event);
    }

    /// Everything stops together when the node closes.
    pub fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) -> AbortHandle {
        let stop = self.stop.clone();
        self.runtime
            .spawn(async move {
                stop.run_until_cancelled(work).await;
            })
            .abort_handle()
    }

    pub fn may_control(&self, id: EndpointId) -> bool {
        self.controllers.lock().unwrap().contains(&id)
    }

    pub fn everyone(&self) -> Vec<Arc<PeerState>> {
        self.peers.lock().unwrap().values().cloned().collect()
    }

    fn peer(&self, id: EndpointId) -> Result<Arc<PeerState>, Error> {
        let peers = self.peers.lock().unwrap();
        peers.get(&id).cloned().ok_or(Error::NotPaired)
    }

    fn add(self: &Arc<Self>, peer: Peer) {
        let state = PeerState::new(peer.clone());
        let old = self.peers.lock().unwrap().insert(peer.id, state.clone());
        if let Some(old) = old {
            old.shut(CloseCode::Replaced);
        }
        let dials = peer.dials;
        self.emit(Event::PeerSaved(peer));
        // The other side is not ready yet while it waits for the answer to its request.
        if dials {
            self.dial(&state);
        }
    }

    fn remove(&self, peer: &Arc<PeerState>, by_peer: bool) {
        let mut peers = self.peers.lock().unwrap();
        // A new pairing may have taken its place meanwhile.
        if peers
            .get(&peer.id)
            .is_some_and(|now| Arc::ptr_eq(now, peer))
        {
            peers.remove(&peer.id);
            drop(peers);
            self.controllers.lock().unwrap().remove(&peer.id);
            peer.shut(CloseCode::NotPaired);
            self.emit(Event::PeerRemoved {
                id: peer.id,
                by_peer,
            });
        }
    }

    // ---- Links ----

    async fn listen(self: Arc<Self>) {
        while let Some(incoming) = self.endpoint.accept().await {
            let inner = self.clone();
            self.spawn(async move {
                match timeout(GREETING, async { incoming.await }).await {
                    Ok(Ok(conn)) => inner.welcome(conn).await,
                    Ok(Err(err)) => tracing::debug!("incoming connection failed: {err}"),
                    Err(_) => tracing::debug!("incoming connection was too slow"),
                }
            });
        }
    }

    async fn welcome(self: Arc<Self>, conn: Connection) {
        let id = conn.remote_id();
        if conn.alpn() == PAIR_ALPN {
            return self.invited(conn).await;
        }
        match self.peer(id) {
            Ok(peer) => {
                self.run(&peer, conn, false).await;
            }
            Err(_) => conn.close((CloseCode::NotPaired as u32).into(), b"not paired"),
        }
    }

    /// Keeps trying if this side dials. Otherwise tries twice, so that a computer that was just
    /// switched on does not have to wait for the phone's next attempt.
    fn dial(self: &Arc<Self>, peer: &Arc<PeerState>) {
        let work = {
            let (inner, peer) = (self.clone(), peer.clone());
            async move {
                if peer.dials() {
                    inner.keep_dialing(&peer).await;
                } else {
                    for wait in [0, 8] {
                        sleep(Duration::from_secs(wait)).await;
                        if peer.current().is_none()
                            && inner.dial_once(&peer).await.is_some_and(|e| e.not_paired)
                        {
                            return inner.remove(&peer, true);
                        }
                    }
                }
            }
        };
        let gone = peer.removed.clone();
        let task = self.spawn(async move {
            gone.run_until_cancelled(work).await;
        });
        if let Some(old) = peer.dialer.lock().unwrap().replace(task) {
            old.abort();
        }
    }

    async fn keep_dialing(self: &Arc<Self>, peer: &Arc<PeerState>) {
        let mut network = self.network.subscribe();
        let mut session = peer.session.subscribe();
        let mut attempt = 0;
        loop {
            // The other side may have dialled first.
            if session.wait_for(Option::is_none).await.is_err() {
                return;
            }
            network.mark_unchanged();
            let ended = self.dial_once(peer).await;
            match ended {
                Some(ended) if ended.not_paired => return self.remove(peer, true),
                Some(ended) if ended.lasted >= STABLE_AFTER => attempt = 0,
                _ => {}
            }
            let wait = BACKOFF_SECS[attempt.min(BACKOFF_SECS.len() - 1)];
            attempt += 1;
            tokio::select! {
                () = sleep(Duration::from_secs(wait)) => {}
                _ = network.changed() => attempt = 0,
                _ = session.wait_for(Option::is_some) => attempt = 0,
            }
        }
    }

    /// `None` when no connection came about.
    async fn dial_once(self: &Arc<Self>, peer: &Arc<PeerState>) -> Option<Ended> {
        let address = {
            let info = peer.info.lock().unwrap();
            let known = info.addresses.iter().copied().map(TransportAddr::Ip);
            EndpointAddr::from_parts(info.id, known)
        };
        match timeout(DIAL_TIMEOUT, self.endpoint.connect(address, ALPN)).await {
            Ok(Ok(conn)) => Some(self.run(peer, conn, true).await),
            Ok(Err(err)) => {
                tracing::debug!("dial failed: {err:#}");
                None
            }
            Err(_) => None,
        }
    }

    /// Runs one connection until it ends.
    async fn run(
        self: &Arc<Self>,
        peer: &Arc<PeerState>,
        conn: Connection,
        dialled: bool,
    ) -> Ended {
        let start = Instant::now();
        let carrier: Arc<dyn Carrier> = Arc::new(IrohCarrier::new(conn));
        let ended = |closed: Closed| Ended {
            lasted: start.elapsed(),
            not_paired: closed.not_paired,
        };
        let hello = match timeout(GREETING, self.greet(&*carrier, dialled)).await {
            Ok(Ok(hello)) => hello,
            other => {
                tracing::debug!("no greeting: {other:?}");
                // A refusal closes the connection a moment after the greeting fails.
                let closed = timeout(Duration::from_secs(1), carrier.closed()).await;
                carrier.close(CloseCode::Bye);
                return ended(closed.unwrap_or(Closed {
                    reason: "no greeting".to_owned(),
                    not_paired: false,
                }));
            }
        };
        // Both sides may dial at the same moment. The link made by the side that is meant to dial
        // wins, the other one only if there is nothing working yet. Both sides decide the same.
        if dialled != peer.dials()
            && let Some(old) = peer.current()
            && old.carrier.alive(Duration::from_secs(1)).await
        {
            carrier.close(CloseCode::Replaced);
            return ended(carrier.closed().await);
        }
        if peer.removed.is_cancelled() {
            carrier.close(CloseCode::NotPaired);
            return ended(carrier.closed().await);
        }
        self.learn(peer, &hello);
        let session = Session {
            number: rand::random(),
            carrier: carrier.clone(),
        };
        self.shelf.start_over(peer.id);
        peer.in_use.store(false, Ordering::Relaxed);
        peer.told_in_use.store(false, Ordering::Relaxed);
        let old = peer.session.send_replace(Some(session.clone()));
        let outage = peer.lost_at.lock().unwrap().take().map(|at| at.elapsed());
        if let Some(old) = old {
            old.carrier.close(CloseCode::Replaced);
        }
        self.emit(Event::Online {
            id: peer.id,
            outage,
        });

        let closed = tokio::select! {
            closed = carrier.closed() => closed,
            _ = async {
                tokio::join!(
                    self.serve(peer, &carrier),
                    self.watch_route(peer, &carrier),
                    self.catch_up(peer, &session),
                )
            } => carrier.closed().await,
        };
        let was_current = peer.session.send_if_modified(|now| {
            let mine = now.as_ref().is_some_and(|now| now.number == session.number);
            if mine {
                *now = None;
            }
            mine
        });
        if was_current {
            peer.lost_at
                .lock()
                .unwrap()
                .get_or_insert_with(Instant::now);
            self.emit(Event::Offline {
                id: peer.id,
                reason: closed.reason.clone(),
            });
            self.tell_use();
        }
        ended(closed)
    }

    async fn greet(&self, carrier: &dyn Carrier, dialled: bool) -> anyhow::Result<Hello> {
        if dialled {
            let (mut send, mut recv) = carrier.open(Priority::Event).await?;
            wire::write(&mut send, &message(Body::Hello(self.hello()))).await?;
            send.shutdown().await?;
            match wire::read::<Reply>(&mut recv).await?.accepted() {
                Ok(Answer::Hello(hello)) => Ok(hello),
                other => anyhow::bail!("unexpected answer to the greeting: {other:?}"),
            }
        } else {
            let (mut send, mut recv) = carrier.accept().await?;
            let Some(Body::Hello(hello)) = wire::read::<Message>(&mut recv).await?.body else {
                anyhow::bail!("the first message was not a greeting");
            };
            let reply: Reply = Answer::Hello(self.hello()).into();
            wire::write(&mut send, &reply).await?;
            send.shutdown().await?;
            Ok(hello)
        }
    }

    /// The other device may have been renamed.
    fn learn(&self, peer: &PeerState, hello: &Hello) {
        let name = short_name(&hello.name);
        self.update(peer, |info| {
            let new = !name.is_empty() && (name != info.name || hello.kind() != info.kind);
            if new {
                info.name = name;
                info.kind = hello.kind();
            }
            new
        });
    }

    async fn watch_route(self: &Arc<Self>, peer: &Arc<PeerState>, carrier: &Arc<dyn Carrier>) {
        let mut last = None;
        loop {
            // iroh repeats the event while it compares routes, so report real changes only.
            if let Some(route) = carrier.route() {
                let now = Some((route.kind, route.address));
                if now != last {
                    last = now;
                    if let Some(address) = route.address {
                        self.remember(peer, address);
                    }
                    let near = route.kind == RouteKind::Local;
                    self.emit(Event::RouteChanged { id: peer.id, route });
                    if near {
                        let (inner, peer) = (self.clone(), peer.clone());
                        self.spawn(async move { inner.fetch_missing(&peer).await });
                    }
                }
            }
            if !carrier.route_change().await {
                return;
            }
        }
    }

    fn remember(&self, peer: &PeerState, address: SocketAddr) {
        self.update(peer, |info| {
            let new = info.dials && info.addresses.first() != Some(&address);
            if new {
                info.addresses.retain(|old| *old != address);
                info.addresses.insert(0, address);
                info.addresses.truncate(MAX_ADDRESSES);
            }
            new
        });
    }

    /// Reports the change after the lock is gone, so that the host may ask for the peers again.
    fn update(&self, peer: &PeerState, change: impl FnOnce(&mut Peer) -> bool) {
        let changed = {
            let mut info = peer.info.lock().unwrap();
            change(&mut info).then(|| info.clone())
        };
        if let Some(info) = changed {
            self.emit(Event::PeerSaved(info));
        }
    }

    async fn check_links(self: &Arc<Self>) {
        let mut checks = JoinSet::new();
        for peer in self.everyone() {
            let inner = self.clone();
            checks.spawn(async move {
                match peer.current() {
                    Some(session) if !session.carrier.alive(REDIAL_AFTER).await => {
                        session.carrier.close(CloseCode::Silent);
                    }
                    Some(_) => {}
                    None if !peer.dials() => inner.dial(&peer),
                    None => {}
                }
            });
        }
        checks.join_all().await;
    }

    // ---- Messages ----

    /// Keeps the message for that long if it cannot be delivered now.
    pub async fn tell(
        self: &Arc<Self>,
        peer: &Arc<PeerState>,
        body: Body,
        keep: Option<Duration>,
    ) -> Result<Sent, Error> {
        let message = message(body);
        if let Some(session) = peer.current() {
            match request(&session, &message).await {
                Ok(Ok(_)) => return Ok(Sent::Delivered),
                Ok(Err(why)) => return Err(Error::Refused(why)),
                Err(err) => tracing::debug!("not delivered: {err:#}"),
            }
        }
        let keep = keep.ok_or(Error::Offline)?;
        peer.keep(message, keep);
        // It may have come back while the message was being given up.
        if let Some(session) = peer.current() {
            let (inner, peer) = (self.clone(), peer.clone());
            self.spawn(async move { inner.flush(&peer, &session).await });
        }
        Ok(Sent::Queued)
    }

    fn anyone_in_use(&self, except: Option<EndpointId>) -> bool {
        self.everyone().iter().any(|peer| {
            Some(peer.id) != except
                && peer.in_use.load(Ordering::Relaxed)
                && peer.current().is_some()
        })
    }

    /// Tells everyone for whom something changed.
    fn tell_use(self: &Arc<Self>) {
        let inner = self.clone();
        self.spawn(async move {
            let _turn = inner.telling_use.lock().await;
            let phone = inner.me.lock().unwrap().kind == i32::from(DeviceKind::Phone);
            for peer in inner.everyone() {
                let Some(session) = peer.current() else {
                    continue;
                };
                let on = if phone {
                    inner.anyone_in_use(Some(peer.id))
                } else {
                    inner.in_use.load(Ordering::Relaxed)
                };
                if peer.told_in_use.swap(on, Ordering::Relaxed) != on {
                    let told = request(&session, &message(Body::InUse(InUse { on }))).await;
                    if told.is_err() {
                        peer.told_in_use.store(!on, Ordering::Relaxed);
                    }
                }
            }
        });
    }

    /// What the other device missed while it was away.
    async fn catch_up(self: &Arc<Self>, peer: &PeerState, session: &Session) {
        let battery = *self.battery.lock().unwrap();
        if let Some(battery) = battery {
            let _ = request(session, &message(Body::Battery(battery))).await;
        }
        self.tell_use();
        self.flush(peer, session).await;
        self.send_shelf(peer).await;
    }

    async fn flush(&self, peer: &PeerState, session: &Session) {
        loop {
            let next = peer.waiting.lock().unwrap().pop_front();
            let Some(next) = next else { return };
            if Instant::now() >= next.until {
                continue;
            }
            if let Err(err) = request(session, &next.message).await {
                tracing::debug!("still not delivered: {err:#}");
                return peer.waiting.lock().unwrap().push_front(next);
            }
        }
    }

    async fn serve(self: &Arc<Self>, peer: &Arc<PeerState>, carrier: &Arc<dyn Carrier>) {
        let room = Arc::new(Semaphore::new(MAX_STREAMS));
        loop {
            let Ok(place) = room.clone().acquire_owned().await else {
                return;
            };
            let Ok((mut send, mut recv)) = carrier.accept().await else {
                return;
            };
            let (inner, peer) = (self.clone(), peer.clone());
            // Not tied to the connection: a file has to report that it was interrupted. Everything
            // else ends by itself when its stream does.
            self.spawn(async move {
                let _place = place;
                let message = match wire::read::<Message>(&mut recv).await {
                    Ok(message) => message,
                    Err(err) => return tracing::debug!("unreadable message: {err:#}"),
                };
                let reply = match message.body {
                    Some(Body::File(offer)) => {
                        return Files::receive(&inner, &peer, offer, send, recv).await;
                    }
                    Some(Body::Control(_)) if inner.may_control(peer.id) => {
                        if wire::write(&mut send, &Reply::done()).await.is_ok() {
                            inner.emit(Event::ControlStarted { id: peer.id });
                            // Kept until the end, for the same reason as on the other side.
                            control::receive(&inner, &peer, recv).await;
                        }
                        return;
                    }
                    Some(Body::Listen(Listen { compressed })) if inner.may_control(peer.id) => {
                        if wire::write(&mut send, &Reply::done()).await.is_ok() {
                            sound::send(&inner, &peer, send, recv, compressed).await;
                        }
                        return;
                    }
                    Some(Body::Control(_) | Body::Listen(_)) => {
                        inner.emit(Event::ControlWanted { id: peer.id });
                        Refusal::NotAllowed.into()
                    }
                    Some(Body::List(SharedPath { path })) => {
                        match inner.on_disk(move |shared| shared.list(&path)).await {
                            Ok(listing) => Answer::Listing(listing).into(),
                            Err(why) => why.into(),
                        }
                    }
                    Some(Body::Rename(NewName { path, name })) if peer.is_new(message.id) => {
                        let done = inner.on_disk(move |shared| shared.rename(&path, &name));
                        done.await.map_or_else(Reply::from, |()| Reply::done())
                    }
                    Some(Body::Delete(SharedPath { path })) if peer.is_new(message.id) => {
                        let done = inner.on_disk(move |shared| shared.delete(&path));
                        done.await.map_or_else(Reply::from, |()| Reply::done())
                    }
                    Some(Body::Shelf(items)) => inner.take_items(&peer, items).await,
                    Some(Body::FetchShelf(ShelfId { id })) => inner.give_item(&peer, id).await,
                    Some(Body::MorePhotos(MorePhotos { skip, count })) => {
                        match inner.on_album(move |album| album.photos(skip, count)).await {
                            Ok(photos) => Answer::Photos(photos).into(),
                            Err(why) => why.into(),
                        }
                    }
                    Some(Body::Preview(PhotoId { id, side })) => {
                        match inner.on_album(move |album| album.preview(id, side)).await {
                            Ok(preview) => Answer::Preview(preview).into(),
                            Err(why) => why.into(),
                        }
                    }
                    Some(Body::MoreThreads(wanted)) => {
                        match inner.on_letters(move |inbox| inbox.threads(wanted)).await {
                            Ok(threads) => Answer::Threads(threads).into(),
                            Err(why) => why.into(),
                        }
                    }
                    Some(Body::MoreTexts(wanted)) => {
                        match inner.on_letters(move |inbox| inbox.texts(wanted)).await {
                            Ok(texts) => Answer::Texts(texts).into(),
                            Err(why) => why.into(),
                        }
                    }
                    // Never twice, not even when the answer got lost.
                    Some(Body::SendText(text)) if peer.is_new(message.id) => {
                        match inner.on_letters(move |inbox| inbox.send(text)).await {
                            Ok(()) => Reply::done(),
                            Err(why) => why.into(),
                        }
                    }
                    Some(Body::Fetch(_) | Body::FetchPhoto(_)) if peer.is_new(message.id) => {
                        let source = match message.body {
                            Some(Body::Fetch(SharedPath { path })) => {
                                inner.on_disk(move |shared| shared.open(&path)).await
                            }
                            Some(Body::FetchPhoto(PhotoId { id, .. })) => {
                                inner.on_album(move |album| album.open(id)).await
                            }
                            _ => Err(Refusal::Unsupported),
                        };
                        match source {
                            Ok(source) => {
                                let transfer = Files::send(&inner, peer.clone(), source);
                                // The person with the phone saw how large it is.
                                inner.files.allow_relay(transfer);
                                Reply::done()
                            }
                            Err(why) => why.into(),
                        }
                    }
                    Some(body) if peer.is_new(message.id) => inner.receive(&peer, body),
                    Some(_) => Reply::done(),
                    None => Refusal::Unsupported.into(),
                };
                let _ = wire::write(&mut send, &reply).await;
                let _ = send.shutdown().await;
            });
        }
    }

    /// A disk can take its time, above all one that has to start turning.
    async fn on_disk<T: Send + 'static>(
        self: &Arc<Self>,
        what: impl FnOnce(&Shared) -> Result<T, Refusal> + Send + 'static,
    ) -> Result<T, Refusal> {
        let inner = self.clone();
        let done = tokio::task::spawn_blocking(move || what(&inner.shared)).await;
        done.unwrap_or(Err(Refusal::Unknown))
    }

    async fn on_letters<T: Send + 'static>(
        self: &Arc<Self>,
        what: impl FnOnce(&Letters) -> Result<T, Refusal> + Send + 'static,
    ) -> Result<T, Refusal> {
        let inner = self.clone();
        let done = tokio::task::spawn_blocking(move || what(&inner.letters)).await;
        done.unwrap_or(Err(Refusal::Unknown))
    }

    async fn on_album<T: Send + 'static>(
        self: &Arc<Self>,
        what: impl FnOnce(&Album) -> Result<T, Refusal> + Send + 'static,
    ) -> Result<T, Refusal> {
        let inner = self.clone();
        let done = tokio::task::spawn_blocking(move || what(&inner.album)).await;
        done.unwrap_or(Err(Refusal::Unknown))
    }

    fn receive(self: &Arc<Self>, peer: &Arc<PeerState>, body: Body) -> Reply {
        let id = peer.id;
        match body {
            Body::Battery(battery) if battery.percent <= 100 => {
                *peer.battery.lock().unwrap() = Some(battery);
                self.emit(Event::Battery { id, battery });
            }
            Body::InUse(InUse { on }) => {
                peer.in_use.store(on, Ordering::Relaxed);
                if self.me.lock().unwrap().kind == i32::from(DeviceKind::Phone) {
                    self.tell_use();
                }
            }
            Body::Ring(Ring { on }) => self.emit(Event::Ring { id, on }),
            Body::Link(link) => match web_address(&link.url) {
                Some(url) => self.emit(Event::Link { id, url }),
                None => return Refusal::Invalid.into(),
            },
            Body::Clipboard(Clipboard { text, auto }) if text.len() <= MAX_CLIPBOARD => {
                self.emit(Event::Clipboard { id, text, auto });
            }
            Body::FileCancelled(FileCancelled { transfer }) => self.files.given_up(id, transfer),
            Body::Hello(hello) => {
                self.learn(peer, &hello);
                return Answer::Hello(self.hello()).into();
            }
            Body::Unpair(_) => {
                let (inner, peer) = (self.clone(), peer.clone());
                self.spawn(async move {
                    // Lets the answer out before the link goes.
                    sleep(Duration::from_millis(200)).await;
                    inner.remove(&peer, true);
                });
            }
            Body::Notice(notice) if names_one(&notice.key) => {
                self.emit(Event::Notice { id, notice });
            }
            Body::Notices(Notices { all }) if all.iter().all(|notice| names_one(&notice.key)) => {
                self.emit(Event::Notices { id, all });
            }
            Body::NoticeGone(NoticeKey { key, time }) => {
                self.emit(Event::NoticeGone { id, key, time });
            }
            Body::DismissNotice(NoticeKey { key, time }) => {
                self.emit(Event::DismissNotice { id, key, time });
            }
            Body::NoticeReply(NoticeReply { key, text }) if text.len() <= MAX_REPLY => {
                self.emit(Event::NoticeReply { id, key, text });
            }
            Body::NoticeReplyFailed(NoticeKey { key, time }) => {
                self.emit(Event::NoticeReplyFailed { id, key, time });
            }
            Body::Media(media) if media.volume.is_none_or(|volume| volume <= 100) => {
                self.emit(Event::Media { id, media });
            }
            Body::MediaCommand(command) => match command.action() {
                MediaAction::Unknown => return Refusal::Unsupported.into(),
                action => self.emit(Event::MediaCommand {
                    id,
                    action,
                    player: command.player,
                    value: command.value,
                }),
            },
            Body::Call(call) => self.emit(Event::Call { id, call }),
            Body::AnswerCall(AnswerCall { accept }) => {
                self.emit(Event::AnswerCall { id, accept });
            }
            Body::Board(board) => self.emit(Event::Board { id, board }),
            Body::ShowPage(PageId { id: page }) => self.emit(Event::ShowPage { id, page }),
            Body::Pressed(_) | Body::Stop(_) if !self.may_control(id) => {
                self.emit(Event::ControlWanted { id });
                return Refusal::NotAllowed.into();
            }
            Body::Pressed(pressed) => self.emit(Event::Pressed { id, pressed }),
            Body::Output(output) => self.emit(Event::Output { id, output }),
            Body::Stop(Run { run }) => self.emit(Event::Stop { id, run }),
            Body::Slides(slides) => self.emit(Event::Slides { id, slides }),
            Body::Watch(Watch { on }) => self.emit(Event::Watch { id, on }),
            Body::Health(health) => self.emit(Event::Health { id, health }),
            Body::Lock(_) => self.emit(Event::Lock { id }),
            Body::TextsChanged(_) => self.emit(Event::TextsChanged { id }),
            Body::Focus(Focus { seconds }) => self.emit(Event::Focus { id, seconds }),
            Body::Battery(_)
            | Body::Clipboard(_)
            | Body::Media(_)
            | Body::Notice(_)
            | Body::Notices(_)
            | Body::NoticeReply(_) => return Refusal::Invalid.into(),
            Body::Pair(_)
            | Body::File(_)
            | Body::Control(_)
            | Body::Listen(_)
            | Body::Shelf(_)
            | Body::FetchShelf(_)
            | Body::Rename(_)
            | Body::Delete(_)
            | Body::List(_)
            | Body::Fetch(_)
            | Body::MorePhotos(_)
            | Body::Preview(_)
            | Body::FetchPhoto(_)
            | Body::MoreThreads(_)
            | Body::MoreTexts(_)
            | Body::SendText(_) => {
                return Refusal::Unsupported.into();
            }
        }
        Reply::done()
    }

    // ---- Pairing ----

    /// The inviting side.
    async fn invited(self: &Arc<Self>, conn: Connection) {
        let id = conn.remote_id();
        let done = async {
            let (mut send, mut recv) = timeout(GREETING, conn.accept_bi()).await??;
            let message = wire::read::<Message>(&mut recv).await?;
            let Some(Body::Pair(PairRequest { token, hello })) = message.body else {
                anyhow::bail!("not a pairing request");
            };
            let reply: Reply = match self.decide(&conn, &token, &hello).await {
                Ok(()) => {
                    // Known before the answer, because the other side dials as soon as it arrives.
                    self.add(Peer {
                        id,
                        name: short_name(&hello.name),
                        kind: hello.kind(),
                        dials: false,
                        addresses: Vec::new(),
                    });
                    Answer::Hello(self.hello()).into()
                }
                Err(why) => why.into(),
            };
            wire::write(&mut send, &reply).await?;
            send.finish()?;
            let _ = timeout(GREETING, conn.closed()).await;
            anyhow::Ok(())
        };
        if let Err(err) = done.await {
            tracing::debug!("pairing failed: {err:#}");
        }
        conn.close((CloseCode::Bye as u32).into(), b"");
    }

    async fn decide(&self, conn: &Connection, token: &[u8], hello: &Hello) -> Result<(), Refusal> {
        let id = conn.remote_id();
        let answer = {
            let mut offer = self.offer.lock().unwrap();
            let open = offer.as_mut().ok_or(Refusal::BadCode)?;
            // One device at a time: whoever has the code first is the one being asked about.
            if open.asked.is_some() || !open.invitation.accepts(token) {
                return Err(Refusal::BadCode);
            }
            let (answer, answered) = oneshot::channel();
            open.asked = Some((id, answer));
            answered
        };
        self.emit(Event::PairingAsked {
            id,
            name: short_name(&hello.name),
            kind: hello.kind(),
            code: code(token, self.endpoint.id(), id),
        });
        let yes = tokio::select! {
            answer = timeout(DECISION, answer) => match answer {
                Ok(Ok(yes)) => yes,
                _ => false,
            },
            _ = conn.closed() => false,
        };
        // Either way this code is used up. A newer one, shown meanwhile, is not.
        self.offer
            .lock()
            .unwrap()
            .take_if(|now| now.invitation.token() == token);
        if yes {
            Ok(())
        } else {
            self.emit(Event::PairingFailed {
                id,
                why: PairingFailure::Declined,
            });
            Err(Refusal::Declined)
        }
    }

    /// The side that scanned the code.
    async fn join(self: Arc<Self>, ticket: Ticket) -> Result<Peer, PairingFailure> {
        let unreachable = |err: anyhow::Error| {
            tracing::debug!("pairing failed: {err:#}");
            PairingFailure::Unreachable
        };
        let addresses: Vec<SocketAddr> = ticket.peer.ip_addrs().copied().collect();
        let id = ticket.peer.id;
        let dial = self.endpoint.connect(ticket.peer, PAIR_ALPN);
        let conn = match timeout(DIAL_TIMEOUT, dial).await {
            Ok(conn) => conn.map_err(|err| unreachable(err.into()))?,
            Err(_) => return Err(PairingFailure::Unreachable),
        };
        let asked = async {
            let (mut send, mut recv) = conn.open_bi().await?;
            let body = Body::Pair(PairRequest {
                token: ticket.token,
                hello: self.hello(),
            });
            wire::write(&mut send, &message(body)).await?;
            send.finish()?;
            wire::read_patiently::<Reply>(&mut recv).await
        };
        let reply = timeout(DECISION + GREETING, asked).await;
        let reply = reply.map_err(|_| PairingFailure::NoAnswer)?;
        let reply = reply.map_err(unreachable)?;
        conn.close((CloseCode::Bye as u32).into(), b"");
        match reply.accepted() {
            Ok(Answer::Hello(hello)) => Ok(Peer {
                id,
                name: short_name(&hello.name),
                kind: hello.kind(),
                dials: true,
                addresses,
            }),
            Err(Refusal::BadCode) => Err(PairingFailure::BadCode),
            _ => Err(PairingFailure::Declined),
        }
    }
}

impl PeerState {
    fn shut(&self, code: CloseCode) {
        self.removed.cancel();
        if let Some(session) = self.current() {
            session.carrier.close(code);
        }
    }
}

pub(crate) fn message(body: Body) -> Message {
    Message {
        id: rand::random(),
        body: Some(body),
    }
}

/// The outer error means the link failed and it is worth trying again.
pub(crate) async fn request(
    session: &Session,
    message: &Message,
) -> anyhow::Result<Result<Answer, Refusal>> {
    timeout(REQUEST, async {
        let (mut send, mut recv) = session.carrier.open(Priority::Event).await?;
        wire::write(&mut send, message).await?;
        send.shutdown().await?;
        Ok(wire::read::<Reply>(&mut recv).await?.accepted())
    })
    .await?
}

fn names_one(key: &str) -> bool {
    (1..=MAX_NOTICE_KEY).contains(&key.len())
}

/// Only web pages: anything else could start a program on the other side.
fn web_address(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() > MAX_URL {
        return None;
    }
    let url = url::Url::parse(text).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then(|| url.into())
}

fn short_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !c.is_control()).collect();
    clean.trim().chars().take(MAX_NAME).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_web_pages() {
        assert_eq!(
            web_address(" https://example.com/a?b=ç ").as_deref(),
            Some("https://example.com/a?b=%C3%A7")
        );
        for bad in [
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings:windowsupdate",
            "javascript:alert(1)",
            "intent://x#Intent;end",
            r"\\server\share",
            "example.com",
            "https://",
            "",
        ] {
            assert_eq!(web_address(bad), None, "{bad}");
        }
        assert_eq!(
            web_address(&format!("https://a.b/{}", "x".repeat(9000))),
            None
        );
    }
}
