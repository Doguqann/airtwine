//! The core as Kotlin sees it.

use std::{fs::File, sync::Arc};

use airtwine_core as core;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum LinkException {
    #[error("offline")]
    Offline,
    #[error("not paired")]
    NotPaired,
    #[error("not a web address")]
    BadLink,
    #[error("too long")]
    TooLong,
    /// Not a code from Airtwine.
    #[error("bad code")]
    BadCode,
    /// The person at the computer has to allow it first.
    #[error("not allowed")]
    NotAllowed,
    /// The program on the computer is too old for this.
    #[error("unsupported")]
    Unsupported,
    #[error("not found")]
    NotFound,
    #[error("{reason}")]
    Failed { reason: String },
}

impl From<core::Error> for LinkException {
    fn from(err: core::Error) -> Self {
        match err {
            core::Error::Offline => Self::Offline,
            core::Error::NotPaired => Self::NotPaired,
            core::Error::BadLink => Self::BadLink,
            core::Error::TooLong => Self::TooLong,
            core::Error::Refused(core::Refusal::NotAllowed) => Self::NotAllowed,
            core::Error::Refused(core::Refusal::Unsupported) => Self::Unsupported,
            core::Error::Refused(core::Refusal::NotFound) => Self::NotFound,
            core::Error::Refused(_) | core::Error::Failed(_) => Self::Failed {
                reason: err.to_string(),
            },
        }
    }
}

type Result<T> = std::result::Result<T, LinkException>;

fn failed(err: impl std::fmt::Display) -> LinkException {
    LinkException::Failed {
        reason: format!("{err:#}"),
    }
}

#[derive(uniffi::Enum)]
pub enum Route {
    Local,
    Direct,
    Relay,
}

impl From<core::Route> for Route {
    fn from(route: core::Route) -> Self {
        match route.kind {
            core::RouteKind::Local => Self::Local,
            core::RouteKind::Direct => Self::Direct,
            core::RouteKind::Relay => Self::Relay,
        }
    }
}

#[derive(uniffi::Record)]
pub struct Computer {
    id: String,
    name: String,
    online: bool,
    route: Option<Route>,
    /// Percent, if it has a battery.
    battery: Option<u32>,
    charging: bool,
    hot: bool,
}

#[derive(uniffi::Enum)]
pub enum FileState {
    Waiting,
    NeedsConsent,
    Running,
    Finished { path: Option<String> },
    Cancelled,
    NotSaved,
    Corrupt,
    Unreadable,
    Lost,
    Refused,
}

#[derive(uniffi::Record)]
pub struct Transfer {
    id: String,
    computer: String,
    name: String,
    size: u64,
    done: u64,
    incoming: bool,
    /// A picture for the clipboard.
    clipboard: bool,
    state: FileState,
}

impl From<core::Transfer> for Transfer {
    fn from(transfer: core::Transfer) -> Self {
        Self {
            id: transfer.id.to_string(),
            computer: transfer.peer.to_string(),
            name: transfer.name,
            size: transfer.size,
            done: transfer.done,
            incoming: transfer.incoming,
            clipboard: transfer.clipboard,
            state: match transfer.state {
                core::TransferState::Waiting => FileState::Waiting,
                core::TransferState::NeedsConsent => FileState::NeedsConsent,
                core::TransferState::Running => FileState::Running,
                core::TransferState::Finished { path } => FileState::Finished {
                    path: path.map(|path| path.to_string_lossy().into_owned()),
                },
                core::TransferState::Failed(why) => match why {
                    core::Failure::Cancelled => FileState::Cancelled,
                    core::Failure::NotSaved => FileState::NotSaved,
                    core::Failure::Corrupt => FileState::Corrupt,
                    core::Failure::Unreadable => FileState::Unreadable,
                    core::Failure::Lost => FileState::Lost,
                    core::Failure::Refused => FileState::Refused,
                },
            },
        }
    }
}

/// How the computer is doing. Sizes in bytes.
#[derive(uniffi::Record)]
pub struct Health {
    /// In percent of all cores together.
    processor: u32,
    memory_used: u64,
    memory: u64,
    /// In one second.
    received: u64,
    sent: u64,
    disks: Vec<Disk>,
    processes: Vec<Process>,
    /// In seconds.
    running_for: u64,
}

#[derive(uniffi::Record)]
pub struct Disk {
    name: String,
    free: u64,
    size: u64,
}

#[derive(uniffi::Record)]
pub struct Process {
    name: String,
    processor: u32,
    memory: u64,
}

impl From<core::Health> for Health {
    fn from(health: core::Health) -> Self {
        let disks = health.disks.into_iter().map(|disk| Disk {
            name: disk.name,
            free: disk.free,
            size: disk.size,
        });
        let processes = health.processes.into_iter().map(|process| Process {
            name: process.name,
            processor: process.processor,
            memory: process.memory,
        });
        Self {
            processor: health.processor,
            memory_used: health.memory_used,
            memory: health.memory,
            received: health.received,
            sent: health.sent,
            disks: disks.collect(),
            processes: processes.collect(),
            running_for: health.running_for,
        }
    }
}

#[derive(uniffi::Record)]
pub struct Listing {
    /// Folders first, then by name.
    entries: Vec<Entry>,
    /// These are not all.
    more: bool,
}

