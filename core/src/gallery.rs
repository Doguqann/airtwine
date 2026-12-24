//! The pictures of the phone. Only the app there can look at them, so it does.

use std::sync::{Arc, Mutex};

use crate::{
    files::FileSource,
    proto::{Photos, Preview, Refusal},
    wire,
};

/// In one answer. The computer asks for the next ones when somebody scrolls there.
const MAX_PHOTOS: u32 = 2000;
const MAX_SIDE: u32 = 2048;

/// What a host answers with. It is called from a thread that may wait.
pub trait Gallery: Send + Sync {
    /// The newest first. `None` when the person does not want them to be seen.
    fn photos(&self, skip: u32, count: u32) -> Option<Photos>;
    /// A JPEG with a longer side of about `side` pixels.
    fn preview(&self, id: u64, side: u32) -> Option<Vec<u8>>;
    fn open(&self, id: u64) -> Option<FileSource>;
}

#[derive(Default)]
pub(crate) struct Album(Mutex<Option<Arc<dyn Gallery>>>);

impl Album {
    pub fn set(&self, gallery: Option<Arc<dyn Gallery>>) {
        *self.0.lock().unwrap() = gallery;
    }

    fn gallery(&self) -> Result<Arc<dyn Gallery>, Refusal> {
        self.0.lock().unwrap().clone().ok_or(Refusal::NotAllowed)
    }

    pub fn photos(&self, skip: u32, count: u32) -> Result<Photos, Refusal> {
        let photos = self.gallery()?.photos(skip, count.min(MAX_PHOTOS));
        photos.ok_or(Refusal::NotAllowed)
    }

    pub fn preview(&self, id: u64, side: u32) -> Result<Preview, Refusal> {
        let jpeg = self.gallery()?.preview(id, side.clamp(32, MAX_SIDE));
        let jpeg = jpeg.filter(|jpeg| jpeg.len() < wire::MAX_MESSAGE - 64);
        Ok(Preview {
            jpeg: jpeg.ok_or(Refusal::NotFound)?,
        })
    }

    pub fn open(&self, id: u64) -> Result<FileSource, Refusal> {
        self.gallery()?.open(id).ok_or(Refusal::NotFound)
    }
}
