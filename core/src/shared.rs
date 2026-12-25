//! The folders that the other device may look into, and nothing next to them.

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime},
};

use crate::{
    files::FileSource,
    proto::{Entry, Listing, Refusal},
};

/// More would not fit into one answer, and nobody scrolls that far.
const MAX_ENTRIES: usize = 3000;
/// How long deleted files stay in the trash.
const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// `name` is what the other device sees, and it has to be the only one with that name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedFolder {
    pub name: String,
    pub path: PathBuf,
    /// The name of a folder in it for what the other device deletes. Without one it can change
    /// nothing.
    pub trash: Option<String>,
}

/// Something in a shared folder, with every link followed.
struct Place {
    root: PathBuf,
    path: PathBuf,
    trash: Option<PathBuf>,
}

impl Place {
    fn is_in_trash(&self) -> bool {
        let trash = self.trash.as_ref();
        trash.is_some_and(|trash| self.path.starts_with(trash))
    }

    /// Returns the trash. The folder itself, its trash and what belongs to Android stay as they are.
    fn changeable(&self) -> Result<&Path, Refusal> {
        let trash = self.trash.as_deref().ok_or(Refusal::NotAllowed)?;
        if self.path == self.root || self.path == trash || self.path == self.root.join("Android") {
            return Err(Refusal::Invalid);
        }
        Ok(trash)
    }

