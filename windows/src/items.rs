//! What went back and forth, as the window shows it.

use std::{collections::VecDeque, path::PathBuf, time::SystemTime};

use airtwine_core::{Failure, Transfer, TransferState};
use serde::{Deserialize, Serialize};

const MAX: usize = 300;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// As text, because JavaScript cannot hold every 64-bit number.
    pub id: String,
    pub device: String,
    /// Milliseconds since 1970.
    pub time: u64,
    pub incoming: bool,
    #[serde(flatten)]
    pub content: Content,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Content {
    File {
        name: String,
        size: u64,
        done: u64,
        state: FileState,
        /// Where it is on this computer.
        path: Option<PathBuf>,
    },
    Link {
        url: String,
    },
    Text {
        text: String,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileState {
    Waiting,
    NeedsConsent,
    Running,
    Finished,
    Cancelled,
    NotSaved,
    Corrupt,
    Unreadable,
    Lost,
    Refused,
}

impl FileState {
    pub fn is_over(self) -> bool {
        !matches!(self, Self::Waiting | Self::NeedsConsent | Self::Running)
    }
}

impl From<&TransferState> for FileState {
    fn from(state: &TransferState) -> Self {
        match state {
            TransferState::Waiting => Self::Waiting,
            TransferState::NeedsConsent => Self::NeedsConsent,
            TransferState::Running => Self::Running,
            TransferState::Finished { .. } => Self::Finished,
            TransferState::Failed(why) => match why {
                Failure::Cancelled => Self::Cancelled,
                Failure::NotSaved => Self::NotSaved,
                Failure::Corrupt => Self::Corrupt,
                Failure::Unreadable => Self::Unreadable,
                Failure::Lost => Self::Lost,
                Failure::Refused => Self::Refused,
            },
        }
    }
}

pub fn now() -> u64 {
    let since = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
    since.as_millis() as u64
}

#[derive(Default)]
pub struct Items(VecDeque<Item>);

impl Items {
    pub fn restore(saved: Vec<Item>) -> Self {
        let mut items: VecDeque<_> = saved.into();
        for item in &mut items {
            // Transfers do not survive the end of the program.
            if let Content::File { state, .. } = &mut item.content
                && !state.is_over()
            {
                *state = FileState::Lost;
            }
        }
        Self(items)
    }

    pub fn all(&self) -> Vec<Item> {
        self.0.iter().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<&Item> {
        self.0.iter().find(|item| item.id == id)
    }

    pub fn add(&mut self, device: String, incoming: bool, content: Content) {
        self.push(Item {
            id: rand::random::<u64>().to_string(),
            device,
            time: now(),
            incoming,
            content,
        });
    }

    fn push(&mut self, item: Item) {
        self.0.push_back(item);
        if self.0.len() > MAX {
            self.0.pop_front();
        }
    }

    /// Adds the transfer or brings it up to date.
    pub fn update(&mut self, transfer: &Transfer) {
        let id = transfer.id.to_string();
        let path = match &transfer.state {
            TransferState::Finished { path } => path.clone(),
            _ => None,
        };
        let state = FileState::from(&transfer.state);
        if let Some(item) = self.0.iter_mut().find(|item| item.id == id) {
            if let Content::File {
                done,
                state: old,
                path: known,
                ..
            } = &mut item.content
            {
                *done = transfer.done;
                *old = state;
                if path.is_some() {
                    *known = path;
                }
            }
            return;
        }
        self.push(Item {
            id,
            device: transfer.peer.to_string(),
            time: now(),
            incoming: transfer.incoming,
            content: Content::File {
                name: transfer.name.clone(),
                size: transfer.size,
                done: transfer.done,
                state,
                path,
            },
        });
    }

    /// Remembers which file is being sent.
    pub fn set_path(&mut self, id: &str, source: PathBuf) {
        let item = self.0.iter_mut().find(|item| item.id == id);
        if let Some(Content::File { path, .. }) = item.map(|item| &mut item.content) {
            *path = Some(source);
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.0.retain(|item| item.id != id);
    }

    pub fn remove_device(&mut self, device: &str) {
        self.0.retain(|item| item.device != device);
    }
}
