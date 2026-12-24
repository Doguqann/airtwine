//! The text messages of the phone. Nothing of them is kept here.

use airtwine_core::{Error, MoreTexts, MoreThreads, Refusal, SendText};
use serde::Serialize;

use crate::app::{Shared, device, word};

const THREADS: u32 = 40;
const TEXTS: u32 = 60;

#[derive(Serialize)]
pub struct Threads {
    some: Vec<Thread>,
    more: bool,
    people: Vec<Person>,
}

#[derive(Serialize)]
struct Thread {
    id: String,
    name: String,
    number: String,
    text: String,
    time: u64,
    unread: u32,
    mine: bool,
}

#[derive(Serialize)]
struct Person {
    name: String,
    number: String,
}

#[derive(Serialize)]
pub struct Texts {
    some: Vec<Text>,
    more: bool,
}

#[derive(Serialize)]
struct Text {
    id: String,
    text: String,
    time: u64,
    mine: bool,
    waiting: bool,
    failed: bool,
}

fn why(err: &Error) -> &'static str {
    match err {
        Error::Refused(Refusal::NotAllowed) => "texts-off",
        err => word(err),
    }
}

#[tauri::command]
pub async fn threads(
    app: Shared<'_>,
    phone: String,
    skip: u32,
    query: String,
) -> Result<Threads, &'static str> {
    let node = app.node().ok_or("offline")?;
    let wanted = MoreThreads {
        skip,
        count: THREADS,
        query,
    };
    let threads = node.threads(device(&phone)?, wanted).await;
    let threads = threads.map_err(|err| why(&err))?;
    let some = threads.some.into_iter().map(|thread| Thread {
        id: thread.id.to_string(),
        name: thread.name,
        number: thread.number,
        text: thread.text,
        time: thread.time,
        unread: thread.unread,
        mine: thread.mine,
    });
    let people = threads.people.into_iter().map(|person| Person {
        name: person.name,
        number: person.number,
    });
    Ok(Threads {
        some: some.collect(),
        more: threads.more,
        people: people.collect(),
    })
}

/// `thread` is 0 when only the number is known.
#[tauri::command]
pub async fn texts(
    app: Shared<'_>,
    phone: String,
    thread: String,
    number: String,
    skip: u32,
) -> Result<Texts, &'static str> {
    let node = app.node().ok_or("offline")?;
    let wanted = MoreTexts {
        thread: thread.parse().map_err(|_| "failed")?,
        number,
        skip,
        count: TEXTS,
    };
    let texts = node.texts(device(&phone)?, wanted).await;
    let texts = texts.map_err(|err| why(&err))?;
    let some = texts.some.into_iter().map(|text| Text {
        id: text.id.to_string(),
        text: text.text,
        time: text.time,
        mine: text.mine,
        waiting: text.waiting,
        failed: text.failed,
    });
    Ok(Texts {
        some: some.collect(),
        more: texts.more,
    })
}

#[tauri::command]
pub async fn write_text(
    app: Shared<'_>,
    phone: String,
    thread: String,
    number: String,
    text: String,
) -> Result<&'static str, &'static str> {
    let node = app.node().ok_or("offline")?;
    let text = SendText {
        thread: thread.parse().map_err(|_| "failed")?,
        number,
        text,
    };
    let done = node.send_text(device(&phone)?, text).await;
    done.map(|()| "ok").map_err(|err| why(&err))
}