#[derive(uniffi::Record)]
pub struct Entry {
    name: String,
    folder: bool,
    size: u64,
    /// In milliseconds since 1970.
    modified: u64,
}

#[derive(uniffi::Enum)]
pub enum PairingProblem {
    Unreachable,
    BadCode,
    Declined,
    NoAnswer,
}

#[derive(uniffi::Enum)]
pub enum LinkEvent {
    /// To be stored and given to [`Link::open`] the next time.
    ShelfSaved {
        items: Vec<u8>,
    },
    /// See [`Link::shelf`]. Also comes while a file is on its way.
    ShelfChanged,
    /// Seconds without interruptions, 0 to end them.
    Focus {
        computer: String,
        seconds: u32,
    },
    /// Someone at the computer takes or refuses the call.
    AnswerCall {
        computer: String,
        accept: bool,
    },
    /// The buttons that this computer offers.
    Board {
        computer: String,
        pages: Vec<Page>,
    },
    /// The page that fits the program in front there, empty for none.
    ShowPage {
        computer: String,
        page: String,
    },
    Output {
        run: u64,
        text: String,
        /// Set in the last one.
        ending: Option<Ending>,
    },
    Health {
        computer: String,
        health: Health,
    },
    Slides {
        computer: String,
        on: bool,
        number: u32,
        count: u32,
        notes: String,
    },
    /// The computer said yes, or something about it changed. Store the devices again.
    Saved {
        computer: String,
    },
    PairingFailed {
        why: PairingProblem,
    },
    Removed {
        computer: String,
        by_computer: bool,
    },
    Online {
        computer: String,
        away_ms: Option<u64>,
    },
    Offline {
        computer: String,
        reason: String,
    },
    RouteChanged {
        computer: String,
        route: Route,
        rtt_ms: f64,
    },
    Battery {
        computer: String,
    },
    Ring {
        computer: String,
        on: bool,
    },
    Link {
        computer: String,
        url: String,
    },
    Text {
        computer: String,
        text: String,
        /// Copied there, but not sent on purpose.
        auto: bool,
    },
    File {
        transfer: Transfer,
    },
    /// Take the notification away, unless it is newer than `time`.
    DismissNotice {
        key: String,
        time: u64,
    },
    NoticeReply {
        computer: String,
        key: String,
        text: String,
    },
    /// What plays on the computer now.
    Media {
        computer: String,
        media: Media,
    },
    /// The computer wants this from what plays here. The value is milliseconds or percent.
    MediaCommand {
        player: String,
        action: MediaAction,
        value: u64,
    },
}

/// Something that plays music or a video. Times are milliseconds.
#[derive(uniffi::Record)]
pub struct Player {
    id: String,
    app: String,
    title: String,
    artist: String,
    playing: bool,
    position: u64,
    /// 0 when it has no end.
    duration: u64,
    can_seek: bool,
    can_next: bool,
    can_previous: bool,
    /// Changes with the picture, 0 when there is none.
    cover_id: u64,
    /// Empty when the other side already has it.
    cover: Vec<u8>,
}

/// The player that matters most comes first.
#[derive(uniffi::Record)]
pub struct Media {
    players: Vec<Player>,
    volume: Option<u32>,
}

#[derive(uniffi::Enum)]
pub enum MediaAction {
    Play,
    Pause,
    Next,
    Previous,
    Seek,
    Volume,
}

impl From<MediaAction> for core::MediaAction {
    fn from(action: MediaAction) -> Self {
        match action {
            MediaAction::Play => Self::Play,
            MediaAction::Pause => Self::Pause,
            MediaAction::Next => Self::Next,
            MediaAction::Previous => Self::Previous,
            MediaAction::Seek => Self::Seek,
            MediaAction::Volume => Self::Volume,
        }
    }
}

#[derive(uniffi::Record)]
pub struct Page {
    pub id: String,
    pub name: String,
    pub tiles: Vec<Tile>,
}

#[derive(uniffi::Record)]
pub struct Tile {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub color: String,
    pub on: bool,
    pub confirm: bool,
    pub fields: Vec<Field>,
    pub talks: bool,
}

#[derive(uniffi::Record)]
pub struct Field {
    pub name: String,
    pub value: String,
}

#[derive(uniffi::Enum)]
pub enum Ending {
    Good,
    Failed,
    Stopped,
    TimedOut,
}

#[derive(uniffi::Enum)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

impl From<core::Page> for Page {
    fn from(page: core::Page) -> Self {
        let tiles = page.tiles.into_iter().map(|tile| Tile {
            id: tile.id,
            label: tile.label,
            icon: tile.icon,
            color: tile.color,
            on: tile.on,
            confirm: tile.confirm,
            fields: tile
                .fields
                .into_iter()
                .map(|field| Field {
                    name: field.name,
                    value: field.value,
                })
                .collect(),
            talks: tile.talks,
        });
        Self {
            id: page.id,
            name: page.name,
            tiles: tiles.collect(),
        }
    }
}

/// What the computer plays. Close it to end that.
#[derive(uniffi::Object)]
pub struct Listening(core::Listener);

#[uniffi::export(async_runtime = "tokio")]
impl Listening {
    /// 48,000 times per second left and right, 16 bits each, the low byte first. Nothing at the
    /// end. What was not asked for in time is left out.
    pub async fn next(&self) -> Option<Vec<u8>> {
        self.0.next().await.map(Into::into)
    }
}

