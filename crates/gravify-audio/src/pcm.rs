//! Format conversion, channel mapping, latency math, and a lock-free bridge for callback-driven outputs.

use std::sync::atomic::{AtomicU64, Ordering::*};
use std::time::Duration;

/// Interleaved PCM sample encodings used by platform outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    F32Le,
    F32Be,
    S16Le,
    S16Be,
    S24Le,
    S24Be,
    /// 24-bit signed sample stored in the low 24 bits of a 32-bit word (PulseAudio S24_32).
    S24In32Le,
    S24In32Be,
    S32Le,
    S32Be,
}

impl Format {
    pub fn bytes_per_sample(self) -> usize {
        match self {
            Self::S16Le | Self::S16Be => 2,
            Self::S24Le | Self::S24Be => 3,
            Self::F32Le | Self::F32Be | Self::S24In32Le | Self::S24In32Be | Self::S32Le | Self::S32Be => 4,
        }
    }

    /// Converts interleaved stereo `f32` frames (`[-1.0, 1.0]`) into `out`, clearing `out` first.
    pub fn write_stereo(self, stereo: &[f32], out: &mut Vec<u8>) {
        out.clear();
        out.reserve(stereo.len() * self.bytes_per_sample());
        match self {
            Self::F32Le => out.extend(stereo.iter().flat_map(|s| s.to_le_bytes())),
            Self::F32Be => out.extend(stereo.iter().flat_map(|s| s.to_be_bytes())),
            Self::S16Le => out.extend(stereo.iter().flat_map(|s| to_i16(*s).to_le_bytes())),
            Self::S16Be => out.extend(stereo.iter().flat_map(|s| to_i16(*s).to_be_bytes())),
            Self::S24Le => out.extend(stereo.iter().flat_map(|s| {
                let [a, b, c, _] = to_i24(*s).to_le_bytes();
                [a, b, c]
            })),
            Self::S24Be => out.extend(stereo.iter().flat_map(|s| {
                let [_, a, b, c] = to_i24(*s).to_be_bytes();
                [a, b, c]
            })),
            Self::S24In32Le => out.extend(stereo.iter().flat_map(|s| to_i24(*s).to_le_bytes())),
            Self::S24In32Be => out.extend(stereo.iter().flat_map(|s| to_i24(*s).to_be_bytes())),
            Self::S32Le => out.extend(stereo.iter().flat_map(|s| to_i32(*s).to_le_bytes())),
            Self::S32Be => out.extend(stereo.iter().flat_map(|s| to_i32(*s).to_be_bytes())),
        }
    }
}

