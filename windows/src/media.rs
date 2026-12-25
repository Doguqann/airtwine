//! Music and videos on this computer: what plays, and the buttons for it.
//!
//! Windows only answers on a thread that may wait for it, so all of it happens on its own.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant},
};

use airtwine_core::{Media, MediaAction, Player};
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::{DataReader, IRandomAccessStreamReference},
    Win32::{
        Media::Audio::{
            AUDIO_VOLUME_NOTIFICATION_DATA,
            Endpoints::{
                IAudioEndpointVolume, IAudioEndpointVolumeCallback,
                IAudioEndpointVolumeCallback_Impl,
            },
            IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications,
            eMultimedia, eRender,
        },
        System::{
            Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            },
            SystemInformation::GetSystemTimeAsFileTime,
        },
        UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY},
    },
    core::{HSTRING, Interface, implement},
};
use windows_future::IAsyncOperation;

use crate::pictures;

/// Some programs never answer.
const PATIENCE: Duration = Duration::from_secs(2);
/// Several changes come at once when a new song starts.
const CALM: Duration = Duration::from_millis(150);
/// The picture often comes later than the title.
const LATER: Duration = Duration::from_millis(1200);
const COVER: u32 = 320;
const MAX_PLAYERS: usize = 6;

pub enum Wish {
    Changed,
    Do {
        player: String,
        action: MediaAction,
        value: u64,
    },
    /// A call began or ended.
    Call(bool),
}

/// `on_change` hears about it whenever something differs, also from what was expected.
pub fn start(on_change: impl Fn(Media) + Send + 'static) -> Sender<Wish> {
    let (tx, rx) = channel();
    let wishes = tx.clone();
    thread::spawn(move || {
        // SAFETY: the thread is ours and stays in this state until the program ends.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        match Desk::new(tx) {
            Ok(desk) => desk.run(&rx, on_change),
            Err(err) => tracing::warn!("no media control: {err}"),
        }
    });
    wishes
}

struct Desk {
    manager: Manager,
    tx: Sender<Wish>,
    /// Kept, because the events stop when the session is dropped.
    sessions: HashMap<String, Known>,
    /// Paused for a call by this program.
    paused: Vec<String>,
    sound: Option<Sound>,
    last: Option<(Media, Instant)>,
}

struct Known {
    session: Session,
    name: String,
    /// The song that the picture belongs to, and whether it was looked at again.
    song: (String, String),
    seen: Instant,
    settled: bool,
    cover_id: u64,
    cover: Vec<u8>,
}

struct Sound {
    device: String,
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

#[implement(IAudioEndpointVolumeCallback)]
struct Listener(Sender<Wish>);

impl IAudioEndpointVolumeCallback_Impl for Listener_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        let _ = self.0.send(Wish::Changed);
        Ok(())
    }
}

/// Waits, but not for ever.
fn wait<T: windows::core::RuntimeType + 'static>(
    work: windows::core::Result<IAsyncOperation<T>>,
) -> Option<T> {
    let (tx, rx) = channel();
    let work = work.ok()?;
    // Only the news crosses the threads, not what came of it.
    let done = move |_| {
        let _ = tx.send(());
    };
    work.when(done).ok()?;
    rx.recv_timeout(PATIENCE).ok()?;
    work.GetResults().ok()
}