/// Mouse, keyboard and pointer. Close it when the screen for them closes.
#[derive(uniffi::Object)]
pub struct Control(core::Controller);

/// Each of these returns `false` when the link is gone.
#[uniffi::export]
impl Control {
    pub fn move_by(&self, x: f32, y: f32) -> bool {
        self.0.send(core::InputAction::Move(core::Move { x, y }))
    }

    /// In notches of a wheel.
    pub fn scroll(&self, x: f32, y: f32) -> bool {
        self.0.send(core::InputAction::Scroll(core::Move { x, y }))
    }

    pub fn button(&self, button: MouseButton, down: bool) -> bool {
        let button = match button {
            MouseButton::Left => core::MouseButton::Left,
            MouseButton::Right => core::MouseButton::Right,
            MouseButton::Middle => core::MouseButton::Middle,
        };
        let button = button.into();
        self.0
            .send(core::InputAction::Button(core::Press { button, down }))
    }

    /// `code` is the number that Windows has for the key.
    pub fn key(&self, code: u32, down: bool) -> bool {
        self.0
            .send(core::InputAction::Key(core::Key { code, down }))
    }

    /// Takes `erase` letters away and writes `text`.
    pub fn write(&self, erase: u32, text: String) -> bool {
        self.0
            .send(core::InputAction::Text(core::Typed { erase, text }))
    }

    /// Moves the red dot, which appears with the first move.
    pub fn point(&self, x: f32, y: f32) -> bool {
        self.0.send(core::InputAction::Point(core::Move { x, y }))
    }

    pub fn point_end(&self) -> bool {
        self.0.send(core::InputAction::PointEnd(core::Empty {}))
    }
}

impl From<core::Media> for Media {
    fn from(media: core::Media) -> Self {
        let players = media.players.into_iter().map(|p| Player {
            id: p.id,
            app: p.app,
            title: p.title,
            artist: p.artist,
            playing: p.playing,
            position: p.position,
            duration: p.duration,
            can_seek: p.can_seek,
            can_next: p.can_next,
            can_previous: p.can_previous,
            cover_id: p.cover_id,
            cover: p.cover,
        });
        Self {
            players: players.collect(),
            volume: media.volume,
        }
    }
}

impl From<Media> for core::Media {
    fn from(media: Media) -> Self {
        let players = media.players.into_iter().map(|p| core::Player {
            id: p.id,
            app: p.app,
            title: p.title,
            artist: p.artist,
            playing: p.playing,
            position: p.position,
            duration: p.duration,
            can_seek: p.can_seek,
            can_next: p.can_next,
            can_previous: p.can_previous,
            cover_id: p.cover_id,
            cover: p.cover,
        });
        Self {
            players: players.collect(),
            volume: media.volume,
        }
    }
}

/// One message of a conversation. `who` is empty when the owner of the phone wrote it.
#[derive(uniffi::Record)]
pub struct NoticeLine {
    who: String,
    text: String,
    time: u64,
}

/// A notification. Times are milliseconds since 1970.
#[derive(uniffi::Record)]
pub struct Notice {
    key: String,
    app: String,
    app_name: String,
    title: String,
    text: String,
    time: u64,
    can_reply: bool,
    /// No reason to interrupt anyone.
    quiet: bool,
    /// Small PNG or WebP of the person or the app.
    picture: Vec<u8>,
    /// Oldest first.
    lines: Vec<NoticeLine>,
}

impl From<Notice> for core::Notice {
    fn from(notice: Notice) -> Self {
        let lines = notice.lines.into_iter();
        Self {
            key: notice.key,
            app: notice.app,
            app_name: notice.app_name,
            title: notice.title,
            text: notice.text,
            time: notice.time,
            can_reply: notice.can_reply,
            quiet: notice.quiet,
            picture: notice.picture,
            lines: lines
                .map(|line| core::NoticeLine {
                    who: line.who,
                    text: line.text,
                    time: line.time,
                })
                .collect(),
        }
    }
}

#[uniffi::export(with_foreign)]
pub trait LinkListener: Send + Sync {
    /// Called on a background thread that must not be held up.
    fn on_event(&self, event: LinkEvent);
}

/// The pictures and videos of the phone, as the app sees them.
#[uniffi::export(with_foreign)]
pub trait Album: Send + Sync {
    /// The newest first, with how many there are in all. `None` when they must not be seen.
    /// Everything here is called on a background thread that may wait.
    fn photos(&self, skip: u32, count: u32) -> Option<Photos>;
    /// A JPEG whose longer side has about `side` pixels.
    fn preview(&self, id: u64, side: u32) -> Option<Vec<u8>>;
    /// Gives up its `fd`.
    fn open(&self, id: u64) -> Option<Original>;
}

#[derive(uniffi::Record)]
pub struct Photos {
    pub some: Vec<Photo>,
    pub count: u32,
}

#[derive(uniffi::Record)]
pub struct Photo {
    pub id: u64,
    pub name: String,
    pub size: u64,
    /// In milliseconds since 1970.
    pub time: u64,
    pub video: bool,
    /// In seconds, 0 for a picture.
    pub length: u32,
}

#[derive(uniffi::Record)]
pub struct Original {
    pub fd: i32,
    pub name: String,
    pub size: u64,
    pub modified: u64,
}

