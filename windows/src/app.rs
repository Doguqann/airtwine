//! The state behind the windows and what they may ask for.

use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize},
        mpsc::Sender,
    },
    time::{Duration, Instant, SystemTime},
};

use airtwine_core::{
    Battery, BatteryAlert, Call, Content as Message, DeviceId, DeviceKind, Event, FileSource,
    Media, Node, Notice, PairingFailure, Refusal, Route, RouteKind, Sent, SharedFolder, Ticket,
    Transfer, TransferState, battery_alert,
};
use qrcode::{Color, EcLevel, QrCode};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State, async_runtime};
use tokio::sync::Notify;

use crate::{
    board::{Boards, first_pages},
    calling::Ringing,
    clipboard::{self, Copied},
    clips::Clips,
    control::Controls,
    finding,
    health::Watchers,
    items::{Content, FileState, Item, Items, now},
    media::{Loudness, Wish},
    notices::{Board, Shown, id_of, is_png},
    playing::Playing,
    quiet::{self, Kind, Mute},
    store::{Choices, Language, Settings, Store, Theme},
    system::{self, Clicked, Toast},
    text::TEXT,
    windows,
};

const INVITATION: Duration = Duration::from_secs(120);
/// Without a touch for that long, nobody sits here any more.
const STILL_THERE: Duration = Duration::from_secs(120);
/// Notifications from while a phone was away that are shown one by one.
const MOST_MISSED: usize = 3;
/// Notifications of a phone that is gone for longer than that are deleted here.
const KEEP_NOTICES: Duration = Duration::from_secs(600);
const LOOK_FOR_USE: Duration = Duration::from_secs(10);
const RING: Duration = Duration::from_secs(120);
const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct App {
    pub handle: AppHandle,
    pub store: Store,
    node: OnceLock<Node>,
    pub settings: Mutex<Settings>,
    pub(crate) items: Mutex<Items>,
    pairing: Mutex<Option<Pairing>>,
    ringing: Mutex<HashMap<DeviceId, Instant>>,
    /// The device that is open in the window. Dropped files go there.
    selected: Mutex<Option<DeviceId>>,
    board: Mutex<Board>,
    /// The notification that was clicked, until the page has shown it.
    clicked: Mutex<Option<String>>,
    pub changed: Notify,
    history_changed: Notify,

    pub clips: Mutex<Clips>,
    pub clips_changed: Notify,
    /// Counts what was copied, so that only the last of several quick changes counts.
    pub copies: AtomicU64,
    pub last_copy: Mutex<Option<(u64, Instant)>>,
    /// The window that was in front before the clipboard history.
    pub before: AtomicUsize,

    pub media: OnceLock<Sender<Wish>>,
    /// What plays here.
    pub my_media: Mutex<Option<(Media, Instant)>>,
    /// The pictures that each phone already has.
    pub covers: Mutex<HashMap<DeviceId, VecDeque<u64>>>,
    /// What plays on the phones.
    pub playing: Mutex<HashMap<DeviceId, Playing>>,
    /// Since when, in milliseconds, until the phone has told what it shows. Only phones that were here before.
    away: Mutex<HashMap<DeviceId, Option<u64>>>,
    /// Grows with every change, so that a timer knows whether anything happened meanwhile.
    comings: Mutex<HashMap<DeviceId, u64>>,
    batteries: Mutex<HashMap<DeviceId, Battery>>,

    pub controls: Controls,
    pub watchers: Watchers,
    pub call: Mutex<Option<(DeviceId, Call)>>,
    pub focus_until: Mutex<Option<u64>>,
    pub listeners: Mutex<Vec<DeviceId>>,
    pub recording: AtomicBool,
    /// The program ends, so nothing begins any more.
    pub ending: AtomicBool,
    pub shelf_changed: Notify,
    /// Dropped files go into the common box.
    pub shelf_open: AtomicBool,
    /// Dropped files go into this folder of a phone.
    pub folder_open: Mutex<Option<(DeviceId, String)>>,
    /// A phone looks for this computer, which rings.
    pub sought_by: Mutex<Option<(DeviceId, Instant)>>,
    pub volume_before: Mutex<Option<Loudness>>,
    pub boards: Boards,
}

#[derive(Clone, Serialize)]
struct Pairing {
    qr: Qr,
    /// The same as text, for a phone that cannot read the picture.
    code: String,
    until: u64,
    asked: Option<Asked>,
}

#[derive(Clone, Serialize)]
struct Qr {
    size: usize,
    path: String,
}

#[derive(Clone, Serialize)]
struct Asked {
    id: String,
    name: String,
    code: String,
}

#[derive(Clone, Serialize)]
pub struct Snapshot {
    ready: bool,
    name: String,
    version: &'static str,
    theme: Theme,
    language: Language,
    downloads: PathBuf,
    autostart: bool,
    explorer: bool,
    choices: Choices,
    devices: Vec<Device>,
    pub(crate) items: Vec<Item>,
    pairing: Option<Pairing>,
    /// The folders that the phones see: name and place.
    shared: Vec<(String, PathBuf)>,
    sought_by: Option<String>,
    call: Option<Ringing>,
    focus_until: Option<u64>,
}

#[derive(Clone, Serialize)]
struct Device {
    id: String,
    name: String,
    phone: bool,
    online: bool,
    route: Option<&'static str>,
    battery: Option<u32>,
    charging: bool,
    hot: bool,
    ringing: bool,
    controls: bool,
    /// Hears what this computer plays.
    listens: bool,
    /// Waits for an answer.
    wants_control: bool,
}

#[derive(Clone, Serialize)]
pub struct ShownNotices {
    all: Vec<Shown>,
    clicked: Option<String>,
}

/// A word that the page turns into a sentence.
pub type Answer = Result<&'static str, &'static str>;

