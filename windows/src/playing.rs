//! Music goes both ways: the phones see what plays here, the window what plays there.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use airtwine_core::{Content as Message, DeviceId, Media, MediaAction};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::Serialize;
use tauri::{Emitter, async_runtime};

use crate::{
    app::{Answer, App, Shared, device, word},
    media::Wish,
    windows,
};

/// How many pictures a phone keeps.
const KEPT: usize = 8;

/// What plays on a phone.
pub struct Playing {
    media: Media,
    at: Instant,
    /// As the page wants them.
    covers: HashMap<u64, String>,
}

#[derive(Clone, Serialize)]
pub struct Shown {
    device: String,
    volume: Option<u32>,
    players: Vec<ShownPlayer>,
}

#[derive(Clone, Serialize)]
struct ShownPlayer {
    id: String,
    app: String,
    title: String,
    artist: String,
    playing: bool,
    position: u64,
    duration: u64,
    can_seek: bool,
    can_next: bool,
    can_previous: bool,
    cover: Option<String>,
}

fn millis(time: Duration) -> u64 {
    time.as_millis() as u64
}

/// The same a while later.
fn aged(media: &Media, at: Instant) -> Media {
    let mut media = media.clone();
    for player in &mut media.players {
        if player.playing {
            player.position += millis(at.elapsed());
            if player.duration > 0 {
                player.position = player.position.min(player.duration);
            }
        }
    }
    media
}

impl App {
    pub fn ask_media(&self, wish: Wish) {
        if let Some(media) = self.media.get() {
            let _ = media.send(wish);
        }
    }

    // ---- From here to the phones ----

    pub fn on_my_media(self: &Arc<Self>, media: Media) {
        *self.my_media.lock().unwrap() = Some((media, Instant::now()));
        self.share_media(None);
    }

    /// To one phone, or to all that are there.
    pub fn share_media(self: &Arc<Self>, only: Option<DeviceId>) {
        for id in self.online_phones(only) {
            let media = self.media_for(id);
            let app = self.clone();
            async_runtime::spawn(async move {
                let Some(node) = app.node() else { return };
                if let Err(err) = node.send(id, Message::Media(media)).await {
                    tracing::debug!("media not sent: {err}");
                    app.covers.lock().unwrap().remove(&id);
                }
            });
        }
    }

    fn media_for(&self, phone: DeviceId) -> Media {
        let mine = self.my_media.lock().unwrap();
        let Some((media, at)) = mine.as_ref().filter(|_| self.choices().share_media) else {
            return Media::default();
        };
        let mut media = aged(media, *at);
        let mut covers = self.covers.lock().unwrap();
        let known = covers.entry(phone).or_default();
        for player in &mut media.players {
            if known.contains(&player.cover_id) {
                player.cover.clear();
            } else if player.cover_id != 0 {
                known.push_back(player.cover_id);
                if known.len() > KEPT {
                    known.pop_front();
                }
            }
        }
        media
    }

    // ---- From the phones to the window ----

    pub fn on_media(&self, phone: DeviceId, mut media: Media) {
        let mut all = self.playing.lock().unwrap();
        let old = all.remove(&phone).map(|old| old.covers);
        let mut covers = old.unwrap_or_default();
        for player in &mut media.players {
            let cover = std::mem::take(&mut player.cover);
            let kind = match cover.as_slice() {
                [0x89, b'P', b'N', b'G', ..] => "png",
                [0xff, 0xd8, ..] => "jpeg",
                _ => continue,
            };
            // The phone counts the same way, so nothing that it relies on is thrown away.
            if covers.len() > KEPT * 4 {
                covers.clear();
            }
            let data = BASE64_STANDARD.encode(&cover);
            covers.insert(player.cover_id, format!("data:image/{kind};base64,{data}"));
        }
        let at = Instant::now();
        all.insert(phone, Playing { media, at, covers });
        drop(all);
        self.playing_changed();
    }

    pub fn playing_changed(&self) {
        if windows::any_open(&self.handle) {
            let _ = self.handle.emit("playing", self.shown_playing());
        }
    }

    fn shown_playing(&self) -> Vec<Shown> {
        let all = self.playing.lock().unwrap();
        all.iter()
            .map(|(device, playing)| {
                let media = aged(&playing.media, playing.at);
                Shown {
                    device: device.to_string(),
                    volume: media.volume,
                    players: media
                        .players
                        .into_iter()
                        .map(|player| ShownPlayer {
                            cover: playing.covers.get(&player.cover_id).cloned(),
                            id: player.id,
                            app: player.app,
                            title: player.title,
                            artist: player.artist,
                            playing: player.playing,
                            position: player.position,
                            duration: player.duration,
                            can_seek: player.can_seek,
                            can_next: player.can_next,
                            can_previous: player.can_previous,
                        })
                        .collect(),
                }
            })
            .collect()
    }
}

#[tauri::command]
pub fn playing(app: Shared<'_>) -> Vec<Shown> {
    app.shown_playing()
}

#[tauri::command]
pub async fn media_command(
    app: Shared<'_>,
    id: String,
    player: String,
    action: &str,
    value: u64,
) -> Answer {
    let action = match action {
        "play" => MediaAction::Play,
        "pause" => MediaAction::Pause,
        "next" => MediaAction::Next,
        "previous" => MediaAction::Previous,
        "seek" => MediaAction::Seek,
        "volume" => MediaAction::Volume,
        _ => return Err("failed"),
    };
    let node = app.node().ok_or("not-ready")?;
    let command = Message::MediaCommand {
        player,
        action,
        value,
    };
    let sent = node.send(device(&id)?, command).await;
    sent.map(|_| "ok").map_err(|err| word(&err))
}