/// The text messages of the phone. Called on a background thread that may wait.
/// `None` when they must not be seen.
#[uniffi::export(with_foreign)]
pub trait Inbox: Send + Sync {
    /// The latest first. With a query, what was found instead.
    fn threads(&self, skip: u32, count: u32, query: String) -> Option<Threads>;
    /// The newest first. `thread` is 0 when only the number is known.
    fn texts(&self, thread: u64, number: String, skip: u32, count: u32) -> Option<Texts>;
    fn send(&self, thread: u64, number: String, text: String) -> bool;
}

/// A note, a link or a file in the box that all devices have in common.
#[derive(uniffi::Record)]
pub struct ShelfEntry {
    pub id: u64,
    /// Empty for a file.
    pub text: String,
    /// Empty for anything but a file.
    pub name: String,
    pub size: u64,
    /// Not set as long as the file is only on another device.
    pub path: Option<String>,
    /// How much of it is here while it is on its way.
    pub done: Option<u64>,
    /// In milliseconds since 1970.
    pub time: u64,
    pub pinned: bool,
    /// The name of a device.
    pub from: String,
}

impl From<core::ShelfEntry> for ShelfEntry {
    fn from(entry: core::ShelfEntry) -> Self {
        let mut new = Self {
            id: entry.id,
            text: String::new(),
            name: String::new(),
            size: 0,
            path: None,
            done: None,
            time: entry.time,
            pinned: entry.pinned,
            from: entry.from,
        };
        match entry.content {
            core::ShelfContent::Note(text) => new.text = text,
            core::ShelfContent::File {
                name,
                size,
                path,
                done,
            } => {
                new.name = name;
                new.size = size;
                new.path = path.map(|path| path.to_string_lossy().into_owned());
                new.done = done;
            }
        }
        new
    }
}

#[derive(uniffi::Record)]
pub struct SharedFolder {
    /// What the computer sees. No other one has it.
    pub name: String,
    pub path: String,
    /// The name of a folder in it for what the computer deletes. Without one it can change nothing.
    pub trash: Option<String>,
}

#[derive(uniffi::Record)]
pub struct Call {
    pub on: bool,
    /// Nobody has answered yet.
    pub ringing: bool,
    /// A name or a number, if known.
    pub who: String,
    pub app: String,
    pub can_answer: bool,
}

#[derive(uniffi::Record)]
pub struct Threads {
    pub some: Vec<Thread>,
    pub more: bool,
    pub people: Vec<Person>,
}

#[derive(uniffi::Record)]
pub struct Thread {
    pub id: u64,
    pub name: String,
    pub number: String,
    pub text: String,
    pub time: u64,
    pub unread: u32,
    pub mine: bool,
}

#[derive(uniffi::Record)]
pub struct Person {
    pub name: String,
    pub number: String,
}

#[derive(uniffi::Record)]
pub struct Texts {
    pub some: Vec<Text>,
    pub more: bool,
}

#[derive(uniffi::Record)]
pub struct Text {
    pub id: u64,
    pub text: String,
    pub time: u64,
    pub mine: bool,
    pub waiting: bool,
    pub failed: bool,
}

struct Letters(Arc<dyn Inbox>);

impl core::Inbox for Letters {
    fn threads(&self, wanted: core::MoreThreads) -> Option<core::Threads> {
        let threads = self.0.threads(wanted.skip, wanted.count, wanted.query)?;
        let some = threads.some.into_iter().map(|thread| core::Thread {
            id: thread.id,
            name: thread.name,
            number: thread.number,
            text: thread.text,
            time: thread.time,
            unread: thread.unread,
            mine: thread.mine,
        });
        let people = threads.people.into_iter().map(|person| core::Person {
            name: person.name,
            number: person.number,
        });
        Some(core::Threads {
            some: some.collect(),
            more: threads.more,
            people: people.collect(),
        })
    }

    fn texts(&self, wanted: core::MoreTexts) -> Option<core::Texts> {
        let inbox = &self.0;
        let texts = inbox.texts(wanted.thread, wanted.number, wanted.skip, wanted.count)?;
        let some = texts.some.into_iter().map(|text| core::Text {
            id: text.id,
            text: text.text,
            time: text.time,
            mine: text.mine,
            waiting: text.waiting,
            failed: text.failed,
        });
        Some(core::Texts {
            some: some.collect(),
            more: texts.more,
        })
    }

    fn send(&self, text: core::SendText) -> Option<()> {
        let sent = self.0.send(text.thread, text.number, text.text);
        sent.then_some(())
    }
}

struct Gallery(Arc<dyn Album>);

impl core::Gallery for Gallery {
    fn photos(&self, skip: u32, count: u32) -> Option<core::Photos> {
        let photos = self.0.photos(skip, count)?;
        let some = photos.some.into_iter().map(|photo| core::Photo {
            id: photo.id,
            time: photo.time,
            length: photo.length,
            name: photo.name,
            size: photo.size,
            video: photo.video,
        });
        Some(core::Photos {
            some: some.collect(),
            count: photos.count,
        })
    }

    fn preview(&self, id: u64, side: u32) -> Option<Vec<u8>> {
        self.0.preview(id, side)
    }

