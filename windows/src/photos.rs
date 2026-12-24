//! The pictures on the phone. They stay there: only what is on the screen comes over.

use airtwine_core::{Error, Refusal};
use serde::Serialize;
use tauri::ipc::Response;

use crate::app::{Shared, device, word};

const AT_ONCE: u32 = 500;

#[derive(Serialize)]
pub struct Photos {
    some: Vec<Photo>,
    count: u32,
}

#[derive(Serialize)]
struct Photo {
    /// Text, because not every number fits into one of JavaScript.
    id: String,
    name: String,
    size: u64,
    time: u64,
    video: bool,
    length: u32,
}

fn why(err: &Error) -> &'static str {
    match err {
        Error::Refused(Refusal::NotAllowed) => "photos-off",
        Error::Refused(Refusal::NotFound) => "photo-gone",
        err => word(err),
    }
}

#[tauri::command]
pub async fn photos(app: Shared<'_>, phone: String, skip: u32) -> Result<Photos, &'static str> {
    let node = app.node().ok_or("offline")?;
    let photos = node.photos(device(&phone)?, skip, AT_ONCE).await;
    let photos = photos.map_err(|err| why(&err))?;
    let some = photos.some.into_iter().map(|photo| Photo {
        id: photo.id.to_string(),
        name: photo.name,
        size: photo.size,
        time: photo.time,
        video: photo.video,
        length: photo.length,
    });
    Ok(Photos {
        some: some.collect(),
        count: photos.count,
    })
}

/// A JPEG, as bytes.
#[tauri::command]
pub async fn photo(
    app: Shared<'_>,
    phone: String,
    id: String,
    side: u32,
) -> Result<Response, &'static str> {
    let node = app.node().ok_or("offline")?;
    let id = id.parse().map_err(|_| "failed")?;
    let jpeg = node.preview(device(&phone)?, id, side).await;
    jpeg.map(Response::new).map_err(|err| why(&err))
}

/// The originals come like any other file.
#[tauri::command]
pub async fn fetch_photos(
    app: Shared<'_>,
    phone: String,
    ids: Vec<String>,
) -> Result<&'static str, &'static str> {
    let node = app.node().ok_or("offline")?;
    let phone = device(&phone)?;
    for id in ids {
        let id = id.parse().map_err(|_| "failed")?;
        let done = node.fetch_photo(phone, id).await;
        done.map_err(|err| why(&err))?;
    }
    Ok("fetching")
}
