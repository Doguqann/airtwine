//! The text messages of the phone. They stay there: the computer only asks for what it shows.

use std::sync::{Arc, Mutex};

use crate::proto::{MoreTexts, MoreThreads, Refusal, SendText, Texts, Threads};

/// In one answer.
const MAX_THREADS: u32 = 100;
const MAX_TEXTS: u32 = 100;

/// What a host answers with. It is called from a thread that may wait.
/// `None` means that the person does not want it.
pub trait Inbox: Send + Sync {
    /// The latest first. With a query, what was found instead.
    fn threads(&self, wanted: MoreThreads) -> Option<Threads>;
    /// The newest first.
    fn texts(&self, wanted: MoreTexts) -> Option<Texts>;
    /// Hands it to the phone. Whether it went out shows up later, in the message itself.
    fn send(&self, text: SendText) -> Option<()>;
}

#[derive(Default)]
pub(crate) struct Letters(Mutex<Option<Arc<dyn Inbox>>>);

impl Letters {
    pub fn set(&self, inbox: Option<Arc<dyn Inbox>>) {
        *self.0.lock().unwrap() = inbox;
    }

    fn inbox(&self) -> Result<Arc<dyn Inbox>, Refusal> {
        self.0.lock().unwrap().clone().ok_or(Refusal::NotAllowed)
    }

    pub fn threads(&self, mut wanted: MoreThreads) -> Result<Threads, Refusal> {
        wanted.count = wanted.count.min(MAX_THREADS);
        self.inbox()?.threads(wanted).ok_or(Refusal::NotAllowed)
    }

    pub fn texts(&self, mut wanted: MoreTexts) -> Result<Texts, Refusal> {
        wanted.count = wanted.count.min(MAX_TEXTS);
        self.inbox()?.texts(wanted).ok_or(Refusal::NotAllowed)
    }

    pub fn send(&self, text: SendText) -> Result<(), Refusal> {
        if text.text.trim().is_empty() || !is_number(&text.number) {
            return Err(Refusal::Invalid);
        }
        self.inbox()?.send(text).ok_or(Refusal::NotAllowed)
    }
}

/// Something that a person can answer to, unlike the name of a company.
fn is_number(number: &str) -> bool {
    let digits = number.chars().filter(char::is_ascii_digit).count();
    let other = |c: char| !c.is_ascii_digit() && !"+*# -()".contains(c);
    (3..=20).contains(&digits) && !number.contains(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_numbers_can_be_written_to() {
        assert!(is_number("+90 (555) 000-00-00") && is_number("7777"));
        assert!(!is_number("TURKCELL") && !is_number("") && !is_number("0555;0556 0"));
    }
}