    fn open(&self, id: u64) -> Option<core::FileSource> {
        let original = self.0.open(id)?;
        Some(core::FileSource {
            file: take_file(original.fd).ok()?,
            name: original.name,
            size: original.size,
            modified: original.modified,
            clipboard: false,
        })
    }
}

#[uniffi::export]
pub fn new_secret() -> Vec<u8> {
    core::new_secret().to_vec()
}

#[derive(uniffi::Enum)]
pub enum BatteryAlert {
    Low,
    High,
    Full,
    Hot,
}

/// Whether what a computer says about its battery now is worth telling.
#[uniffi::export]
pub fn battery_alert(before: Option<Computer>, now: Computer) -> Option<BatteryAlert> {
    let state = |computer: Computer| {
        Some(core::Battery {
            percent: computer.battery?,
            charging: computer.charging,
            hot: computer.hot,
        })
    };
    let alert = core::battery_alert(before.and_then(state), state(now)?)?;
    Some(match alert {
        core::BatteryAlert::Low => BatteryAlert::Low,
        core::BatteryAlert::High => BatteryAlert::High,
        core::BatteryAlert::Full => BatteryAlert::Full,
        core::BatteryAlert::Hot => BatteryAlert::Hot,
    })
}

/// Where received things go.
#[derive(uniffi::Record)]
pub struct LinkFolders {
    pub downloads: String,
    /// Pictures from the clipboard.
    pub clipboard: String,
    /// Files of the common box.
    pub shelf: String,
}

#[derive(uniffi::Object)]
pub struct Link(core::Node);

#[uniffi::export(async_runtime = "tokio")]
impl Link {
    /// `devices` is what [`Link::saved_devices`] returned the last time, `shelf_items` what came
    /// with the last [`LinkEvent::ShelfSaved`].
    #[uniffi::constructor]
    pub async fn open(
        secret: Vec<u8>,
        devices: Vec<u8>,
        name: String,
        app: String,
        folders: LinkFolders,
        shelf_items: Vec<u8>,
        listener: Arc<dyn LinkListener>,
    ) -> Result<Arc<Self>> {
        let config = core::Config {
            secret: secret
                .try_into()
                .map_err(|_| failed("the key is damaged"))?,
            name,
            kind: core::DeviceKind::Phone,
            app,
            downloads: folders.downloads.into(),
            clipboard: folders.clipboard.into(),
            shelf: folders.shelf.into(),
            shelf_items,
            peers: core::load_peers(&devices),
            port: None,
            reach: core::Reach::Everywhere,
        };
        let on_event = Arc::new(move |event| {
            if let Some(event) = translate(event) {
                listener.on_event(event);
            }
        });
        let node = core::Node::start(config, on_event).await.map_err(failed)?;
        Ok(Arc::new(Self(node)))
    }

    pub fn saved_devices(&self) -> Vec<u8> {
        let peers: Vec<_> = self
            .0
            .peers()
            .into_iter()
            .map(|status| status.peer)
            .collect();
        core::save_peers(&peers)
    }

    pub fn computers(&self) -> Vec<Computer> {
        let peers = self.0.peers().into_iter();
        peers
            .map(|status| Computer {
                id: status.peer.id.to_string(),
                name: status.peer.name,
                online: status.online,
                route: status.route.map(Into::into),
                battery: status.battery.map(|battery| battery.percent),
                charging: status.battery.is_some_and(|battery| battery.charging),
                hot: status.battery.is_some_and(|battery| battery.hot),
            })
            .collect()
    }

    /// Returns the six digits to show. How it ended arrives as an event.
    ///
    /// Async only so that it runs inside the Tokio runtime, like the others below.
    pub async fn pair(&self, code: String) -> Result<String> {
        let ticket = core::Ticket::decode(&code).map_err(|_| LinkException::BadCode)?;
        Ok(self.0.pair(ticket)?)
    }

    /// The person changed their mind.
    pub fn stop_pairing(&self) {
        self.0.stop_pairing();
    }

    pub async fn forget(&self, computer: String) -> Result<()> {
        Ok(self.0.forget(id(&computer)?).await?)
    }

    pub async fn network_changed(&self, online: bool) {
        self.0.network_changed(online).await;
    }

    pub async fn set_battery(&self, percent: u32, charging: bool, hot: bool) {
        self.0.set_battery(core::Battery {
            percent,
            charging,
            hot,
        });
    }

    pub async fn set_name(&self, name: String) {
        self.0.set_name(&name);
    }

    pub async fn ring(&self, computer: String, on: bool) -> Result<()> {
        self.0.send(id(&computer)?, core::Content::Ring(on)).await?;
        Ok(())
    }

    /// `true` when it arrived, `false` when it waits for the computer.
    pub async fn send_link(&self, computer: String, url: String) -> Result<bool> {
        let sent = self
            .0
            .send(id(&computer)?, core::Content::Link(url))
            .await?;
        Ok(sent == core::Sent::Delivered)
    }

    /// Lands in the clipboard of the computer. `true` when it arrived.
    pub async fn send_text(&self, computer: String, text: String) -> Result<bool> {
        let sent = self
            .0
            .send(
                id(&computer)?,
                core::Content::Clipboard { text, auto: false },
            )
            .await?;
        Ok(sent == core::Sent::Delivered)
    }