impl App {
    pub fn new(handle: AppHandle, store: Store, settings: Settings) -> Arc<Self> {
        let items = Items::restore(store.items());
        let clips = Clips::restore(store.clips());
        let boards = Boards::new(store.board().unwrap_or_else(first_pages));
        store.remove_pictures();
        let _ = std::fs::remove_dir_all(store.arriving());
        Arc::new(Self {
            handle,
            store,
            node: OnceLock::new(),
            settings: Mutex::new(settings),
            items: Mutex::new(items),
            pairing: Mutex::default(),
            ringing: Mutex::default(),
            selected: Mutex::default(),
            board: Mutex::default(),
            clicked: Mutex::default(),
            changed: Notify::new(),
            history_changed: Notify::new(),
            clips: Mutex::new(clips),
            clips_changed: Notify::new(),
            copies: AtomicU64::new(0),
            last_copy: Mutex::default(),
            before: AtomicUsize::new(0),
            media: OnceLock::new(),
            my_media: Mutex::default(),
            covers: Mutex::default(),
            playing: Mutex::default(),
            away: Mutex::default(),
            comings: Mutex::default(),
            batteries: Mutex::default(),
            controls: Controls::default(),
            watchers: Watchers::default(),
            call: Mutex::default(),
            focus_until: Mutex::default(),
            listeners: Mutex::default(),
            recording: AtomicBool::default(),
            ending: AtomicBool::default(),
            shelf_changed: Notify::new(),
            shelf_open: AtomicBool::new(false),
            folder_open: Mutex::default(),
            sought_by: Mutex::default(),
            volume_before: Mutex::default(),
            boards,
        })
    }

    pub fn set_node(&self, node: Node) {
        let _ = self.node.set(node);
        self.report_battery();
        self.changed.notify_one();
    }

    pub fn node(&self) -> Option<&Node> {
        self.node.get()
    }

    pub fn theme(&self) -> Theme {
        self.settings.lock().unwrap().theme
    }

    pub fn choices(&self) -> Choices {
        self.settings.lock().unwrap().choices.clone()
    }

    pub fn name_of(&self, id: DeviceId) -> String {
        let peers = self.node.get().map(Node::peers).unwrap_or_default();
        let peer = peers.into_iter().find(|status| status.peer.id == id);
        peer.map(|status| status.peer.name).unwrap_or_default()
    }

    /// All that are there, or `only` this one if it is.
    pub fn online_phones(&self, only: Option<DeviceId>) -> Vec<DeviceId> {
        let peers = self.node.get().map(Node::peers).unwrap_or_default();
        let phones = peers.into_iter().filter(|status| {
            status.online
                && status.peer.kind == DeviceKind::Phone
                && only.is_none_or(|only| only == status.peer.id)
        });
        phones.map(|status| status.peer.id).collect()
    }

    pub fn report_battery(&self) {
        if let (Some(node), Some(battery)) = (self.node.get(), system::battery()) {
            node.set_battery(battery);
        }
    }

