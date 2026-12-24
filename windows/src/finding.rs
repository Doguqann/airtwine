//! A phone looks for this computer: it makes itself heard, or locks itself.

use std::{
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use airtwine_core::{Content, DeviceId};
use tauri::async_runtime;
use windows::{
    Win32::{
        Media::Audio::{
            PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FILENAME, SND_FLAGS, SND_LOOP, SND_NODEFAULT,
        },
        System::{
            Power::{ES_DISPLAY_REQUIRED, SetThreadExecutionState},
            Shutdown::LockWorkStation,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    app::{App, Shared},
    media, system, windows as pages,
};

/// As long as a phone rings.
const LIMIT: Duration = Duration::from_secs(120);
/// Loud enough for the next room, in percent.
const LOUD: f32 = 0.6;

impl App {
    pub fn on_found_me(self: &Arc<Self>, id: DeviceId, on: bool) {
        if !on {
            return self.hush(Some(id));
        }
        let mut sought = self.sought_by.lock().unwrap();
        if sought.is_none() {
            // SAFETY: a plain call. It wakes a screen that went dark.
            unsafe { SetThreadExecutionState(ES_DISPLAY_REQUIRED) };
            let app = self.clone();
            thread::spawn(move || {
                system::with_com(|| {
                    let before = media::raise_volume(LOUD).ok();
                    // Held, so that it cannot be found between the look and the first sound.
                    let sought = app.sought_by.lock().unwrap();
                    if sought.is_some() {
                        *app.volume_before.lock().unwrap() = before;
                        play();
                    } else if let Some(before) = before {
                        media::restore_volume(before);
                    }
                });
            });
        }
        let since = Instant::now();
        *sought = Some((id, since));
        drop(sought);
        pages::show_main(self);
        let app = self.clone();
        async_runtime::spawn(async move {
            tokio::time::sleep(LIMIT).await;
            let sought = *app.sought_by.lock().unwrap();
            // Not one that started later.
            if sought == Some((id, since)) {
                app.hush(Some(id));
            }
        });
    }

    /// `by` is the phone that gave up, or none when the person here found it.
    fn hush(self: &Arc<Self>, by: Option<DeviceId>) {
        let mut sought = self.sought_by.lock().unwrap();
        if sought.is_none() || by.is_some_and(|id| sought.is_none_or(|one| one.0 != id)) {
            return;
        }
        let phone = sought.take();
        drop(sought);
        // SAFETY: nothing to play ends what plays.
        let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0)) };
        if let Some(before) = self.volume_before.lock().unwrap().take() {
            thread::spawn(move || system::with_com(|| media::restore_volume(before)));
        }
        if let (None, Some((id, _))) = (by, phone) {
            let app = self.clone();
            async_runtime::spawn(async move {
                if let Some(node) = app.node() {
                    let _ = node.send(id, Content::Ring(false)).await;
                }
            });
        }
        self.changed.notify_one();
    }
}

fn play() {
    let folder = std::env::var_os("SystemRoot").map(PathBuf::from);
    let file = folder.map(|folder| folder.join(r"Media\Alarm01.wav"));
    let found = file.filter(|file| file.exists());
    // SAFETY: the name outlives the call, which loads the sound before it returns.
    let _ = unsafe {
        match found {
            Some(file) => PlaySoundW(
                &HSTRING::from(file.as_path()),
                None,
                SND_FILENAME | SND_ASYNC | SND_LOOP | SND_NODEFAULT,
            ),
            None => PlaySoundW(
                w!("SystemExclamation"),
                None,
                SND_ALIAS | SND_ASYNC | SND_LOOP,
            ),
        }
    };
}

pub fn lock() {
    // SAFETY: a plain call.
    if let Err(err) = unsafe { LockWorkStation() } {
        tracing::warn!("not locked: {err}");
    }
}

#[tauri::command]
pub fn found(app: Shared<'_>) {
    app.hush(None);
}