    pub async fn send_notice(&self, computer: String, notice: Notice) -> Result<()> {
        self.tell(&computer, core::Content::Notice(notice.into()))
            .await
    }

    /// Everything there is, for a computer that has just come online.
    pub async fn send_notices(&self, computer: String, all: Vec<Notice>) -> Result<()> {
        let all = all.into_iter().map(Into::into).collect();
        self.tell(&computer, core::Content::Notices(all)).await
    }

    pub async fn notice_gone(&self, computer: String, key: String, time: u64) -> Result<()> {
        self.tell(&computer, core::Content::NoticeGone { key, time })
            .await
    }

    pub async fn notice_reply_failed(
        &self,
        computer: String,
        key: String,
        time: u64,
    ) -> Result<()> {
        self.tell(&computer, core::Content::NoticeReplyFailed { key, time })
            .await
    }

    /// Everything that plays here. Again for a computer that has just come online.
    pub async fn send_media(&self, computer: String, media: Media) -> Result<()> {
        self.tell(&computer, core::Content::Media(media.into()))
            .await
    }

    pub async fn send_media_command(
        &self,
        computer: String,
        player: String,
        action: MediaAction,
        value: u64,
    ) -> Result<()> {
        let command = core::Content::MediaCommand {
            player,
            action: action.into(),
            value,
        };
        self.tell(&computer, command).await
    }

    /// The phone rings or someone talks on it.
    pub async fn send_call(&self, computer: String, call: Call) -> Result<()> {
        let call = core::Call {
            on: call.on,
            ringing: call.ringing,
            who: call.who,
            app: call.app,
            can_answer: call.can_answer,
        };
        self.tell(&computer, core::Content::Call(call)).await
    }

    /// Fails with [`LinkException::NotAllowed`] until the computer says yes.
    pub async fn control(&self, computer: String) -> Result<Arc<Control>> {
        let control = self.0.control(id(&computer)?).await?;
        Ok(Arc::new(Control(control)))
    }

    /// Fails like [`Link::control`].
    pub async fn listen(&self, computer: String, compressed: bool) -> Result<Arc<Listening>> {
        let listener = self.0.listen(id(&computer)?, compressed).await?;
        Ok(Arc::new(Listening(listener)))
    }

    /// `run` comes back with whatever the button has to say.
    pub async fn press_tile(
        &self,
        computer: String,
        tile: String,
        values: Vec<String>,
        run: u64,
    ) -> Result<()> {
        let pressed = core::Pressed { tile, values, run };
        self.tell(&computer, core::Content::Pressed(pressed)).await
    }

    pub async fn stop_run(&self, computer: String, run: u64) -> Result<()> {
        self.tell(&computer, core::Content::Stop(run)).await
    }

    /// To be called again every few seconds, as long as someone looks.
    pub async fn watch_health(&self, computer: String, on: bool) -> Result<()> {
        self.tell(&computer, core::Content::Watch(on)).await
    }

    pub async fn lock(&self, computer: String) -> Result<()> {
        self.tell(&computer, core::Content::Lock).await
    }

    /// What is in a shared folder, or which there are when `path` is empty. `/` goes in between.
    pub async fn list(&self, computer: String, path: String) -> Result<Listing> {
        let listing = self.0.list(id(&computer)?, path).await?;
        let entries = listing.entries.into_iter().map(|entry| Entry {
            name: entry.name,
            folder: entry.folder,
            size: entry.size,
            modified: entry.modified,
        });
        Ok(Listing {
            entries: entries.collect(),
            more: listing.more,
        })
    }

    /// The file comes like any other that the computer sends.
    pub async fn fetch(&self, computer: String, path: String) -> Result<()> {
        Ok(self.0.fetch(id(&computer)?, path).await?)
    }

    /// What the computers may look at, download and perhaps change. Replaces the ones from before.
    pub fn share_folders(&self, folders: Vec<SharedFolder>) {
        let folders = folders.into_iter().map(|one| core::SharedFolder {
            name: one.name,
            path: one.path.into(),
            trash: one.trash,
        });
        self.0.share_folders(folders.collect());
    }

    /// Lets the computers read and write text messages. `None` ends that.
    pub fn show_inbox(&self, inbox: Option<Arc<dyn Inbox>>) {
        let letters = inbox.map(|inbox| Arc::new(Letters(inbox)) as Arc<dyn core::Inbox>);
        self.0.show_inbox(letters);
    }

    /// Seconds without interruptions on the computer too, 0 to end them.
    pub async fn send_focus(&self, computer: String, seconds: u32) -> Result<()> {
        self.0
            .send(id(&computer)?, core::Content::Focus(seconds))
            .await?;
        Ok(())
    }

    /// Something came, went out or was deleted.
    pub async fn texts_changed(&self, computer: String) -> Result<()> {
        let content = core::Content::TextsChanged;
        self.0.send(id(&computer)?, content).await?;
        Ok(())
    }

    /// Lets the computers see the pictures of the phone. `None` ends that.
    pub fn show_album(&self, album: Option<Arc<dyn Album>>) {
        let gallery = album.map(|album| Arc::new(Gallery(album)) as Arc<dyn core::Gallery>);
        self.0.show_gallery(gallery);
    }