    /// Sends the newest state to the windows, many changes at once if they come quickly.
    pub async fn publish(self: Arc<Self>) {
        loop {
            self.changed.notified().await;
            if windows::any_open(&self.handle) {
                let _ = self.handle.emit("state", self.snapshot());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// With two computers, notifications pop up only on the one that is used.
    pub async fn watch_use(self: Arc<Self>) {
        loop {
            if let Some(node) = self.node() {
                node.set_in_use(system::untouched() < STILL_THERE);
            }
            tokio::time::sleep(LOOK_FOR_USE).await;
        }
    }

    fn is_person_elsewhere(&self) -> bool {
        system::untouched() >= STILL_THERE && self.node().is_some_and(|node| node.is_other_in_use())
    }

    pub async fn keep_history(self: Arc<Self>) {
        loop {
            self.history_changed.notified().await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            self.save_history();
        }
    }

    pub fn save_history(&self) {
        let items = self.items.lock().unwrap().all();
        self.store.save_items(&items);
    }

    fn items_changed(&self) {
        self.changed.notify_one();
        self.history_changed.notify_one();
    }

    pub fn notice(&self, word: &str) {
        let _ = self.handle.emit("notice", word);
    }

    fn snapshot(&self) -> Snapshot {
        let settings = self.settings.lock().unwrap().clone();
        let ringing = self.ringing.lock().unwrap();
        let wanting = self.controls.wanting.lock().unwrap();
        let listeners = self.listeners.lock().unwrap();
        let peers = self.node.get().map(Node::peers).unwrap_or_default();
        Snapshot {
            ready: self.node.get().is_some(),
            name: settings.name,
            version: VERSION,
            theme: settings.theme,
            language: settings.language,
            downloads: settings.downloads,
            shared: named(&settings.shared),
            call: self.shown_call(),
            focus_until: *self.focus_until.lock().unwrap(),
            sought_by: self
                .sought_by
                .lock()
                .unwrap()
                .map(|(id, _)| self.name_of(id)),
            autostart: system::starts_with_windows(),
            explorer: system::is_in_explorer(),
            choices: settings.choices,
            devices: peers
                .into_iter()
                .map(|status| Device {
                    controls: settings.controllers.contains(&status.peer.id.to_string()),
                    wants_control: wanting.contains(&status.peer.id),
                    listens: listeners.contains(&status.peer.id),
                    ringing: ringing
                        .get(&status.peer.id)
                        .is_some_and(|at| at.elapsed() < RING),
                    id: status.peer.id.to_string(),
                    name: status.peer.name,
                    phone: status.peer.kind == DeviceKind::Phone,
                    online: status.online,
                    route: status.route.as_ref().map(route_word),
                    battery: status.battery.map(|b| b.percent),
                    charging: status.battery.is_some_and(|b| b.charging),
                    hot: status.battery.is_some_and(|b| b.hot),
                })
                .collect(),
            items: self.items.lock().unwrap().all(),
            pairing: self.pairing.lock().unwrap().clone(),
        }
    }

    // ---- What the core reports ----

    pub fn on_event(self: &Arc<Self>, event: Event) {
        // Too many, and too private.
        if let Event::Input { id, action } = event {
            return self.controls.hands.act(id, action);
        }
        if event != Event::ShelfChanged {
            tracing::info!("{}", describe(&event));
        }
        match event {
            Event::PairingAsked { id, name, code, .. } => {
                if let Some(pairing) = &mut *self.pairing.lock().unwrap() {
                    pairing.asked = Some(Asked {
                        id: id.to_string(),
                        name,
                        code,
                    });
                }
                windows::show_main(self);
            }
            Event::PairingFailed { why, .. } => {
                self.pairing.lock().unwrap().take();
                self.notice(match why {
                    PairingFailure::Declined => "pair-declined",
                    PairingFailure::BadCode => "pair-bad-code",
                    PairingFailure::NoAnswer | PairingFailure::Unreachable => "pair-failed",
                });
            }
            Event::PeerSaved(_) => {
                if self.node.get().is_some_and(|node| {
                    let paired = self.pairing.lock().unwrap();
                    let asked = paired.as_ref().and_then(|p| p.asked.as_ref());
                    asked.is_some_and(|asked| {
                        node.peers()
                            .iter()
                            .any(|p| p.peer.id.to_string() == asked.id)
                    })
                }) {
                    self.pairing.lock().unwrap().take();
                }
                self.save_peers();
            }
            Event::PeerRemoved { id, by_peer } => {
                self.items.lock().unwrap().remove_device(&id.to_string());
                self.forget_controller(id);
                self.board.lock().unwrap().remove_device(id);
                self.playing.lock().unwrap().remove(&id);
                self.playing_changed();
                self.notices_changed();
                self.save_peers();
                self.items_changed();
                if by_peer {
                    self.notice("removed-by-phone");
                }
            }
            Event::Offline { id, .. } => {
                // Of several outages in a row the first one counts.
                let mut away = self.away.lock().unwrap();
                away.entry(id).or_default().get_or_insert_with(lost_since);
                drop(away);
                self.ringing.lock().unwrap().remove(&id);
                self.playing.lock().unwrap().remove(&id);
                self.playing_changed();
                self.call_lost(id);
                self.forget_notices_later(id);
            }
            Event::Online { id, .. } => {
                // An app that ended without a word is back before anybody noticed.
                let mut away = self.away.lock().unwrap();
                away.entry(id)
                    .and_modify(|since| _ = since.get_or_insert_with(lost_since))
                    .or_default();
                drop(away);
                self.came_or_went(id);
                self.covers.lock().unwrap().remove(&id);
                self.share_media(Some(id));
                self.share_board(Some(id));
                if self.in_focus() {
                    let app = self.clone();
                    async_runtime::spawn(async move { app.tell_focus(None, Some(id)).await });
                }
            }
            Event::Media { id, media } => self.on_media(id, media),
            Event::MediaCommand {
                player,
                action,
                value,
                ..
            } => {
                if self.choices().share_media {
                    self.ask_media(Wish::Do {
                        player,
                        action,
                        value,
                    });
                }
            }
            Event::Call { id, call } => self.on_call(id, call),
            Event::Listening { id, on } => self.on_listening(id, on),
            Event::ShelfSaved(items) => self.store.save_shelf(&items),
            Event::ShelfChanged => self.shelf_changed.notify_one(),
            Event::Focus { id, seconds } => self.focus(Some(id), seconds.into()),
            Event::Battery { id, battery } => self.on_battery(id, battery),
            Event::Ring { id, on: false } => {
                self.ringing.lock().unwrap().remove(&id);
                self.on_found_me(id, false);
            }
            Event::Ring { id, on: true } => self.on_found_me(id, true),
            Event::Lock { .. } => finding::lock(),
            Event::Watch { id, on } => return self.on_watch(id, on),
            Event::Link { id, url } => {
                system::open(url.as_ref());
                self.add_item(id, true, Content::Link { url });
            }
            Event::Clipboard { id, text, auto } => {
                match clipboard::write_text(&text, true) {
                    Ok(()) if auto => {}
                    Ok(()) if self.is_undisturbed() => {}
                    Ok(()) => system::toast(TEXT.copied, &first_line(&text), true, || {}),
                    Err(err) => tracing::warn!("clipboard not set: {err:#}"),
                }
                self.keep_text(&self.name_of(id), &text);
                if !auto {
                    self.add_item(id, true, Content::Text { text });
                }
            }
            Event::Transfer(transfer) => self.on_transfer(&transfer),
            Event::Notice { id, notice } => self.on_notice(id, notice),
            Event::Notices { id, all } => {
                let (gone, fresh) = self.board.lock().unwrap().replace(id, all);
                gone.iter().for_each(|id| self.forget_toast(id));
                self.notices_changed();
                // What came while the phone was away. Older ones have been seen by now.
                let since = self
                    .away
                    .lock()
                    .unwrap()
                    .get_mut(&id)
                    .and_then(Option::take);
                if let Some(since) = since {
                    let missed: Vec<_> = fresh.into_iter().filter(|n| n.time >= since).collect();
                    let first = missed.len().saturating_sub(MOST_MISSED);
                    for notice in missed.into_iter().skip(first) {
                        self.announce(id, notice);
                    }
                }
            }
            Event::NoticeGone { id, key, .. } => {
                let id = id_of(id, &key);
                self.board.lock().unwrap().close(&id);
                self.forget_toast(&id);
                self.notices_changed();
            }
            Event::NoticeReplyFailed { id, key, .. } => {
                let id = id_of(id, &key);
                let text = self.board.lock().unwrap().not_answered(&id);
                system::toast(TEXT.not_replied, &text.unwrap_or_default(), false, || {});
                self.notices_changed();
            }
            Event::ControlWanted { id } => self.on_control_wanted(id),
            Event::ControlStarted { id } => self.on_control_started(id),
            Event::ControlEnded { id } => self.on_control_ended(id),
            Event::Pressed { id, pressed } => self.on_pressed(id, pressed),
            Event::Stop { id, run } => self.stop_run(Some(id), run),
            // Handled above.
            Event::Input { .. } => {}
            // Only computers send these.
            Event::Board { .. }
            | Event::ShowPage { .. }
            | Event::Output { .. }
            | Event::Slides { .. }
            | Event::AnswerCall { .. }
            | Event::Health { .. } => {}
            // Only phones have notifications to answer.
            Event::DismissNotice { .. } | Event::NoticeReply { .. } => {}
            Event::RouteChanged { .. } => {}
        }
        self.changed.notify_one();
    }

    fn on_notice(self: &Arc<Self>, device: DeviceId, notice: Notice) {
        let fresh = self.board.lock().unwrap().put(device, notice.clone());
        self.notices_changed();
        if fresh {
            self.announce(device, notice);
        } else {
            tracing::info!("only in the list: nothing new in it");
        }
    }

    /// Shows it on the screen, unless something speaks against that.
    fn announce(self: &Arc<Self>, device: DeviceId, notice: Notice) {
        let id = id_of(device, &notice.key);
        if windows::is_reading(&self.handle, &id, self) {
            return;
        }
        let choices = self.choices();
        let reason = if notice.quiet {
            Some("silent on the phone")
        } else if self.is_undisturbed() {
            Some("focus or full screen")
        } else if self.is_person_elsewhere() {
            Some("the person is at another device")
        } else if quiet::covers(&choices.mutes, &notice) {
            Some("muted")
        } else if choices.night.covers(system::minute_of_day()) {
            Some("night")
        } else {
            None
        };
        if let Some(reason) = reason {
            tracing::info!("only in the list: {reason}");
            return;
        }
        let picture = is_png(&notice.picture)
            .then(|| self.store.save_picture(&id, &notice.picture))
            .flatten();
        let last = notice.lines.last();
        let (title, body) = match last {
            // In a group it matters who wrote.
            Some(line) if line.who != notice.title => {
                (notice.title, format!("{}: {}", line.who, line.text))
            }
            Some(line) => (notice.title, line.text.clone()),
            None => (notice.title, notice.text),
        };
        let toast = Toast {
            title: &title,
            body: &body,
            from: &notice.app_name,
            picture: picture.as_deref(),
            can_reply: notice.can_reply,
            mutes: &mutes_for(&notice.app_name, !notice.lines.is_empty()),
            id: &id,
            silent: false,
            ..Default::default()
        };
        let app = self.clone();
        let clicked_id = id.clone();
        system::show_toast(&toast, move |clicked| {
            let (app, id) = (app.clone(), clicked_id.clone());
            match clicked {
                Clicked::Open | Clicked::Answer(_) => app.show_notice(id),
                Clicked::Mute(kind, how_long) => drop(app.mute(&id, kind, how_long)),
                Clicked::Reply(text) => {
                    async_runtime::spawn(async move {
                        if app.reply(&id, text.clone()).await.is_err() {
                            system::toast(TEXT.not_replied, &text, false, || {});
                        }
                    });
                }
            }
        });
    }

    fn show_notice(self: &Arc<Self>, id: String) {
        *self.clicked.lock().unwrap() = Some(id);
        windows::show_main(self);
        self.notices_changed();
    }

    fn forget_toast(&self, id: &str) {
        system::remove_toast(id);
        self.store.remove_picture(id);
    }

    fn came_or_went(&self, id: DeviceId) -> u64 {
        let mut comings = self.comings.lock().unwrap();
        let count = comings.entry(id).or_default();
        *count += 1;
        *count
    }

    /// Unless the phone is back by then.
    fn forget_notices_later(self: &Arc<Self>, id: DeviceId) {
        let (app, before) = (self.clone(), self.came_or_went(id));
        async_runtime::spawn(async move {
            tokio::time::sleep(KEEP_NOTICES).await;
            if app.comings.lock().unwrap().get(&id) != Some(&before) {
                return;
            }
            let gone = app.board.lock().unwrap().remove_device(id);
            tracing::info!("{} notifications of a phone that left", gone.len());
            gone.iter().for_each(|id| app.forget_toast(id));
            app.notices_changed();
        });
    }

    fn notices_changed(&self) {
        if windows::any_open(&self.handle) {
            let _ = self.handle.emit("notices", self.shown_notices());
        }
    }

    fn shown_notices(&self) -> ShownNotices {
        ShownNotices {
            all: self.board.lock().unwrap().all(&self.choices().mutes),
            clicked: self.clicked.lock().unwrap().clone(),
        }
    }

    /// The window was closed.
    pub fn nobody_reads(&self) {
        self.board.lock().unwrap().open(None);
    }

    pub fn has_open(&self, id: &str) -> bool {
        self.board.lock().unwrap().is_open(id)
    }

    async fn reply(&self, id: &str, text: String) -> Answer {
        let node = self.node.get().ok_or("not-ready")?;
        let found = self.board.lock().unwrap().find(id);
        let (device, key, _) = found.ok_or("notice-gone")?;
        let message = Message::NoticeReply {
            key,
            text: text.clone(),
        };
        node.send(device, message).await.map_err(|err| word(&err))?;
        self.board.lock().unwrap().answered(id, text, now());
        self.forget_toast(id);
        self.notices_changed();
        Ok("ok")
    }

    /// Quiet about this person or app for `how_long`: "hour", "today" or "always".
    fn mute(&self, id: &str, kind: Kind, how_long: &str) -> Answer {
        let notice = self.board.lock().unwrap().get(id).ok_or("notice-gone")?;
        const MINUTE: u64 = 60_000;
        let until = match how_long {
            "hour" => Some(now() + 60 * MINUTE),
            "today" => Some(now() + u64::from(1440 - system::minute_of_day()) * MINUTE),
            _ => None,
        };
        let name = match kind {
            Kind::App => notice.app_name,
            _ => notice.title,
        };
        let mute = Mute {
            kind,
            app: notice.app,
            name,
            until,
        };
        self.change(|settings| quiet::add(&mut settings.choices.mutes, mute));
        self.notices_changed();
        Ok("muted")
    }

    fn on_battery(&self, id: DeviceId, battery: Battery) {
        let before = self.batteries.lock().unwrap().insert(id, battery);
        let choices = self.choices();
        let body = match battery_alert(before, battery) {
            _ if !choices.battery_alerts => return,
            Some(BatteryAlert::High) if !choices.battery_high => return,
            Some(BatteryAlert::Low) => TEXT.battery_low,
            Some(BatteryAlert::High) => TEXT.battery_high,
            Some(BatteryAlert::Full) => TEXT.battery_full,
            Some(BatteryAlert::Hot) => TEXT.battery_hot,
            None => return,
        };
        if self.is_undisturbed() {
            return;
        }
        let title = (TEXT.battery)(&self.name_of(id), battery.percent);
        system::toast(&title, body, false, || {});
    }

    fn on_transfer(self: &Arc<Self>, transfer: &Transfer) {
        if transfer.clipboard {
            return self.on_picture(transfer);
        }
        self.items.lock().unwrap().update(transfer);
        if let TransferState::Finished { path: Some(path) } = &transfer.state {
            system::mark_if_runnable(path);
            if !self.is_undisturbed() {
                let path = path.clone();
                system::toast(TEXT.file_arrived, &transfer.name, false, move || {
                    system::reveal(&path);
                });
            }
        }
        if !transfer.incoming && matches!(transfer.state, TransferState::Finished { .. }) {
            // It may be in the folder that is open.
            let _ = self.handle.emit("sent", ());
        }
        if FileState::from(&transfer.state).is_over() {
            self.history_changed.notify_one();
        }
    }

    fn save_peers(&self) {
        if let Some(node) = self.node.get() {
            let peers: Vec<_> = node.peers().into_iter().map(|status| status.peer).collect();
            self.store.save_peers(&peers);
        }
    }

    fn add_item(&self, device: DeviceId, incoming: bool, content: Content) {
        let mut items = self.items.lock().unwrap();
        items.add(device.to_string(), incoming, content);
        drop(items);
        self.items_changed();
    }

    // ---- Sending ----

    /// The device the person looks at, or the only one there is.
    pub fn target(&self) -> Option<DeviceId> {
        let peers = self.node.get()?.peers();
        let selected = *self.selected.lock().unwrap();
        let known = |id: &DeviceId| peers.iter().any(|status| status.peer.id == *id);
        let online = peers.iter().find(|status| status.online);
        selected
            .filter(known)
            .or_else(|| online.or(peers.first()).map(|status| status.peer.id))
    }

    pub fn send_to_target(&self, paths: Vec<PathBuf>) {
        if let Some(device) = self.target() {
            self.send_files(device, paths);
        }
    }

    pub fn send_files(&self, device: DeviceId, paths: Vec<PathBuf>) {
        self.send_files_into(device, paths, "");
    }

    /// `folder` is one on the phone, or empty for its downloads.
    pub fn send_files_into(&self, device: DeviceId, paths: Vec<PathBuf>, folder: &str) {
        let Some(node) = self.node.get() else { return };
        for path in paths {
            match open_source(&path) {
                Ok(source) => {
                    if let Ok(id) = node.send_file_into(device, source, folder.to_owned()) {
                        self.items.lock().unwrap().set_path(&id.to_string(), path);
                    }
                }
                Err(word) => self.notice(word),
            }
        }
        self.items_changed();
    }

    async fn send_text(&self, device: DeviceId, text: String) -> Answer {
        let node = self.node.get().ok_or("not-ready")?;
        // A lone web address opens on the phone, anything else lands in its clipboard.
        let trimmed = text.trim();
        let is_link = !trimmed.contains(char::is_whitespace)
            && (trimmed.starts_with("https://") || trimmed.starts_with("http://"));
        let (message, content) = if is_link {
            let url = trimmed.to_owned();
            (Message::Link(url.clone()), Content::Link { url })
        } else {
            let message = Message::Clipboard {
                text: text.clone(),
                auto: false,
            };
            (message, Content::Text { text })
        };
        let sent = node.send(device, message).await.map_err(|err| word(&err))?;
        self.add_item(device, false, content);
        Ok(match sent {
            Sent::Delivered => "sent",
            Sent::Queued => "queued",
        })
    }
}

pub fn open_source(path: &Path) -> Result<FileSource, &'static str> {
    let file = File::open(path);
    if path.is_dir() {
        return Err("no-folders");
    }
    let file = file.map_err(|_| "cannot-read")?;
    let info = file.metadata().map_err(|_| "cannot-read")?;
    let modified = info.modified().ok();
    let modified = modified.and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok());
    Ok(FileSource {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        size: info.len(),
        clipboard: false,
        modified: modified.map_or(0, |time| time.as_millis() as u64),
        file,
    })
}

pub fn word(err: &airtwine_core::Error) -> &'static str {
    use airtwine_core::Error;
    match err {
        Error::Offline => "offline",
        Error::TooLong => "too-long",
        Error::BadLink => "bad-link",
        Error::Refused(Refusal::Unsupported) => "phone-too-old",
        Error::NotPaired | Error::Refused(_) | Error::Failed(_) => "failed",
    }
}

