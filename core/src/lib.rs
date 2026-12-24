//! The part of Airtwine that the phone and the computer share: pairing, the link, messages, files.
//!
//! A host (the Windows or the Android app) creates one [`Node`], stores what [`Event::PeerSaved`]
//! hands it, and gives it back on the next start.

mod battery;
mod carrier;
mod control;
mod files;
mod gallery;
mod inbox;
mod names;
mod node;
mod opus;
mod pairing;
mod paper;
mod proto;
mod saved;
mod shared;
mod shelf;
mod sound;
mod wire;

pub use battery::{BatteryAlert, battery_alert};
pub use carrier::{Route, RouteKind};
pub use control::Controller;
pub use files::{Failure, FileSource, Transfer, TransferState};
pub use gallery::Gallery;
pub use inbox::Inbox;
pub use iroh::EndpointId as DeviceId;
pub use node::{
    Config, Content, Error, Event, Node, OnEvent, PairingFailure, Peer, PeerStatus, Reach, Sent,
    new_secret,
};
pub use pairing::Ticket;
pub use paper::{
    Corners, Found, Sheet, clean_paper, find_paper, paper_shape, pdf_pictures, write_pdf,
};
pub use proto::{
    Battery, Board, Call, DeviceKind, Disk, Empty, Ending, Entry, Field, Health, InputAction, Key,
    Listing, Media, MediaAction, MediaCommand, MoreTexts, MoreThreads, MouseButton, Move, Notice,
    NoticeLine, Output, Page, Person, Photo, Photos, Player, Press, Pressed, Process, Refusal,
    SendText, Slides, Text, Texts, Thread, Threads, Tile, Typed,
};
pub use saved::{load_peers, save_peers};
pub use shared::SharedFolder;
pub use shelf::{SHELF_COPIES, ShelfContent, ShelfEntry};
pub use sound::{Listener, SOUND_RATE};
