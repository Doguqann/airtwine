//! The clipboard history of this computer.

use airtwine_core::new_secret;
use serde::{Deserialize, Serialize};

use crate::items::now;

const MAX: usize = 500;
/// Pictures take far more room than text.
const MAX_PICTURES: usize = 60;
const MAX_TEXT: usize = 256 * 1024;
const MAX_ALL_TEXT: usize = 12 * 1024 * 1024;
/// What the list shows of a long text.
const PREVIEW: usize = 400;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: String,
    /// Milliseconds since 1970.
    time: u64,
    pinned: bool,
    /// The name of the phone it came from. Empty for this computer.
    from: String,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum What {
    Text {
        text: String,
    },
    Picture {
        width: u32,
        height: u32,
        /// Tells whether two pictures are the same.
        hash: u64,
    },
}

/// Newest first.
#[derive(Default)]
pub struct Clips(Vec<Clip>);

impl Clips {
    pub fn restore(saved: Vec<Clip>) -> Self {
        Self(saved)
    }

    pub fn all(&self) -> &[Clip] {
        &self.0
    }

    pub fn get(&self, id: &str) -> Option<&Clip> {
        self.0.iter().find(|clip| clip.id == id)
    }

    /// Returns its id if it is new here, and the ids that had to make room. What is known already
    /// only moves to the top.
    pub fn add(&mut self, from: &str, what: What) -> (Option<String>, Vec<String>) {
        if let What::Text { text } = &what
            && (text.trim().is_empty() || text.len() > MAX_TEXT)
        {
            return (None, Vec::new());
        }
        if let Some(at) = self.0.iter().position(|clip| clip.what.is_same(&what)) {
            let mut clip = self.0.remove(at);
            clip.time = now();
            self.0.insert(0, clip);
            return (None, Vec::new());
        }
        let secret = new_secret();
        let id: String = secret[..8].iter().map(|b| format!("{b:02x}")).collect();
        self.0.insert(
            0,
            Clip {
                id: id.clone(),
                time: now(),
                pinned: false,
                from: from.to_owned(),
                what,
            },
        );
        (Some(id), self.trim())
    }

    /// Pinned ones stay.
    fn trim(&mut self) -> Vec<String> {
        let (mut count, mut pictures, mut letters) = (0, 0, 0);
        let mut gone = Vec::new();
        self.0.retain(|clip| {
            if clip.pinned {
                return true;
            }
            count += 1;
            let fits = match &clip.what {
                What::Text { text } => {
                    letters += text.len();
                    letters <= MAX_ALL_TEXT
                }
                What::Picture { .. } => {
                    pictures += 1;
                    pictures <= MAX_PICTURES
                }
            };
            let stays = fits && count <= MAX;
            if !stays {
                gone.push(clip.id.clone());
            }
            stays
        });
        gone
    }

    pub fn pin(&mut self, id: &str, on: bool) {
        if let Some(clip) = self.0.iter_mut().find(|clip| clip.id == id) {
            clip.pinned = on;
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.0.retain(|clip| clip.id != id);
    }

    /// Everything but the pinned ones. Returns their ids.
    pub fn clear(&mut self) -> Vec<String> {
        let gone = self.0.iter().filter(|clip| !clip.pinned);
        let gone = gone.map(|clip| clip.id.clone()).collect();
        self.0.retain(|clip| clip.pinned);
        gone
    }

    /// Pinned ones first. Every word has to be in it somewhere.
    pub fn find(&self, query: &str) -> Vec<Clip> {
        let words: Vec<_> = query.split_whitespace().map(fold).collect();
        let fits = |clip: &&Clip| match &clip.what {
            _ if words.is_empty() => true,
            What::Text { text } => {
                let text = fold(text);
                words.iter().all(|word| text.contains(word.as_str()))
            }
            What::Picture { .. } => false,
        };
        let mut found: Vec<_> = self.0.iter().filter(fits).map(Clip::preview).collect();
        found.sort_by_key(|clip| !clip.pinned);
        found
    }
}

impl Clip {
    fn preview(&self) -> Self {
        let mut short = Self {
            what: What::Text {
                text: String::new(),
            },
            ..self.clone()
        };
        short.what = match &self.what {
            What::Text { text } => What::Text {
                text: text.trim().chars().take(PREVIEW).collect(),
            },
            picture => picture.clone(),
        };
        short
    }
}

impl What {
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Text { text: a }, Self::Text { text: b }) => a == b,
            (Self::Picture { hash: a, .. }, Self::Picture { hash: b, .. }) => a == b,
            _ => false,
        }
    }
}

/// For comparing: small letters, and the four Turkish i's are one.
pub fn fold(text: &str) -> String {
    let small = text.to_lowercase().replace('\u{307}', "");
    small.replace('ı', "i")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> What {
        What::Text {
            text: text.to_owned(),
        }
    }

    #[test]
    fn keeps_the_newest_and_the_pinned() {
        let mut clips = Clips::default();
        let (first, _) = clips.add("", text("ilk"));
        let first = first.unwrap();
        clips.pin(&first, true);
        for number in 0..MAX + 20 {
            clips.add("", text(&number.to_string()));
        }
        assert_eq!(clips.all().len(), MAX + 1);
        assert!(clips.get(&first).is_some());
        assert!(clips.find("")[0].pinned);
        // Again the same: moves up, but is not there twice.
        assert_eq!(clips.add("", text("400")).0, None);
        assert_eq!(clips.all().len(), MAX + 1);
        assert!(clips.all()[0].what.is_same(&text("400")));
        assert!(clips.add("", text("  \n")).0.is_none());
        assert_eq!(clips.clear().len(), MAX);
        assert_eq!(clips.all().len(), 1);
    }

    #[test]
    fn finds_turkish_words_however_they_are_written() {
        let mut clips = Clips::default();
        clips.add("", text("İSTANBUL Kadıköy ışık"));
        clips.add("", text("Ankara"));
        for query in [
            "istanbul",
            "IŞIK",
            "kadikoy istanbul".split(' ').next_back().unwrap(),
        ] {
            assert_eq!(clips.find(query).len(), 1, "{query}");
        }
        assert_eq!(clips.find("ışık ankara").len(), 0);
        assert_eq!(clips.find("").len(), 2);
    }
}