fn route_word(route: &Route) -> &'static str {
    match route.kind {
        RouteKind::Local => "local",
        RouteKind::Direct => "direct",
        RouteKind::Relay => "relay",
    }
}

fn first_line(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default();
    line.chars().take(120).collect()
}

/// For the log. Never what was sent, only that something was.
fn describe(event: &Event) -> String {
    match event {
        Event::Link { .. } => "link".to_owned(),
        Event::Clipboard { text, auto, .. } => format!("text, {} bytes, auto {auto}", text.len()),
        Event::Media { media, .. } => format!("{} players", media.players.len()),
        Event::MediaCommand { action, .. } => format!("media {action:?}"),
        Event::Call { call, .. } => format!("call {}, rings {}", call.on, call.ringing),
        Event::PairingAsked { id, .. } => format!("pairing asked by {}", id.fmt_short()),
        Event::PeerSaved(peer) => format!("saved {}", peer.id.fmt_short()),
        Event::Online { id, outage } => format!("online {}, away {outage:?}", id.fmt_short()),
        Event::Offline { id, reason } => format!("offline {}: {reason}", id.fmt_short()),
        Event::RouteChanged { route, .. } => format!("route {:?}, {:?}", route.kind, route.rtt),
        Event::Battery { battery, .. } => format!("battery {}%", battery.percent),
        Event::Transfer(t) => format!(
            "file {}, {} of {}, {:?}",
            t.id,
            t.done,
            t.size,
            Short(&t.state)
        ),
        Event::PairingFailed { why, .. } => format!("pairing failed: {why:?}"),
        Event::PeerRemoved { by_peer, .. } => format!("removed, by the phone: {by_peer}"),
        Event::Ring { on, .. } => format!("ring {on}"),
        Event::Notice { notice, .. } => format!("notification from {}", notice.app),
        Event::Notices { all, .. } => format!("{} notifications", all.len()),
        Event::NoticeGone { .. } => "notification gone".to_owned(),
        Event::NoticeReplyFailed { .. } => "reply not taken".to_owned(),
        Event::DismissNotice { .. }
        | Event::NoticeReply { .. }
        | Event::Board { .. }
        | Event::ShowPage { .. }
        | Event::Output { .. }
        | Event::Slides { .. }
        | Event::AnswerCall { .. }
        | Event::Health { .. } => "for a phone".to_owned(),
        Event::Watch { on, .. } => format!("looks at the health: {on}"),
        Event::Listening { on, .. } => format!("hears the computer: {on}"),
        Event::ShelfSaved(items) => format!("box of {} bytes", items.len()),
        Event::ShelfChanged => "box changed".to_owned(),
        Event::Focus { seconds, .. } => format!("focus for {seconds} s"),
        Event::Lock { id } => format!("locked by {}", id.fmt_short()),
        Event::ControlWanted { id } => format!("{} wants control", id.fmt_short()),
        Event::ControlStarted { id } => format!("{} controls", id.fmt_short()),
        Event::ControlEnded { id } => format!("{} controls no more", id.fmt_short()),
        Event::Input { .. } => "input".to_owned(),
        Event::Pressed { pressed, .. } => format!("button {}", pressed.tile),
        Event::Stop { .. } => "stop a command".to_owned(),
    }
}