    /// Takes over `fd`, whatever happens. It must allow jumping to any place in the file.
    pub async fn send_file(
        &self,
        computer: String,
        fd: i32,
        name: String,
        size: u64,
        modified: u64,
        clipboard: bool,
    ) -> Result<String> {
        let file = take_file(fd)?;
        let source = core::FileSource {
            file,
            name,
            size,
            modified,
            clipboard,
        };
        Ok(self.0.send_file(id(&computer)?, source)?.to_string())
    }

    /// What all devices have in common. Pinned ones first, then the newest. Looks at the disk.
    pub fn shelf(&self) -> Vec<ShelfEntry> {
        self.0.shelf().into_iter().map(Into::into).collect()
    }

    pub async fn shelve_note(&self, text: String) -> Result<()> {
        self.0.shelve_note(text).await?;
        Ok(())
    }

    /// Copies the file. Takes over `fd`, whatever happens.
    pub async fn shelve_file(&self, fd: i32, name: String) -> Result<()> {
        let source = core::FileSource {
            file: take_file(fd)?,
            name,
            size: 0,
            modified: 0,
            clipboard: false,
        };
        self.0.shelve_file(source).await?;
        Ok(())
    }

    pub async fn pin_shelved(&self, item: u64, pinned: bool) {
        self.0.pin_shelved(item, pinned).await;
    }

    /// On all devices.
    pub async fn remove_shelved(&self, item: u64) {
        self.0.remove_shelved(item).await;
    }

    pub async fn fetch_shelved(&self, item: u64) -> Result<()> {
        Ok(self.0.fetch_shelved(item).await?)
    }

    /// Copies the file into `folder` and returns where it is.
    pub async fn save_shelved(&self, item: u64, folder: String) -> Result<String> {
        let path = self.0.save_shelved(item, folder.into()).await?;
        Ok(path.to_string_lossy().into_owned())
    }

    pub fn cancel(&self, transfer: String) {
        if let Ok(id) = transfer.parse() {
            self.0.cancel_transfer(id);
        }
    }

    pub fn allow_relay(&self, transfer: String) {
        if let Ok(id) = transfer.parse() {
            self.0.allow_relay(id);
        }
    }

    pub async fn shutdown(&self) {
        self.0.close().await;
    }
}

impl Link {
    async fn tell(&self, computer: &str, content: core::Content) -> Result<()> {
        self.0.send(id(computer)?, content).await?;
        Ok(())
    }
}

fn id(text: &str) -> Result<core::DeviceId> {
    text.parse().map_err(|_| LinkException::NotPaired)
}

