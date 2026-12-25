//! The files on the phone.

use airtwine_core::{Error, Refusal};
use serde::Serialize;

use crate::app::{Shared, device, word};

#[derive(Serialize)]
pub struct Folder {
    entries: Vec<Entry>,
    /// These are not all.
    more: bool,
    /// What is deleted here is gone for good.
    trash: bool,
    /// Files may be put here.
    open: bool,
}

#[derive(Serialize)]
struct Entry {
    name: String,
    folder: bool,
    size: u64,
    time: u64,
}

fn why(err: &Error) -> &'static str {
    match err {
        Error::Refused(Refusal::NotFound) => "phone-file-gone",
        Error::Refused(Refusal::NotAllowed) => "changes-off",
        Error::Refused(Refusal::Taken) => "name-taken",
        Error::Refused(Refusal::Invalid) => "not-changeable",
        err => word(err),
    }
}

/// `path` has `/` in between and is empty for the phone itself.
#[tauri::command]
pub async fn phone_folder(
    app: Shared<'_>,
    phone: String,
    path: String,
) -> Result<Folder, &'static str> {
    let node = app.node().ok_or("offline")?;
    let top = path.is_empty();
    let listing = node.list(device(&phone)?, path).await;
    let listing = listing.map_err(|err| why(&err))?;
    if top && listing.entries.is_empty() {
        return Err("files-off");
    }
    let entries = listing.entries.into_iter().map(|one| Entry {
        name: one.name,
        folder: one.folder,
        size: one.size,
        time: one.modified,
    });
    Ok(Folder {
        entries: entries.collect(),
        more: listing.more,
        trash: listing.trash,
        open: listing.open,
    })
}

#[tauri::command]
pub async fn rename_file(
    app: Shared<'_>,
    phone: String,
    path: String,
    name: String,
) -> Result<&'static str, &'static str> {
    let node = app.node().ok_or("offline")?;
    let done = node.rename(device(&phone)?, path, name).await;
    done.map(|()| "renamed").map_err(|err| why(&err))
}

/// To the trash of the phone, or out of there for good.
#[tauri::command]
pub async fn delete_file(
    app: Shared<'_>,
    phone: String,
    path: String,
) -> Result<&'static str, &'static str> {
    let node = app.node().ok_or("offline")?;
    let done = node.delete(device(&phone)?, path).await;
    done.map(|()| "deleted").map_err(|err| why(&err))
}

/// While a folder that takes files is open, dropped files go there.
#[tauri::command]
pub fn look_at_folder(app: Shared<'_>, phone: String, path: Option<String>) {
    let place = device(&phone).ok().zip(path);
    *app.folder_open.lock().unwrap() = place;
}

/// Puts files into the open folder of the phone.
#[tauri::command]
pub async fn put_files(
    app: Shared<'_>,
    window: tauri::WebviewWindow,
    phone: String,
    path: String,
) -> Result<(), &'static str> {
    let device = device(&phone)?;
    let picker = rfd::AsyncFileDialog::new().set_parent(&window);
    if let Some(files) = picker.pick_files().await {
        let paths = files.iter().map(|file| file.path().to_owned()).collect();
        app.send_files_into(device, paths, &path);
    }
    Ok(())
}

/// It comes like any other file.
#[tauri::command]
pub async fn fetch_file(
    app: Shared<'_>,
    phone: String,
    path: String,
) -> Result<&'static str, &'static str> {
    let node = app.node().ok_or("offline")?;
    let done = node.fetch(device(&phone)?, path).await;
    done.map(|()| "fetching").map_err(|err| why(&err))
}