struct Short<'a>(&'a TransferState);

impl std::fmt::Debug for Short<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            TransferState::Finished { .. } => f.write_str("finished"),
            other => write!(f, "{other:?}"),
        }
    }
}

fn draw(ticket: &str) -> Qr {
    // The code is short, so there is room for the level that survives a dirty screen.
    let code = QrCode::with_error_correction_level(ticket, EcLevel::M).expect("short enough");
    let size = code.width();
    let mut path = String::new();
    for (at, color) in code.to_colors().into_iter().enumerate() {
        if color == Color::Dark {
            path.push_str(&format!("M{} {}h1v1h-1z", at % size, at / size));
        }
    }
    Qr { size, path }
}

// ---- Commands ----

pub type Shared<'a> = State<'a, Arc<App>>;

pub fn device(id: &str) -> Result<DeviceId, &'static str> {
    id.parse().map_err(|_| "failed")
}

#[tauri::command]
pub fn state(app: Shared<'_>) -> Snapshot {
    app.snapshot()
}

#[tauri::command]
pub fn select(app: Shared<'_>, id: &str) {
    *app.selected.lock().unwrap() = id.parse().ok();
}

/// What stands behind the three dots. The title of anything but a conversation is different every time,
/// so only the whole app can be quiet there.
fn mutes_for(app: &str, is_talk: bool) -> Vec<(Kind, &'static str, String)> {
    let named = |text: &str| text.replace("{}", app);
    if is_talk {
        vec![
            (Kind::Person, "hour", TEXT.mute_talk_hour.to_owned()),
            (Kind::Person, "always", TEXT.mute_talk.to_owned()),
            (Kind::App, "always", named(TEXT.mute_app)),
        ]
    } else {
        vec![
            (Kind::App, "hour", named(TEXT.mute_app_hour)),
            (Kind::App, "always", named(TEXT.mute_app)),
        ]
    }
}