impl Desk {
    fn new(tx: Sender<Wish>) -> windows::core::Result<Self> {
        let manager = Manager::RequestAsync()?.join()?;
        let changed = tx.clone();
        manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            let _ = changed.send(Wish::Changed);
            Ok(())
        }))?;
        let changed = tx.clone();
        manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = changed.send(Wish::Changed);
            Ok(())
        }))?;
        Ok(Self {
            manager,
            tx,
            sessions: HashMap::new(),
            paused: Vec::new(),
            sound: None,
            last: None,
        })
    }

    fn run(mut self, rx: &Receiver<Wish>, on_change: impl Fn(Media)) {
        let mut look = Some(Instant::now());
        loop {
            let wish = match look {
                Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match wish {
                Ok(Wish::Changed) => {
                    let soon = Instant::now() + CALM;
                    look = Some(look.map_or(soon, |at| at.min(soon)));
                }
                Ok(Wish::Do {
                    player,
                    action,
                    value,
                }) => self.act(&player, action, value),
                Ok(Wish::Call(on)) => self.call(on),
                Err(RecvTimeoutError::Timeout) => {
                    let media = self.media();
                    if self.differs(&media) {
                        self.last = Some((media.clone(), Instant::now()));
                        on_change(media);
                    }
                    let unsettled = self.sessions.values().any(|known| !known.settled);
                    look = unsettled.then(|| Instant::now() + LATER);
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// The time that goes by is no news.
    fn differs(&self, new: &Media) -> bool {
        let Some((old, at)) = &self.last else {
            return !new.players.is_empty() || new.volume.is_some();
        };
        let still = |media: &Media| {
            let mut media = media.clone();
            for player in &mut media.players {
                player.position = 0;
                player.cover.clear();
            }
            media
        };
        if still(old) != still(new) {
            return true;
        }
        let gone = at.elapsed().as_millis() as u64;
        old.players.iter().zip(&new.players).any(|(old, new)| {
            let expected = old.position + if old.playing { gone } else { 0 };
            new.position.abs_diff(expected) > 2000
        })
    }

    fn media(&mut self) -> Media {
        let current = self.manager.GetCurrentSession().ok();
        let current = current.and_then(|session| id_of(&session));
        let mut all = Vec::new();
        if let Ok(sessions) = self.manager.GetSessions() {
            for session in sessions {
                if let Some(id) = id_of(&session) {
                    self.know(&id, &session);
                    all.push(id);
                }
            }
        }
        self.sessions.retain(|id, _| all.contains(id));
        let mut players: Vec<_> = all
            .iter()
            .filter_map(|id| self.sessions.get_mut(id)?.player(id))
            .collect();
        players.sort_by_key(|p| (!p.playing, Some(&p.id) != current.as_ref()));
        players.truncate(MAX_PLAYERS);
        Media {
            players,
            volume: self.volume(),
        }
    }

    fn know(&mut self, id: &str, session: &Session) {
        if self.sessions.contains_key(id) {
            return;
        }
        let tell = || {
            let tx = self.tx.clone();
            move || drop(tx.send(Wish::Changed))
        };
        let (a, b, c) = (tell(), tell(), tell());
        let listening = session
            .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                a();
                Ok(())
            }))
            .and_then(|_| {
                session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                    b();
                    Ok(())
                }))
            })
            .and_then(|_| {
                session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                    c();
                    Ok(())
                }))
            });
        if let Err(err) = listening {
            tracing::debug!("a player says nothing: {err}");
        }
        self.sessions.insert(
            id.to_owned(),
            Known {
                session: session.clone(),
                name: name_of(id),
                song: Default::default(),
                seen: Instant::now(),
                settled: false,
                cover_id: 0,
                cover: Vec::new(),
            },
        );
    }

    fn volume(&mut self) -> Option<u32> {
        let device = default_device().ok()?;
        let id = device_name(&device).ok()?;
        if self.sound.as_ref().is_none_or(|sound| sound.device != id) {
            self.sound = Sound::new(id, &device, self.tx.clone()).ok();
        }
        let sound = self.sound.as_ref()?;
        // SAFETY: a plain question.
        let level = unsafe { sound.volume.GetMasterVolumeLevelScalar() }.ok()?;
        Some((level * 100.0).round().clamp(0.0, 100.0) as u32)
    }

    fn act(&mut self, player: &str, action: MediaAction, value: u64) {
        if action == MediaAction::Volume {
            // The program may not have looked at the sound yet.
            self.volume();
            if let Some(sound) = &self.sound {
                let level = value.min(100) as f32 / 100.0;
                // SAFETY: the level is between 0 and 1.
                let _ = unsafe {
                    sound
                        .volume
                        .SetMasterVolumeLevelScalar(level, std::ptr::null())
                };
            }
            return;
        }
        let Some(known) = self.sessions.get(player) else {
            return;
        };
        let session = &known.session;
        let done = wait(match action {
            MediaAction::Play => session.TryPlayAsync(),
            MediaAction::Pause => session.TryPauseAsync(),
            MediaAction::Next => session.TrySkipNextAsync(),
            MediaAction::Previous => session.TrySkipPreviousAsync(),
            MediaAction::Seek => {
                let ticks = i64::try_from(value).unwrap_or(0).saturating_mul(10_000);
                session.TryChangePlaybackPositionAsync(ticks)
            }
            MediaAction::Unknown | MediaAction::Volume => return,
        });
        if done != Some(true) {
            tracing::info!("the player did not take {action:?}");
        }
        let _ = self.tx.send(Wish::Changed);
    }

    /// Only what was stopped for the call goes on after it.
    fn call(&mut self, on: bool) {
        if on {
            // Also what started a moment ago.
            self.media();
            for (id, known) in &self.sessions {
                if known.is(Status::Playing) && wait(known.session.TryPauseAsync()) == Some(true) {
                    self.paused.push(id.clone());
                }
            }
        } else {
            for id in std::mem::take(&mut self.paused) {
                if let Some(known) = self.sessions.get(&id)
                    && known.is(Status::Paused)
                {
                    wait(known.session.TryPlayAsync());
                }
            }
        }
    }
}

