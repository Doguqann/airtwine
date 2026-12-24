//! What the phones show right now. Only in memory, because these are other people's messages.

use crate::quiet::{Mute, covers};
use airtwine_core::{DeviceId, Notice, NoticeLine};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::Serialize;

const MAX: usize = 100;
/// Of one conversation.
const MAX_SAID: usize = 200;

struct Entry {
    id: String,
    device: DeviceId,
    notice: Notice,
    unread: usize,
    /// No longer on the phone. Stays for as long as someone is looking at it.
    gone: bool,
}

/// What was said in one conversation. Apps leave out the older part of it after an answer, and the
/// notification may go and come back.
struct Talk {
    id: String,
    device: DeviceId,
    said: Vec<Said>,
}

struct Said {
    line: NoticeLine,
    /// Answered from here, and the app has not shown it yet.
    pending: bool,
}

impl Talk {
    /// Returns how much of it others wrote and was not known.
    fn hear(&mut self, lines: &[NoticeLine]) -> usize {
        let mut news = 0;
        for line in lines {
            if self
                .said
                .iter()
                .any(|said| !said.pending && said.line == *line)
            {
                continue;
            }
            // Most apps add the answer to the conversation by themselves.
            let mine = |said: &&mut Said| said.pending && said.line.text == line.text;
            if let Some(said) = self.said.iter_mut().find(mine) {
                said.pending = false;
                said.line = line.clone();
                continue;
            }
            news += usize::from(!line.who.is_empty());
            self.said.push(Said {
                line: line.clone(),
                pending: false,
            });
        }
        self.said.sort_by_key(|said| said.line.time);
        let old = self.said.len().saturating_sub(MAX_SAID);
        self.said.drain(..old);
        news
    }
}

#[derive(Default)]
pub struct Board {
    entries: Vec<Entry>,
    talks: Vec<Talk>,
    open: Option<String>,
}

#[derive(Clone, PartialEq, Serialize)]
pub struct Shown {
    id: String,
    device: String,
    app: String,
    title: String,
    text: String,
    time: u64,
    can_reply: bool,
    picture: Option<String>,
    lines: Vec<Line>,
    unread: usize,
    muted: bool,
    gone: bool,
}

#[derive(Clone, PartialEq, Serialize)]
struct Line {
    who: String,
    text: String,
    time: u64,
}

impl From<&NoticeLine> for Line {
    fn from(line: &NoticeLine) -> Self {
        Self {
            who: line.who.clone(),
            text: line.text.clone(),
            time: line.time,
        }
    }
}

/// Short, and different for every phone.
pub fn id_of(device: DeviceId, key: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (device.as_bytes(), key).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

impl Board {
    /// `true` when there is something in it that the person has not seen.
    pub fn put(&mut self, device: DeviceId, notice: Notice) -> bool {
        let id = id_of(device, &notice.key);
        let open = self.open.as_ref() == Some(&id);
        let old = self.entries.iter().position(|entry| entry.id == id);
        let old = old.map(|at| self.entries.remove(at));
        let fresh = if notice.lines.is_empty() {
            usize::from(old.as_ref().is_none_or(|old| {
                old.notice.title != notice.title || old.notice.text != notice.text
            }))
        } else {
            self.talk(device, &id).hear(&notice.lines)
        };
        let unread = old.map_or(0, |old| old.unread) + fresh;
        self.entries.push(Entry {
            id,
            device,
            notice,
            unread: if open { 0 } else { unread },
            gone: false,
        });
        if self.entries.len() > MAX {
            self.entries.remove(0);
        }
        fresh > 0
    }

    /// The newest conversation is the last one.
    fn talk(&mut self, device: DeviceId, id: &str) -> &mut Talk {
        let old = self.talks.iter().position(|talk| talk.id == id);
        let talk = match old {
            Some(at) => self.talks.remove(at),
            None => Talk {
                id: id.to_owned(),
                device,
                said: Vec::new(),
            },
        };
        if self.talks.len() >= MAX {
            self.talks.remove(0);
        }
        self.talks.push(talk);
        self.talks.last_mut().expect("one was just added")
    }

    /// Makes the list equal to the one on the phone. Returns the ids that are no longer there.
    pub fn replace(&mut self, device: DeviceId, all: Vec<Notice>) -> Vec<String> {
        let ids: Vec<_> = all.iter().map(|n| id_of(device, &n.key)).collect();
        for notice in all {
            self.put(device, notice);
        }
        let old = self.entries.iter();
        let old: Vec<_> = old
            .filter(|entry| entry.device == device && !ids.contains(&entry.id))
            .map(|entry| entry.id.clone())
            .collect();
        for id in &old {
            self.remove(id);
        }
        old
    }

    pub fn remove(&mut self, id: &str) {
        if self.open.as_deref() == Some(id) {
            if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
                entry.gone = true;
            }
        } else {
            self.entries.retain(|entry| entry.id != id);
        }
    }

    pub fn remove_device(&mut self, device: DeviceId) {
        self.entries.retain(|entry| entry.device != device);
        self.talks.retain(|talk| talk.device != device);
    }

    /// The person looks at this one now, or at none.
    pub fn open(&mut self, id: Option<String>) {
        self.entries
            .retain(|entry| !entry.gone || Some(&entry.id) == id.as_ref());
        for entry in &mut self.entries {
            if Some(&entry.id) == id.as_ref() {
                entry.unread = 0;
            }
        }
        self.open = id;
    }

    pub fn is_open(&self, id: &str) -> bool {
        self.open.as_deref() == Some(id)
    }

    /// The phone it is on, its key and its time.
    pub fn find(&self, id: &str) -> Option<(DeviceId, String, u64)> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        let notice = &entry.notice;
        (!entry.gone).then(|| (entry.device, notice.key.clone(), notice.time))
    }

    pub fn get(&self, id: &str) -> Option<Notice> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(entry.notice.clone())
    }

    pub fn answered(&mut self, id: &str, text: String, time: u64) {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return;
        };
        entry.unread = 0;
        let device = entry.device;
        self.talk(device, id).said.push(Said {
            line: NoticeLine {
                who: String::new(),
                text,
                time,
            },
            pending: true,
        });
    }

    /// Returns what could not be delivered.
    pub fn not_answered(&mut self, id: &str) -> Option<String> {
        let talk = self.talks.iter_mut().find(|talk| talk.id == id)?;
        let at = talk.said.iter().rposition(|said| said.pending)?;
        Some(talk.said.remove(at).line.text)
    }

    /// Newest first.
    pub fn all(&self, mutes: &[Mute]) -> Vec<Shown> {
        let all = self.entries.iter().map(|entry| {
            let talk = self.talks.iter().find(|talk| talk.id == entry.id);
            entry.show(mutes, talk)
        });
        let mut all: Vec<_> = all.collect();
        all.sort_by_key(|shown| std::cmp::Reverse(shown.time));
        all
    }
}