#[inline]
pub(crate) fn to_i16(sample: f32) -> i16 {
    (f64::from(sample) * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

#[inline]
fn to_i24(sample: f32) -> i32 {
    (f64::from(sample) * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32
}

#[inline]
fn to_i32(sample: f32) -> i32 {
    (f64::from(sample) * 2_147_483_648.0).round().clamp(-2_147_483_648.0, 2_147_483_647.0) as i32
}

/// Computes total playback latency from hardware sink latency and byte stream offsets.
/// Clamped to 10 seconds to guard against bogus server numbers.
pub(crate) fn latency_from_offsets(
    sink_usec: u64,
    write_offset: i64,
    read_offset: i64,
    bytes_per_sec: u64,
) -> Duration {
    let queued = write_offset.saturating_sub(read_offset).max(0) as u64;
    let queued_usec =
        if bytes_per_sec > 0 { (u128::from(queued) * 1_000_000 / u128::from(bytes_per_sec)) as u64 } else { 0 };
    Duration::from_micros(sink_usec.saturating_add(queued_usec).min(10_000_000))
}

/// Frames to keep ready for a device that takes `period` frames at a time: about 46 ms, but never less than two such
/// periods, as some devices take 4096 frames at once.
pub(crate) fn level(period: usize, rate: u32, capacity: usize) -> usize {
    (period * 2).max(rate as usize * 46 / 1000).min(capacity)
}

/// Lock-free single-producer, single-consumer ring of stereo `f32` frames.
/// Used to feed callback-driven outputs (CoreAudio) without locking or allocating on the audio thread.
pub(crate) struct Bridge {
    cells: Box<[AtomicU64]>,
    write: AtomicU64,
    read: AtomicU64,
}

impl Bridge {
    pub fn new(frames: usize) -> Self {
        let cap = frames.max(2).next_power_of_two();
        Self { cells: (0..cap).map(|_| AtomicU64::new(0)).collect(), write: AtomicU64::new(0), read: AtomicU64::new(0) }
    }

    pub fn capacity(&self) -> usize {
        self.cells.len()
    }

    pub fn queued(&self) -> usize {
        self.write.load(Acquire).saturating_sub(self.read.load(Acquire)) as usize
    }

    /// Frames that are missing until `level` of them are queued.
    pub fn room(&self, level: usize) -> usize {
        level.min(self.capacity()).saturating_sub(self.queued())
    }

    /// Writes as many stereo `f32` frames as fit and returns the count written.
    pub fn push(&self, stereo: &[f32]) -> usize {
        let write = self.write.load(Relaxed);
        let read = self.read.load(Acquire);
        let free = self.capacity().saturating_sub((write - read) as usize);
        let n = (stereo.len() / 2).min(free);
        let mask = self.capacity() - 1;
        for (i, f) in stereo.as_chunks::<2>().0.iter().take(n).enumerate() {
            let both = u64::from(f[0].to_bits()) << 32 | u64::from(f[1].to_bits());
            self.cells[(write as usize + i) & mask].store(both, Relaxed);
        }
        self.write.store(write + n as u64, Release);
        n
    }

    /// Reads frames into `out` (with `channels` samples per frame). Fills any shortfall with silence.
    pub fn pop_f32(&self, channels: usize, out: &mut [f32]) -> usize {
        if channels == 0 {
            return 0;
        }
        let want = out.len() / channels;
        let read = self.read.load(Relaxed);
        let write = self.write.load(Acquire);
        let n = want.min(write.saturating_sub(read) as usize);
        let mask = self.capacity() - 1;
        for i in 0..n {
            let both = self.cells[(read as usize + i) & mask].load(Relaxed);
            let l = f32::from_bits((both >> 32) as u32);
            let r = f32::from_bits(both as u32);
            let slot = &mut out[i * channels..(i + 1) * channels];
            match channels {
                1 => slot[0] = (l + r) * 0.5,
                2 => {
                    slot[0] = l;
                    slot[1] = r;
                }
                _ => {
                    slot[0] = l;
                    slot[1] = r;
                    slot[2..].fill(0.0);
                }
            }
        }
        if n < want {
            out[n * channels..].fill(0.0);
        }
        self.read.store(read + n as u64, Release);
        n
    }

    /// Same as [`Self::pop_f32`], writing `i16` samples.
    pub fn pop_i16(&self, channels: usize, out: &mut [i16]) -> usize {
        if channels == 0 {
            return 0;
        }
        let want = out.len() / channels;
        let read = self.read.load(Relaxed);
        let write = self.write.load(Acquire);
        let n = want.min(write.saturating_sub(read) as usize);
        let mask = self.capacity() - 1;
        for i in 0..n {
            let both = self.cells[(read as usize + i) & mask].load(Relaxed);
            let l = f32::from_bits((both >> 32) as u32);
            let r = f32::from_bits(both as u32);
            let slot = &mut out[i * channels..(i + 1) * channels];
            match channels {
                1 => slot[0] = to_i16((l + r) * 0.5),
                2 => {
                    slot[0] = to_i16(l);
                    slot[1] = to_i16(r);
                }
                _ => {
                    slot[0] = to_i16(l);
                    slot[1] = to_i16(r);
                    slot[2..].fill(0);
                }
            }
        }
        if n < want {
            out[n * channels..].fill(0);
        }
        self.read.store(read + n as u64, Release);
        n
    }

    /// Drops everything queued. Call only while the consumer is stopped.
    pub fn clear(&self) {
        let write = self.write.load(Acquire);
        self.read.store(write, Release);
    }

    pub fn queued_duration(&self, rate: u32) -> Duration {
        if rate == 0 {
            return Duration::ZERO;
        }
        Duration::from_secs_f64(self.queued() as f64 / f64::from(rate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_conversion_clamps_and_encodes_all_variants() {
        let samples = [-1.5, -1.0, 0.0, 0.5, 1.0, 1.5];
        let mut out = Vec::new();

        Format::F32Le.write_stereo(&samples, &mut out);
        assert_eq!(out.len(), 24);
        assert_eq!(f32::from_le_bytes(out[4..8].try_into().unwrap()), -1.0);

        Format::F32Be.write_stereo(&samples, &mut out);
        assert_eq!(f32::from_be_bytes(out[12..16].try_into().unwrap()), 0.5);

        Format::S16Le.write_stereo(&samples, &mut out);
        let s16: Vec<i16> = out.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect();
        assert_eq!(s16, [-32768, -32768, 0, 16384, 32767, 32767]);

        Format::S16Be.write_stereo(&samples, &mut out);
        let s16be: Vec<i16> = out.as_chunks::<2>().0.iter().map(|c| i16::from_be_bytes(*c)).collect();
        assert_eq!(s16be, [-32768, -32768, 0, 16384, 32767, 32767]);

        Format::S24Le.write_stereo(&[-1.0, 1.0], &mut out);
        assert_eq!(out, [0x00, 0x00, 0x80, 0xff, 0xff, 0x7f]);

        Format::S24Be.write_stereo(&[-1.0, 1.0], &mut out);
        assert_eq!(out, [0x80, 0x00, 0x00, 0x7f, 0xff, 0xff]);

        Format::S24In32Le.write_stereo(&[-1.0, 1.0], &mut out);
        let s24: Vec<i32> = out.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c)).collect();
        assert_eq!(s24, [-8_388_608, 8_388_607]);

        Format::S32Le.write_stereo(&[-1.5, 0.0, 1.5, 0.5], &mut out);
        let s32: Vec<i32> = out.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c)).collect();
        assert_eq!(s32, [i32::MIN, 0, i32::MAX, 1_073_741_824]);
    }

    #[test]
    fn channel_mapping_handles_mono_stereo_and_surround() {
        let stereo = [0.25, 0.75, -1.0, 1.0];
        let bridge = Bridge::new(4);

        bridge.push(&stereo);
        let mut mono = [9.0; 2];
        assert_eq!(bridge.pop_f32(1, &mut mono), 2);
        assert_eq!(mono, [0.5, 0.0]);

        bridge.push(&stereo);
        let mut pair = [9.0; 4];
        assert_eq!(bridge.pop_f32(2, &mut pair), 2);
        assert_eq!(pair, stereo);

        bridge.push(&stereo);
        let mut quad = [9.0; 8];
        assert_eq!(bridge.pop_f32(4, &mut quad), 2);
        assert_eq!(quad, [0.25, 0.75, 0.0, 0.0, -1.0, 1.0, 0.0, 0.0]);

        bridge.push(&stereo);
        let mut quad_i16 = [99; 8];
        assert_eq!(bridge.pop_i16(4, &mut quad_i16), 2);
        assert_eq!(quad_i16, [8192, 24576, 0, 0, -32768, 32767, 0, 0]);
    }

    #[test]
    fn latency_from_offsets_adds_sink_and_buffer_and_handles_underrun() {
        // 44100 Hz, stereo, f32 = 352_800 bytes/sec -> 35_280 bytes = 100 ms.
        let bps = 44_100 * 2 * 4;
        assert_eq!(latency_from_offsets(25_000, 35_280, 0, bps), Duration::from_millis(125));
        // Underrun (read ahead of write) contributes 0 queued time.
        assert_eq!(latency_from_offsets(20_000, 100, 500, bps), Duration::from_millis(20));
        // Clamped to 10 s.
        assert_eq!(latency_from_offsets(u64::MAX, 0, 0, bps), Duration::from_secs(10));
    }

    #[test]
    fn a_device_with_a_long_period_gets_whole_periods() {
        assert_eq!(level(512, 44100, 16384), 2028);
        assert_eq!(level(512, 96000, 16384), 4416, "the same time at another rate");
        let bridge = Bridge::new(16384);
        let level = level(4096, 44100, bridge.capacity());
        let mut out = [0.0; 4096 * 2];
        for _ in 0..8 {
            bridge.push(&vec![0.5; bridge.room(level) * 2]);
            assert_eq!(bridge.pop_f32(2, &mut out), 4096, "no hole in the sound");
        }
    }

    #[test]
    fn bridge_wraps_and_fills_silence_on_underrun() {
        let bridge = Bridge::new(4);
        assert_eq!((bridge.capacity(), bridge.room(4), bridge.queued()), (4, 4, 0));
        assert_eq!(bridge.push(&[0.25, 0.5, -0.25, -0.5, 1.0, -1.0]), 3);
        assert_eq!((bridge.queued(), bridge.room(4), bridge.room(2), bridge.room(99)), (3, 1, 0, 1));

        let mut out = [9.0; 4];
        assert_eq!(bridge.pop_f32(2, &mut out), 2);
        assert_eq!(out, [0.25, 0.5, -0.25, -0.5]);

        // Wrap around the ring boundary.
        assert_eq!(bridge.push(&[0.1, 0.2, 0.3, 0.4, 0.5, 0.6]), 3);
        assert_eq!(bridge.queued(), 4);

        let mut quad = [9.0; 20];
        assert_eq!(bridge.pop_f32(4, &mut quad), 4);
        assert_eq!(&quad[..4], &[1.0, -1.0, 0.0, 0.0]);
        assert_eq!(&quad[12..16], &[0.5, 0.6, 0.0, 0.0]);
        assert_eq!(&quad[16..20], &[0.0, 0.0, 0.0, 0.0], "shortfall is silence");
        assert_eq!(bridge.queued(), 0);

        bridge.push(&[0.5, -0.5]);
        assert_eq!(bridge.queued_duration(1000), Duration::from_millis(1));
        let mut i16_out = [99; 4];
        assert_eq!(bridge.pop_i16(2, &mut i16_out), 1);
        assert_eq!(i16_out, [16384, -16384, 0, 0]);

        bridge.push(&[0.2, 0.3, 0.4, 0.5]);
        bridge.clear();
        assert_eq!((bridge.queued(), bridge.queued_duration(44100)), (0, Duration::ZERO));
    }
}
