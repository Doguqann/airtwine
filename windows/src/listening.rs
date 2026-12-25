//! Phones hear what this computer plays. Nothing is recorded unless one listens.

use std::{
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use airtwine_core::{DeviceId, Played, SOUND_RATE};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            Endpoints::IAudioEndpointVolume, IAudioCaptureClient, IAudioClient, WAVE_FORMAT_PCM,
            WAVEFORMATEX,
        },
        NetworkManagement::WiFi::{
            WLAN_INTERFACE_INFO, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
            WlanOpenHandle, WlanSetInterface, wlan_intf_opcode_media_streaming_mode,
        },
        System::{
            Com::CLSCTX_ALL,
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject},
        },
    },
    core::{BOOL, w},
};

use crate::{app::App, media, system};

const FRAME: usize = 4;
/// In units of 100 ns.
const BUFFER: i64 = 2_000_000;
/// In milliseconds. Windows says when there is sound, but nothing while nothing plays.
const PATIENCE: u32 = 100;
/// The sound was paused when none came for so long.
const PAUSE: Duration = Duration::from_millis(60);
/// How often it looks whether somebody still listens, and where the sound goes.
const CHECK: Duration = Duration::from_secs(1);
/// How long a phone may be away before the loudspeaker here is heard again.
const RETURN: Duration = Duration::from_secs(6);
/// After this much silence nothing is sent until there is a sound.
const SILENCE: Duration = Duration::from_millis(500);

impl App {
    pub fn on_listening(self: &Arc<Self>, id: DeviceId, on: bool) {
        let mut listeners = self.listeners.lock().unwrap();
        if on {
            listeners.push(id);
        } else if let Some(at) = listeners.iter().position(|one| *one == id) {
            listeners.swap_remove(at);
        }
        drop(listeners);
        self.changed.notify_one();
        if on && !self.recording.swap(true, Ordering::SeqCst) {
            let app = self.clone();
            thread::spawn(move || system::with_com(|| app.record()));
        }
    }

    fn hushes(&self) -> bool {
        self.settings.lock().unwrap().choices.hush_for_phones
    }

    fn is_heard(&self) -> bool {
        !self.ending.load(Ordering::SeqCst) && self.node().is_some_and(|node| node.listeners() > 0)
    }

    fn record(&self) {
        let mut task = 0;
        // SAFETY: a plain call. It ends with the thread, and without it the sound is only later.
        let _ = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) };
        loop {
            let calm = CalmWifi::new();
            while self.is_heard() {
                if let Err(err) = record(self) {
                    // No loudspeaker, or another one from now on.
                    tracing::info!("sound interrupted: {err}");
                    thread::sleep(CHECK);
                }
            }
            drop(calm);
            self.recording.store(false, Ordering::SeqCst);
            // Somebody may have come just now.
            if !self.is_heard() || self.recording.swap(true, Ordering::SeqCst) {
                return;
            }
        }
    }

    /// Before the program ends, so that the loudspeaker does not stay silent.
    pub fn stop_recording(&self) {
        self.ending.store(true, Ordering::SeqCst);
        let since = Instant::now();
        while self.recording.load(Ordering::SeqCst) && since.elapsed() < CHECK {
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// The last time this program ended while the loudspeaker was silent for a phone.
    pub fn end_old_silence(self: &Arc<Self>) {
        if self.store.is_hushed() {
            let app = self.clone();
            thread::spawn(move || {
                system::with_com(|| match media::unmute() {
                    Ok(()) => app.store.set_hushed(false),
                    Err(err) => tracing::warn!("the loudspeaker stays silent: {err}"),
                });
            });
        }
    }
}

/// Tells when there is sound.
struct Bell(HANDLE);

impl Drop for Bell {
    fn drop(&mut self) {
        // SAFETY: it is ours and nobody uses it any more.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// While it exists, Windows does not look for other Wi-Fi networks, which would hold up the sound.
struct CalmWifi(HANDLE);

impl CalmWifi {
    fn new() -> Option<Self> {
        let (mut version, mut handle) = (0, HANDLE::default());
        // SAFETY: Windows writes to both.
        if unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) } != 0 {
            // No Wi-Fi here.
            return None;
        }
        let calm = Self(handle);
        let mut list = std::ptr::null_mut();
        let on = BOOL::from(true);
        // SAFETY: the list is as long as it says, and it is freed after its last use.
        unsafe {
            if WlanEnumInterfaces(handle, None, &mut list) != 0 || list.is_null() {
                return None;
            }
            let first = (&raw const (*list).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>();
            for at in 0..(*list).dwNumberOfItems as usize {
                WlanSetInterface(
                    handle,
                    &raw const (*first.add(at)).InterfaceGuid,
                    wlan_intf_opcode_media_streaming_mode,
                    size_of::<BOOL>() as u32,
                    (&raw const on).cast(),
                    None,
                );
            }
            WlanFreeMemory(list.cast());
        }
        Some(calm)
    }
}

impl Drop for CalmWifi {
    fn drop(&mut self) {
        // SAFETY: it is ours. This also takes the setting back.
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

/// How long ago that was, on the clock that Windows uses for sound, in units of 100 ns.
fn since(time: u64) -> Duration {
    let (mut count, mut second) = (0, 1);
    // SAFETY: plain calls that cannot fail since Windows XP.
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut second);
    }
    let now = (i128::from(count) * 10_000_000 / i128::from(second.max(1))) as u64;
    Duration::from_nanos(now.saturating_sub(time) * 100)
}

/// Ends when nobody listens any more or the sound goes to another device.
fn record(app: &App) -> windows::core::Result<()> {
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 2,
        nSamplesPerSec: SOUND_RATE,
        nAvgBytesPerSec: SOUND_RATE * FRAME as u32,
        nBlockAlign: FRAME as u16,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let device = media::default_device()?;
    let name = media::device_name(&device)?;
    // SAFETY: COM is ready on this thread.
    let volume = unsafe { device.Activate(CLSCTX_ALL, None)? };
    let mut hush = Hush {
        app,
        volume,
        on: false,
        before: false,
    };
    // SAFETY: a plain call.
    let bell = Bell(unsafe { CreateEventW(None, false, false, None)? });
    // SAFETY: COM is ready on this thread, and the format and the bell outlive the calls.
    let (client, recorder) = unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            BUFFER,
            0,
            &format,
            None,
        )?;
        client.SetEventHandle(bell.0)?;
        let recorder: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        (client, recorder)
    };
    let mut checked = Instant::now();
    let mut alone: Option<Instant> = None;
    let mut heard = Instant::now();
    let mut sent: Option<Instant> = None;
    loop {
        // SAFETY: the bell lives until the end.
        unsafe { WaitForSingleObject(bell.0, PATIENCE) };
        if app.ending.load(Ordering::SeqCst) {
            return Ok(());
        }
        hush.keep(app.hushes())?;
        let (samples, time) = take(&recorder)?;
        if samples.iter().any(|byte| *byte != 0) {
            heard = Instant::now();
        }
        if let Some(node) = app.node()
            && !samples.is_empty()
            && heard.elapsed() < SILENCE
        {
            node.play(Played {
                samples,
                age: since(time),
                first: sent.is_none_or(|sent| sent.elapsed() > PAUSE),
                // Windows hands out the sound as it is before its volume counts.
                volume: loudness(&hush.volume)?,
            });
            sent = Some(Instant::now());
        }
        if checked.elapsed() > CHECK {
            checked = Instant::now();
            let moved = media::default_device().and_then(|now| media::device_name(&now))? != name;
            if app.is_heard() {
                alone = None;
            }
            // A phone that lost its Wi-Fi comes back, and until then the room stays quiet.
            let left = !app.is_heard() && alone.get_or_insert_with(Instant::now).elapsed() > RETURN;
            if moved || left {
                // SAFETY: a plain call.
                return unsafe { client.Stop() };
            }
        }
    }
}