impl Entry {
    fn show(&self, mutes: &[Mute], talk: Option<&Talk>) -> Shown {
        let notice = &self.notice;
        let muted = covers(mutes, notice);
        Shown {
            id: self.id.clone(),
            device: self.device.to_string(),
            app: notice.app_name.clone(),
            title: notice.title.clone(),
            text: notice.text.clone(),
            time: notice.time,
            can_reply: notice.can_reply && !self.gone,
            picture: is_png(&notice.picture).then(|| {
                let data = BASE64_STANDARD.encode(&notice.picture);
                format!("data:image/png;base64,{data}")
            }),
            lines: talk
                .into_iter()
                .flat_map(|talk| &talk.said)
                .map(|said| Line::from(&said.line))
                .collect(),
            unread: if muted { 0 } else { self.unread },
            muted,
            gone: self.gone,
        }
    }
}

pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone() -> DeviceId {
        // The public half of an all-ones key.
        "8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c"
            .parse()
            .unwrap()
    }

    fn chat(key: &str, lines: &[(&str, &str, u64)]) -> Notice {
        Notice {
            key: key.to_owned(),
            can_reply: true,
            lines: lines
                .iter()
                .map(|(who, text, time)| NoticeLine {
                    who: (*who).to_owned(),
                    text: (*text).to_owned(),
                    time: *time,
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn counts_only_what_others_wrote_since() {
        let (mut board, phone) = (Board::default(), phone());
        assert!(board.put(phone, chat("a", &[("Ece", "1", 1), ("Ece", "2", 2)])));
        assert_eq!(board.all(&[])[0].unread, 2);
        let id = id_of(phone, "a");
        board.open(Some(id.clone()));
        assert_eq!(board.all(&[])[0].unread, 0);
        board.open(None);
        board.answered(&id, "Olur".to_owned(), 3);
        assert_eq!(board.all(&[])[0].lines.len(), 3);
        // The app shows the same with the answer in it.
        let same = [("Ece", "1", 1), ("Ece", "2", 2), ("", "Olur", 4)];
        assert!(!board.put(phone, chat("a", &same)));
        assert_eq!(
            (board.all(&[])[0].unread, board.all(&[])[0].lines.len()),
            (0, 3)
        );
    }

    #[test]
    fn a_conversation_outlives_its_notification() {
        let (mut board, phone) = (Board::default(), phone());
        board.put(phone, chat("a", &[("Ece", "1", 1), ("Ece", "2", 1)]));
        let id = id_of(phone, "a");
        board.answered(&id, "Olur".to_owned(), 3);
        // The app drops everything after an answer and starts anew with the next message.
        board.remove(&id);
        assert!(board.all(&[]).is_empty());
        assert!(board.put(phone, chat("a", &[("", "Olur", 2), ("Ece", "3", 9)])));
        let shown = &board.all(&[])[0];
        let texts: Vec<_> = shown.lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!((texts, shown.unread), (vec!["1", "2", "Olur", "3"], 1));
        // The same once more, for example after the link was gone, is nothing new.
        assert!(!board.put(phone, chat("a", &[("Ece", "3", 9)])));
        // Saying the same twice counts twice.
        assert!(board.put(phone, chat("a", &[("Ece", "3", 9), ("Ece", "3", 10)])));
        assert_eq!(board.all(&[])[0].lines.len(), 5);
        board.answered(&id, "Gelmedi".to_owned(), 11);
        assert_eq!(board.not_answered(&id).as_deref(), Some("Gelmedi"));
        assert_eq!(board.all(&[])[0].lines.len(), 5);
        board.remove_device(phone);
        assert!(board.put(phone, chat("a", &[("Ece", "3", 9)])));
        assert_eq!(board.all(&[])[0].lines.len(), 1);
    }

    #[test]
    fn what_is_being_read_stays_until_it_is_left() {
        let (mut board, phone) = (Board::default(), phone());
        board.put(phone, chat("a", &[("Ece", "1", 1)]));
        board.put(phone, chat("b", &[("Ali", "1", 1)]));
        let (a, b) = (id_of(phone, "a"), id_of(phone, "b"));
        board.open(Some(a.clone()));
        let gone = board.replace(phone, Vec::new());
        assert_eq!(gone.len(), 2);
        assert_eq!(board.all(&[]).len(), 1);
        assert!(board.find(&a).is_none() && !board.all(&[])[0].can_reply);
        board.open(Some(b));
        assert!(board.all(&[]).is_empty());
    }
}
