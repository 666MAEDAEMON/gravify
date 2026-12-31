//! 6-band equalizer, mono summing, and peak limiter for the borrowed output.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const EQ_BANDS: usize = 6;
pub const EQ_FREQUENCIES: [f32; EQ_BANDS] = [60., 150., 400., 1000., 2400., 15000.];
/// As far as the sliders go. The limiter behind it keeps loud songs from clipping.
pub const EQ_MAX_DB: f32 = 12.;
const Q: f64 = 1.15;

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0. }
}

#[derive(Debug)]
pub struct EqShared {
    settings: Mutex<(bool, [f32; EQ_BANDS])>,
    version: AtomicU64,
    mono: AtomicBool,
    /// For how many buffers somebody still wants to know the level.
    asked: AtomicU32,
    /// The peak of the last buffer, as the bits of an f32.
    level: AtomicU32,
    /// Where the players tell what beat there is.
    pub beat: Arc<gravify_beat::Stage>,
}

impl Default for EqShared {
    fn default() -> Self {
        Self::new()
    }
}

impl EqShared {
    pub fn new() -> Self {
        Self {
            settings: Mutex::new((false, [0.; EQ_BANDS])),
            version: AtomicU64::new(1),
            mono: AtomicBool::new(false),
            asked: AtomicU32::new(0),
            level: AtomicU32::new(0),
            beat: Arc::default(),
        }
    }