impl Sound {
    fn new(device: String, from: &IMMDevice, tx: Sender<Wish>) -> windows::core::Result<Self> {
        let callback: IAudioEndpointVolumeCallback = Listener(tx).into();
        // SAFETY: the callback is unregistered before it goes away.
        let volume = unsafe {
            let volume: IAudioEndpointVolume = from.Activate(CLSCTX_ALL, None)?;
            volume.RegisterControlChangeNotify(&callback)?;
            volume
        };
        Ok(Self {
            device,
            volume,
            callback,
        })
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        // SAFETY: registered in `new`.
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) };
    }
}

/// Fails without one. Needs COM on this thread.
pub fn is_microphone_off() -> windows::core::Result<bool> {
    // SAFETY: a plain question.
    unsafe { microphone()?.GetMute() }.map(|off| off.as_bool())
}

pub fn flip_microphone() -> windows::core::Result<()> {
    let microphone = microphone()?;
    // SAFETY: nobody has to know who changed it.
    unsafe {
        let off = microphone.GetMute()?.as_bool();
        microphone.SetMute(!off, std::ptr::null())
    }
}

/// How loud it was, and whether it was off.
pub type Loudness = (f32, bool);

/// To at least `least`, from 0 to 1. Returns what it was.
pub fn raise_volume(least: f32) -> windows::core::Result<Loudness> {
    // SAFETY: the caller has started COM, and nobody has to know who changed it.
    unsafe {
        let volume: IAudioEndpointVolume = default_device()?.Activate(CLSCTX_ALL, None)?;
        let before = (
            volume.GetMasterVolumeLevelScalar()?,
            volume.GetMute()?.as_bool(),
        );
        volume.SetMute(false, std::ptr::null())?;
        volume.SetMasterVolumeLevelScalar(before.0.max(least), std::ptr::null())?;
        Ok(before)
    }
}

pub fn unmute() -> windows::core::Result<()> {
    // SAFETY: as above.
    unsafe {
        let volume: IAudioEndpointVolume = default_device()?.Activate(CLSCTX_ALL, None)?;
        volume.SetMute(false, std::ptr::null())
    }
}

pub fn restore_volume(before: Loudness) {
    // SAFETY: as above.
    let done = unsafe {
        default_device()
            .and_then(|device| device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
            .and_then(|volume| {
                volume.SetMasterVolumeLevelScalar(before.0, std::ptr::null())?;
                volume.SetMute(before.1, std::ptr::null())
            })
    };
    if let Err(err) = done {
        tracing::warn!("volume not restored: {err}");
    }
}

/// The one that calls use.
fn microphone() -> windows::core::Result<IAudioEndpointVolume> {
    // SAFETY: the caller has started COM.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        all.GetDefaultAudioEndpoint(eCapture, eCommunications)?
            .Activate(CLSCTX_ALL, None)
    }
}

/// What Windows calls it, which no other one has.
pub fn device_name(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: the text belongs to us, so it is freed after the copy.
    unsafe {
        let text = device.GetId()?;
        let name = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        Ok(name)
    }
}

pub fn default_device() -> windows::core::Result<IMMDevice> {
    // SAFETY: COM is ready on this thread.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        all.GetDefaultAudioEndpoint(eRender, eMultimedia)
    }
}

