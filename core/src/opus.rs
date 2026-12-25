//! Sound in a tenth of the data, for mobile connections. Hardly anybody hears a difference.

use std::ptr::NonNull;

use unsafe_libopus::{
    OPUS_APPLICATION_AUDIO, OPUS_APPLICATION_RESTRICTED_LOWDELAY, OPUS_OK,
    OPUS_SET_BITRATE_REQUEST, OpusDecoder, OpusEncoder, opus_decode, opus_decoder_create,
    opus_decoder_destroy, opus_encode, opus_encoder_create, opus_encoder_ctl, opus_encoder_destroy,
};

use crate::sound::SOUND_RATE;

const CHANNELS: usize = 2;
/// Bits per second.
const BITRATE: i32 = 128_000;
/// Samples per channel in one packet, a fiftieth of a second. Shorter ones need more data for headers.
pub const LONG: usize = SOUND_RATE as usize / 50;
/// Half of that, for the least delay.
pub const SHORT: usize = SOUND_RATE as usize / 100;
/// Opus allows no longer packets than 120 ms.
const LONGEST: usize = SOUND_RATE as usize * 120 / 1000;
/// Of a packet in bytes. Opus recommends this.
const MAX_PACKET: usize = 4000;

pub struct Encoder {
    state: NonNull<OpusEncoder>,
    /// [`LONG`] or [`SHORT`].
    length: usize,
    /// Does not fill a packet yet.
    waiting: Vec<i16>,
}

// SAFETY: the state is plain memory that belongs to this value alone.
unsafe impl Send for Encoder {}

impl Encoder {
    pub fn new(length: usize) -> Option<Self> {
        let mut error = OPUS_OK;
        let purpose = if length == SHORT {
            OPUS_APPLICATION_RESTRICTED_LOWDELAY
        } else {
            OPUS_APPLICATION_AUDIO
        };
        // SAFETY: `error` outlives the call, and the state is only used when there is one.
        let state =
            unsafe { opus_encoder_create(SOUND_RATE as i32, CHANNELS as i32, purpose, &mut error) };
        let state = NonNull::new(state).filter(|_| error == OPUS_OK)?;
        // SAFETY: the state was just created, and this request takes a number.
        unsafe { opus_encoder_ctl!(state.as_ptr(), OPUS_SET_BITRATE_REQUEST, BITRATE) };
        Some(Self {
            state,
            length,
            waiting: Vec::new(),
        })
    }

    /// As many packets as are full now.
    pub fn encode(&mut self, samples: &[u8]) -> Vec<Vec<u8>> {
        let samples = samples.as_chunks::<2>().0;
        self.waiting
            .extend(samples.iter().map(|two| i16::from_le_bytes(*two)));
        let mut packets = Vec::new();
        let size = self.length * CHANNELS;
        let full = self.waiting.len() / size * size;
        for piece in self.waiting[..full].chunks_exact(size) {
            let mut packet = vec![0; MAX_PACKET];
            // SAFETY: the piece has as many samples as it says, and the packet as many bytes.
            let length = unsafe {
                opus_encode(
                    self.state.as_ptr(),
                    piece.as_ptr(),
                    self.length as i32,
                    packet.as_mut_ptr(),
                    MAX_PACKET as i32,
                )
            };
            if let Ok(length @ 1..) = usize::try_from(length) {
                packet.truncate(length);
                packets.push(packet);
            }
        }
        self.waiting.drain(..full);
        packets
    }

    /// Samples per channel that did not fill a packet yet.
    pub fn waiting(&self) -> usize {
        self.waiting.len() / CHANNELS
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: nothing uses the state after this.
        unsafe { opus_encoder_destroy(self.state.as_ptr()) };
    }
}

pub struct Decoder(NonNull<OpusDecoder>);

// SAFETY: the state is plain memory that belongs to this value alone.
unsafe impl Send for Decoder {}

impl Decoder {
    pub fn new() -> Option<Self> {
        let mut error = OPUS_OK;
        // SAFETY: `error` outlives the call, and the state is only used when there is one.
        let state = unsafe { opus_decoder_create(SOUND_RATE as i32, CHANNELS as i32, &mut error) };
        NonNull::new(state).filter(|_| error == OPUS_OK).map(Self)
    }

