//! When a notification should not interrupt. It stays in the list either way.

use airtwine_core::Notice;
use serde::{Deserialize, Serialize};

use crate::{clips::fold, items::now};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    App,
    /// One conversation in one app.
    Person,
    Word,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Mute {
    pub kind: Kind,
    /// What Android calls the app. Empty for a word.
    pub app: String,
    /// What people call it: the app, the person or the word.
    pub name: String,
    /// Milliseconds since 1970, `None` for ever.
    pub until: Option<u64>,
}

/// Minutes since midnight. The end may be on the next day.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Night {
    pub on: bool,
    pub from: u16,
    pub to: u16,
}

impl Default for Night {
    fn default() -> Self {
        Self {
            on: false,
            from: 23 * 60,
            to: 8 * 60,
        }
    }
}

impl Night {
    pub fn covers(self, minute: u16) -> bool {
        self.on
            && if self.from <= self.to {
                (self.from..self.to).contains(&minute)
            } else {
                minute >= self.from || minute < self.to
            }
    }
}

impl Mute {
    fn is_over(&self) -> bool {
        self.until.is_some_and(|until| until <= now())
    }

    fn covers(&self, notice: &Notice) -> bool {
        match self.kind {
            Kind::App => notice.app == self.app,
            Kind::Person => notice.app == self.app && notice.title == self.name,
            Kind::Word => {
                let word = fold(&self.name);
                let last = notice.lines.last();
                let text = last.map_or(&notice.text, |line| &line.text);
                fold(&notice.title).contains(&word) || fold(text).contains(&word)
            }
        }
    }

    fn is_about_the_same(&self, other: &Self) -> bool {
        (self.kind, &self.app, &self.name) == (other.kind, &other.app, &other.name)
    }
}

pub fn covers(mutes: &[Mute], notice: &Notice) -> bool {
    mutes
        .iter()
        .any(|mute| !mute.is_over() && mute.covers(notice))
}

/// Takes the place of an earlier one about the same.
pub fn add(mutes: &mut Vec<Mute>, new: Mute) {
    remove(mutes, &new);
    mutes.push(new);
}

pub fn remove(mutes: &mut Vec<Mute>, old: &Mute) {
    mutes.retain(|mute| !mute.is_over() && !mute.is_about_the_same(old));
}

/// Nothing about this one is quiet any more, except for words.
pub fn lift(mutes: &mut Vec<Mute>, notice: &Notice) {
    mutes.retain(|mute| !mute.is_over() && (mute.kind == Kind::Word || !mute.covers(notice)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(app: &str, title: &str, text: &str) -> Notice {
        Notice {
            app: app.to_owned(),
            title: title.to_owned(),
            text: text.to_owned(),
            ..Default::default()
        }
    }

    fn mute(kind: Kind, app: &str, name: &str, until: Option<u64>) -> Mute {
        Mute {
            kind,
            app: app.to_owned(),
            name: name.to_owned(),
            until,
        }
    }

    #[test]
    fn the_night_may_pass_midnight() {
        let night = |from, to| Night { on: true, from, to };
        assert!(night(1380, 480).covers(1400) && night(1380, 480).covers(0));
        assert!(!night(1380, 480).covers(480) && !night(1380, 480).covers(720));
        assert!(night(60, 120).covers(60) && !night(60, 120).covers(120));
        assert!(!Night::default().covers(0));
    }

    #[test]
    fn quiet_for_an_app_a_person_or_a_word() {
        let chat = notice("com.whatsapp", "Ece", "Yarın KAMPANYA var");
        let mut mutes = Vec::new();
        assert!(!covers(&mutes, &chat));
        for (one, expected) in [
            (mute(Kind::App, "com.whatsapp", "WhatsApp", None), true),
            (mute(Kind::App, "com.whatsapp", "WhatsApp", Some(5)), false),
            (mute(Kind::Person, "com.whatsapp", "Ece", None), true),
            (mute(Kind::Person, "com.whatsapp", "Ali", None), false),
            (mute(Kind::Person, "org.telegram", "Ece", None), false),
            (mute(Kind::Word, "", "kampanya", Some(u64::MAX)), true),
        ] {
            assert_eq!(covers(std::slice::from_ref(&one), &chat), expected);
            add(&mut mutes, one);
        }
        // The one that was over is gone, and the one it replaced too.
        assert_eq!(mutes.len(), 4);
        lift(&mut mutes, &chat);
        assert_eq!(mutes.len(), 3);
        assert!(covers(&mutes, &chat), "the word is still there");
    }
}