/// Everything that was played since the last time, and when that began.
fn take(recorder: &IAudioCaptureClient) -> windows::core::Result<(Vec<u8>, u64)> {
    let mut sound = Vec::new();
    let mut began = 0;
    // SAFETY: Windows owns the buffer until it gets it back, and says how long it is.
    unsafe {
        while recorder.GetNextPacketSize()? > 0 {
            let (mut data, mut frames, mut flags, mut time) = (std::ptr::null_mut(), 0, 0, 0);
            recorder.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut time))?;
            if sound.is_empty() {
                began = time;
            }
            let length = frames as usize * FRAME;
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                sound.resize(sound.len() + length, 0);
            } else {
                sound.extend_from_slice(std::slice::from_raw_parts(data, length));
            }
            recorder.ReleaseBuffer(frames)?;
        }
    }
    Ok((sound, began))
}

/// Keeps the loudspeaker here silent while a phone listens. The volume still counts, for the phone.
struct Hush<'a> {
    app: &'a App,
    volume: IAudioEndpointVolume,
    on: bool,
    before: bool,
}

impl Hush<'_> {
    fn keep(&mut self, on: bool) -> windows::core::Result<()> {
        // Somebody looks for this computer, which has to be loud for that. What comes back
        // afterwards is what was before.
        if self.app.sought_by.lock().unwrap().is_some() {
            if let Some((_, muted)) = &mut *self.app.volume_before.lock().unwrap()
                && self.on
            {
                *muted = on || self.before;
                if !on {
                    self.on = false;
                    self.app.store.set_hushed(false);
                }
            }
            return Ok(());
        }
        // SAFETY: plain calls.
        unsafe {
            if on {
                let muted = self.volume.GetMute()?.as_bool();
                if !self.on {
                    (self.on, self.before) = (true, muted);
                    self.app.store.set_hushed(!muted);
                }
                // Making it louder ends the silence, so this comes again.
                if !muted {
                    self.volume.SetMute(true, std::ptr::null())?;
                }
            } else if self.on {
                self.volume.SetMute(self.before, std::ptr::null())?;
                self.on = false;
                self.app.store.set_hushed(false);
            }
        }
        Ok(())
    }
}

impl Drop for Hush<'_> {
    fn drop(&mut self) {
        let _ = self.keep(false);
    }
}

/// How much of the sound is left at the volume of this computer. Being muted does not count, since
/// [`Hush`] does that.
fn loudness(volume: &IAudioEndpointVolume) -> windows::core::Result<f32> {
    // SAFETY: plain calls.
    let (part, decibels) = unsafe {
        (
            volume.GetMasterVolumeLevelScalar()?,
            volume.GetMasterVolumeLevel()?,
        )
    };
    Ok(if part == 0.0 {
        0.0
    } else {
        10_f32.powf(decibels / 20.0).min(1.0)
    })
}
