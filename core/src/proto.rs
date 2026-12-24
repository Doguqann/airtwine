//! What the two sides say to each other, as Protobuf.
//!
//! Never reuse or renumber a tag: an older version on the other side must keep understanding the
//! rest. A body it does not know arrives as `None` and is answered with [`Refusal::Unsupported`].

/// Raised only for a change that older versions cannot ignore.
pub const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, prost::Enumeration)]
#[repr(i32)]
pub enum DeviceKind {
    Unknown = 0,
    Phone = 1,
    Computer = 2,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Hello {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(enumeration = "DeviceKind", tag = "3")]
    pub kind: i32,
    /// Version of the app, for display only.
    #[prost(string, tag = "4")]
    pub app: String,
}

/// Sent once on the pairing connection.
#[derive(Clone, PartialEq, prost::Message)]
pub struct PairRequest {
    #[prost(bytes = "vec", tag = "1")]
    pub token: Vec<u8>,
    #[prost(message, required, tag = "2")]
    pub hello: Hello,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct InUse {
    #[prost(bool, tag = "1")]
    pub on: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct Battery {
    #[prost(uint32, tag = "1")]
    pub percent: u32,
    #[prost(bool, tag = "2")]
    pub charging: bool,
    #[prost(bool, tag = "3")]
    pub hot: bool,
}

/// Makes the other device easy to find.
#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct Ring {
    #[prost(bool, tag = "1")]
    pub on: bool,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Link {
    #[prost(string, tag = "1")]
    pub url: String,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Clipboard {
    #[prost(string, tag = "1")]
    pub text: String,
    /// Copied on the other side, but nobody asked to send it. No reason to say anything.
    #[prost(bool, tag = "2")]
    pub auto: bool,
}

/// Answered with [`FileReady`]. Then the bytes follow in pieces, see `files.rs`.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct FileOffer {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint64, tag = "2")]
    pub size: u64,
    /// Milliseconds since 1970, 0 when unknown.
    #[prost(uint64, tag = "3")]
    pub modified: u64,
    /// Stays the same when the sender tries again.
    #[prost(fixed64, tag = "4")]
    pub transfer: u64,
    /// A picture for the clipboard, not for the download folder.
    #[prost(bool, tag = "5")]
    pub clipboard: bool,
    /// Belongs to this item in the common box, 0 for any other file.
    #[prost(fixed64, tag = "6")]
    pub shelf: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct FileReady {
    /// How much is already here from an earlier attempt.
    #[prost(uint64, tag = "1")]
    pub offset: u64,
}

/// The sender gave up. The receiver may be waiting for the rest.
#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct FileCancelled {
    #[prost(fixed64, tag = "1")]
    pub transfer: u64,
}

/// One message of a conversation.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct NoticeLine {
    /// Empty when the owner of the phone wrote it.
    #[prost(string, tag = "1")]
    pub who: String,
    #[prost(string, tag = "2")]
    pub text: String,
    /// Milliseconds since 1970.
    #[prost(uint64, tag = "3")]
    pub time: u64,
}

/// A notification on the phone. The same key again replaces it.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Notice {
    #[prost(string, tag = "1")]
    pub key: String,
    /// What Android calls the app, such as `com.whatsapp`.
    #[prost(string, tag = "2")]
    pub app: String,
    #[prost(string, tag = "3")]
    pub app_name: String,
    #[prost(string, tag = "4")]
    pub title: String,
    #[prost(string, tag = "5")]
    pub text: String,
    /// Milliseconds since 1970.
    #[prost(uint64, tag = "6")]
    pub time: u64,
    #[prost(bool, tag = "7")]
    pub can_reply: bool,
    /// Belongs in the list, but is no reason to interrupt anyone.
    #[prost(bool, tag = "8")]
    pub quiet: bool,
    /// The person or the app, as a small PNG or WebP.
    #[prost(bytes = "vec", tag = "9")]
    pub picture: Vec<u8>,
    /// Oldest first. Empty when it is not a conversation.
    #[prost(message, repeated, tag = "10")]
    pub lines: Vec<NoticeLine>,
}

