//! What is copied: over to the phones, back from them, and into the history.

use std::{
    fs::{self, OpenOptions},
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    os::windows::fs::OpenOptionsExt,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use airtwine_core::{
    Content as Message, DeviceId, DeviceKind, FileSource, RouteKind, Transfer, TransferState,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use tauri::{Emitter, async_runtime};

use crate::{
    app::{Answer, App, Shared, word},
    clipboard::{self, Copied},
    clips::{Clip, What},
    pictures,
    system::{self, Keys},
    text::TEXT,
    windows,
};

/// Programs often write the clipboard in several steps.
const CALM: Duration = Duration::from_millis(120);
/// Some write the same thing twice.
const TWICE: Duration = Duration::from_millis(1500);
const SMALL: u32 = 480;
const MAX_PICTURE: usize = 25 * 1024 * 1024;

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl App {
    pub fn watch_keys(&self) {
        let choices = self.choices();
        system::set_history_keys(if choices.history {
            choices.history_keys
        } else {
            Keys::None
        });
    }

    /// Something new is in the clipboard of this computer.
    pub fn on_copied(self: &Arc<Self>) {
        let choices = self.choices();
        if !choices.history && !choices.clipboard_auto {
            return;
        }
        let number = self.copies.fetch_add(1, Ordering::Relaxed) + 1;
        let app = self.clone();
        async_runtime::spawn(async move {
            tokio::time::sleep(CALM).await;
            if app.copies.load(Ordering::Relaxed) != number {
                return;
            }
            let _ = async_runtime::spawn_blocking(move || app.take_copy()).await;
        });
    }

    fn take_copy(self: &Arc<Self>) {
        let auto = self.choices().clipboard_auto;
        match clipboard::read() {
            Ok(Copied::Text(text)) => {
                self.keep_text("", &text);
                if auto && self.is_new_copy(hash(&text)) {
                    self.spread_text(&text);
                }
            }
            Ok(Copied::Picture(png)) => {
                self.keep_picture("", &png);
                if auto && self.is_new_copy(hash(&png)) {
                    self.spread_picture(&png);
                }
            }
            Ok(Copied::Private | Copied::Arrived | Copied::Nothing) => {}
            Err(err) => tracing::debug!("clipboard not read: {err:#}"),
        }
    }

    fn is_new_copy(&self, hash: u64) -> bool {
        let mut last = self.last_copy.lock().unwrap();
        let same = last.is_some_and(|(old, at)| old == hash && at.elapsed() < TWICE);
        *last = Some((hash, Instant::now()));
        !same
    }

    fn spread_text(self: &Arc<Self>, text: &str) {
        let peers = self.node().map(|node| node.peers()).unwrap_or_default();
        for status in peers {
            if status.peer.kind != DeviceKind::Phone {
                continue;
            }
            let (app, message) = (
                self.clone(),
                Message::Clipboard {
                    text: text.to_owned(),
                    auto: true,
                },
            );
            async_runtime::spawn(async move {
                if let Some(node) = app.node()
                    && let Err(err) = node.send(status.peer.id, message).await
                {
                    tracing::info!("copied text not sent: {err}");
                }
            });
        }
    }

    /// Only on the same network: elsewhere it could cost the person money.
    fn spread_picture(&self, png: &[u8]) {
        let peers = self.node().map(|node| node.peers()).unwrap_or_default();
        for status in peers {
            let near = status
                .route
                .is_some_and(|route| route.kind == RouteKind::Local);
            if near && status.peer.kind == DeviceKind::Phone {
                let _ = self.send_picture(status.peer.id, png);
            }
        }
    }

    pub fn send_picture(&self, device: DeviceId, png: &[u8]) -> Answer {
        let node = self.node().ok_or("not-ready")?;
        if png.len() > MAX_PICTURE {
            return Err("too-long");
        }
        /// Windows deletes the file as soon as nobody has it open.
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        let name = format!("{:016x}.png", hash(&png));
        let folder = self.store.arriving();
        let file = fs::create_dir_all(&folder).and_then(|()| {
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .custom_flags(DELETE_ON_CLOSE)
                .open(folder.join(format!("out-{:08x}-{name}", rand::random::<u32>())))?;
            file.write_all(png)?;
            Ok(file)
        });
        let source = FileSource {
            file: file.map_err(|err| {
                tracing::warn!("no room for a picture: {err}");
                "failed"
            })?,
            name,
            size: png.len() as u64,
            modified: 0,
            clipboard: true,
        };
        node.send_file(device, source).map_err(|err| word(&err))?;
        Ok("sent")
    }

    /// A picture for the clipboard came from a phone, or one is on its way there.
    pub fn on_picture(self: &Arc<Self>, transfer: &Transfer) {
        let TransferState::Finished { path: Some(path) } = &transfer.state else {
            return;
        };
        let (app, path, from) = (self.clone(), path.clone(), self.name_of(transfer.peer));
        async_runtime::spawn_blocking(move || {
            let picture = fs::read(&path);
            let _ = fs::remove_file(&path);
            let done = picture.map_err(Into::into).and_then(|picture| {
                clipboard::write_picture(&picture, true)?;
                app.keep_picture(&from, &picture);
                anyhow::Ok(())
            });
            match done {
                Ok(()) if app.is_undisturbed() => {}
                Ok(()) => system::toast(TEXT.picture_copied, &from, true, || {}),
                Err(err) => tracing::warn!("picture not copied: {err:#}"),
            }
        });
    }

    // ---- History ----

    pub fn keep_text(&self, from: &str, text: &str) {
        if self.choices().history {
            let text = text.to_owned();
            let (_, gone) = self.clips.lock().unwrap().add(from, What::Text { text });
            self.store.remove_clip_pictures(&gone);
            self.clips_changed.notify_one();
        }
    }

    fn keep_picture(&self, from: &str, picture: &[u8]) {
        if !self.choices().history || picture.len() > MAX_PICTURE {
            return;
        }
        let small = pictures::small(picture, SMALL);
        let (Ok(small), Ok((width, height))) = (small, pictures::size(picture)) else {
            return tracing::warn!("a copied picture cannot be read");
        };
        let what = What::Picture {
            width,
            height,
            hash: hash(&picture),
        };
        let (new, gone) = self.clips.lock().unwrap().add(from, what);
        if let Some(id) = new {
            self.store.save_clip_picture(&id, picture, &small);
        }
        self.store.remove_clip_pictures(&gone);
        self.clips_changed.notify_one();
    }

    pub async fn keep_clips(self: Arc<Self>) {
        loop {
            self.clips_changed.notified().await;
            let _ = self.handle.emit("clips", ());
            tokio::time::sleep(Duration::from_secs(2)).await;
            self.save_clips();
        }
    }

    pub fn save_clips(&self) {
        let clips = self.clips.lock().unwrap().all().to_vec();
        self.store.save_clips(&clips);
    }

    fn write_clip(&self, id: &str) -> Answer {
        let clip = self.clips.lock().unwrap().get(id).cloned();
        let done = match clip.ok_or("failed")?.what {
            What::Text { text } => clipboard::write_text(&text, false),
            What::Picture { .. } => {
                let picture = self.store.clip_picture(id, false).ok_or("failed")?;
                clipboard::write_picture(&picture, false)
            }
        };
        done.map(|()| "copied").map_err(|err| {
            tracing::warn!("clipboard not set: {err:#}");
            "failed"
        })
    }
}

// ---- Commands ----

#[tauri::command]
pub async fn clips(app: Shared<'_>, query: String) -> Result<Vec<Clip>, ()> {
    Ok(app.clips.lock().unwrap().find(&query))
}

#[tauri::command]
pub async fn clip_picture(app: Shared<'_>, id: String) -> Result<Option<String>, ()> {
    let known = app.clips.lock().unwrap().get(&id).is_some();
    let small = known.then(|| app.store.clip_picture(&id, true)).flatten();
    Ok(small.map(|small| format!("data:image/jpeg;base64,{}", BASE64_STANDARD.encode(small))))
}

/// Puts it into the clipboard and, if wanted, straight into the program behind the window.
#[tauri::command]
pub async fn use_clip(app: Shared<'_>, id: String, paste: bool) -> Answer {
    let app = app.inner().clone();
    let done = async_runtime::spawn_blocking(move || {
        app.write_clip(&id)?;
        let before = app.before.swap(0, Ordering::Relaxed);
        windows::close_history(&app);
        if paste && before != 0 {
            system::paste_into(before);
        }
        Ok("copied")
    });
    done.await.unwrap_or(Err("failed"))
}

#[tauri::command]
pub fn pin_clip(app: Shared<'_>, id: &str, on: bool) {
    app.clips.lock().unwrap().pin(id, on);
    app.clips_changed.notify_one();
}

#[tauri::command]
pub fn remove_clip(app: Shared<'_>, id: &str) {
    app.clips.lock().unwrap().remove(id);
    app.store.remove_clip_pictures(&[id.to_owned()]);
    app.clips_changed.notify_one();
}

#[tauri::command]
pub fn clear_clips(app: Shared<'_>) {
    let gone = app.clips.lock().unwrap().clear();
    app.store.remove_clip_pictures(&gone);
    app.clips_changed.notify_one();
}