    fn takes_files(&self) -> Result<(), Refusal> {
        if self.trash.is_none() {
            return Err(Refusal::NotAllowed);
        }
        if self.is_in_trash() || self.path.starts_with(self.root.join("Android")) {
            return Err(Refusal::Invalid);
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Shared(Mutex<Vec<SharedFolder>>);

impl Shared {
    pub fn set(&self, folders: Vec<SharedFolder>) {
        *self.0.lock().unwrap() = folders;
    }

    /// `path` is the name of a folder and what comes below it, with `/` in between. Empty for the
    /// folders themselves. Reads the disk.
    pub fn list(&self, path: &str) -> Result<Listing, Refusal> {
        if path.is_empty() {
            let folders = self.0.lock().unwrap().clone();
            let entries = folders.into_iter().map(|one| Entry {
                name: one.name,
                folder: true,
                ..Entry::default()
            });
            return Ok(Listing {
                entries: entries.collect(),
                ..Listing::default()
            });
        }
        let place = self.find(path)?;
        if let Some(trash) = place.trash.as_ref().filter(|_| place.path == place.root) {
            empty_old(trash);
        }
        let mut entries: Vec<_> = fs::read_dir(&place.path)
            .map_err(|_| Refusal::NotFound)?
            .filter_map(|entry| describe(&entry.ok()?))
            .collect();
        entries.sort_by_cached_key(|one| (!one.folder, one.name.to_lowercase()));
        let more = entries.len() > MAX_ENTRIES;
        entries.truncate(MAX_ENTRIES);
        Ok(Listing {
            entries,
            more,
            trash: place.is_in_trash(),
            open: place.takes_files().is_ok(),
        })
    }

    /// The folder on the disk that the other device wants to put a file into.
    pub fn target(&self, path: &str) -> Result<PathBuf, Refusal> {
        let place = self.find(path)?;
        place.takes_files()?;
        if !place.path.is_dir() {
            return Err(Refusal::Invalid);
        }
        Ok(place.path)
    }

    /// Gives a file or a folder another name.
    pub fn rename(&self, path: &str, name: &str) -> Result<(), Refusal> {
        let place = self.find(path)?;
        place.changeable()?;
        if !is_good_name(name) {
            return Err(Refusal::Invalid);
        }
        let folder = place.path.parent().ok_or(Refusal::Invalid)?;
        let old = place.path.file_name().unwrap_or_default().to_string_lossy();
        // Only other capitals: many disks would say that this name is taken, by the file itself.
        let same = old != name && old.to_lowercase() == name.to_lowercase();
        let taken = if same {
            let mut all = fs::read_dir(folder).map_err(|_| Refusal::NotFound)?;
            all.any(|one| one.is_ok_and(|one| one.file_name() == name))
        } else {
            fs::symlink_metadata(folder.join(name)).is_ok()
        };
        if taken {
            return Err(Refusal::Taken);
        }
        let new = folder.join(name);
        if !same {
            return fs::rename(&place.path, new).map_err(|_| Refusal::NotSaved);
        }
        // Android says yes to a change of capitals alone and does nothing.
        let between = free(folder, Path::new(&format!("{name}~")));
        fs::rename(&place.path, &between).map_err(|_| Refusal::NotSaved)?;
        fs::rename(&between, new).map_err(|_| {
            let _ = fs::rename(&between, &place.path);
            Refusal::NotSaved
        })
    }

    /// Moves it to the trash. What is there already is gone for good.
    pub fn delete(&self, path: &str) -> Result<(), Refusal> {
        let place = self.find(path)?;
        let trash = place.changeable()?;
        if place.is_in_trash() {
            let gone = if place.path.is_dir() {
                fs::remove_dir_all(&place.path)
            } else {
                fs::remove_file(&place.path)
            };
            return gone.map_err(|_| Refusal::NotSaved);
        }
        let day = trash.join(date(SystemTime::now()));
        fs::create_dir_all(&day).map_err(|_| Refusal::NotSaved)?;
        // Otherwise deleted pictures would show up in the gallery again.
        let _ = File::create_new(trash.join(".nomedia"));
        let name = place.path.file_name().ok_or(Refusal::Invalid)?;
        fs::rename(&place.path, free(&day, Path::new(name))).map_err(|_| Refusal::NotSaved)
    }

    pub fn open(&self, path: &str) -> Result<FileSource, Refusal> {
        let path = self.find(path)?.path;
        let file = File::open(&path).map_err(|_| Refusal::NotFound)?;
        let info = file.metadata().map_err(|_| Refusal::NotFound)?;
        if !info.is_file() {
            return Err(Refusal::Invalid);
        }
        Ok(FileSource {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            size: info.len(),
            modified: millis(info.modified()),
            clipboard: false,
            file,
        })
    }

    fn find(&self, path: &str) -> Result<Place, Refusal> {
        let mut parts = path.split('/');
        let name = parts.next().unwrap_or_default();
        let folders = self.0.lock().unwrap().clone();
        let root = folders.into_iter().find(|one| one.name == name);
        let SharedFolder { path, trash, .. } = root.ok_or(Refusal::NotFound)?;
        let root = fs::canonicalize(path);
        let root = root.map_err(|_| Refusal::NotFound)?;
        let mut path = root.clone();
        for part in parts {
            if !is_plain(part) {
                return Err(Refusal::Invalid);
            }
            path.push(part);
        }
        // Follows links, so that one that leads out of the folder is noticed.
        let path = fs::canonicalize(path).map_err(|_| Refusal::NotFound)?;
        if !path.starts_with(&root) {
            return Err(Refusal::Invalid);
        }
        // What is not in the list cannot be asked for either.
        let below = path.strip_prefix(&root).unwrap_or(Path::new(""));
        let mut step = root.clone();
        for part in below {
            step.push(part);
            if is_hidden(
                &fs::symlink_metadata(&step).map_err(|_| Refusal::NotFound)?,
                &step,
            ) {
                return Err(Refusal::NotFound);
            }
        }
        Ok(Place {
            trash: trash.map(|name| root.join(name)),
            root,
            path,
        })
    }
}

/// `name`, or `name (2)` when there is one already.
fn free(folder: &Path, name: &Path) -> PathBuf {
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let end = name
        .extension()
        .map(|end| format!(".{}", end.to_string_lossy()));
    let end = end.unwrap_or_default();
    let more = (2..).map(|number| folder.join(format!("{stem} ({number}){end}")));
    let mut all = std::iter::once(folder.join(name)).chain(more);
    all.find(|path| fs::symlink_metadata(path).is_err())
        .expect("there is no last number")
}

/// Throws away the days that are over. Touches nothing that someone else put there.
fn empty_old(trash: &Path) {
    let Ok(days) = fs::read_dir(trash) else {
        return;
    };
    for day in days.flatten() {
        let info = day.metadata().ok().filter(fs::Metadata::is_dir);
        let age = info.and_then(|info| info.modified().ok()?.elapsed().ok());
        if is_date(&day.file_name().to_string_lossy()) && age.is_some_and(|age| age > KEEP) {
            let _ = fs::remove_dir_all(day.path());
        }
    }
}

fn is_date(name: &str) -> bool {
    let shape = name
        .bytes()
        .map(|byte| if byte.is_ascii_digit() { b'0' } else { byte });
    shape.eq(*b"0000-00-00")
}

/// Such as 2026-12-24, in Greenwich.
fn date(time: SystemTime) -> String {
    let days = millis(Ok(time)) / 86_400_000;
    // Counted from 1 March of the year 0, so that a leap day is the last one of its year.
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = era * 400 + year + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// One that every disk takes, and that can still be seen afterwards.
fn is_good_name(name: &str) -> bool {
    is_plain(name)
        && name.len() <= 255
        && !name.starts_with('.')
        && !name.ends_with(['.', ' '])
        && !name.contains(['"', '*', '<', '>', '?', '|'])
        && !name.contains(char::is_control)
}

/// One name, not a way up, to another drive or to a second stream of a file.
fn is_plain(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && !part.contains(['/', '\\', ':', '\0'])
}

fn describe(entry: &fs::DirEntry) -> Option<Entry> {
    let info = entry.metadata().ok()?;
    if is_hidden(&info, &entry.path()) || info.is_symlink() {
        return None;
    }
    Some(Entry {
        // One that is not text could not be asked for.
        name: entry.file_name().into_string().ok()?,
        folder: info.is_dir(),
        size: if info.is_file() { info.len() } else { 0 },
        modified: millis(info.modified()),
    })
}

#[cfg(windows)]
fn is_hidden(info: &fs::Metadata, _: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;

    const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
    info.file_attributes() & HIDDEN_OR_SYSTEM != 0
}

#[cfg(not(windows))]
fn is_hidden(_: &fs::Metadata, path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
}

fn millis(time: std::io::Result<SystemTime>) -> u64 {
    let since = time
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok());
    since.map_or(0, |since| since.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some_folder() -> (tempfile::TempDir, Shared) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Ders");
        fs::create_dir_all(root.join("Bölüm 1")).unwrap();
        fs::write(root.join("b.txt"), "iki").unwrap();
        fs::write(root.join("Bölüm 1/a.txt"), "bir").unwrap();
        fs::write(dir.path().join("secret.txt"), "gizli").unwrap();
        let shared = Shared::default();
        shared.set(vec![SharedFolder {
            name: "Ders".to_owned(),
            path: root,
            trash: None,
        }]);
        (dir, shared)
    }

    fn allow_changes(shared: &Shared) {
        shared.0.lock().unwrap()[0].trash = Some("Çöp".to_owned());
    }

    #[test]
    fn changes_nothing_unless_it_is_allowed() {
        let (dir, shared) = some_folder();
        let refused = Err(Refusal::NotAllowed);
        assert_eq!(shared.delete("Ders/b.txt"), refused);
        assert_eq!(shared.rename("Ders/b.txt", "c.txt"), refused);
        allow_changes(&shared);
        for path in [
            "Ders",
            "Ders/../secret.txt",
            "Ders/yok.txt",
            "",
            "secret.txt",
        ] {
            assert!(shared.delete(path).is_err(), "{path}");
            assert!(shared.rename(path, "x").is_err(), "{path}");
        }
        for name in [
            "", "..", "../x", "a/b", r"a\b", "a:b", ".gizli", "a.", "a?", "a\n",
        ] {
            assert_eq!(
                shared.rename("Ders/b.txt", name),
                Err(Refusal::Invalid),
                "{name}"
            );
        }
        assert!(dir.path().join("Ders/b.txt").exists());
        assert!(dir.path().join("secret.txt").exists());
    }

    #[test]
    fn files_go_only_where_it_is_allowed() {
        let (folder, shared) = some_folder();
        assert_eq!(shared.target("Ders"), Err(Refusal::NotAllowed));
        assert!(!shared.list("Ders").unwrap().open);
        allow_changes(&shared);
        assert!(shared.list("Ders").unwrap().open);
        let root = fs::canonicalize(folder.path().join("Ders")).unwrap();
        assert_eq!(shared.target("Ders"), Ok(root.clone()));
        assert_eq!(shared.target("Ders/Bölüm 1"), Ok(root.join("Bölüm 1")));
        fs::create_dir_all(root.join("Android/data")).unwrap();
        for wrong in ["", "Ders/..", "Ders/yok", "Ders/Android/data", "Başka"] {
            assert!(shared.target(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_new_name_never_replaces_another_file() {
        let (dir, shared) = some_folder();
        allow_changes(&shared);
        let root = dir.path().join("Ders");
        fs::write(root.join("c.txt"), "üç").unwrap();
        assert_eq!(shared.rename("Ders/b.txt", "c.txt"), Err(Refusal::Taken));
        assert_eq!(shared.rename("Ders/b.txt", "b.txt"), Err(Refusal::Taken));
        assert_eq!(fs::read_to_string(root.join("c.txt")).unwrap(), "üç");
        shared.rename("Ders/b.txt", "B.txt").unwrap();
        shared.rename("Ders/Bölüm 1", "Bölüm 2").unwrap();
        let entries = shared.list("Ders").unwrap().entries;
        let names: Vec<_> = entries.iter().map(|one| one.name.as_str()).collect();
        assert_eq!(names, ["Bölüm 2", "B.txt", "c.txt"]);
        assert_eq!(shared.open("Ders/Bölüm 2/a.txt").unwrap().size, 3);
    }

    #[test]
    fn deleted_files_wait_in_the_trash() {
        let (dir, shared) = some_folder();
        allow_changes(&shared);
        let root = dir.path().join("Ders");
        let day = date(SystemTime::now());
        shared.delete("Ders/b.txt").unwrap();
        fs::write(root.join("b.txt"), "yine").unwrap();
        shared.delete("Ders/b.txt").unwrap();
        shared.delete("Ders/Bölüm 1").unwrap();
        let there = root.join("Çöp").join(&day);
        assert_eq!(fs::read_to_string(there.join("b.txt")).unwrap(), "iki");
        assert_eq!(fs::read_to_string(there.join("b (2).txt")).unwrap(), "yine");
        assert!(there.join("Bölüm 1/a.txt").exists());
        assert!(!shared.list("Ders").unwrap().trash);
        // From there it goes for good, but the trash itself stays.
        let inside = format!("Ders/Çöp/{day}");
        assert!(shared.list(&inside).unwrap().trash);
        shared.delete(&format!("{inside}/b.txt")).unwrap();
        assert!(!there.join("b.txt").exists());
        assert_eq!(shared.delete("Ders/Çöp"), Err(Refusal::Invalid));
        fs::create_dir(root.join("Android")).unwrap();
        assert_eq!(shared.delete("Ders/Android"), Err(Refusal::Invalid));
        // Only days that are over are thrown away, and nothing with another name.
        let (old, mine) = (root.join("Çöp/2020-02-29"), root.join("Çöp/Benim"));
        for folder in [&old, &mine] {
            fs::create_dir(folder).unwrap();
        }
        let long_ago = SystemTime::now() - KEEP - Duration::from_secs(60);
        for folder in [&old, &mine] {
            touch(folder, long_ago);
        }
        shared.list("Ders").unwrap();
        assert!(!old.exists() && mine.exists() && there.exists());
        shared.delete(&inside).unwrap();
        assert!(!there.exists());
    }

    fn touch(folder: &Path, time: SystemTime) {
        let mut open = File::options();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // The way to open a folder on Windows.
            open.write(true).custom_flags(0x0200_0000);
        }
        #[cfg(not(windows))]
        open.read(true);
        open.open(folder).unwrap().set_modified(time).unwrap();
    }

    #[test]
    fn knows_the_date() {
        let after = |days: u64| date(SystemTime::UNIX_EPOCH + Duration::from_secs(days * 86_400));
        assert_eq!(after(0), "1970-01-01");
        assert_eq!(after(11_016), "2000-02-29");
        assert_eq!(after(20_811), "2026-12-24");
        assert_eq!(after(20_819), "2027-01-01");
        assert!(is_date("2026-12-24") && !is_date("2026-12-2x") && !is_date("Benim"));
    }

    #[test]
    fn shows_folders_first() {
        let (_dir, shared) = some_folder();
        let names = |path| -> Vec<_> {
            let entries = shared.list(path).unwrap().entries;
            entries
                .into_iter()
                .map(|one| (one.name, one.size))
                .collect()
        };
        assert_eq!(names(""), [("Ders".to_owned(), 0)]);
        assert_eq!(
            names("Ders"),
            [("Bölüm 1".to_owned(), 0), ("b.txt".to_owned(), 3)]
        );
        assert_eq!(names("Ders/Bölüm 1"), [("a.txt".to_owned(), 3)]);
        assert_eq!(shared.open("Ders/Bölüm 1/a.txt").unwrap().size, 3);
    }

    #[test]
    fn nothing_leads_out_of_a_folder() {
        let (dir, shared) = some_folder();
        let secret = dir.path().join("secret.txt");
        let whole = format!("Ders/{}", secret.display());
        for path in [
            "Ders/../secret.txt",
            "Ders/Bölüm 1/../../secret.txt",
            r"Ders/..\secret.txt",
            "Ders//secret.txt",
            "Ders/.",
            "Ders/b.txt::$DATA",
            "secret.txt",
            "../secret.txt",
            "/",
            &whole,
        ] {
            assert!(shared.open(path).is_err(), "{path}");
            assert!(shared.list(path).is_err(), "{path}");
        }
        shared.set(Vec::new());
        assert!(shared.open("Ders/b.txt").is_err());
    }

    /// Junctions need no special rights on Windows, unlike links.
    #[cfg(windows)]
    #[test]
    fn a_junction_does_not_lead_out_either() {
        let (dir, shared) = some_folder();
        let (link, outside) = (dir.path().join(r"Ders\kapı"), dir.path().join("dışarı"));
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("x.txt"), "x").unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, &outside])
            .output()
            .unwrap();
        assert!(made.status.success());
        assert!(link.join("x.txt").exists());
        assert!(shared.open("Ders/kapı/x.txt").is_err());
        assert!(shared.list("Ders/kapı").is_err());
        assert!(
            shared
                .list("Ders")
                .unwrap()
                .entries
                .iter()
                .all(|one| one.name != "kapı")
        );
    }
}