/// Everything there is right now. Replaces what the other side had.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Notices {
    #[prost(message, repeated, tag = "1")]
    pub all: Vec<Notice>,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct NoticeKey {
    #[prost(string, tag = "1")]
    pub key: String,
    /// [`Notice::time`] of the one that is meant. A newer one with the same key stays.
    #[prost(uint64, tag = "2")]
    pub time: u64,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct NoticeReply {
    #[prost(string, tag = "1")]
    pub key: String,
    #[prost(string, tag = "2")]
    pub text: String,
}

/// Something that plays music or a video.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Player {
    #[prost(string, tag = "1")]
    pub id: String,
    /// Name of the app.
    #[prost(string, tag = "2")]
    pub app: String,
    #[prost(string, tag = "3")]
    pub title: String,
    #[prost(string, tag = "4")]
    pub artist: String,
    #[prost(bool, tag = "5")]
    pub playing: bool,
    /// Milliseconds, at the moment this was sent.
    #[prost(uint64, tag = "6")]
    pub position: u64,
    /// Milliseconds, 0 when it has no end.
    #[prost(uint64, tag = "7")]
    pub duration: u64,
    #[prost(bool, tag = "8")]
    pub can_seek: bool,
    #[prost(bool, tag = "9")]
    pub can_next: bool,
    #[prost(bool, tag = "10")]
    pub can_previous: bool,
    /// Changes with the picture, 0 when there is none.
    #[prost(fixed64, tag = "11")]
    pub cover_id: u64,
    /// PNG or JPEG. Empty when the other side already has the one with this id.
    #[prost(bytes = "vec", tag = "12")]
    pub cover: Vec<u8>,
}

/// Everything that plays on a device. Replaces what was sent before.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Media {
    /// The one that matters most comes first.
    #[prost(message, repeated, tag = "1")]
    pub players: Vec<Player>,
    /// Of the whole device, 0 to 100.
    #[prost(uint32, optional, tag = "2")]
    pub volume: Option<u32>,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct MediaCommand {
    /// [`Player::id`]. Empty for the volume.
    #[prost(string, tag = "1")]
    pub player: String,
    #[prost(enumeration = "MediaAction", tag = "2")]
    pub action: i32,
    /// Milliseconds or percent.
    #[prost(uint64, tag = "3")]
    pub value: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, prost::Enumeration)]
#[repr(i32)]
pub enum MediaAction {
    Unknown = 0,
    Play = 1,
    Pause = 2,
    Next = 3,
    Previous = 4,
    Seek = 5,
    Volume = 6,
}

/// The phone rings or someone is talking on it.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Call {
    #[prost(bool, tag = "1")]
    pub on: bool,
    /// Nobody has answered yet.
    #[prost(bool, tag = "2")]
    pub ringing: bool,
    /// A name or a number. Empty when the phone does not know.
    #[prost(string, tag = "3")]
    pub who: String,
    #[prost(string, tag = "4")]
    pub app: String,
    /// The other device can take or refuse it. The sound stays on the phone.
    #[prost(bool, tag = "5")]
    pub can_answer: bool,
}