    /// The peak of the last buffer as it was heard, after volume and limiter. It is measured only while somebody
    /// asks for it, so the first answer can be an old one.
    pub fn output_level(&self) -> f32 {
        self.asked.store(64, Ordering::Relaxed);
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    /// Plays the same on all channels.
    pub fn set_mono(&self, on: bool) {
        self.mono.store(on, Ordering::Relaxed);
    }

    pub fn is_mono(&self) -> bool {
        self.mono.load(Ordering::Relaxed)
    }

    /// Whether it is on, and the gain of each band in dB.
    pub fn settings(&self) -> (bool, [f32; EQ_BANDS]) {
        *self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set(&self, enabled: bool, gains: &[f32; EQ_BANDS]) {
        let mut guard = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        let gains = gains.map(|v| finite(v).clamp(-EQ_MAX_DB, EQ_MAX_DB));
        *guard = (enabled, gains);
        self.version.fetch_add(1, Ordering::Release);
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Biquad {
    fn peaking(fs: f32, freq: f32, db: f32) -> Self {
        let w = std::f64::consts::TAU * (freq as f64 / fs as f64).min(0.45);
        let a = 10f64.powf(db as f64 / 40.);
        let alpha = w.sin() / (2. * Q);
        let norm = 1. / (1. + alpha / a);
        Self {
            b0: (1. + alpha * a) * norm,
            b1: -2. * w.cos() * norm,
            b2: (1. - alpha * a) * norm,
            a1: -2. * w.cos() * norm,
            a2: (1. - alpha / a) * norm,
        }
    }

    /// The two filters of ITU-R BS.1770, for any sample rate.
    pub(crate) fn hearing(fs: f64) -> [Self; 2] {
        let k = (std::f64::consts::PI * 1681.974450955533 / fs).tan();
        let (high, q) = (10f64.powf(3.999843853973347 / 20.), 0.7071752369554196);
        let band = high.powf(0.4996667741545416);
        let norm = 1. / (1. + k / q + k * k);
        let head = Self {
            b0: (high + band * k / q + k * k) * norm,
            b1: 2. * (k * k - high) * norm,
            b2: (high - band * k / q + k * k) * norm,
            a1: 2. * (k * k - 1.) * norm,
            a2: (1. - k / q + k * k) * norm,
        };
        let k = (std::f64::consts::PI * 38.13547087602444 / fs).tan();
        let q = 0.5003270373238773;
        let norm = 1. / (1. + k / q + k * k);
        let ear = Self {
            b0: 1.,
            b1: -2.,
            b2: 1.,
            a1: 2. * (k * k - 1.) * norm,
            a2: (1. - k / q + k * k) * norm,
        };
        [head, ear]
    }

    pub(crate) fn lowpass(fs: f32, freq: f32, q: f32) -> Self {
        let fs = fs.max(1000.) as f64;
        let w = std::f64::consts::TAU * (freq as f64 / fs).clamp(0.0001, 0.45);
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2. * q.max(0.05) as f64);
        let norm = 1. / (1. + alpha);
        Self {
            b0: (1. - cos) * 0.5 * norm,
            b1: (1. - cos) * norm,
            b2: (1. - cos) * 0.5 * norm,
            a1: -2. * cos * norm,
            a2: (1. - alpha) * norm,
        }
    }

    pub(crate) fn highpass(fs: f32, freq: f32, q: f32) -> Self {
        let fs = fs.max(1000.) as f64;
        let w = std::f64::consts::TAU * (freq as f64 / fs).clamp(0.0001, 0.45);
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2. * q.max(0.05) as f64);
        let norm = 1. / (1. + alpha);
        Self {
            b0: (1. + cos) * 0.5 * norm,
            b1: -(1. + cos) * norm,
            b2: (1. + cos) * 0.5 * norm,
            a1: -2. * cos * norm,
            a2: (1. - alpha) * norm,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct State {
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl State {
    #[inline]
    pub(crate) fn run(&mut self, c: Biquad, x: f64) -> f64 {
        let y = c.b0 * x + c.b1 * self.x1 + c.b2 * self.x2 - c.a1 * self.y1 - c.a2 * self.y2;
        let y = if y.abs() < 1e-30 { 0. } else { y };
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

pub(crate) struct EqRuntime {
    shared: Arc<EqShared>,
    fs: f32,
    version: u64,
    enabled: bool,
    target: [f32; EQ_BANDS],
    current: [f32; EQ_BANDS],
    coeffs: [Biquad; EQ_BANDS],
    active: [usize; EQ_BANDS],
    count: usize,
    states: Vec<[State; EQ_BANDS]>,
    step: f32,
    tick: u32,
    bypass: bool,
    limit: f32,
    release: f32,
    /// The peak of this buffer so far, while somebody asks.
    heard: Option<f32>,
}

impl EqRuntime {
    pub(crate) fn new(shared: Arc<EqShared>, fs: f32, channels: usize) -> Self {
        let fs = fs.max(1000.);
        let mut rt = Self {
            shared,
            fs,
            version: 0,
            enabled: false,
            target: [0.; EQ_BANDS],
            current: [0.; EQ_BANDS],
            coeffs: [Biquad::default(); EQ_BANDS],
            active: [0; EQ_BANDS],
            count: 0,
            states: vec![[State::default(); EQ_BANDS]; channels.max(1)],
            step: 1. - (-32. / (0.009 * fs)).exp(),
            tick: 0,
            bypass: true,
            limit: 1.,
            release: 1. - (-1. / (0.100 * fs)).exp(),
            heard: None,
        };
        rt.begin_buffer();
        // An output opens for every song, and must not glide there each time.
        rt.current = rt.target;
        rt.update();
        rt.begin_buffer();
        rt
    }

    pub(crate) fn begin_buffer(&mut self) {
        if let Some(heard) = self.heard.take() {
            self.shared.level.store(heard.to_bits(), Ordering::Relaxed);
        }
        let asked = self.shared.asked.load(Ordering::Relaxed);
        if asked > 0 {
            self.heard = Some(0.);
            // Somebody who asks at this moment starts the count again.
            let _ = self.shared.asked.compare_exchange(asked, asked - 1, Ordering::Relaxed, Ordering::Relaxed);
        }
        let v = self.shared.version.load(Ordering::Acquire);
        if v != self.version {
            let next = self.shared.settings.try_lock().ok().map(|guard| *guard);
            if let Some((enabled, gains)) = next {
                self.version = v;
                self.enabled = enabled;
                self.target = if enabled { gains } else { [0.; EQ_BANDS] };
                if self.current != self.target {
                    self.update();
                }
            }
        }
        self.bypass = !self.enabled && self.count == 0 && self.current == [0.; EQ_BANDS];
    }

    fn update(&mut self) {
        self.count = 0;
        for i in 0..EQ_BANDS {
            let d = self.target[i] - self.current[i];
            let g = if d.abs() < 0.0005 {
                self.target[i]
            } else {
                self.current[i] + d * self.step
            };
            self.current[i] = g;
            if g.abs() < 0.0001 {
                for channel in &mut self.states {
                    channel[i] = State::default();
                }
            } else {
                self.active[self.count] = i;
                self.count += 1;
                self.coeffs[i] = Biquad::peaking(self.fs, EQ_FREQUENCIES[i], g);
            }
        }
    }

    #[inline]
    fn process(&mut self, channel: usize, x: f32) -> f32 {
        if channel == 0 {
            self.tick = (self.tick + 1) & 31;
            if self.tick == 0 && self.current != self.target {
                self.update();
            }
        }
        let mut y = finite(x).clamp(-16., 16.) as f64;
        let states = &mut self.states[channel];
        for &i in &self.active[..self.count] {
            y = states[i].run(self.coeffs[i], y);
        }
        y as f32
    }

    /// Zero-latency, channel-linked sample peak limiter after volume and fade.
    #[inline]
    pub(crate) fn frame(&mut self, frame: &mut [f32], volume: f32) {
        let mut peak = 0f32;
        if self.shared.mono.load(Ordering::Relaxed) && frame.len() > 1 {
            let both = frame.iter().sum::<f32>() / frame.len() as f32;
            frame.fill(both);
        }
        if self.bypass {
            for x in frame.iter_mut() {
                *x = finite(*x).clamp(-16., 16.);
            }
        } else {
            for (c, x) in frame.iter_mut().enumerate() {
                *x = self.process(c, *x);
            }
        }
        for x in frame.iter_mut() {
            *x *= volume;
            peak = peak.max(x.abs());
        }
        if self.enabled || self.count != 0 || self.limit < 1. || peak > 1. {
            self.limit += (1. - self.limit) * self.release;
            if self.limit > 0.9998 {
                self.limit = 1.;
            }
            if peak * self.limit > 1. {
                self.limit = 1. / peak;
            }
            if self.limit < 1. {
                for s in frame.iter_mut() {
                    *s = (*s * self.limit).clamp(-1., 1.);
                }
            }
        }
        if let Some(heard) = &mut self.heard {
            *heard = heard.max(peak * self.limit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_rms(fs: f32, freq: f32, eq: &mut EqRuntime, samples: usize) -> f32 {
        let mut sum = 0f64;
        let mut count = 0usize;
        for n in 0..samples {
            let x = (std::f32::consts::TAU * freq * n as f32 / fs).sin() * 0.25;
            let y = eq.process(0, x);
            if n > samples / 2 {
                sum += (y as f64) * (y as f64);
                count += 1;
            }
        }
        (sum / count.max(1) as f64).sqrt() as f32
    }

    #[test]
    fn limiter_links_channels_and_recovers() {
        let eq = Arc::new(EqShared::new());
        eq.set(true, &[0.; EQ_BANDS]);
        let mut rt = EqRuntime::new(eq, 48000., 2);
        let mut peak = [2., -0.8];
        rt.frame(&mut peak, 1.);
        assert_eq!(peak, [1., -0.4]);
        let mut next = [0.5, 0.5];
        rt.frame(&mut next, 1.);
        assert!((0.25..0.26).contains(&next[0]));
        for _ in 0..48000 {
            rt.frame(&mut [0., 0.], 1.);
        }
        rt.frame(&mut peak, 0.5);
        assert_eq!(peak, [0.5, -0.2]);
    }

    #[test]
    fn the_level_is_what_is_heard_and_only_while_somebody_asks() {
        let shared = Arc::new(EqShared::new());
        let mut rt = EqRuntime::new(shared.clone(), 48000., 2);
        rt.frame(&mut [0.5, 0.25], 1.);
        rt.begin_buffer();
        assert_eq!(shared.output_level(), 0., "nobody had asked");
        rt.begin_buffer();
        rt.frame(&mut [0.25, -0.5], 0.5);
        rt.begin_buffer();
        assert_eq!(shared.output_level(), 0.25, "after the volume");
        rt.frame(&mut [1., 0.5], 1.5);
        rt.begin_buffer();
        assert!((shared.output_level() - 1.).abs() < 1e-6, "after the limiter");
        for _ in 0..70 {
            rt.begin_buffer();
        }
        assert!(rt.heard.is_none());
    }

    #[test]
    fn mono_plays_the_same_on_both_sides() {
        let shared = Arc::new(EqShared::new());
        let mut rt = EqRuntime::new(shared.clone(), 48000., 2);
        shared.set_mono(true);
        let mut frame = [0.5, -0.1];
        rt.begin_buffer();
        rt.frame(&mut frame, 1.);
        assert_eq!(frame, [0.2, 0.2]);
    }

    #[test]
    fn a_slider_is_heard_up_to_its_ends() {
        let level = |gain: f32| {
            let shared = Arc::new(EqShared::new());
            shared.set(true, &[0., 0., 0., gain, 0., 0.]);
            let mut rt = EqRuntime::new(shared, 48000., 2);
            rt.begin_buffer();
            20. * sine_rms(48000., 1000., &mut rt, 96000).log10()
        };
        let flat = level(0.);
        for gain in [-12., -6., 6.9, 12.] {
            assert!((level(gain) - flat - gain).abs() < 0.2, "{gain}: {}", level(gain) - flat);
        }
    }

    #[test]
    fn bypass_is_transparent() {
        let shared = Arc::new(EqShared::new());
        let mut rt = EqRuntime::new(shared, 48000., 2);
        rt.begin_buffer();
        assert!(rt.bypass);
        for n in 0..1000 {
            let x = (n as f32 * 0.1).sin();
            let y = rt.process(0, x);
            assert!((x - y).abs() < 1e-6);
        }
        let mut frame = [f32::NAN, 2.];
        rt.frame(&mut frame, 1.);
        assert_eq!(frame, [0., 1.]);
    }

    #[test]
    fn peaking_band_boosts_mid_frequency_after_smoothing() {
        let shared = Arc::new(EqShared::new());
        let flat = sine_rms(
            48000.,
            1000.,
            &mut EqRuntime::new(Arc::clone(&shared), 48000., 2),
            48000,
        );
        shared.set(true, &[0., 0., 0., 6., 0., 0.]);
        let mut rt = EqRuntime::new(shared, 48000., 2);
        rt.begin_buffer();
        let boosted = sine_rms(48000., 1000., &mut rt, 96000);
        assert!(boosted > flat * 1.7, "flat={flat} boosted={boosted}");
    }

    #[test]
    fn disable_ramps_back_to_transparent() {
        let shared = Arc::new(EqShared::new());
        shared.set(true, &[6.; EQ_BANDS]);
        let mut rt = EqRuntime::new(Arc::clone(&shared), 48000., 2);
        rt.begin_buffer();
        shared.set(false, &[6.; EQ_BANDS]);
        rt.begin_buffer();
        let shaped = sine_rms(48000., 1000., &mut rt, 96000);
        let mut flat = EqRuntime::new(Arc::new(EqShared::new()), 48000., 2);
        flat.begin_buffer();
        let bypass = sine_rms(48000., 1000., &mut flat, 96000);
        assert!(
            (shaped - bypass).abs() < 0.002,
            "shaped={shaped} bypass={bypass}"
        );
    }

    #[test]
    fn cut_reduces_its_band_and_others_are_less_affected() {
        let shared = Arc::new(EqShared::new());
        let flat_hi = sine_rms(
            48000.,
            6000.,
            &mut EqRuntime::new(Arc::clone(&shared), 48000., 2),
            48000,
        );
        shared.set(true, &[0., 0., 0., -6., 0., 0.]);
        let mut rt = EqRuntime::new(shared, 48000., 2);
        rt.begin_buffer();
        let cut = sine_rms(48000., 1000., &mut rt, 96000);
        let mut rt2 = EqRuntime::new(Arc::new(EqShared::new()), 48000., 2);
        let flat_mid = sine_rms(48000., 1000., &mut rt2, 48000);
        assert!(cut < flat_mid * 0.55, "cut={cut} flat={flat_mid}");
        let mut rt3 = EqRuntime::new(Arc::new(EqShared::new()), 48000., 2);
        assert!((flat_hi - sine_rms(48000., 6000., &mut rt3, 48000)).abs() < 0.02);
    }

    /// How far two runtimes are apart while both play the same tone, from its first sample on.
    fn apart(a: &mut EqRuntime, b: &mut EqRuntime) -> f32 {
        (0..4800)
            .map(|n| (std::f32::consts::TAU * 1000. * n as f32 / 48000.).sin() * 0.25)
            .map(|x| (a.process(0, x) - b.process(0, x)).abs())
            .fold(0., f32::max)
    }

    fn after_silence(rt: &mut EqRuntime, ms: usize) {
        rt.begin_buffer();
        (0..48 * ms).for_each(|_| {
            rt.process(0, 0.);
        });
    }

    #[test]
    fn a_new_output_has_the_whole_equalizer_from_its_first_sample() {
        let shared = Arc::new(EqShared::new());
        shared.set(true, &[0., 0., 0., 6., 0., 0.]);
        let mut settled = EqRuntime::new(shared.clone(), 48000., 2);
        after_silence(&mut settled, 1000);
        let mut fresh = EqRuntime::new(shared, 48000., 2);
        fresh.begin_buffer();
        let apart = apart(&mut fresh, &mut settled);
        assert!(apart < 1e-4, "{apart}");
    }

    #[test]
    fn a_moved_slider_is_heard_at_once() {
        let shared = Arc::new(EqShared::new());
        let mut moved = EqRuntime::new(shared.clone(), 48000., 2);
        shared.set(true, &[0., 0., 0., 6., 0., 0.]);
        after_silence(&mut moved, 60);
        let mut settled = EqRuntime::new(shared, 48000., 2);
        after_silence(&mut settled, 1000);
        let apart = apart(&mut moved, &mut settled);
        assert!(apart < 1e-3, "{apart}");
    }
}