/// It takes a while to notice that a phone is gone.
fn lost_since() -> u64 {
    crate::items::now().saturating_sub(60_000)
}

#[tauri::command]
pub fn pair_start(app: Shared<'_>) -> Answer {
    let ticket: Ticket = app.node.get().ok_or("not-ready")?.invite();
    let code = ticket.encode();
    *app.pairing.lock().unwrap() = Some(Pairing {
        qr: draw(&code),
        code,
        until: now() + INVITATION.as_millis() as u64,
        asked: None,
    });
    app.changed.notify_one();
    Ok("ok")
}

#[tauri::command]
pub fn pair_stop(app: Shared<'_>) {
    if let Some(node) = app.node.get() {
        node.stop_inviting();
    }
    app.pairing.lock().unwrap().take();
    app.changed.notify_one();
}

#[tauri::command]
pub fn pair_answer(app: Shared<'_>, id: &str, yes: bool) -> Answer {
    let node = app.node.get().ok_or("not-ready")?;
    node.answer_pairing(device(id)?, yes);
    Ok("ok")
}

#[tauri::command]
pub async fn send_text(app: Shared<'_>, id: String, text: String) -> Answer {
    app.send_text(device(&id)?, text).await
}

#[tauri::command]
pub async fn send_clipboard(app: Shared<'_>, id: String) -> Answer {
    let copied = async_runtime::spawn_blocking(clipboard::read);
    match copied.await {
        Ok(Ok(Copied::Text(text))) => app.send_text(device(&id)?, text).await,
        Ok(Ok(Copied::Picture(png))) => app.send_picture(device(&id)?, &png),
        Ok(Ok(Copied::Private)) => Err("clipboard-private"),
        Ok(Ok(Copied::Arrived)) => Err("clipboard-arrived"),
        Ok(Ok(Copied::Nothing)) => Err("clipboard-empty"),
        _ => Err("failed"),
    }
}

