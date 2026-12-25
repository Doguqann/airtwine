//! A box that all paired devices have in common: notes, links and files.
//!
//! Every device has the whole list. A change goes to everyone who is connected, and two devices
//! that meet again exchange their lists. Whatever was changed last counts, and what was deleted
//! stays deleted. Small files are copied to everyone, large ones only when somebody wants them.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use iroh::EndpointId;
use prost::Message;

use crate::{
    carrier::RouteKind,
    files::{FileSource, Files, PART_PREFIX, publish},
    names,
    node::{Error, Event, Inner, PeerState, Session, message, request},
    proto::{Answer, Body, Refusal, Reply, ShelfId, ShelfItem, ShelfItems},
};

/// Up to here a file is copied to every device by itself.
pub const SHELF_COPIES: u64 = 20 * 1024 * 1024;
/// The same when it may cost somebody's mobile data.
const COPIES_FAR: u64 = 1024 * 1024;
const MAX_NOTE: usize = 16 * 1024;
const MAX_NAME: usize = 1024;
const MAX_ITEMS: usize = 500;
/// Including the deleted ones, and whatever another device makes up.
const MAX_KNOWN: usize = 4000;
/// What nobody pinned is gone after this. Unpinning starts it anew.
const KEEP: Duration = Duration::from_secs(30 * 86_400);
/// Longer, so that a device that was away hears about it.
const KEEP_GONE: Duration = Duration::from_secs(90 * 86_400);
/// A folder that is younger may belong to a file that is just being added.
const JUST_MADE: Duration = Duration::from_secs(3600);
/// Of items in one message.
const BATCH: usize = 256 * 1024;
const AGAIN: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfEntry {
    pub id: u64,
    pub content: ShelfContent,
    /// Milliseconds since 1970.
    pub time: u64,
    pub pinned: bool,
    /// The name of the device that it came from.
    pub from: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShelfContent {
    Note(String),
    File {
        name: String,
        size: u64,
        /// Not set as long as it is only on another device.
        path: Option<PathBuf>,
        /// How much of it is here while it is on its way.
        done: Option<u64>,
    },
}

#[derive(Default)]
struct State {
    items: HashMap<u64, ShelfItem>,
    /// Files on their way here, from whom, and how much of them has arrived.
    coming: HashMap<u64, (EndpointId, u64)>,
    /// Files on their way to someone.
    going: HashSet<(EndpointId, u64)>,
}

pub(crate) struct Shelf {
    folder: PathBuf,
    state: Mutex<State>,
    /// So that an older list is never stored after a newer one.
    storing: Mutex<()>,
}

impl Shelf {
    pub fn new(folder: PathBuf, saved: &[u8]) -> Self {
        let saved = ShelfItems::decode(saved).unwrap_or_default();
        let items: HashMap<_, _> = saved.items.into_iter().map(|one| (one.id, one)).collect();
        let shelf = Self {
            folder,
            state: Mutex::new(State {
                items,
                ..State::default()
            }),
            storing: Mutex::default(),
        };
        shelf.tidy();
        shelf
    }

    pub fn saved(&self) -> Vec<u8> {
        ShelfItems { items: self.all() }.encode_to_vec()
    }

    fn all(&self) -> Vec<ShelfItem> {
        self.state.lock().unwrap().items.values().cloned().collect()
    }

    pub fn folder_of(&self, id: u64) -> PathBuf {
        self.folder.join(format!("{id:016x}"))
    }

    fn path(&self, item: &ShelfItem) -> PathBuf {
        self.folder_of(item.id).join(names::safe(&item.name))
    }

    /// Where the file is, if all of it is here. While it arrives there is an empty one for a moment.
    fn here(&self, item: &ShelfItem) -> Option<PathBuf> {
        let path = self.path(item);
        let info = fs::metadata(&path).ok()?;
        (info.is_file() && info.len() == item.size).then_some(path)
    }

    /// Forgets what is too old, and deletes the files that belong to nothing any more.
    fn tidy(&self) {
        let now = now();
        let live: HashSet<_> = {
            let mut state = self.state.lock().unwrap();
            // The list may have been lost. That is no reason to lose the files too.
            if state.items.is_empty() {
                return;
            }
            state.items.retain(|_, item| !is_over(item, now));
            let live = state.items.values().filter(|item| !item.gone);
            live.map(|item| self.folder_of(item.id)).collect()
        };
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let made = entry.metadata().and_then(|info| info.modified());
            let age = made.ok().and_then(|made| made.elapsed().ok());
            if !live.contains(&entry.path()) && age.is_some_and(|age| age > JUST_MADE) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    /// Pinned ones first, then the newest.
    pub fn entries(&self) -> Vec<ShelfEntry> {
        let now = now();
        let state = self.state.lock().unwrap();
        let live = state.items.values();
        let live = live.filter(|item| !item.gone && !is_over(item, now));
        let mut all: Vec<_> = live
            .map(|item| ShelfEntry {
                id: item.id,
                content: if item.name.is_empty() {
                    ShelfContent::Note(item.text.clone())
                } else {
                    ShelfContent::File {
                        name: names::safe(&item.name),
                        size: item.size,
                        path: self.here(item),
                        done: state.coming.get(&item.id).map(|(_, done)| *done),
                    }
                },
                time: item.created,
                pinned: item.pinned,
                from: item.from.clone(),
            })
            .collect();
        all.sort_by_key(|one| std::cmp::Reverse((one.pinned, one.time, one.id)));
        all
    }

    fn add(&self, item: ShelfItem) -> Result<(), Refusal> {
        let mut state = self.state.lock().unwrap();
        if state.items.values().filter(|item| !item.gone).count() >= MAX_ITEMS {
            return Err(Refusal::NotSaved);
        }
        state.items.insert(item.id, item);
        Ok(())
    }

    /// Copies the file, so that it stays here when the original goes.
    fn add_file(&self, source: FileSource, from: String) -> Result<ShelfItem, Refusal> {
        let mut item = ShelfItem {
            name: names::safe(&source.name),
            ..fresh(from)
        };
        let folder = self.folder_of(item.id);
        let copied = (|| {
            fs::create_dir_all(&folder)?;
            let part = folder.join(".part");
            let size = io::copy(&mut &source.file, &mut File::create(&part)?)?;
            fs::rename(part, self.path(&item))?;
            protect(&self.path(&item));
            io::Result::Ok(size)
        })();
        let added = match copied {
            Ok(size) => {
                item.size = size;
                self.add(item.clone())
            }
            Err(err) => {
                tracing::warn!("cannot keep the file: {err}");
                Err(Refusal::NotSaved)
            }
        };
        if added.is_err() {
            let _ = fs::remove_dir_all(folder);
        }
        added.map(|()| item)
    }

    fn change(&self, id: u64, change: impl FnOnce(&mut ShelfItem)) -> Option<ShelfItem> {
        let mut state = self.state.lock().unwrap();
        let item = state.items.get_mut(&id).filter(|item| !item.gone)?;
        change(item);
        // Also right when the clock of the other device is ahead.
        item.changed = now().max(item.changed.saturating_add(1));
        let item = item.clone();
        drop(state);
        self.drop_file(&item);
        Some(item)
    }

    fn drop_file(&self, item: &ShelfItem) {
        if item.gone {
            let _ = fs::remove_dir_all(self.folder_of(item.id));
        }
    }

    /// Returns what was new here.
    fn merge(&self, theirs: Vec<ShelfItem>) -> Vec<ShelfItem> {
        let now = now();
        let mut news = Vec::new();
        let mut state = self.state.lock().unwrap();
        for item in theirs {
            let too_long = item.text.len() > MAX_NOTE
                || item.name.len() > MAX_NAME
                || item.from.len() > MAX_NAME;
            if too_long || item.id == 0 || is_over(&item, now) {
                continue;
            }
            let known = state.items.len();
            let item = match state.items.get_mut(&item.id) {
                Some(mine) => {
                    let newer = (item.changed, item.pinned) > (mine.changed, mine.pinned);
                    if mine.gone || !(item.gone || newer) {
                        continue;
                    }
                    mine.changed = item.changed.max(mine.changed);
                    mine.pinned = item.pinned;
                    if item.gone {
                        bury(mine);
                    }
                    mine.clone()
                }
                None if known >= MAX_KNOWN => continue,
                None => {
                    let mut item = item;
                    if item.gone {
                        bury(&mut item);
                    }
                    state.items.insert(item.id, item.clone());
                    item
                }
            };
            news.push(item);
        }
        drop(state);
        for item in &news {
            self.drop_file(item);
        }
        news
    }

    /// Files that are only on other devices.
    fn missing(&self, limit: u64) -> Vec<u64> {
        let state = self.state.lock().unwrap();
        let files = state.items.values().filter(|item| {
            !item.gone && !item.name.is_empty() && item.size <= limit && self.here(item).is_none()
        });
        files.map(|item| item.id).collect()
    }

    fn open(&self, id: u64) -> Result<FileSource, Refusal> {
        let item = {
            let state = self.state.lock().unwrap();
            let item = state.items.get(&id).filter(|item| !item.gone);
            item.cloned().ok_or(Refusal::NotFound)?
        };
        let path = self.here(&item).ok_or(Refusal::NotFound)?;
        let file = File::open(path).map_err(|_| Refusal::NotFound)?;
        Ok(FileSource {
            file,
            name: item.name,
            size: item.size,
            modified: item.created,
            clipboard: false,
        })
    }

    /// Puts a copy into `folder`, next to whatever has the same name there.
    fn save(&self, id: u64, folder: &Path) -> Result<PathBuf, Refusal> {
        let source = self.open(id)?;
        let part = folder.join(format!("{PART_PREFIX}{id:016x}.part"));
        let saved = fs::create_dir_all(folder)
            .and_then(|()| io::copy(&mut &source.file, &mut File::create(&part)?))
            .and_then(|_| publish(&part, folder, &names::safe(&source.name), 0));
        saved.map_err(|err| {
            tracing::warn!("cannot save the file: {err}");
            let _ = fs::remove_file(&part);
            Refusal::NotSaved
        })
    }

    // ---- For the transfers ----

    /// Whether this file is missing here. Another device cannot put anything else into the box.
    pub fn expects(&self, peer: EndpointId, id: u64, size: u64) -> bool {
        let mut state = self.state.lock().unwrap();
        let expected = state.items.get(&id).is_some_and(|item| {
            !item.gone && !item.name.is_empty() && item.size == size && self.here(item).is_none()
        });
        if expected {
            state.coming.insert(id, (peer, 0));
        }
        expected
    }

    pub fn progress(&self, id: u64, done: u64) {
        if let Some((_, known)) = self.state.lock().unwrap().coming.get_mut(&id) {
            *known = done;
        }
    }

    fn begin(&self, peer: EndpointId, id: u64) -> bool {
        let mut state = self.state.lock().unwrap();
        let new = !state.coming.contains_key(&id);
        state.coming.entry(id).or_insert((peer, 0));
        new
    }

    /// Whatever this device promised over the last link is asked for again.
    pub fn start_over(&self, peer: EndpointId) {
        let coming = &mut self.state.lock().unwrap().coming;
        coming.retain(|_, (from, _)| *from != peer);
    }

    /// Returns the item if it is here now.
    fn end(&self, id: u64) -> Option<ShelfItem> {
        let mut state = self.state.lock().unwrap();
        state.coming.remove(&id);
        let item = state.items.get(&id).filter(|item| !item.gone).cloned();
        drop(state);
        match item {
            Some(item) => {
                let path = self.here(&item)?;
                protect(&path);
                Some(item)
            }
            // Deleted while it was on its way.
            None => {
                let _ = fs::remove_dir_all(self.folder_of(id));
                None
            }
        }
    }

    pub fn sent(&self, peer: EndpointId, id: u64) {
        self.state.lock().unwrap().going.remove(&(peer, id));
    }
}

impl Inner {
    /// Off the threads of the network, because it touches the disk.
    async fn on_shelf<T: Send + 'static>(
        self: &Arc<Self>,
        what: impl FnOnce(&Shelf) -> T + Send + 'static,
    ) -> Result<T, Refusal> {
        let inner = self.clone();
        let done = tokio::task::spawn_blocking(move || what(&inner.shelf)).await;
        done.map_err(|_| Refusal::Unknown)
    }

    fn shelf_changed(&self) {
        {
            let _turn = self.shelf.storing.lock().unwrap();
            self.emit(Event::ShelfSaved(self.shelf.saved()));
        }
        self.emit(Event::ShelfChanged);
    }

    /// Tells everyone who is connected. The others hear it when they come back.
    fn share_items(self: &Arc<Self>, items: &[ShelfItem], except: Option<EndpointId>) {
        for peer in self.everyone() {
            if Some(peer.id) != except && peer.current().is_some() {
                let (inner, items) = (self.clone(), items.to_vec());
                self.spawn(async move { inner.send_items(&peer, items).await });
            }
        }
    }

    pub async fn send_shelf(self: &Arc<Self>, peer: &PeerState) {
        let _ = self.on_shelf(Shelf::tidy).await;
        self.send_items(peer, self.shelf.all()).await;
    }

    async fn send_items(&self, peer: &PeerState, mut items: Vec<ShelfItem>) {
        // A new link starts with everything, so only this one matters.
        let Some(session) = peer.current() else {
            return;
        };
        while !items.is_empty() {
            let mut size = 0;
            let fits = items.iter().take_while(|item| {
                size += item.encoded_len() + 8;
                size <= BATCH
            });
            let rest = items.split_off(fits.count().max(1));
            let news = message(Body::Shelf(ShelfItems { items }));
            loop {
                match request(&session, &news).await {
                    Ok(Ok(_)) => break,
                    // Too old to have one.
                    Ok(Err(why)) => return tracing::debug!("the box was refused: {why:?}"),
                    Err(err) => tracing::debug!("the box has to wait: {err:#}"),
                }
                // The link can live through a short time without a network.
                tokio::time::sleep(AGAIN).await;
                let same = |now: Session| Arc::ptr_eq(&now.carrier, &session.carrier);
                if !peer.current().is_some_and(same) {
                    return;
                }
            }
            items = rest;
        }
    }

    pub async fn take_items(self: &Arc<Self>, peer: &Arc<PeerState>, items: ShelfItems) -> Reply {
        let news = match self.on_shelf(move |shelf| shelf.merge(items.items)).await {
            Ok(news) => news,
            Err(why) => return why.into(),
        };
        if !news.is_empty() {
            self.share_items(&news, Some(peer.id));
            self.shelf_changed();
        }
        let (inner, peer) = (self.clone(), peer.clone());
        self.spawn(async move { inner.fetch_missing(&peer).await });
        Reply::done()
    }

    /// Small files that this device does not have yet.
    pub async fn fetch_missing(self: &Arc<Self>, peer: &Arc<PeerState>) {
        let Some(session) = peer.current() else {
            return;
        };
        let near = session
            .carrier
            .route()
            .is_some_and(|r| r.kind == RouteKind::Local);
        let limit = if near { SHELF_COPIES } else { COPIES_FAR };
        let missing = self.on_shelf(move |shelf| shelf.missing(limit)).await;
        for id in missing.unwrap_or_default() {
            let _ = self.fetch_item(peer, id).await;
        }
    }

    async fn fetch_item(self: &Arc<Self>, peer: &Arc<PeerState>, id: u64) -> Result<(), Error> {
        let session = peer.current().ok_or(Error::Offline)?;
        if !self.shelf.begin(peer.id, id) {
            return Ok(());
        }
        let wanted = message(Body::FetchShelf(ShelfId { id }));
        let answer = match request(&session, &wanted).await {
            Ok(answer) => answer.map(|_: Answer| ()).map_err(Error::Refused),
            Err(_) => Err(Error::Offline),
        };
        match answer {
            Ok(()) => self.emit(Event::ShelfChanged),
            Err(_) => drop(self.shelf.end(id)),
        }
        answer
    }

    pub async fn give_item(self: &Arc<Self>, peer: &Arc<PeerState>, id: u64) -> Reply {
        let source = match self.on_shelf(move |shelf| shelf.open(id)).await {
            Ok(Ok(source)) => source,
            Ok(Err(why)) | Err(why) => return why.into(),
        };
        // The other side may have started anew while this one still tries.
        if self.shelf.state.lock().unwrap().going.insert((peer.id, id)) {
            let transfer = Files::send_item(self, peer.clone(), source, id, String::new());
            // Whoever asked saw how large it is.
            self.files.allow_relay(transfer);
        }
        Reply::done()
    }

    /// A file for the box is here, or will not come.
    pub async fn item_over(self: &Arc<Self>, id: u64) {
        if let Ok(Some(item)) = self.on_shelf(move |shelf| shelf.end(id)).await {
            // Now there is one more device that others can get it from.
            self.share_items(&[item], None);
        }
        self.emit(Event::ShelfChanged);
    }

    // ---- What the host asks for ----

    pub async fn put_note(self: &Arc<Self>, text: String) -> Result<u64, Error> {
        let text = text.trim().to_owned();
        if text.len() > MAX_NOTE {
            return Err(Error::TooLong);
        }
        if text.is_empty() {
            return Err(Error::Refused(Refusal::Invalid));
        }
        let item = ShelfItem {
            text,
            ..fresh(self.name())
        };
        self.shelf.add(item.clone()).map_err(Error::Refused)?;
        Ok(self.put(item))
    }

    pub async fn put_file(self: &Arc<Self>, source: FileSource) -> Result<u64, Error> {
        let from = self.name();
        let added = self
            .on_shelf(move |shelf| shelf.add_file(source, from))
            .await;
        let item = added.and_then(|added| added).map_err(Error::Refused)?;
        Ok(self.put(item))
    }

    fn put(self: &Arc<Self>, item: ShelfItem) -> u64 {
        let id = item.id;
        self.share_items(&[item], None);
        self.shelf_changed();
        id
    }

    pub async fn change_item(self: &Arc<Self>, id: u64, pinned: Option<bool>) {
        let changed = self.on_shelf(move |shelf| {
            shelf.change(id, |item| match pinned {
                Some(pinned) => item.pinned = pinned,
                None => bury(item),
            })
        });
        if let Ok(Some(item)) = changed.await {
            self.put(item);
        }
    }

    pub async fn save_item(self: &Arc<Self>, id: u64, folder: PathBuf) -> Result<PathBuf, Error> {
        let saved = self.on_shelf(move |shelf| shelf.save(id, &folder)).await;
        saved.and_then(|saved| saved).map_err(Error::Refused)
    }

    /// From whoever has it.
    pub async fn get_item(self: &Arc<Self>, id: u64) -> Result<(), Error> {
        let mut problem = Error::Offline;
        for peer in self.everyone() {
            match self.fetch_item(&peer, id).await {
                Ok(()) => return Ok(()),
                Err(Error::Offline) => {}
                Err(err) => problem = err,
            }
        }
        Err(problem)
    }
}

fn fresh(from: String) -> ShelfItem {
    let now = now();
    ShelfItem {
        id: rand::random::<u64>().max(1),
        created: now,
        changed: now,
        from,
        ..ShelfItem::default()
    }
}

/// Whoever opens it and changes it would think that the others see that too.
fn protect(path: &Path) {
    if let Ok(info) = fs::metadata(path) {
        let mut rights = info.permissions();
        rights.set_readonly(true);
        let _ = fs::set_permissions(path, rights);
    }
}

/// Only the number stays, so that the others can be told.
fn bury(item: &mut ShelfItem) {
    item.gone = true;
    item.pinned = false;
    item.text.clear();
    item.name.clear();
    item.from.clear();
    item.size = 0;
}

fn is_over(item: &ShelfItem, now: u64) -> bool {
    let age = Duration::from_millis(now.saturating_sub(item.changed));
    if item.gone {
        age > KEEP_GONE
    } else {
        !item.pinned && age > KEEP
    }
}

fn now() -> u64 {
    let since = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
    since.as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf(folder: &Path) -> Shelf {
        Shelf::new(folder.join("kutu"), &[])
    }

    fn note(shelf: &Shelf, text: &str) -> ShelfItem {
        let item = ShelfItem {
            text: text.to_owned(),
            ..fresh("PC".to_owned())
        };
        shelf.add(item.clone()).unwrap();
        item
    }

    #[test]
    fn both_sides_end_up_with_the_same_in_any_order() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (
            shelf(&folder.path().join("a")),
            shelf(&folder.path().join("b")),
        );
        let first = note(&a, "bir");
        let second = note(&b, "iki");
        assert_eq!(b.merge(a.all()).len(), 1);
        assert_eq!(a.merge(b.all()).len(), 1);
        // Both change the same one while they are apart.
        a.change(first.id, |item| item.pinned = true).unwrap();
        b.change(first.id, bury).unwrap();
        a.change(second.id, |item| item.pinned = true).unwrap();
        let theirs = a.all();
        a.merge(b.all());
        b.merge(theirs);
        assert_eq!(a.entries(), b.entries());
        assert_eq!(a.entries().len(), 1);
        assert!(a.entries()[0].pinned);
        // Nothing is left to say, so nothing goes around in circles.
        assert!(a.merge(b.all()).is_empty());
        assert!(b.merge(a.all()).is_empty());
        // What was deleted does not stay readable anywhere.
        assert!(a.all().iter().all(|item| item.text != "bir"));
    }

    #[test]
    fn old_ones_go_unless_they_are_pinned() {
        let folder = tempfile::tempdir().unwrap();
        let shelf = shelf(folder.path());
        let old = now() - KEEP.as_millis() as u64 - 1;
        for pinned in [true, false] {
            let item = ShelfItem {
                changed: old,
                pinned,
                text: "eski".to_owned(),
                ..fresh(String::new())
            };
            shelf.add(item).unwrap();
        }
        note(&shelf, "yeni");
        assert_eq!(shelf.entries().len(), 2);
        let again = Shelf::new(folder.path().join("kutu"), &shelf.saved());
        assert_eq!(again.entries(), shelf.entries());
        assert_eq!(again.all().len(), 2);
        assert!(
            Shelf::new(folder.path().join("x"), b"damaged")
                .all()
                .is_empty()
        );
    }

    #[test]
    fn files_are_copied_and_go_with_their_item() {
        let folder = tempfile::tempdir().unwrap();
        let shelf = shelf(folder.path());
        let path = folder.path().join("ödev.txt");
        fs::write(&path, "içerik").unwrap();
        let source = || FileSource {
            file: File::open(&path).unwrap(),
            name: "../ödev.txt".to_owned(),
            size: 0,
            modified: 0,
            clipboard: false,
        };
        let item = shelf.add_file(source(), "PC".to_owned()).unwrap();
        fs::remove_file(&path).unwrap();
        let ShelfContent::File {
            name, size, path, ..
        } = shelf.entries().remove(0).content
        else {
            panic!("not a file");
        };
        let path = path.unwrap();
        assert_eq!((name.as_str(), size), ("ödev.txt", 7));
        assert_eq!(fs::read_to_string(&path).unwrap(), "içerik");
        assert!(shelf.missing(u64::MAX).is_empty());
        // Nobody may replace it, and nobody may send what was not asked for.
        let someone = iroh::SecretKey::generate().public();
        assert!(!shelf.expects(someone, item.id, 7));
        shelf.change(item.id, bury).unwrap();
        assert!(!path.exists());
        assert!(shelf.open(item.id).is_err());
    }
}