#[cfg(unix)]
fn take_file(fd: i32) -> Result<File> {
    use std::os::fd::FromRawFd;
    if fd < 0 {
        return Err(failed("not a file"));
    }
    // SAFETY: Kotlin gives it away with `detachFd` and never uses it again.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// Only so that the Kotlin side can be generated on a computer.
#[cfg(not(unix))]
fn take_file(_fd: i32) -> Result<File> {
    Err(failed("phones only"))
}

fn translate(event: core::Event) -> Option<LinkEvent> {
    use core::{Event, PairingFailure};
    Some(match event {
        Event::ShelfSaved(items) => LinkEvent::ShelfSaved { items },
        Event::ShelfChanged => LinkEvent::ShelfChanged,
        // Only a computer shows codes.
        Event::PairingAsked { .. } => return None,
        Event::PairingFailed { why, .. } => LinkEvent::PairingFailed {
            why: match why {
                PairingFailure::Unreachable => PairingProblem::Unreachable,
                PairingFailure::BadCode => PairingProblem::BadCode,
                PairingFailure::Declined => PairingProblem::Declined,
                PairingFailure::NoAnswer => PairingProblem::NoAnswer,
            },
        },
        Event::PeerSaved(peer) => LinkEvent::Saved {
            computer: peer.id.to_string(),
        },
        Event::PeerRemoved { id, by_peer } => LinkEvent::Removed {
            computer: id.to_string(),
            by_computer: by_peer,
        },
        Event::Online { id, outage } => LinkEvent::Online {
            computer: id.to_string(),
            away_ms: outage.map(|time| time.as_millis() as u64),
        },
        Event::Offline { id, reason } => LinkEvent::Offline {
            computer: id.to_string(),
            reason,
        },
        Event::RouteChanged { id, route } => LinkEvent::RouteChanged {
            computer: id.to_string(),
            rtt_ms: route.rtt.as_secs_f64() * 1e3,
            route: route.into(),
        },
        Event::Battery { id, .. } => LinkEvent::Battery {
            computer: id.to_string(),
        },
        Event::Ring { id, on } => LinkEvent::Ring {
            computer: id.to_string(),
            on,
        },
        Event::Link { id, url } => LinkEvent::Link {
            computer: id.to_string(),
            url,
        },
        Event::Clipboard { id, text, auto } => LinkEvent::Text {
            computer: id.to_string(),
            text,
            auto,
        },
        Event::DismissNotice { key, time, .. } => LinkEvent::DismissNotice { key, time },
        Event::NoticeReply { id, key, text } => LinkEvent::NoticeReply {
            computer: id.to_string(),
            key,
            text,
        },
        Event::Media { id, media } => LinkEvent::Media {
            computer: id.to_string(),
            media: media.into(),
        },
        Event::MediaCommand {
            player,
            action,
            value,
            ..
        } => LinkEvent::MediaCommand {
            player,
            action: match action {
                core::MediaAction::Unknown => return None,
                core::MediaAction::Play => MediaAction::Play,
                core::MediaAction::Pause => MediaAction::Pause,
                core::MediaAction::Next => MediaAction::Next,
                core::MediaAction::Previous => MediaAction::Previous,
                core::MediaAction::Seek => MediaAction::Seek,
                core::MediaAction::Volume => MediaAction::Volume,
            },
            value,
        },
        Event::Board { id, board } => LinkEvent::Board {
            computer: id.to_string(),
            pages: board.pages.into_iter().map(Into::into).collect(),
        },
        Event::ShowPage { id, page } => LinkEvent::ShowPage {
            computer: id.to_string(),
            page,
        },
        Event::Output { output, .. } => LinkEvent::Output {
            run: output.run,
            ending: match output.ending() {
                core::Ending::None => None,
                core::Ending::Good => Some(Ending::Good),
                core::Ending::Failed => Some(Ending::Failed),
                core::Ending::Stopped => Some(Ending::Stopped),
                core::Ending::TimedOut => Some(Ending::TimedOut),
            },
            text: output.text,
        },
        Event::Health { id, health } => LinkEvent::Health {
            computer: id.to_string(),
            health: health.into(),
        },
        Event::Focus { id, seconds } => LinkEvent::Focus {
            computer: id.to_string(),
            seconds,
        },
        Event::AnswerCall { id, accept } => LinkEvent::AnswerCall {
            computer: id.to_string(),
            accept,
        },
        Event::Slides { id, slides } => LinkEvent::Slides {
            computer: id.to_string(),
            on: slides.on,
            number: slides.number,
            count: slides.count,
            notes: slides.notes,
        },
        // Nobody controls a phone.
        Event::ControlWanted { .. }
        | Event::ControlStarted { .. }
        | Event::Input { .. }
        | Event::ControlEnded { .. }
        | Event::Pressed { .. }
        | Event::Stop { .. }
        | Event::Watch { .. }
        | Event::Lock { .. }
        | Event::TextsChanged { .. }
        | Event::Listening { .. } => return None,
        // Computers do not send theirs, and nobody calls them.
        Event::Notice { .. }
        | Event::Notices { .. }
        | Event::NoticeGone { .. }
        | Event::NoticeReplyFailed { .. }
        | Event::Call { .. } => return None,
        Event::Transfer(transfer) => LinkEvent::File {
            transfer: transfer.into(),
        },
    })
}

/// iroh reads the DNS servers through Java, so it needs the application context once.
///
/// Kotlin: `io.github.airtwine.Native.install(context)`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_airtwine_Native_install<'local>(
    mut env: jni::EnvUnowned<'local>,
    _class: jni::objects::JClass<'local>,
    context: jni::objects::JObject<'local>,
) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    env.with_env(|env| -> jni::errors::Result<()> {
        let vm = env.get_java_vm()?;
        let context = env.new_global_ref(&context)?;
        ONCE.call_once(|| {
            let raw = context.as_raw();
            // Leaked on purpose: the resolver keeps the pointer until the process exits.
            std::mem::forget(context);
            // SAFETY: both pointers stay valid as long as the process lives.
            unsafe { iroh::dns::install_android_jni_context(vm.get_raw().cast(), raw.cast()) };
        });
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

// ---- Paper in front of the camera ----

/// A point as parts of the width and the height.
#[derive(uniffi::Record)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
}

#[derive(uniffi::Record)]
pub struct Sheet {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// A sheet in a photo. The corners go clockwise from the top left.
#[derive(uniffi::Record)]
pub struct Paper {
    pub corners: Vec<Spot>,
    /// Nobody has to check the corners.
    pub sure: bool,
}

/// Looks for a sheet in a grey picture.
#[uniffi::export]
pub fn find_paper(pixels: Vec<u8>, width: u32, height: u32, stride: u32) -> Option<Paper> {
    let found = core::find_paper(&pixels, width as usize, height as usize, stride as usize)?;
    let corners = found.corners.iter().map(|&(x, y)| Spot { x, y }).collect();
    Some(Paper {
        corners,
        sure: found.sure,
    })
}

/// Width by height of the sheet itself, for four corners in a photo of this size.
#[uniffi::export]
pub fn paper_shape(corners: Vec<Spot>, width: u32, height: u32) -> f32 {
    let corners: Vec<_> = corners.iter().map(|spot| (spot.x, spot.y)).collect();
    match corners.try_into() {
        Ok(corners) => core::paper_shape(&corners, width as f32, height as f32),
        Err(_) => width as f32 / height.max(1) as f32,
    }
}

/// Takes shadows away, and colors too with `ink`. Four bytes a pixel.
#[uniffi::export]
pub fn clean_paper(mut pixels: Vec<u8>, width: u32, height: u32, ink: bool) -> Vec<u8> {
    core::clean_paper(&mut pixels, width as usize, height as usize, ink);
    pixels
}

#[uniffi::export]
pub fn write_pdf(sheets: Vec<Sheet>) -> Vec<u8> {
    let sheets: Vec<_> = sheets
        .into_iter()
        .map(
            |Sheet {
                 jpeg,
                 width,
                 height,
             }| core::Sheet {
                jpeg,
                width,
                height,
            },
        )
        .collect();
    core::write_pdf(&sheets)
}