#[tauri::command]
pub async fn pick_files(
    app: Shared<'_>,
    window: tauri::WebviewWindow,
    id: String,
) -> Result<(), &'static str> {
    let device = device(&id)?;
    let picker = rfd::AsyncFileDialog::new().set_parent(&window);
    if let Some(files) = picker.pick_files().await {
        let paths = files.iter().map(|file| file.path().to_owned()).collect();
        app.send_files(device, paths);
    }
    Ok(())
}

#[tauri::command]
pub async fn ring(app: Shared<'_>, id: String, on: bool) -> Answer {
    let node = app.node.get().ok_or("not-ready")?;
    let device = device(&id)?;
    let sent = node.send(device, Message::Ring(on)).await;
    let mut ringing = app.ringing.lock().unwrap();
    if on && sent.is_ok() {
        ringing.insert(device, Instant::now());
        // The phone stops by itself after the same time.
        let app = app.inner().clone();
        async_runtime::spawn(async move {
            tokio::time::sleep(RING + Duration::from_secs(1)).await;
            app.changed.notify_one();
        });
    } else {
        ringing.remove(&device);
    }
    drop(ringing);
    app.changed.notify_one();
    sent.map(|_| "ok").map_err(|err| word(&err))
}

#[tauri::command]
pub async fn forget(app: Shared<'_>, id: String) -> Answer {
    let node = app.node.get().ok_or("not-ready")?;
    let gone = node.forget(device(&id)?).await;
    gone.map(|()| "ok").map_err(|err| word(&err))
}

#[tauri::command]
pub fn cancel(app: Shared<'_>, item: &str) {
    if let (Some(node), Ok(id)) = (app.node.get(), item.parse()) {
        node.cancel_transfer(id);
    }
}

#[tauri::command]
pub fn allow_relay(app: Shared<'_>, item: &str) {
    if let (Some(node), Ok(id)) = (app.node.get(), item.parse()) {
        node.allow_relay(id);
    }
}

#[tauri::command]
pub fn open_item(app: Shared<'_>, item: &str, folder: bool) -> Answer {
    let content = app
        .items
        .lock()
        .unwrap()
        .get(item)
        .map(|item| item.content.clone());
    match content {
        Some(Content::Link { url }) => system::open(url.as_ref()),
        Some(Content::File {
            path: Some(path), ..
        }) => {
            if !path.exists() {
                return Err("file-gone");
            }
            if folder {
                system::reveal(&path);
            } else {
                system::open(path.as_os_str());
            }
        }
        _ => return Err("failed"),
    }
    Ok("ok")
}

#[tauri::command]
pub async fn copy_item(app: Shared<'_>, item: String) -> Answer {
    let content = app
        .items
        .lock()
        .unwrap()
        .get(&item)
        .map(|item| item.content.clone());
    let (Some(Content::Text { text }) | Some(Content::Link { url: text })) = content else {
        return Err("failed");
    };
    let copied = async_runtime::spawn_blocking(move || clipboard::write_text(&text, false));
    let copied = copied.await;
    match copied {
        Ok(Ok(())) => Ok("copied"),
        _ => Err("failed"),
    }
}

#[tauri::command]
pub fn remove_item(app: Shared<'_>, item: &str) {
    app.items.lock().unwrap().remove(item);
    app.items_changed();
}

#[tauri::command]
pub fn notices(app: Shared<'_>) -> ShownNotices {
    app.shown_notices()
}

/// Opens the big window on it.
#[tauri::command]
pub fn show_notice(app: Shared<'_>, id: String) {
    app.show_notice(id);
}

/// The one that is on the screen, or none.
#[tauri::command]
pub fn open_notice(app: Shared<'_>, id: Option<String>) {
    app.clicked.lock().unwrap().take();
    if let Some(id) = &id {
        app.forget_toast(id);
    }
    app.board.lock().unwrap().open(id);
    app.notices_changed();
}

#[tauri::command]
pub async fn dismiss_notice(app: Shared<'_>, id: String) -> Answer {
    let node = app.node.get().ok_or("not-ready")?;
    let found = app.board.lock().unwrap().find(&id);
    if let Some((device, key, time)) = found {
        let message = Message::DismissNotice { key, time };
        node.send(device, message).await.map_err(|err| word(&err))?;
    }
    {
        let mut board = app.board.lock().unwrap();
        board.open(None);
        board.remove(&id);
    }
    app.forget_toast(&id);
    app.notices_changed();
    Ok("ok")
}

