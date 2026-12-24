//! Some time without interruptions, on the computer and the phones together.

use std::{sync::Arc, time::Duration};

use airtwine_core::{Content, DeviceId};
use tauri::async_runtime;

use crate::{
    app::{App, Shared},
    items::now,
    system,
    text::TEXT,
};

const LONGEST: u64 = 12 * 60 * 60;

impl App {
    /// `from` is the phone that wants it, or none for this computer. 0 ends it.
    pub fn focus(self: &Arc<Self>, from: Option<DeviceId>, seconds: u64) {
        let seconds = seconds.min(LONGEST);
        let until = (seconds > 0).then(|| now() + seconds * 1000);
        let before = std::mem::replace(&mut *self.focus_until.lock().unwrap(), until);
        if before.is_none() && until.is_none() {
            return;
        }
        self.changed.notify_one();
        let app = self.clone();
        async_runtime::spawn(async move {
            app.tell_focus(from, None).await;
            if until.is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            // Not one that was ended or started anew meanwhile.
            if *app.focus_until.lock().unwrap() == until {
                app.focus(None, 0);
                system::toast(TEXT.focus_over, TEXT.focus_over_hint, false, || {});
            }
        });
    }

    pub fn in_focus(&self) -> bool {
        self.focus_until.lock().unwrap().is_some()
    }

    /// Nothing may pop up: there is focus, or a film, a game or a presentation fills the screen.
    pub fn is_undisturbed(&self) -> bool {
        self.in_focus() || (self.choices().quiet_full_screen && system::is_full_screen())
    }

    /// All phones but one, or only one.
    pub async fn tell_focus(&self, except: Option<DeviceId>, only: Option<DeviceId>) {
        let until = *self.focus_until.lock().unwrap();
        let seconds = until.map_or(0, |until| until.saturating_sub(now()).div_ceil(1000));
        let Some(node) = self.node() else { return };
        for status in node.peers() {
            let id = status.peer.id;
            if Some(id) != except && only.is_none_or(|only| only == id) {
                let content = Content::Focus(u32::try_from(seconds).unwrap_or(0));
                // One that is offline hears it when it is back, if there is any left.
                let _ = node.send(id, content).await;
            }
        }
    }
}

#[tauri::command]
pub fn focus(app: Shared<'_>, minutes: u64) {
    app.focus(None, minutes.saturating_mul(60));
}