    /// Nothing for a broken packet.
    pub fn decode(&mut self, packet: &[u8]) -> Vec<u8> {
        if packet.is_empty() || packet.len() > MAX_PACKET {
            return Vec::new();
        }
        self.run(packet, LONGEST)
    }

    /// Something that fits in the place of a packet with [`SHORT`] samples that never came.
    pub fn conceal(&mut self) -> Vec<u8> {
        self.run(&[], SHORT)
    }

    fn run(&mut self, packet: &[u8], most: usize) -> Vec<u8> {
        let mut samples = vec![0; most * CHANNELS];
        let data = if packet.is_empty() {
            std::ptr::null()
        } else {
            packet.as_ptr()
        };
        // SAFETY: both have the lengths that are given here. Opus takes no data for a lost packet.
        let length = unsafe {
            opus_decode(
                self.0.as_ptr(),
                data,
                packet.len() as i32,
                samples.as_mut_ptr(),
                most as i32,
                0,
            )
        };
        samples.truncate(usize::try_from(length).unwrap_or(0) * CHANNELS);
        samples.into_iter().flat_map(i16::to_le_bytes).collect()
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: nothing uses the state after this.
        unsafe { opus_decoder_destroy(self.0.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    /// A second of a tone, another one on the right.
    fn tone() -> Vec<i16> {
        (0..SOUND_RATE)
            .flat_map(|at| {
                [440.0, 1000.0].map(|pitch| {
                    ((f64::from(at) / f64::from(SOUND_RATE) * pitch * TAU).sin() * 9000.0) as i16
                })
            })
            .collect()
    }

    #[test]
    fn sounds_the_same_with_less_data() {
        let tone = tone();
        let bytes: Vec<u8> = tone.iter().flat_map(|one| one.to_le_bytes()).collect();
        let (mut encoder, mut decoder) = (Encoder::new(LONG).unwrap(), Decoder::new().unwrap());
        // Windows hands it over in pieces that do not fit the packets.
        let packets: Vec<_> = bytes
            .chunks(1764)
            .flat_map(|piece| encoder.encode(piece))
            .collect();
        assert_eq!(packets.len(), 50);
        let size: usize = packets.iter().map(Vec::len).sum();
        assert!(size < bytes.len() / 9, "{size} of {}", bytes.len());

        let heard: Vec<u8> = packets
            .iter()
            .flat_map(|packet| decoder.decode(packet))
            .collect();
        assert_eq!(heard.len(), bytes.len());
        let heard: Vec<i16> = heard
            .as_chunks::<2>()
            .0
            .iter()
            .map(|two| i16::from_le_bytes(*two))
            .collect();
        // It comes 6.5 ms later. The start is left out, because it fades in.
        let late = 312 * CHANNELS;
        let (mut signal, mut noise) = (0.0, 0.0);
        for at in 9600..tone.len() - late {
            let (was, is) = (f64::from(tone[at]), f64::from(heard[at + late]));
            signal += was * was;
            noise += (was - is) * (was - is);
        }
        assert!(signal / noise > 1000.0, "{}", signal / noise);
    }

    #[test]
    fn a_lost_packet_leaves_no_hole() {
        let bytes: Vec<u8> = tone().iter().flat_map(|one| one.to_le_bytes()).collect();
        let (mut encoder, mut decoder) = (Encoder::new(SHORT).unwrap(), Decoder::new().unwrap());
        let packets = encoder.encode(&bytes);
        assert_eq!(packets.len(), 100);
        for packet in &packets[..50] {
            assert_eq!(decoder.decode(packet).len(), SHORT * 4);
        }
        let instead = decoder.conceal();
        assert_eq!(instead.len(), SHORT * 4);
        let samples = instead.as_chunks::<2>().0;
        let loudest = samples
            .iter()
            .map(|two| i16::from_le_bytes(*two).unsigned_abs());
        assert!(loudest.max().unwrap() > 4000);
    }

    #[test]
    fn broken_packets_are_silent() {
        let mut decoder = Decoder::new().unwrap();
        for length in [1, 2, 3, 50, 400, MAX_PACKET + 1] {
            for first in 0..=255 {
                let mut packet = vec![0xa7; length];
                packet[0] = first;
                assert!(decoder.decode(&packet).len() <= LONGEST * 4);
            }
        }
    }
}
