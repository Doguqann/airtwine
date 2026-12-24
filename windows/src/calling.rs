//! The phone rings: who it is, and taking or refusing it from here. The sound stays on the phone.

use std::sync::Arc;

use airtwine_core::{Call, Content, DeviceId};
use serde::Serialize;

use crate::{
    app::{App, Shared, word},
    media::Wish,
    system::{self, Clicked, Toast},
    text::TEXT,
    windows,
};

const TOAST: &str = "call";

#[derive(Clone, Serialize)]
pub struct Ringing {
    who: String,
    app: String,
    phone: String,
    can_answer: bool,
}

impl App {
    pub fn on_call(self: &Arc<Self>, id: DeviceId, call: Call) {
        let mut now = self.call.lock().unwrap();
        // One phone hanging up says nothing about the call of another one.
        if !call.on && now.as_ref().is_some_and(|(phone, _)| *phone != id) {
            return;
        }
        let before = now.replace((id, call.clone())).map(|(_, call)| call);
        if !call.on {
            *now = None;
        }
        drop(now);
        let was_on = before.as_ref().is_some_and(|call| call.on);
        // What was stopped has to go on, even if this was switched off meanwhile.
        if call.on != was_on && (!call.on || self.choices().pause_for_calls) {
            self.ask_media(Wish::Call(call.on));
        }
        if call.ringing && before.as_ref() != Some(&call) && !self.is_undisturbed() {
            self.show_call(&call);
        } else if !call.ringing && before.is_some_and(|call| call.ringing) {
            system::remove_toast(TOAST);
        }
        self.changed.notify_one();
    }

    /// Nobody can answer over a link that is gone. The phone tells the rest when it is back.
    pub fn call_lost(self: &Arc<Self>, id: DeviceId) {
        let now = self.call.lock().unwrap().clone();
        if let Some((phone, call)) = now
            && phone == id
        {
            let ringing = false;
            self.on_call(id, Call { ringing, ..call });
        }
    }

    fn show_call(self: &Arc<Self>, call: &Call) {
        let toast = Toast {
            title: who(call),
            body: TEXT.calls,
            // The phone makes enough noise.
            silent: true,
            from: &call.app,
            is_call: call.can_answer,
            can_answer: call.can_answer,
            id: TOAST,
            ..Default::default()
        };
        let app = self.clone();
        system::show_toast(&toast, move |clicked| match clicked {
            Clicked::Answer(accept) => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { app.answer(accept).await.err() });
            }
            _ => windows::show_main(&app),
        });
    }

    pub fn shown_call(&self) -> Option<Ringing> {
        let now = self.call.lock().unwrap();
        let (id, call) = now.as_ref().filter(|(_, call)| call.ringing)?;
        Some(Ringing {
            who: who(call).to_owned(),
            app: call.app.clone(),
            phone: self.name_of(*id),
            can_answer: call.can_answer,
        })
    }

    async fn answer(&self, accept: bool) -> Result<(), &'static str> {
        let phone = self.call.lock().unwrap().as_ref().map(|(id, _)| *id);
        let (Some(phone), Some(node)) = (phone, self.node()) else {
            return Ok(());
        };
        let done = node.send(phone, Content::AnswerCall(accept)).await;
        done.map(|_| ()).map_err(|err| word(&err))
    }
}

fn who(call: &Call) -> &str {
    if call.who.is_empty() {
        TEXT.unknown
    } else {
        &call.who
    }
}

#[tauri::command]
pub async fn answer_call(app: Shared<'_>, accept: bool) -> Result<(), &'static str> {
    app.answer(accept).await
}