/// Something in the box that all devices have in common.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct ShelfItem {
    #[prost(fixed64, tag = "1")]
    pub id: u64,
    /// A note or a link.
    #[prost(string, tag = "2")]
    pub text: String,
    /// Only set for a file.
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(uint64, tag = "4")]
    pub size: u64,
    /// Milliseconds since 1970, like the next one.
    #[prost(uint64, tag = "5")]
    pub created: u64,
    #[prost(uint64, tag = "6")]
    pub changed: u64,
    #[prost(bool, tag = "7")]
    pub pinned: bool,
    /// Deleted. It stays in the list so that everybody hears about it.
    #[prost(bool, tag = "8")]
    pub gone: bool,
    /// The name of the device that it came from.
    #[prost(string, tag = "9")]
    pub from: String,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct ShelfItems {
    #[prost(message, repeated, tag = "1")]
    pub items: Vec<ShelfItem>,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct ShelfId {
    #[prost(fixed64, tag = "1")]
    pub id: u64,
}

/// Follows [`Body::Listen`], again and again.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Sound {
    #[prost(bytes = "vec", tag = "1")]
    pub samples: Vec<u8>,
    /// One packet of Opus instead of them.
    #[prost(bytes = "vec", tag = "2")]
    pub packet: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct Listen {
    /// Takes about a tenth of the data. A program that does not know this sends plain samples.
    #[prost(bool, tag = "1")]
    pub compressed: bool,
}

/// Some time without interruptions, on all devices together.
#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct Focus {
    /// What is left of it. 0 ends it.
    #[prost(uint32, tag = "1")]
    pub seconds: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct AnswerCall {
    /// Or refuses it.
    #[prost(bool, tag = "1")]
    pub accept: bool,
}

/// In pixels, or in notches of the wheel.
#[derive(Clone, Copy, PartialEq, prost::Message)]
pub struct Move {
    /// To the right.
    #[prost(float, tag = "1")]
    pub x: f32,
    /// Down.
    #[prost(float, tag = "2")]
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, prost::Enumeration)]
#[repr(i32)]
pub enum MouseButton {
    Unknown = 0,
    Left = 1,
    Right = 2,
    Middle = 3,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct Press {
    #[prost(enumeration = "MouseButton", tag = "1")]
    pub button: i32,
    #[prost(bool, tag = "2")]
    pub down: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct Key {
    /// The number that Windows has for the key, such as 0x0D for Enter.
    #[prost(uint32, tag = "1")]
    pub code: u32,
    #[prost(bool, tag = "2")]
    pub down: bool,
}

/// Any letters, whether the keyboard of the computer has them or not.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Typed {
    /// So many letters go first, because the keyboard of the phone corrected them.
    #[prost(uint32, tag = "1")]
    pub erase: u32,
    #[prost(string, tag = "2")]
    pub text: String,
}

/// Follows [`Body::Control`] on the same stream, again and again.
#[derive(Clone, PartialEq, prost::Message)]
pub struct Input {
    #[prost(oneof = "InputAction", tags = "1, 2, 3, 4, 5, 6, 7")]
    pub action: Option<InputAction>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
pub enum InputAction {
    #[prost(message, tag = "1")]
    Move(Move),
    #[prost(message, tag = "2")]
    Scroll(Move),
    #[prost(message, tag = "3")]
    Button(Press),
    #[prost(message, tag = "4")]
    Key(Key),
    #[prost(message, tag = "5")]
    Text(Typed),
    /// Moves the red dot of a presentation, which appears with the first one.
    #[prost(message, tag = "6")]
    Point(Move),
    #[prost(message, tag = "7")]
    PointEnd(Empty),
}

/// The buttons that the person made on the computer. Replaces what the phone had.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Board {
    #[prost(message, repeated, tag = "1")]
    pub pages: Vec<Page>,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Page {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(message, repeated, tag = "3")]
    pub tiles: Vec<Tile>,
}

/// One button. What it does stays on the computer, the phone only knows its name.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Tile {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub label: String,
    /// One of the names in `design/icons`. A phone that does not have it shows a plain one.
    #[prost(string, tag = "3")]
    pub icon: String,
    /// A name from `design/tokens.json`, empty for none.
    #[prost(string, tag = "4")]
    pub color: String,
    /// What it switches is on.
    #[prost(bool, tag = "5")]
    pub on: bool,
    /// The phone has to ask before it presses.
    #[prost(bool, tag = "6")]
    pub confirm: bool,
    /// To be filled in on the phone.
    #[prost(message, repeated, tag = "7")]
    pub fields: Vec<Field>,
    /// Has something to say while it runs, see [`Output`].
    #[prost(bool, tag = "8")]
    pub talks: bool,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Field {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub value: String,
}

/// The page that fits the program in front, empty for none.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct PageId {
    #[prost(string, tag = "1")]
    pub id: String,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Pressed {
    #[prost(string, tag = "1")]
    pub tile: String,
    /// In the order of [`Tile::fields`].
    #[prost(string, repeated, tag = "2")]
    pub values: Vec<String>,
    /// Chosen by the phone, to know which [`Output`] belongs to it.
    #[prost(fixed64, tag = "3")]
    pub run: u64,
}

/// What a command prints.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Output {
    #[prost(fixed64, tag = "1")]
    pub run: u64,
    #[prost(string, tag = "2")]
    pub text: String,
    /// Set in the last one.
    #[prost(enumeration = "Ending", tag = "3")]
    pub ending: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, prost::Enumeration)]
#[repr(i32)]
pub enum Ending {
    /// It still runs.
    None = 0,
    Good = 1,
    Failed = 2,
    Stopped = 3,
    TimedOut = 4,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct Run {
    #[prost(fixed64, tag = "1")]
    pub run: u64,
}

/// The presentation on the computer.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Slides {
    #[prost(bool, tag = "1")]
    pub on: bool,
    /// Starts at 1.
    #[prost(uint32, tag = "2")]
    pub number: u32,
    #[prost(uint32, tag = "3")]
    pub count: u32,
    #[prost(string, tag = "4")]
    pub notes: String,
}

