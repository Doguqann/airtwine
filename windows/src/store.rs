//! What stays on this computer between two starts.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use airtwine_core::{Peer, load_peers, new_secret, save_peers};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    },
    core::PCWSTR,
};

use crate::{
    board::Page,
    clips::Clip,
    items::Item,
    quiet::{Mute, Night},
    system::Keys,
};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Turkish,
    English,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    pub name: String,
    pub downloads: PathBuf,
    pub theme: Theme,
    #[serde(default)]
    pub language: Language,
    pub port: u16,
    /// The phones that may be mouse and keyboard and press the buttons.
    #[serde(default)]
    pub controllers: Vec<String>,
    /// What every paired phone may look into.
    #[serde(default)]
    pub shared: Vec<PathBuf>,
    #[serde(flatten)]
    pub choices: Choices,
}

/// Everything that can be switched on and off.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// What is copied here goes to the phones by itself.
    pub clipboard_auto: bool,
    pub history: bool,
    pub history_keys: Keys,
    /// The phones see and control what plays here.
    pub share_media: bool,
    pub pause_for_calls: bool,
    /// While a phone plays what plays here, only the phone does.
    pub hush_for_phones: bool,
    pub battery_alerts: bool,
    /// Also when it is time to unplug.
    pub battery_high: bool,
    pub quiet_full_screen: bool,
    pub night: Night,
    pub mutes: Vec<Mute>,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            clipboard_auto: true,
            history: true,
            history_keys: Keys::CtrlAltV,
            share_media: true,
            pause_for_calls: true,
            hush_for_phones: true,
            battery_alerts: true,
            battery_high: false,
            quiet_full_screen: true,
            night: Night::default(),
            mutes: Vec::new(),
        }
    }
}

pub struct Store(PathBuf);

impl Store {
    pub fn open(folder: PathBuf) -> Result<Self> {
        fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
        Ok(Self(folder))
    }

    pub fn web_data(&self) -> PathBuf {
        self.0.join("web")
    }

    /// Windows only shows pictures that are files.
    pub fn save_picture(&self, id: &str, bytes: &[u8]) -> Option<PathBuf> {
        let folder = self.pictures();
        let file = folder.join(format!("{id}.png"));
        fs::create_dir_all(folder).ok()?;
        fs::write(&file, bytes).ok()?;
        Some(file)
    }

    pub fn remove_picture(&self, id: &str) {
        let _ = fs::remove_file(self.pictures().join(format!("{id}.png")));
    }

    pub fn remove_pictures(&self) {
        let _ = fs::remove_dir_all(self.pictures());
    }

    fn pictures(&self) -> PathBuf {
        self.0.join("pictures")
    }

    /// Where pictures for the clipboard arrive. Emptied when the program starts.
    pub fn arriving(&self) -> PathBuf {
        self.0.join("arriving")
    }

    pub fn log(&self) -> PathBuf {
        self.0.join("log.txt")
    }

    /// Without the key every pairing is worthless, so a new key also means no devices.
    pub fn identity(&self) -> Result<([u8; 32], Vec<Peer>)> {
        let key = self.0.join("key");
        match fs::read(&key) {
            Ok(bytes) => match unprotect(&bytes).map(<[u8; 32]>::try_from) {
                Ok(Ok(secret)) => return Ok((secret, self.peers())),
                _ => tracing::warn!("the key belongs to another Windows user or is damaged"),
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err).context("cannot read the key"),
        }
        let secret = new_secret();
        write(&key, &protect(&secret)?)?;
        Ok((secret, Vec::new()))
    }

    fn peers(&self) -> Vec<Peer> {
        let bytes = fs::read(self.0.join("devices"));
        bytes.map(|bytes| load_peers(&bytes)).unwrap_or_default()
    }

    pub fn save_peers(&self, peers: &[Peer]) {
        if let Err(err) = write(&self.0.join("devices"), &save_peers(peers)) {
            tracing::warn!("devices not saved: {err:#}");
        }
    }

    /// Whether the loudspeaker is silent because of this program, which could end without notice.
    pub fn is_hushed(&self) -> bool {
        self.0.join("hushed").exists()
    }

    pub fn set_hushed(&self, on: bool) {
        let mark = self.0.join("hushed");
        let _ = if on {
            fs::write(mark, [])
        } else {
            fs::remove_file(mark)
        };
    }

    pub fn settings(&self) -> Option<Settings> {
        self.read("settings.json")
    }

    pub fn save_settings(&self, settings: &Settings) {
        self.save("settings.json", settings);
    }

    pub fn board(&self) -> Option<Vec<Page>> {
        self.read("buttons.json")
    }

    pub fn save_board(&self, pages: &[Page]) {
        self.save("buttons.json", &pages);
    }

    /// Encrypted, because people send themselves private things.
    pub fn items(&self) -> Vec<Item> {
        self.read_secret("history")
    }

    pub fn save_items(&self, items: &[Item]) {
        self.save_secret("history", items);
    }

