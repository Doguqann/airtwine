//! Phones that may be mouse, keyboard and pointer, and the presentation they see.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use airtwine_core::{Content, DeviceId, Slides};
use tauri::async_runtime;

use crate::{app::App, input::Hands, slides, system, text::TEXT, windows};

/// How often to look for the next slide, and only while a phone is a remote control.
const LOOK: Duration = Duration::from_millis(600);

#[derive(Default)]
pub struct Controls {
    pub hands: Hands,
    /// Asked, and the person has not answered yet.
    pub wanting: Mutex<HashSet<DeviceId>>,
    /// Said no. Asked again only after the program was started again.
    refused: Mutex<HashSet<DeviceId>>,
    active: Mutex<HashSet<DeviceId>>,
}

impl App {
    /// From the settings, once the link is ready.
    pub fn restore_controllers(&self) {
        let allowed = self.settings.lock().unwrap().controllers.clone();
        if let Some(node) = self.node() {
            for id in allowed.iter().filter_map(|id| id.parse().ok()) {
                node.allow_control(id, true);
            }
        }
    }

    pub fn allow_control(self: &Arc<Self>, id: DeviceId, yes: bool) {
        self.controls.wanting.lock().unwrap().remove(&id);
        if yes {
            self.controls.refused.lock().unwrap().remove(&id);
        } else {
            self.controls.refused.lock().unwrap().insert(id);
            self.controls.hands.let_go(id);
        }
        if let Some(node) = self.node() {
            node.allow_control(id, yes);
        }
        let name = id.to_string();
        self.change(|settings| {
            settings.controllers.retain(|one| *one != name);
            if yes {
                settings.controllers.push(name);
            }
        });
    }

    /// The pairing is gone, and with it everything that was allowed.
    pub fn forget_controller(&self, id: DeviceId) {
        self.controls.wanting.lock().unwrap().remove(&id);
        self.controls.refused.lock().unwrap().remove(&id);
        self.controls.hands.let_go(id);
        if let Some(node) = self.node() {
            node.allow_control(id, false);
        }
        let name = id.to_string();
        self.change(|settings| settings.controllers.retain(|one| *one != name));
    }

    pub fn on_control_wanted(self: &Arc<Self>, id: DeviceId) {
        if self.controls.refused.lock().unwrap().contains(&id)
            || !self.controls.wanting.lock().unwrap().insert(id)
        {
            return;
        }
        let app = self.clone();
        system::toast(
            &(TEXT.control_wanted)(&self.name_of(id)),
            TEXT.control_hint,
            false,
            move || {
                windows::show_main(&app);
            },
        );
        windows::show_main(self);
        self.changed.notify_one();
    }

    pub fn on_control_started(self: &Arc<Self>, id: DeviceId) {
        let mut active = self.controls.active.lock().unwrap();
        let first = active.is_empty();
        active.insert(id);
        if first {
            let app = self.clone();
            thread::spawn(move || system::with_com(|| app.watch_slides()));
        }
    }

    pub fn on_control_ended(&self, id: DeviceId) {
        self.controls.active.lock().unwrap().remove(&id);
        self.controls.hands.let_go(id);
    }

    fn watch_slides(&self) {
        let mut last = Slides::default();
        let mut told = HashSet::new();
        loop {
            let active = self.controls.active.lock().unwrap().clone();
            if active.is_empty() {
                return;
            }
            let now = slides::now();
            if now != last {
                told.clear();
                last = now;
            }
            told.retain(|id| active.contains(id));
            for id in active {
                if !told.insert(id) || !last.on && told.len() > 1 {
                    continue;
                }
                if let Some(node) = self.node() {
                    let content = Content::Slides(last.clone());
                    let _ = async_runtime::block_on(node.send(id, content));
                }
            }
            thread::sleep(LOOK);
        }
    }
}
