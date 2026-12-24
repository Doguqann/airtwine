//! The box that this computer and the phones have in common.

use std::{path::PathBuf, sync::Arc, time::Duration};

use airtwine_core::{Error, Refusal, ShelfContent, ShelfEntry};
use serde::Serialize;
use tauri::{Emitter, WebviewWindow, async_runtime};

use crate::{
    app::{Answer, App, Shared, open_source, word},
    clipboard, system, windows,
};

#[derive(Clone, Serialize)]
pub struct Row {
    /// As text, because JavaScript cannot hold every 64-bit number.
    id: String,
    time: u64,
    pinned: bool,
    from: String,
    #[serde(flatten)]
    content: Content,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Content {
    Note {
        text: String,
    },
    Link {
        url: String,
    },
    File {
        name: String,
        size: u64,
        /// It is on this computer.
        here: bool,
        /// How much has arrived while it is on its way.
        done: Option<u64>,
    },
}

impl From<ShelfEntry> for Row {
    fn from(entry: ShelfEntry) -> Self {
        Self {
            id: entry.id.to_string(),
            time: entry.time,
            pinned: entry.pinned,
            from: entry.from,
            content: match entry.content {
                ShelfContent::Note(url) if is_link(&url) => Content::Link { url },
                ShelfContent::Note(text) => Content::Note { text },
                ShelfContent::File {
                    name,
                    size,
                    path,
                    done,
                } => Content::File {
                    name,
                    size,
                    here: path.is_some(),
                    done,
                },
            },
        }
    }
}

pub fn is_link(text: &str) -> bool {
    !text.contains(char::is_whitespace)
        && (text.starts_with("https://") || text.starts_with("http://"))
        && tauri::Url::parse(text).is_ok()
}

fn why(err: &Error) -> &'static str {
    match err {
        Error::Refused(Refusal::NotFound) => "shelf-nowhere",
        Error::Refused(Refusal::NotSaved) => "shelf-full",
        err => word(err),
    }
}

impl App {
    /// Files on their way change it all the time, so the window hears about it now and then.
    pub async fn show_shelf(self: Arc<Self>) {
        loop {
            self.shelf_changed.notified().await;
            if windows::any_open(&self.handle) {
                let _ = self.handle.emit("shelf", self.shelf_rows());
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    fn shelf_rows(&self) -> Vec<Row> {
        let all = self.node().map(|node| node.shelf()).unwrap_or_default();
        all.into_iter().map(Row::from).collect()
    }

    pub fn shelve_files(self: &Arc<Self>, paths: Vec<PathBuf>) {
        let app = self.clone();
        async_runtime::spawn(async move {
            let Some(node) = app.node() else { return };
            for path in paths {
                let added = match open_source(&path) {
                    Ok(source) => node.shelve_file(source).await.map_err(|err| why(&err)),
                    Err(word) => Err(word),
                };
                if let Err(word) = added {
                    app.notice(word);
                }
            }
        });
    }

    fn shelved(&self, item: &str) -> Option<ShelfEntry> {
        let id = item.parse::<u64>().ok()?;
        self.node()?.shelf().into_iter().find(|one| one.id == id)
    }
}

#[tauri::command]
pub fn shelf(app: Shared<'_>) -> Vec<Row> {
    app.shelf_rows()
}

/// While the page is open, dropped files go into the box.
#[tauri::command]
pub fn look_at_shelf(app: Shared<'_>, on: bool) {
    app.shelf_open
        .store(on, std::sync::atomic::Ordering::Relaxed);
}

#[tauri::command]
pub async fn shelve_text(app: Shared<'_>, text: String) -> Answer {
    let node = app.node().ok_or("not-ready")?;
    let added = node.shelve_note(text).await;
    added.map(|_| "ok").map_err(|err| why(&err))
}

#[tauri::command]
pub async fn shelve_picked(app: Shared<'_>, window: WebviewWindow) -> Result<(), &'static str> {
    let picker = rfd::AsyncFileDialog::new().set_parent(&window);
    if let Some(files) = picker.pick_files().await {
        app.shelve_files(files.iter().map(|file| file.path().to_owned()).collect());
    }
    Ok(())
}

/// Opens it, or gets it first if it is only on another device.
#[tauri::command]
pub async fn open_shelved(app: Shared<'_>, item: String) -> Answer {
    let entry = app.shelved(&item).ok_or("failed")?;
    match entry.content {
        ShelfContent::Note(url) if is_link(&url) => system::open(url.as_ref()),
        ShelfContent::Note(_) => return Err("failed"),
        ShelfContent::File {
            path: Some(path), ..
        } => {
            system::mark_if_runnable(&path);
            system::open(path.as_os_str());
        }
        ShelfContent::File { .. } => {
            let node = app.node().ok_or("not-ready")?;
            let asked = node.fetch_shelved(entry.id).await;
            return asked.map(|()| "ok").map_err(|err| why(&err));
        }
    }
    Ok("ok")
}

/// A copy in the download folder, which the person may change.
#[tauri::command]
pub async fn save_shelved(app: Shared<'_>, item: String) -> Answer {
    let entry = app.shelved(&item).ok_or("failed")?;
    let folder = app.settings.lock().unwrap().downloads.clone();
    let node = app.node().ok_or("not-ready")?;
    match node.save_shelved(entry.id, folder).await {
        Ok(path) => {
            system::mark_if_runnable(&path);
            system::reveal(&path);
            Ok("ok")
        }
        Err(err) => Err(why(&err)),
    }
}

#[tauri::command]
pub async fn copy_shelved(app: Shared<'_>, item: String) -> Answer {
    let Some(ShelfContent::Note(text)) = app.shelved(&item).map(|entry| entry.content) else {
        return Err("failed");
    };
    let copied = async_runtime::spawn_blocking(move || clipboard::write_text(&text, false)).await;
    match copied {
        Ok(Ok(())) => Ok("copied"),
        _ => Err("failed"),
    }
}

#[tauri::command]
pub async fn pin_shelved(app: Shared<'_>, item: String, on: bool) -> Answer {
    let entry = app.shelved(&item).ok_or("failed")?;
    let node = app.node().ok_or("not-ready")?;
    node.pin_shelved(entry.id, on).await;
    Ok("ok")
}

#[tauri::command]
pub async fn remove_shelved(app: Shared<'_>, item: String) -> Answer {
    let entry = app.shelved(&item).ok_or("failed")?;
    let node = app.node().ok_or("not-ready")?;
    node.remove_shelved(entry.id).await;
    Ok("ok")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_lone_address_is_a_link() {
        assert!(is_link("https://example.com/a?b=c"));
        for text in [
            "https://",
            "bak: https://example.com",
            "file:///c:/",
            "süt al",
            "",
        ] {
            assert!(!is_link(text), "{text}");
        }
    }
}