    /// What the common box keeps, encrypted for the same reason. The files in it are not.
    pub fn shelf(&self) -> Vec<u8> {
        let bytes = fs::read(self.0.join("shelf")).ok();
        let plain = bytes.and_then(|bytes| unprotect(&bytes).ok());
        plain.unwrap_or_default()
    }

    pub fn save_shelf(&self, items: &[u8]) {
        let saved = protect(items).and_then(|bytes| write(&self.0.join("shelf"), &bytes));
        if let Err(err) = saved {
            tracing::warn!("box not saved: {err:#}");
        }
    }

    pub fn shelf_files(&self) -> PathBuf {
        self.0.join("shelf-files")
    }

    /// Encrypted, because people copy even more private things.
    pub fn clips(&self) -> Vec<Clip> {
        self.read_secret("clips")
    }

    pub fn save_clips(&self, clips: &[Clip]) {
        self.save_secret("clips", clips);
    }

    /// The picture of a clip and a small one for the list.
    pub fn save_clip_picture(&self, id: &str, picture: &[u8], small: &[u8]) {
        let folder = self.0.join("clip-pictures");
        let saved = fs::create_dir_all(&folder)
            .map_err(Into::into)
            .and_then(|()| write(&folder.join(id), &protect(picture)?))
            .and_then(|()| write(&folder.join(format!("{id}-small")), &protect(small)?));
        if let Err(err) = saved {
            tracing::warn!("picture not saved: {err:#}");
        }
    }

    pub fn clip_picture(&self, id: &str, small: bool) -> Option<Vec<u8>> {
        let name = if small { "-small" } else { "" };
        let file = self.0.join("clip-pictures").join(format!("{id}{name}"));
        unprotect(&fs::read(file).ok()?).ok()
    }

    pub fn remove_clip_pictures(&self, ids: &[String]) {
        let folder = self.0.join("clip-pictures");
        for id in ids {
            let _ = fs::remove_file(folder.join(id));
            let _ = fs::remove_file(folder.join(format!("{id}-small")));
        }
    }

    fn read_secret<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let bytes = fs::read(self.0.join(name)).ok();
        let plain = bytes.and_then(|bytes| unprotect(&bytes).ok());
        plain
            .and_then(|plain| serde_json::from_slice(&plain).ok())
            .unwrap_or_default()
    }

    fn save_secret<T: Serialize + ?Sized>(&self, name: &str, value: &T) {
        let saved = serde_json::to_vec(value)
            .map_err(Into::into)
            .and_then(|plain| protect(&plain))
            .and_then(|bytes| write(&self.0.join(name), &bytes));
        if let Err(err) = saved {
            tracing::warn!("{name} not saved: {err:#}");
        }
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let bytes = fs::read(self.0.join(name)).ok()?;
        match serde_json::from_slice(&bytes) {
            Ok(value) => Some(value),
            Err(err) => {
                tracing::warn!("{name} is damaged: {err}");
                None
            }
        }
    }

    fn save(&self, name: &str, value: &impl Serialize) {
        let saved = serde_json::to_vec_pretty(value)
            .map_err(Into::into)
            .and_then(|bytes| write(&self.0.join(name), &bytes));
        if let Err(err) = saved {
            tracing::warn!("{name} not saved: {err:#}");
        }
    }
}

/// Never leaves half a file behind.
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let new = path.with_extension("new");
    fs::write(&new, bytes)?;
    fs::rename(&new, path)?;
    Ok(())
}

/// Encrypts for the current Windows user.
fn protect(plain: &[u8]) -> Result<Vec<u8>> {
    let input = blob(plain)?;
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` points into `plain`, which outlives the call; Windows only reads it.
    unsafe {
        CryptProtectData(
            &input,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
        Ok(take(output))
    }
}

fn unprotect(bytes: &[u8]) -> Result<Vec<u8>> {
    let input = blob(bytes)?;
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`.
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
        Ok(take(output))
    }
}

fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

/// # Safety
/// `blob` must come from a successful `CryptProtectData` or `CryptUnprotectData`.
unsafe fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    // SAFETY: Windows allocated `cbData` bytes with `LocalAlloc` and hands them over.
    unsafe {
        let bytes = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(blob.pbData.cast())));
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_an_older_version_still_open() {
        let old = r#"{"name":"PC","downloads":"C:/x","theme":"light","port":50000}"#;
        let settings: Settings = serde_json::from_str(old).unwrap();
        assert!(settings.choices == Choices::default());
        let text = serde_json::to_string(&settings).unwrap();
        let again: Settings = serde_json::from_str(&text).unwrap();
        assert!(again.choices == settings.choices && again.port == 50_000);
    }

    #[test]
    fn protected_bytes_come_back_and_are_not_readable() {
        let plain = b"gizli bir anahtar".repeat(5);
        let bytes = protect(&plain).unwrap();
        assert!(!bytes.windows(5).any(|part| part == b"gizli"));
        assert_eq!(unprotect(&bytes).unwrap(), plain);
        assert!(unprotect(&plain).is_err());
    }
}
