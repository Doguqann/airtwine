//! Phones hear what this computer plays. Nothing is recorded unless one listens.

use std::{
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use airtwine_core::{DeviceId, Node, SOUND_RATE};
use windows::Win32::{
    Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient,
        IAudioClient, WAVE_FORMAT_PCM, WAVEFORMATEX,
    },
    System::Com::CLSCTX_ALL,
};

use crate::{app::App, media, system};

const FRAME: usize = 4;
/// In units of 100 ns.
const BUFFER: i64 = 2_000_000;
const PAUSE: Duration = Duration::from_millis(8);
/// How often it looks whether somebody still listens, and where the sound goes.
const CHECK: Duration = Duration::from_secs(1);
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

    fn record(&self) {
        let is_heard = || self.node().filter(|node| node.listeners() > 0);
        loop {
            while let Some(node) = is_heard() {
                if let Err(err) = record(node) {
                    // No loudspeaker, or another one from now on.
                    tracing::info!("sound interrupted: {err}");
                    thread::sleep(CHECK);
                }
            }
            self.recording.store(false, Ordering::SeqCst);
            // Somebody may have come just now.
            if is_heard().is_none() || self.recording.swap(true, Ordering::SeqCst) {
                return;
            }
        }
    }
}

/// Ends when nobody listens any more or the sound goes to another device.
fn record(node: &Node) -> windows::core::Result<()> {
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
    // SAFETY: COM is ready on this thread, and the format outlives the call.
    let (client, recorder) = unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            BUFFER,
            0,
            &format,
            None,
        )?;
        let recorder: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        (client, recorder)
    };
    let mut checked = Instant::now();
    let mut heard = Instant::now();
    loop {
        thread::sleep(PAUSE);
        let sound = take(&recorder)?;
        if sound.iter().any(|byte| *byte != 0) {
            heard = Instant::now();
        }
        if !sound.is_empty() && heard.elapsed() < SILENCE {
            node.play(sound);
        }
        if checked.elapsed() > CHECK {
            checked = Instant::now();
            let moved = media::default_device().and_then(|now| media::device_name(&now))? != name;
            if moved || node.listeners() == 0 {
                // SAFETY: a plain call.
                return unsafe { client.Stop() };
            }
        }
    }
}

/// Everything that was played since the last time.
fn take(recorder: &IAudioCaptureClient) -> windows::core::Result<Vec<u8>> {
    let mut sound = Vec::new();
    // SAFETY: Windows owns the buffer until it gets it back, and says how long it is.
    unsafe {
        while recorder.GetNextPacketSize()? > 0 {
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
            recorder.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
            let length = frames as usize * FRAME;
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                sound.resize(sound.len() + length, 0);
            } else {
                sound.extend_from_slice(std::slice::from_raw_parts(data, length));
            }
            recorder.ReleaseBuffer(frames)?;
        }
    }
    Ok(sound)
}