/// The phone looks at how the computer is doing, and says so again every few seconds.
#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct Watch {
    #[prost(bool, tag = "1")]
    pub on: bool,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Health {
    /// In percent of all cores together.
    #[prost(uint32, tag = "1")]
    pub processor: u32,
    /// All sizes in bytes.
    #[prost(uint64, tag = "2")]
    pub memory_used: u64,
    #[prost(uint64, tag = "3")]
    pub memory: u64,
    /// In one second.
    #[prost(uint64, tag = "4")]
    pub received: u64,
    #[prost(uint64, tag = "5")]
    pub sent: u64,
    #[prost(message, repeated, tag = "6")]
    pub disks: Vec<Disk>,
    /// The busiest ones first.
    #[prost(message, repeated, tag = "7")]
    pub processes: Vec<Process>,
    /// In seconds.
    #[prost(uint64, tag = "8")]
    pub running_for: u64,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Disk {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint64, tag = "2")]
    pub free: u64,
    #[prost(uint64, tag = "3")]
    pub size: u64,
}

/// All processes of one program together.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Process {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint32, tag = "2")]
    pub processor: u32,
    #[prost(uint64, tag = "3")]
    pub memory: u64,
}

/// See [`crate::SharedFolder`]. Empty for all of them.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct SharedPath {
    #[prost(string, tag = "1")]
    pub path: String,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Listing {
    /// Folders first, then by name.
    #[prost(message, repeated, tag = "1")]
    pub entries: Vec<Entry>,
    /// These are not all.
    #[prost(bool, tag = "2")]
    pub more: bool,
    /// What is deleted here is gone for good.
    #[prost(bool, tag = "3")]
    pub trash: bool,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct NewName {
    /// Like [`SharedPath::path`].
    #[prost(string, tag = "1")]
    pub path: String,
    #[prost(string, tag = "2")]
    pub name: String,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Entry {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(bool, tag = "2")]
    pub folder: bool,
    #[prost(uint64, tag = "3")]
    pub size: u64,
    /// In milliseconds since 1970.
    #[prost(uint64, tag = "4")]
    pub modified: u64,
}

/// Asks for the pictures and videos of the phone, the newest first.
#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct MorePhotos {
    /// How many of them are there already.
    #[prost(uint32, tag = "1")]
    pub skip: u32,
    #[prost(uint32, tag = "2")]
    pub count: u32,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Photos {
    #[prost(message, repeated, tag = "1")]
    pub some: Vec<Photo>,
    /// Of all, not only of these.
    #[prost(uint32, tag = "2")]
    pub count: u32,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Photo {
    #[prost(uint64, tag = "1")]
    pub id: u64,
    /// When it was taken, in milliseconds since 1970.
    #[prost(uint64, tag = "2")]
    pub time: u64,
    /// In seconds, 0 for a picture.
    #[prost(uint32, tag = "3")]
    pub length: u32,
    #[prost(string, tag = "4")]
    pub name: String,
    #[prost(uint64, tag = "5")]
    pub size: u64,
    #[prost(bool, tag = "6")]
    pub video: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct PhotoId {
    #[prost(uint64, tag = "1")]
    pub id: u64,
    /// The longer side, in pixels.
    #[prost(uint32, tag = "2")]
    pub side: u32,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct MoreThreads {
    /// How many of them are there already.
    #[prost(uint32, tag = "1")]
    pub skip: u32,
    #[prost(uint32, tag = "2")]
    pub count: u32,
    /// Looks through all messages, names and numbers. Empty for simply the latest.
    #[prost(string, tag = "3")]
    pub query: String,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Threads {
    #[prost(message, repeated, tag = "1")]
    pub some: Vec<Thread>,
    #[prost(bool, tag = "2")]
    pub more: bool,
    /// Contacts that match the query.
    #[prost(message, repeated, tag = "3")]
    pub people: Vec<Person>,
}

/// Everything that was written with one number, or one message of that when it was looked for.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Thread {
    #[prost(uint64, tag = "1")]
    pub id: u64,
    /// Empty when it is not in the contacts.
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(string, tag = "3")]
    pub number: String,
    /// Of the last message, or of the one that was found.
    #[prost(string, tag = "4")]
    pub text: String,
    #[prost(uint64, tag = "5")]
    pub time: u64,
    #[prost(uint32, tag = "6")]
    pub unread: u32,
    /// The person wrote it.
    #[prost(bool, tag = "7")]
    pub mine: bool,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Person {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub number: String,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct MoreTexts {
    /// 0 when only the number is known.
    #[prost(uint64, tag = "1")]
    pub thread: u64,
    #[prost(string, tag = "2")]
    pub number: String,
    #[prost(uint32, tag = "3")]
    pub skip: u32,
    #[prost(uint32, tag = "4")]
    pub count: u32,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Texts {
    #[prost(message, repeated, tag = "1")]
    pub some: Vec<Text>,
    #[prost(bool, tag = "2")]
    pub more: bool,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Text {
    #[prost(uint64, tag = "1")]
    pub id: u64,
    #[prost(string, tag = "2")]
    pub text: String,
    #[prost(uint64, tag = "3")]
    pub time: u64,
    #[prost(bool, tag = "4")]
    pub mine: bool,
    #[prost(bool, tag = "5")]
    pub waiting: bool,
    #[prost(bool, tag = "6")]
    pub failed: bool,
}

#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct SendText {
    /// Whose SIM card is used, 0 for a new one.
    #[prost(uint64, tag = "1")]
    pub thread: u64,
    #[prost(string, tag = "2")]
    pub number: String,
    #[prost(string, tag = "3")]
    pub text: String,
}

/// A small JPEG.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Preview {
    #[prost(bytes = "vec", tag = "1")]
    pub jpeg: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, prost::Message)]
pub struct Empty {}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Message {
    /// The same message can arrive twice when the link breaks before the answer does.
    #[prost(fixed64, tag = "1")]
    pub id: u64,
    #[prost(
        oneof = "Body",
        tags = "2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46"
    )]
    pub body: Option<Body>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
pub enum Body {
    #[prost(message, tag = "2")]
    Hello(Hello),
    #[prost(message, tag = "3")]
    Pair(PairRequest),
    /// The other side deleted the pairing.
    #[prost(message, tag = "4")]
    Unpair(Empty),
    #[prost(message, tag = "5")]
    Battery(Battery),
    #[prost(message, tag = "6")]
    Ring(Ring),
    #[prost(message, tag = "7")]
    Link(Link),
    #[prost(message, tag = "8")]
    Clipboard(Clipboard),
    #[prost(message, tag = "9")]
    File(FileOffer),
    #[prost(message, tag = "10")]
    FileCancelled(FileCancelled),
    #[prost(message, tag = "11")]
    Notice(Notice),
    #[prost(message, tag = "12")]
    Notices(Notices),
    /// It is no longer on the phone.
    #[prost(message, tag = "13")]
    NoticeGone(NoticeKey),
    /// Asks the phone to take it away.
    #[prost(message, tag = "14")]
    DismissNotice(NoticeKey),
    #[prost(message, tag = "15")]
    NoticeReply(NoticeReply),
    /// The app on the phone did not take the reply.
    #[prost(message, tag = "16")]
    NoticeReplyFailed(NoticeKey),
    #[prost(message, tag = "17")]
    Media(Media),
    #[prost(message, tag = "18")]
    MediaCommand(MediaCommand),
    #[prost(message, tag = "19")]
    Call(Call),
    /// Wants to be mouse and keyboard. Once that is answered with yes, [`Input`]s follow.
    #[prost(message, tag = "20")]
    Control(Empty),
    #[prost(message, tag = "21")]
    Board(Board),
    #[prost(message, tag = "22")]
    ShowPage(PageId),
    #[prost(message, tag = "23")]
    Pressed(Pressed),
    #[prost(message, tag = "24")]
    Output(Output),
    /// Asks the computer to end what a button started.
    #[prost(message, tag = "25")]
    Stop(Run),
    #[prost(message, tag = "26")]
    Slides(Slides),
    #[prost(message, tag = "27")]
    Watch(Watch),
    #[prost(message, tag = "28")]
    Health(Health),
    /// Asks the computer to lock its screen.
    #[prost(message, tag = "29")]
    Lock(Empty),
    /// Answered with a [`Listing`].
    #[prost(message, tag = "30")]
    List(SharedPath),
    /// Asks for the file, which then comes like any other.
    #[prost(message, tag = "31")]
    Fetch(SharedPath),
    /// Answered with [`Photos`].
    #[prost(message, tag = "32")]
    MorePhotos(MorePhotos),
    /// Answered with a [`Preview`].
    #[prost(message, tag = "33")]
    Preview(PhotoId),
    /// Asks for the original, which then comes like any other file.
    #[prost(message, tag = "34")]
    FetchPhoto(PhotoId),
    /// Answered with [`Threads`].
    #[prost(message, tag = "35")]
    MoreThreads(MoreThreads),
    /// Answered with [`Texts`].
    #[prost(message, tag = "36")]
    MoreTexts(MoreTexts),
    #[prost(message, tag = "37")]
    SendText(SendText),
    /// Something came, went out or was deleted.
    #[prost(message, tag = "38")]
    TextsChanged(Empty),
    #[prost(message, tag = "39")]
    AnswerCall(AnswerCall),
    #[prost(message, tag = "40")]
    Focus(Focus),
    /// Starts what the computer plays. [`Sound`] follows on the same stream.
    #[prost(message, tag = "41")]
    Listen(Listen),
    /// New or changed in the common box, or all of it when two devices meet.
    #[prost(message, tag = "42")]
    Shelf(ShelfItems),
    /// Asks for a file out of the common box.
    #[prost(message, tag = "43")]
    FetchShelf(ShelfId),
    /// From a computer: whether someone sits at it. From a phone: whether someone sits at another
    /// computer of the same person.
    #[prost(message, tag = "44")]
    InUse(InUse),
    /// Gives a file or a folder of the phone another name.
    #[prost(message, tag = "45")]
    Rename(NewName),
    /// Moves it to the trash of the phone.
    #[prost(message, tag = "46")]
    Delete(SharedPath),
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Reply {
    #[prost(oneof = "Answer", tags = "1, 2, 3, 4, 5, 6, 7, 8, 9")]
    pub answer: Option<Answer>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
pub enum Answer {
    #[prost(message, tag = "1")]
    Done(Empty),
    #[prost(enumeration = "Refusal", tag = "2")]
    Refused(i32),
    #[prost(message, tag = "3")]
    Hello(Hello),
    #[prost(message, tag = "4")]
    FileReady(FileReady),
    #[prost(message, tag = "5")]
    Listing(Listing),
    #[prost(message, tag = "6")]
    Photos(Photos),
    #[prost(message, tag = "7")]
    Preview(Preview),
    #[prost(message, tag = "8")]
    Threads(Threads),
    #[prost(message, tag = "9")]
    Texts(Texts),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, prost::Enumeration)]
#[repr(i32)]
pub enum Refusal {
    /// Also what an unknown reason from a newer version reads as.
    Unknown = 0,
    /// Too old to know this message.
    Unsupported = 1,
    /// The content breaks a rule, such as a link that is not a web page.
    Invalid = 2,
    /// Wrong or expired pairing code.
    BadCode = 3,
    /// The person on the other side said no.
    Declined = 4,
    Cancelled = 5,
    /// Could not be written there, usually a full disk.
    NotSaved = 6,
    /// The bytes that arrived are not the ones that were sent.
    Corrupt = 7,
    /// The person at the computer has not allowed it yet.
    NotAllowed = 8,
    /// No such file or folder, or not one that may be seen.
    NotFound = 9,
    /// There is a file with this name already.
    Taken = 10,
}

impl From<Refusal> for Reply {
    fn from(why: Refusal) -> Self {
        Answer::Refused(why.into()).into()
    }
}

impl From<Answer> for Reply {
    fn from(answer: Answer) -> Self {
        Self {
            answer: Some(answer),
        }
    }
}

impl Reply {
    pub fn done() -> Self {
        Answer::Done(Empty {}).into()
    }

    /// Splits a refusal from every other answer.
    pub fn accepted(self) -> Result<Answer, Refusal> {
        match self.answer {
            Some(Answer::Refused(why)) => Err(Refusal::try_from(why).unwrap_or(Refusal::Unknown)),
            Some(answer) => Ok(answer),
            None => Err(Refusal::Unknown),
        }
    }
}

#[cfg(test)]
mod tests {
    use prost::Message as _;

    use super::*;

    #[test]
    fn a_body_from_a_newer_version_reads_as_none() {
        // Tag 1 (fixed64 id) and an unknown message with tag 60.
        let mut bytes = vec![0x09, 7, 0, 0, 0, 0, 0, 0, 0];
        bytes.extend([0xe2, 0x03, 0x02, 0x08, 0x01]);
        let got = Message::decode(&bytes[..]).unwrap();
        assert_eq!((got.id, got.body), (7, None));
    }

    #[test]
    fn an_unknown_refusal_is_still_a_refusal() {
        let reply: Reply = Answer::Refused(999).into();
        assert_eq!(reply.accepted(), Err(Refusal::Unknown));
    }
}