impl Known {
    fn is(&self, status: Status) -> bool {
        let now = self
            .session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus());
        now.is_ok_and(|now| now == status)
    }

    fn player(&mut self, id: &str) -> Option<Player> {
        let info = self.session.GetPlaybackInfo().ok()?;
        let status = info.PlaybackStatus().ok()?;
        if ![Status::Playing, Status::Paused, Status::Changing].contains(&status) {
            self.settled = true;
            return None;
        }
        let Some(about) = wait(self.session.TryGetMediaPropertiesAsync()) else {
            self.settled = true;
            return None;
        };
        let text = |text: windows::core::Result<HSTRING>| text.unwrap_or_default().to_string();
        let (title, artist) = (text(about.Title()), text(about.Artist()));
        let song = (title.clone(), artist.clone());
        if self.song != song {
            self.song = song;
            self.seen = Instant::now();
            self.settled = false;
        }
        if !self.settled {
            self.settled = self.seen.elapsed() >= LATER;
            let picture = about.Thumbnail().ok().and_then(|picture| read(&picture));
            self.cover = picture
                .and_then(|picture| pictures::small(&picture, COVER).ok())
                .unwrap_or_default();
            self.cover_id = if self.cover.is_empty() {
                0
            } else {
                let mut hasher = DefaultHasher::new();
                self.cover.hash(&mut hasher);
                hasher.finish().max(1)
            };
        }
        if title.is_empty() && artist.is_empty() {
            return None;
        }
        let playing = status == Status::Playing;
        let (position, duration) = self.time(playing);
        let can = info.Controls().ok();
        Some(Player {
            id: id.to_owned(),
            app: self.name.clone(),
            title,
            artist,
            playing,
            position,
            duration,
            can_seek: duration > 0
                && can
                    .as_ref()
                    .is_some_and(|c| c.IsPlaybackPositionEnabled().unwrap_or(false)),
            can_next: can
                .as_ref()
                .is_some_and(|c| c.IsNextEnabled().unwrap_or(false)),
            can_previous: can
                .as_ref()
                .is_some_and(|c| c.IsPreviousEnabled().unwrap_or(false)),
            cover_id: self.cover_id,
            cover: self.cover.clone(),
        })
    }

    /// Position and length in milliseconds.
    fn time(&self, playing: bool) -> (u64, u64) {
        let Ok(line) = self.session.GetTimelineProperties() else {
            return (0, 0);
        };
        let ticks = |span: windows::core::Result<windows::Foundation::TimeSpan>| {
            span.map_or(0, |span| span.Duration)
        };
        let start = ticks(line.StartTime());
        let length = ticks(line.EndTime()) - start;
        let mut position = ticks(line.Position()) - start;
        if playing {
            // SAFETY: takes nothing and cannot fail.
            let now = unsafe { GetSystemTimeAsFileTime() };
            let now = i64::from(now.dwHighDateTime) << 32 | i64::from(now.dwLowDateTime);
            let told = line.LastUpdatedTime().map_or(now, |at| at.UniversalTime);
            // Programs that never say when leave this at zero.
            if told > 0 && now > told && now - told < 36_000_000_000 * 12 {
                position += now - told;
            }
        }
        let length = length.max(0);
        let position = position.clamp(0, if length > 0 { length } else { i64::MAX });
        (position as u64 / 10_000, length as u64 / 10_000)
    }
}

fn read(picture: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
    let stream = wait(picture.OpenReadAsync())?;
    let size = u32::try_from(stream.Size().ok()?).ok()?;
    if size == 0 || size > 20_000_000 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let load = reader.LoadAsync(size).ok()?;
    let loaded = wait(load.cast::<IAsyncOperation<u32>>())?;
    let mut bytes = vec![0; loaded as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

fn id_of(session: &Session) -> Option<String> {
    Some(session.SourceAppUserModelId().ok()?.to_string())
}

/// What the start menu calls it.
fn name_of(id: &str) -> String {
    // SAFETY: Windows allocates the text, which is freed after being copied.
    let known = unsafe {
        let path = HSTRING::from(format!("shell:AppsFolder\\{id}"));
        let item: windows::core::Result<IShellItem> = SHCreateItemFromParsingName(&path, None);
        item.and_then(|item| item.GetDisplayName(SIGDN_NORMALDISPLAY))
            .map(|text| {
                let name = text.to_string().unwrap_or_default();
                CoTaskMemFree(Some(text.0.cast()));
                name
            })
    };
    known
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| {
            let name = id.rsplit(['\\', '!']).next().unwrap_or(id);
            let name = name.strip_suffix(".exe").unwrap_or(name);
            let mut letters = name.chars();
            let first = letters.next().map(|c| c.to_uppercase().to_string());
            first.unwrap_or_default() + letters.as_str()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_is_not_in_the_start_menu_still_has_a_name() {
        assert_eq!(name_of("deneme-oynatici.exe"), "Deneme-oynatici");
        assert_eq!(name_of("Bir.Paket_x!Oynat"), "Oynat");
    }
}