/// Deletes what is no longer on the phone.
#[tauri::command]
pub fn tidy_notices(app: Shared<'_>) -> Answer {
    app.board.lock().unwrap().tidy();
    app.notices_changed();
    Ok("ok")
}

#[tauri::command]
pub async fn reply_notice(app: Shared<'_>, id: String, text: String) -> Answer {
    app.reply(&id, text).await
}

#[tauri::command]
pub fn mute(app: Shared<'_>, id: &str, kind: Kind, how_long: &str) -> Answer {
    app.mute(id, kind, how_long)
}

#[tauri::command]
pub fn unmute(app: Shared<'_>, id: &str) -> Answer {
    let notice = app.board.lock().unwrap().get(id).ok_or("notice-gone")?;
    app.change(|settings| quiet::lift(&mut settings.choices.mutes, &notice));
    app.notices_changed();
    Ok("ok")
}

/// From the list in the settings.
#[tauri::command]
pub fn remove_mute(app: Shared<'_>, mute: Mute) {
    app.change(|settings| quiet::remove(&mut settings.choices.mutes, &mute));
    app.notices_changed();
}

#[tauri::command]
pub fn mute_word(app: Shared<'_>, word: &str) {
    let word = word.trim();
    if word.is_empty() {
        return;
    }
    let mute = Mute {
        kind: Kind::Word,
        app: String::new(),
        name: word.chars().take(60).collect(),
        until: None,
    };
    app.change(|settings| quiet::add(&mut settings.choices.mutes, mute));
    app.notices_changed();
}

/// One of the switches in [`Choices`], by its name there.
#[tauri::command]
pub fn choose(app: Shared<'_>, name: &str, value: serde_json::Value) -> Answer {
    let mut all = serde_json::to_value(app.choices()).map_err(|_| "failed")?;
    *all.get_mut(name).ok_or("failed")? = value;
    let new: Choices = serde_json::from_value(all).map_err(|_| "failed")?;
    app.change(|settings| settings.choices = new.clone());
    match name {
        "history_keys" | "history" => app.watch_keys(),
        "share_media" => app.share_media(None),
        _ => {}
    }
    Ok("ok")
}

#[tauri::command]
pub fn set_explorer(app: Shared<'_>, on: bool) -> Answer {
    let done = system::set_in_explorer(on);
    app.changed.notify_one();
    done.map(|()| "ok").map_err(|err| {
        tracing::warn!("explorer menu: {err:#}");
        "failed"
    })
}

#[tauri::command]
pub fn rename(app: Shared<'_>, name: &str) {
    let name = name.trim();
    if !name.is_empty() {
        app.change(|settings| settings.name = name.to_owned());
        if let Some(node) = app.node.get() {
            node.set_name(name);
        }
    }
}

#[tauri::command]
pub fn set_theme(app: Shared<'_>, theme: Theme) {
    app.change(|settings| settings.theme = theme);
}

#[tauri::command]
pub fn set_autostart(app: Shared<'_>, on: bool) -> Answer {
    let done = system::set_starts_with_windows(on);
    app.changed.notify_one();
    done.map(|()| "ok").map_err(|err| {
        tracing::warn!("autostart: {err:#}");
        "failed"
    })
}

#[tauri::command]
pub async fn pick_downloads(
    app: Shared<'_>,
    window: tauri::WebviewWindow,
) -> Result<(), &'static str> {
    let now = app.settings.lock().unwrap().downloads.clone();
    let picker = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_directory(now);
    if let Some(folder) = picker.pick_folder().await {
        let folder = folder.path().to_owned();
        app.change(|settings| settings.downloads.clone_from(&folder));
        if let Some(node) = app.node.get() {
            node.set_downloads(folder);
        }
    }
    Ok(())
}

/// Lets the phones look into one more folder.
#[tauri::command]
pub async fn add_shared(app: Shared<'_>, window: tauri::WebviewWindow) -> Result<(), &'static str> {
    let picker = rfd::AsyncFileDialog::new().set_parent(&window);
    if let Some(folder) = picker.pick_folder().await {
        let folder = folder.path().to_owned();
        app.change(|settings| {
            if !settings.shared.contains(&folder) {
                settings.shared.push(folder);
            }
        });
        app.share_folders();
    }
    Ok(())
}

#[tauri::command]
pub fn remove_shared(app: Shared<'_>, folder: PathBuf) {
    app.change(|settings| settings.shared.retain(|one| *one != folder));
    app.share_folders();
}

/// What a phone calls the folders. Two with the same name get a number.
fn named(folders: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut all: Vec<(String, PathBuf)> = Vec::new();
    for folder in folders {
        let name = match folder.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            // A whole drive, such as `D:\`.
            None => folder.to_string_lossy().replace(['\\', '/'], ""),
        };
        let taken = |name: &str| all.iter().any(|one| one.0 == name);
        let mut names = (2..).map(|n| format!("{name} ({n})"));
        let name = if taken(&name) {
            names.find(|name| !taken(name)).unwrap_or(name)
        } else {
            name.clone()
        };
        all.push((name, folder.clone()));
    }
    all
}

impl App {
    pub fn share_folders(&self) {
        let folders = named(&self.settings.lock().unwrap().shared);
        let folders = folders.into_iter();
        if let Some(node) = self.node() {
            node.share_folders(
                folders
                    .map(|(name, path)| SharedFolder {
                        name,
                        path,
                        trash: None,
                    })
                    .collect(),
            );
        }
    }

    pub fn change(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.settings.lock().unwrap();
        change(&mut settings);
        self.store.save_settings(&settings);
        drop(settings);
        self.changed.notify_one();
    }
}
