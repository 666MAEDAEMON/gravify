//! What "Auto" does between two songs: where one is left and the next is entered, for how long and in which way.
//! The rules are our own, see `docs/spec/playlist-mixing.md` section 9.3. The row, the editor and the player all ask here.

use crate::key_tempo::{KeyTempoSetting, PitchKey};
use crate::mixing::*;
use crate::playlist::PlaylistItemContent;
use crate::uri::{Uri, UriKind};

/// Shorter tracks are not blended.
const LEAST_TRACK_MS: u64 = 8_000;
const LONGEST_MS: f64 = 20_000.0;
/// With keys that clash, or a bend that moves the pitch: long enough to be heard, too short to hurt.
const SHORT_MS: f64 = 10_500.0;
/// Two beats that do not meet, in keys that do and in keys that do not.
const APART_MS: [f64; 2] = [10_000.0, 7_000.0];
/// The tempo of the new song is bent by at most this much, and for a long transition by at most the second. One of the
/// two players bends the pitch as well.
const BEND: [f64; 2] = [0.08, 0.03];
/// Where nothing is known about a song, its last seconds are taken for its end.
const LAST_MS: u64 = 5_000;
/// How much of a song is looked at for its beat.
const BEATS_MS: usize = 30_000;

/// Where a song begins, gets going, lets go and ends. Made once out of its waveform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outline {
    pub starts_ms: u32,
    pub opens_ms: u32,
    pub closes_ms: u32,
    pub ends_ms: u32,
    pub long_ms: u32,
    /// How much quieter it is in the seconds before it opens, in dB.
    intro: i8,
    window_ms: u32,
    /// The three bands from where it opens on, and up to where it closes.
    head: Box<[[u8; 3]]>,
    tail: Box<[[u8; 3]]>,
}

/// A bar begins at `bar_ms`, and at every fourth beat before and after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beats {
    pub bar_ms: f64,
    pub beat_ms: f64,
}

impl Beats {
    fn bar(self) -> f64 {
        4.0 * self.beat_ms
    }

    /// The bar that begins closest to `ms`.
    fn near(self, ms: f64) -> f64 {
        self.bar_ms + ((ms - self.bar_ms) / self.bar()).round() * self.bar()
    }
}

/// Where the first sound is, and where it gets as loud as most of the song. Looks no further than `most`.
fn begins(power: &[f64], loud: f64, window: usize, most: usize) -> (usize, usize) {
    let mut sums = vec![0.0; power.len() + 1];
    for (i, p) in power.iter().enumerate() {
        sums[i + 1] = sums[i] + p;
    }
    let wide = |ms: usize| (ms / window).max(1);
    let of = |from: usize, to: usize| (sums[to] - sums[from]) / (to - from).max(1) as f64;
    let mean = |from: usize, ms: usize| of(from, (from + wide(ms)).min(power.len()));
    let starts = (0..power.len()).find(|i| mean(*i, 60) > loud * 2.5e-4).unwrap_or(0);
    let over = |db: f64| {
        let least = loud * 10f64.powf(db / 10.0);
        let at = (starts..most.min(power.len())).find(|i| mean(*i, 200) >= least && mean(*i, 2000) >= least)?;
        // A single drum before it may have been loud enough. If there is a step, it stands there.
        let step = |i: &usize| mean(*i, 1000) / of(i.saturating_sub(wide(1000)), *i).max(loud * 1e-5);
        let highest = (at..(at + wide(2000)).min(power.len())).max_by(|a, b| step(a).total_cmp(&step(b)));
        highest.filter(|i| step(i) > 2.5).or(Some(at))
    };
    (starts, [-8.0, -14.0, -20.0].into_iter().find_map(over).unwrap_or(starts))
}

impl Outline {
    pub fn new(wave: &ThreeBandWaveform) -> Option<Self> {
        if !wave.is_valid() {
            return None;
        }
        let window = wave.sample_window_ms as usize;
        let square = |v: i32| f64::from(v) * f64::from(v);
        let bands = || wave.lows.iter().zip(&wave.mids).zip(&wave.highs);
        let mut power: Vec<f64> = bands().map(|((l, m), h)| square(*l) + square(*m) + square(*h)).collect();
        let count = power.len();
        let second = (1000 / window).max(1);
        let mut seconds: Vec<f64> = power.chunks(second).map(|p| p.iter().sum::<f64>() / p.len() as f64).collect();
        seconds.sort_by(f64::total_cmp);
        let loud = seconds[seconds.len() * 3 / 4];
        if loud <= 0.0 {
            return None;
        }
        let (starts, opens) = begins(&power, loud, window, count / 5);
        let before = &power[opens.saturating_sub(8 * second).max(starts)..opens];
        let quiet = before.iter().sum::<f64>() / before.len().max(1) as f64 / loud;
        power.reverse();
        // An eighth of the song may be missed at its end: the transition itself needs time as well.
        let (ends, closes) = begins(&power, loud, window, count / 8);
        let (ends, closes) = (count - ends, count - closes);
        let highest = wave.maxima();
        let part = |from: usize, to: usize| {
            let level = |v: i32, most: f32| (v as f32 / most * 255.0).clamp(0.0, 255.0) as u8;
            bands()
                .take(to)
                .skip(from)
                .map(|((l, m), h)| [level(*l, highest.0), level(*m, highest.1), level(*h, highest.2)])
                .collect()
        };
        let far = BEATS_MS / window;
        let ms = |at: usize| (at * window) as u32;
        Some(Self {
            starts_ms: ms(starts),
            opens_ms: ms(opens),
            closes_ms: ms(closes),
            ends_ms: ms(ends),
            long_ms: ms(count),
            intro: (10.0 * quiet.max(1e-9).log10()).clamp(-90.0, 0.0) as i8,
            window_ms: window as u32,
            head: part(opens, (opens + far).min(count)),
            tail: part(closes.saturating_sub(far), closes),
        })
    }

    /// The beat where the song gets going, or where it lets go. `None` if the waveform does not show one.
    pub(crate) fn beats(&self, bpm: f64, leaving: bool) -> Option<Beats> {
        let (part, from, edge) = if leaving {
            (&self.tail, f64::from(self.closes_ms) - (self.tail.len() * self.window_ms as usize) as f64, self.closes_ms)
        } else {
            (&self.head, f64::from(self.opens_ms), self.opens_ms)
        };
        let window = f64::from(self.window_ms);
        let rise = |i: usize, band: usize| f64::from(part[i][band].saturating_sub(part[i - 1][band])) / 255.0;
        let hits: Vec<(f64, f64)> = (1..part.len())
            .map(|i| (i as f64 * window, rise(i, 0) + 0.4 * rise(i, 1) + 0.3 * rise(i, 2)))
            .filter(|h| h.1 > 0.02)
            .collect();
        let all: f64 = hits.iter().map(|h| h.1).sum();
        if hits.len() < 16 || part.len() < BEATS_MS / 3 / self.window_ms as usize {
            return None;
        }
        // The hits of all beats laid over each other: at the right tempo they stand in one place.
        const PLACES: usize = 48;
        let fold = |beat: f64| {
            let mut places = [0.0; PLACES];
            for (at, hit) in &hits {
                let place = (at / beat).fract() * PLACES as f64;
                let (i, more) = (place as usize % PLACES, place.fract());
                places[i] += hit * (1.0 - more);
                places[(i + 1) % PLACES] += hit * more;
            }
            let around = |i: usize| (0..5).map(|n| places[(i + PLACES + n - 2) % PLACES]).sum::<f64>();
            let top = (0..PLACES).max_by(|a, b| around(*a).total_cmp(&around(*b))).unwrap_or(0);
            let middle = (0..5).map(|n| (n as f64 - 2.0) * places[(top + PLACES + n - 2) % PLACES]).sum::<f64>();
            (around(top), (top as f64 + middle / around(top).max(1e-9)) / PLACES as f64 * beat)
        };
        // The service rounds the tempo.
        let tempos = (-16..=16).map(|n| 60_000.0 / (bpm * (1.0 + f64::from(n) * 3e-4)));
        let (beat_ms, (strong, first)) =
            tempos.map(|beat| (beat, fold(beat))).max_by(|a, b| a.1 .0.total_cmp(&b.1 .0))?;
        // By chance a tenth of it is there.
        if strong < 0.26 * all {
            return None;
        }
        // The straight line through those hits says it more exactly than the places can.
        let mut sums = [0.0; 5];
        for (at, hit) in &hits {
            let n = ((at - first) / beat_ms).round();
            if (at - first - n * beat_ms).abs() < 0.08 * beat_ms {
                for (sum, more) in sums.iter_mut().zip([1.0, n, *at, n * n, n * at]) {
                    *sum += hit * more;
                }
            }
        }
        let [w, n, at, nn, nat] = sums;
        let line = (w * nat - n * at) / (w * nn - n * n);
        let straight = line.is_finite() && (line / beat_ms - 1.0).abs() < 2e-3;
        let (first, beat_ms) = if straight { ((at - line * n) / w, line) } else { (first, beat_ms) };
        // The first beat of a bar: deep and without a snare, and most of all where the song changes.
        let mut score = [0.0; 4];
        for (at, hit) in &hits {
            let n = (at - first) / beat_ms;
            if (n - n.round()).abs() < 0.12 {
                let deep = rise((at / window) as usize, 0);
                score[(n.round() as i64).rem_euclid(4) as usize] += 1.5 * deep - hit;
            }
        }
        let range = score.iter().fold(1e-9f64, |most, s| most.max(s.abs()));
        let n = (f64::from(edge) - from - first) / beat_ms;
        if (n - n.round()).abs() < 0.25 {
            let on = (n.round() as i64).rem_euclid(4) as usize;
            score[on] += 1.2 * range;
            score[(on + 2) % 4] += 0.4 * range;
        }
        let one = (0..4).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap_or(0);
        Some(Beats { bar_ms: from + first + one as f64 * beat_ms, beat_ms })
    }
}

/// One of the two songs, with everything that is known about it.
#[derive(Clone, Copy, Debug)]
pub struct Side<'a> {
    pub uri: &'a Uri,
    pub uid: &'a str,
    pub long_ms: u64,
    pub mix: &'a PlaylistItemMix,
    pub audio: Option<&'a TrackAudioInfo>,
    /// At which key and tempo the listener has it.
    pub tune: KeyTempoSetting,
    /// Album, disc and number.
    pub album: Option<(&'a Uri, u32, u32)>,
}

impl<'a> Side<'a> {
    /// Without what is known about its sound.
    pub fn new(uid: &'a str, content: &'a PlaylistItemContent, mix: &'a PlaylistItemMix) -> Self {
        let album = content.as_track().and_then(|t| Some((&t.album.as_ref()?.uri, t.disc_number, t.track_number)));
        let (uri, long_ms) = (content.uri(), content.duration_ms());
        Self { uri, uid, long_ms, mix, audio: None, tune: KeyTempoSetting::NEUTRAL, album }
    }

    fn blends(&self) -> bool {
        // The service cannot blend what lies on this PC and may say so. We can.
        let local = self.uri.kind() == UriKind::Local;
        let not = self.mix.not_mixable.filter(|not| !local || *not != NotMixableReason::EntityKind);
        (local || self.uri.kind() == UriKind::Track) && not.is_none() && self.long_ms >= LEAST_TRACK_MS
    }

    fn bpm(&self) -> Option<f64> {
        self.audio.and_then(|a| a.bpm).filter(|b| b.is_finite() && *b > 0.0)
    }

    /// Not if the waveform belongs to another recording.
    fn outline(&self) -> Option<&Outline> {
        let outline = self.audio?.outline.as_deref()?;
        (u64::from(outline.long_ms).abs_diff(self.long_ms) < 3_000).then_some(outline)
    }

    fn beats(&self, leaving: bool) -> Option<Beats> {
        self.outline()?;
        self.audio?.beats()[usize::from(leaving)]
    }

    fn pace(&self) -> f64 {
        f64::from(self.tune.clamped().tempo)
    }

    fn camelot(&self) -> Option<String> {
        let key = PitchKey::from_camelot(&self.audio?.key.as_ref()?.camelot)?;
        let tune = self.tune.clamped();
        let with_tempo = if tune.vinyl { 12.0 * tune.tempo.log2() } else { 0.0 };
        let steps = f32::from(tune.semitones) + f32::from(tune.cents) / 100.0 + with_tempo;
        Some(key.transposed(steps.round() as i8).camelot().to_string())
    }
}

/// The songs belong together: the next one of the same album, and no gap as far as is known.
fn belong_together(a: &Side, b: &Side) -> bool {
    let (Some((x, disc, number)), Some((y, next_disc, next))) = (a.album, b.album) else { return false };
    let edge = |o: Option<&Outline>, gap: fn(&Outline) -> u32| o.is_none_or(|o| gap(o) <= 300);
    x == y
        && disc == next_disc
        && number > 0
        && number + 1 == next
        && edge(a.outline(), |o| o.long_ms - o.closes_ms)
        && edge(b.outline(), |o| o.starts_ms)
}

/// The bass goes over in the middle each time, so that there is never one too many.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Swap,
    /// The song that goes loses its cymbals and snares, which would stumble over those of the new one.
    Filter,
    /// It rings on in its own beat over the first bars of the new one.
    Echo,
}

impl Style {
    fn preset(self) -> TransitionPresetData {
        let curve =
            |points: [(f32, f32); 4]| points.map(|(position, value)| TransitionCurvePoint { position, value }).to_vec();
        TransitionPresetData {
            id: match self {
                Self::Filter => TransitionPreset::BassSwapLowPassFilterOut,
                Self::Swap | Self::Echo => TransitionPreset::BassSwap,
            },
            fx_style_override: (self == Self::Echo).then_some(FxEffectStyle::EchoHalfOutEnd),
            // Without its bass a song is a good deal quieter, so both may be loud for most of the time.
            volume_style_override: Some(VolumeStyle::Crossfade),
            has_curve_overrides: true,
            volume_out_curve: curve([(0.0, 1.0), (0.5, 1.0), (0.7, 0.9), (1.0, 0.0)]),
            volume_in_curve: curve([(0.0, 0.0), (0.3, 0.9), (0.5, 1.0), (1.0, 1.0)]),
            ..Default::default()
        }
    }
}

/// What is played between `a` and `b` if nobody has said anything else. Nothing of `a` before `from_ms` is used, for when
/// it is already playing. `None` if the two are not blended.
pub fn auto_mix(a: &Side, b: &Side, from_ms: u64) -> Option<TransitionRecipe> {
    if !a.blends() || !b.blends() {
        return None;
    }
    let mut overlap = TransitionOverlap {
        track_a_row_id: a.uid.into(),
        track_b_row_id: b.uid.into(),
        track_a_uri: a.uri.as_str().into(),
        track_b_uri: b.uri.as_str().into(),
        bpm_a: a.bpm().unwrap_or(0.0) as f32,
        bpm_b: b.bpm().unwrap_or(0.0) as f32,
        item_speed_a: a.mix.speed(),
        item_speed_b: b.mix.speed(),
        ..Default::default()
    };
    if belong_together(a, b) {
        overlap.start_a_ms = a.long_ms as i32;
        let preset = Some(TransitionPresetData { id: TransitionPreset::None, ..Default::default() });
        return Some(TransitionRecipe {
            overlap: Some(overlap),
            preset,
            is_preset_id_override: true,
            ours: true,
            ..Default::default()
        });
    }

    let (out, into) = (a.outline(), b.outline());
    let (beats_a, beats_b) = (a.beats(true), b.beats(false));
    // How fast the new song plays so that its beat, or every second one, or two of them, meet the beat of the old one.
    let bend = beats_a.zip(beats_b).and_then(|(x, y)| {
        let at = |times: f64| y.beat_ms / x.beat_ms * times;
        let heard = |speed: &f64| (speed * a.pace() / b.pace() - 1.0).abs();
        let best = [1.0, 2.0, 0.5].map(at).into_iter().min_by(|x, y| heard(x).total_cmp(&heard(y)))?;
        (heard(&best) <= BEND[0]).then_some((best, heard(&best)))
    });
    let fits = a.camelot().zip(b.camelot()).map(|(x, y)| camelot_compatible(&x, &y));
    // Without a beat on one side there is nothing that could stumble.
    let free = (out.is_some() && beats_a.is_none()) || (into.is_some() && beats_b.is_none());
    let (style, longest) = match bend {
        Some((_, bend)) if fits == Some(true) && bend <= BEND[1] => (Style::Swap, LONGEST_MS),
        Some(_) => (Style::Swap, SHORT_MS),
        None if free && fits != Some(false) => (Style::Swap, SHORT_MS),
        None if fits == Some(false) && a.bpm().is_some() => (Style::Echo, APART_MS[1]),
        None => (Style::Filter, APART_MS[0]),
    };

    // Nothing of the last fifth of the old song and of the first fifth of the new one is safe, everything else is.
    let from = (a.long_ms as f64 * 0.8).max(from_ms as f64);
    let until = out.map_or(a.long_ms.saturating_sub(LAST_MS), |o| u64::from(o.closes_ms)) as f64;
    let end = out.map_or(a.long_ms, |o| u64::from(o.ends_ms)) as f64;
    let longest = longest.min(b.long_ms as f64 / 5.0);
    let length = |until: f64| {
        let bar = beats_a.map(Beats::bar);
        let most = longest.min(until - from + 1.0);
        // Phrases are 2, 4 or 8 bars long. Where the beats do not meet nobody counts along.
        let phrases = |n: &i32| bend.is_none() || n.count_ones() == 1;
        let bars = |bar: f64| (1..=8).rev().filter(phrases).find(|n| f64::from(*n) * bar <= most);
        match bar.and_then(|bar| bars(bar).map(|n| (f64::from(n) * bar, Some(n)))) {
            Some(whole) => whole,
            None => (longest.min(until - from), None),
        }
    };
    let on_bar = |ms: f64| beats_a.map_or(ms, |x| x.near(ms)).min(a.long_ms as f64);
    // Too late for the best place: what is left of the song is used.
    let least = 3_000.0;
    let mut until = on_bar(until);
    if until - from < least {
        until = end;
    }
    let (mut length, bars) = length(until);
    if length < 1_000.0 {
        // The song is over, and only its silence is left.
        length = (a.long_ms as f64 - from).min(longest).min(least);
        until = from + length;
    }
    if length < 500.0 {
        return None;
    }

    let speed = bend.map_or(1.0, |b| b.0);
    // An intro that is heard runs under the old song, and the new one gets going when the old one has lost its bass.
    let (starts, opens) = into.map_or((0.0, 0.0), |o| (f64::from(o.starts_ms), f64::from(o.opens_ms)));
    let lead = if into.is_some_and(|o| o.intro >= -15) { length / 2.0 * speed } else { 0.0 };
    // The closest bar, or the step where it gets loud, may be a little behind the first fifth. Silence is no loss.
    let latest = (b.long_ms as f64 / 5.0).max(starts);
    let enter = match beats_b {
        Some(y) => {
            let opens = y.near(opens);
            let bars = (lead / y.bar() + 0.01).floor().min(((opens - starts) / y.bar() + 0.1).floor()).max(0.0);
            let enter = opens - bars * y.bar();
            if enter < 0.0 {
                enter + y.bar()
            } else if enter > latest {
                (enter - y.bar()).max(0.0)
            } else {
                enter
            }
        }
        None => (opens - lead).max(starts).min(latest),
    };

    overlap.start_a_ms = (until - length).round() as i32;
    overlap.start_b_ms = enter.round() as i32;
    overlap.duration_ms = length.round() as i32;
    overlap.duration_bars = bars;
    overlap.is_beatmatched = bend.is_some();
    overlap.speed_b = bend.map(|b| b.0 as f32);
    Some(TransitionRecipe { overlap: Some(overlap), preset: Some(style.preset()), ours: true, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: f64 = 200.0;

    /// A song with a drum on each beat, a snare on every second one and a cymbal in between, `first` being the first of a
    /// bar. `gain` says how loud it is at a second.
    fn song(bpm: f64, key: &str, first: f64, gain: impl Fn(f64) -> f64) -> TrackAudioInfo {
        let beat = 60.0 / bpm.max(1.0);
        let band = |hit: &dyn Fn(f64) -> f64| -> Vec<i32> {
            let level = |t: f64| 40.0 + if bpm > 0.0 { hit((t - first) / beat) } else { 0.0 };
            // Each number stands for 20 ms, in which the drum may begin at any time.
            let mean = |i: usize| (0..10).map(|n| (i * 10 + n) as f64 / 500.0).map(|t| level(t) * gain(t)).sum::<f64>();
            (0..(LONG * 50.0) as usize).map(|i| (mean(i) / 10.0) as i32).collect()
        };
        let ring = |at: f64| (-at.rem_euclid(1.0) * beat * 12.0).exp();
        let wave = ThreeBandWaveform {
            sample_window_ms: 20,
            lows: band(&|n| 90.0 * ring(n)),
            mids: band(&|n| if n.floor() as i64 % 2 == 1 { 50.0 * ring(n) } else { 0.0 }),
            highs: band(&|n| 25.0 * ring(n + 0.5)),
            ..Default::default()
        };
        let key = Some(MusicalKey { camelot: key.into(), ..Default::default() });
        let mut info = TrackAudioInfo { bpm: (bpm > 0.0).then_some(bpm), key, ..Default::default() };
        info.set_waveform(wave.with_maxima());
        info
    }

    fn between(from: f64, to: f64) -> impl Fn(f64) -> f64 {
        move |t| f64::from(u8::from((from..to).contains(&t)))
    }

    struct Pair {
        names: [Uri; 2],
        mix: PlaylistItemMix,
    }

    impl Pair {
        fn new() -> Self {
            Self { names: ["a", "b"].map(Uri::track), mix: PlaylistItemMix::default() }
        }

        fn sides<'a>(&'a self, a: Option<&'a TrackAudioInfo>, b: Option<&'a TrackAudioInfo>) -> [Side<'a>; 2] {
            let long_ms = (LONG * 1000.0) as u64;
            [(&self.names[0], a), (&self.names[1], b)].map(|(uri, audio)| Side {
                uri,
                uid: uri.id(),
                long_ms,
                mix: &self.mix,
                audio,
                tune: KeyTempoSetting::NEUTRAL,
                album: None,
            })
        }
    }

    fn mix(a: &TrackAudioInfo, b: &TrackAudioInfo) -> (TransitionOverlap, TransitionPresetData) {
        let pair = Pair::new();
        let [a, b] = pair.sides(Some(a), Some(b));
        let recipe = auto_mix(&a, &b, 0).unwrap();
        assert_eq!(recipe.kind(), TransitionKind::Auto);
        (recipe.overlap.unwrap(), recipe.preset.unwrap())
    }

    fn end(o: &TransitionOverlap) -> f64 {
        f64::from(o.start_a_ms + o.duration_ms) / 1000.0
    }

    /// How far a place is from the first beat of a bar, in ms.
    fn off_bar(ms: f64, bpm: f64, first: f64) -> f64 {
        let bar = 240_000.0 / bpm;
        let off = (ms - first * 1000.0).rem_euclid(bar);
        off.min(bar - off)
    }

    #[test]
    fn a_song_that_fades_out_is_left_before_it_is_gone() {
        let fades = song(120.0, "8A", 0.0, |t| ((198.0 - t) / 20.0).clamp(0.0, 1.0));
        let (o, _) = mix(&fades, &song(121.0, "8A", 0.0, between(0.0, 199.0)));
        assert!((184.0..192.5).contains(&end(&o)), "the old rule went on into the silence: {}", end(&o));
        assert!(o.duration_ms >= 15_000, "{o:?}");
    }

    #[test]
    fn a_song_that_stops_is_left_with_its_last_bar() {
        let stops = song(120.0, "8A", 0.5, between(0.5, 190.5));
        let (o, preset) = mix(&stops, &song(118.0, "9A", 0.25, between(0.25, 199.0)));
        assert!((end(&o) - 190.5).abs() < 0.03, "{}", end(&o));
        assert_eq!((o.duration_bars, preset.id), (Some(8), TransitionPreset::BassSwap));
    }

    #[test]
    fn the_beats_of_both_songs_meet_and_so_do_their_bars() {
        for (x, y, times) in [(120.0, 124.0, 1.0), (128.0, 63.0, 0.5), (71.0, 140.0, 2.0), (174.0, 172.5, 1.0)] {
            let bar: f64 = 240.0 / x;
            let last = 0.33 + (187.0 / bar).floor() * bar;
            let (a, b) = (song(x, "8A", 0.33, between(0.33, last)), song(y, "8A", 0.71, between(0.71, 199.0)));
            let (o, _) = mix(&a, &b);
            assert!(o.is_beatmatched, "{x} and {y}");
            let bent = f64::from(o.speed_b.unwrap());
            assert!((bent - x * times / y).abs() < 0.001, "{x} and {y}: {bent}");
            let off = off_bar(f64::from(o.start_a_ms), x, 0.33) - off_bar(f64::from(o.start_b_ms), y, 0.71);
            assert!(off.abs() < 10.0, "{x} and {y} are {off} ms apart");
            assert!(off_bar(f64::from(o.start_a_ms), x, 0.33) < 12.0);
        }
    }

    #[test]
    fn a_long_quiet_beginning_is_passed_over_and_one_that_is_heard_runs_under_the_old_song() {
        let old = song(120.0, "8A", 0.0, between(0.0, 192.0));
        let loud_at_32 = |quiet: f64| song(120.0, "8A", 0.0, move |t| if t < 32.0 { quiet } else { 1.0 });
        let (o, _) = mix(&old, &loud_at_32(0.05));
        assert!((o.start_b_ms - 32_000).abs() < 30, "{o:?}");
        let (o, _) = mix(&old, &loud_at_32(0.3));
        assert_eq!(o.duration_bars, Some(8));
        assert!((o.start_b_ms - 24_000).abs() < 30, "it gets loud in the middle: {o:?}");
    }

    #[test]
    fn tempos_that_do_not_meet_get_no_plain_fade() {
        let a = song(116.0, "8A", 0.0, between(0.0, 192.0));
        let (o, preset) = mix(&a, &song(129.0, "9A", 0.0, between(0.0, 199.0)));
        assert!(!o.is_beatmatched && o.speed_b.is_none());
        assert_eq!(preset.id, TransitionPreset::BassSwapLowPassFilterOut);
        assert!((7_000..=10_000).contains(&o.duration_ms), "{o:?}");
        let (o, preset) = mix(&a, &song(129.0, "3B", 0.0, between(0.0, 199.0)));
        assert_eq!(preset.fx_style_override, Some(FxEffectStyle::EchoHalfOutEnd));
        assert!((5_000..=7_000).contains(&o.duration_ms), "keys that clash are heard together for less: {o:?}");
    }

    #[test]
    fn a_song_without_a_beat_is_not_said_to_have_one() {
        let (o, preset) = mix(&song(0.0, "8A", 0.0, between(0.0, 190.0)), &song(120.0, "8A", 0.0, between(0.0, 199.0)));
        assert!(!o.is_beatmatched);
        assert_eq!((o.duration_bars, preset.id), (None, TransitionPreset::BassSwap));
        assert!((9_000..=10_500).contains(&o.duration_ms), "{o:?}");
        assert!((end(&o) - 190.0).abs() < 0.3);
        // The service may name a tempo for it all the same.
        let mut pads = song(0.0, "8A", 0.0, between(0.0, 190.0));
        pads.set_bpm(Some(120.0));
        assert_eq!(pads.beats(), &[None, None]);
    }

    #[test]
    fn little_is_known_and_still_something_is_heard() {
        let pair = Pair::new();
        let known = TrackAudioInfo { bpm: Some(116.0), ..Default::default() };
        for audio in [None, Some(&known)] {
            let [a, b] = pair.sides(audio, audio);
            let o = auto_mix(&a, &b, 0).unwrap().overlap.unwrap();
            assert!(end(&o) < 196.0, "the last seconds are the end of most songs");
            assert!(o.duration_ms >= 7_000 && !o.is_beatmatched, "nobody knows where the beats are: {o:?}");
        }
    }

    #[test]
    fn the_end_of_another_recording_says_nothing() {
        let pair = Pair::new();
        let audio = song(120.0, "8A", 0.0, between(0.0, 170.0));
        let [a, b] = pair.sides(Some(&audio), None);
        let o = auto_mix(&Side { long_ms: 230_000, ..a }, &b, 0).unwrap().overlap.unwrap();
        assert!(end(&o) > 220.0, "{o:?}");
    }

    #[test]
    fn no_song_loses_more_than_a_fifth_and_what_is_no_song_is_not_blended() {
        let pair = Pair::new();
        let early = song(100.0, "8A", 0.0, |t| if t < 120.0 { 1.0 } else { 0.2 });
        let late = song(100.0, "8A", 0.0, |t| if t < 90.0 { 0.02 } else { 1.0 });
        let [a, b] = pair.sides(Some(&early), Some(&late));
        let o = auto_mix(&a, &b, 0).unwrap().overlap.unwrap();
        assert!(o.start_a_ms >= 160_000 && o.start_b_ms <= 40_000, "{o:?}");
        let short =
            auto_mix(&Side { long_ms: 20_000, audio: None, ..a }, &Side { long_ms: 20_000, audio: None, ..b }, 0);
        let o = short.unwrap().overlap.unwrap();
        assert!(o.start_a_ms >= 16_000 && o.duration_ms <= 4_000, "{o:?}");

        assert!(auto_mix(&Side { long_ms: 4_000, ..a }, &b, 0).is_none());
        let episode = Uri::episode("b");
        assert!(auto_mix(&a, &Side { uri: &episode, ..b }, 0).is_none());
        let not = PlaylistItemMix { not_mixable: Some(NotMixableReason::OptOut), ..Default::default() };
        assert!(auto_mix(&a, &Side { mix: &not, ..b }, 0).is_none());
    }

    /// The service says of a song on this PC that it is the wrong kind for a transition. For ours it is a song like others.
    #[test]
    fn a_song_on_this_pc_is_blended_like_any_other() {
        let pair = Pair::new();
        let (first, second) = (song(120.0, "8A", 0.0, |_| 1.0), song(121.0, "8A", 0.0, |_| 1.0));
        let [a, b] = pair.sides(Some(&first), Some(&second));
        let local = Uri::parse("spotify:local:Ada:Lake:Fern:200").unwrap();
        let not = |why| PlaylistItemMix { not_mixable: Some(why), ..Default::default() };
        let (kind, wish) = (not(NotMixableReason::EntityKind), not(NotMixableReason::OptOut));
        let (as_track, as_local) = (auto_mix(&a, &b, 0), auto_mix(&a, &Side { uri: &local, mix: &kind, ..b }, 0));
        let overlap =
            |mix: Option<TransitionRecipe>| mix.and_then(|mix| mix.overlap).map(|o| (o.start_a_ms, o.duration_ms));
        assert!(overlap(as_track.clone()).is_some());
        assert_eq!(overlap(as_local), overlap(as_track));
        assert!(auto_mix(&Side { uri: &local, ..a }, &Side { uri: &local, ..b }, 0).is_some());
        // For songs of the service it still counts, and so does the wish of its artist.
        assert!(auto_mix(&a, &Side { mix: &kind, ..b }, 0).is_none());
        assert!(auto_mix(&a, &Side { uri: &local, mix: &wish, ..b }, 0).is_none());
    }

    /// Spotify counts a song after half a minute or half of it. The rest of it is not lost to its two transitions.
    #[test]
    fn enough_of_a_song_is_left_between_its_two_transitions() {
        let pair = Pair::new();
        for long in (8..90).step_by(3).map(f64::from) {
            for (bpm, quiet) in [(60.0, 0.2), (61.0, 0.24), (120.0, 0.2), (0.0, 0.25)] {
                let all = song(bpm, "8A", 0.3, |t| if t < quiet * long { 0.1 } else { 1.0 });
                let mut wave = all.waveform.unwrap();
                for band in [&mut wave.lows, &mut wave.mids, &mut wave.highs] {
                    band.truncate((long * 50.0) as usize);
                }
                let mut known = TrackAudioInfo { bpm: all.bpm, key: all.key, ..Default::default() };
                known.set_waveform(wave.with_maxima());
                let long_ms = (long * 1000.0) as u64;
                let [a, b] = pair.sides(Some(&known), Some(&known)).map(|s| Side { long_ms, ..s });
                let o = auto_mix(&a, &b, 0).unwrap().overlap.unwrap();
                let why = format!("{long} s at {bpm}: {o:?}");
                assert!(f64::from(o.start_b_ms) <= long * 200.0 + 1.0, "more than a fifth is passed over, {why}");
                assert!(f64::from(o.start_a_ms) >= long * 800.0 - 1.0, "it is left too early, {why}");
                assert!(f64::from(o.start_a_ms - o.start_b_ms) >= (long * 500.0).min(30_000.0), "{why}");
            }
        }
    }

    #[test]
    fn songs_that_belong_together_stay_together() {
        let pair = Pair::new();
        let (whole, gap) = (song(120.0, "8A", 0.0, |_| 1.0), song(120.0, "8A", 0.0, between(0.0, 197.0)));
        let (album, other) = (Uri::album("x"), Uri::album("y"));
        let at = |audio, second: (&'_ Uri, u32, u32)| {
            let [a, b] = pair.sides(audio, Some(&whole));
            let second = Some((if second.0 == &album { &album } else { &other }, second.1, second.2));
            auto_mix(&Side { album: Some((&album, 1, 4)), ..a }, &Side { album: second, ..b }, 0).unwrap()
        };
        let gapless = |r: TransitionRecipe| {
            assert!(r.ours, "nobody has set it by hand");
            let none = r.overlap.as_ref().unwrap().duration_ms == 0 && r.is_preset_id_override;
            assert_eq!(none, r.kind() == TransitionKind::Preset(TransitionPreset::None), "and it says so");
            none
        };
        assert!(gapless(at(Some(&whole), (&album, 1, 5))));
        assert!(gapless(at(None, (&album, 1, 5))), "as long as nobody knows of a gap");
        assert!(!gapless(at(Some(&gap), (&album, 1, 5))));
        assert!(!gapless(at(Some(&whole), (&album, 1, 6))));
        assert!(!gapless(at(Some(&whole), (&album, 2, 5))));
        assert!(!gapless(at(Some(&whole), (&other, 1, 5))));
    }

    #[test]
    fn what_comes_late_uses_what_is_left_of_the_song() {
        let pair = Pair::new();
        let audio = song(120.0, "8A", 0.0, between(0.0, 190.0));
        let [a, b] = pair.sides(Some(&audio), Some(&audio));
        let whole = auto_mix(&a, &b, 0).unwrap();
        assert_eq!(auto_mix(&a, &b, 170_000), Some(whole), "it is not late yet");
        for (from, least) in [(180_000, 7_900), (185_000, 3_900), (188_500, 1_000), (195_000, 3_000)] {
            let o = auto_mix(&a, &b, from).unwrap().overlap.unwrap();
            assert!(o.start_a_ms as u64 >= from && o.duration_ms >= least, "from {from}: {o:?}");
        }
        assert!(auto_mix(&a, &b, 199_800).is_none());
    }

    #[test]
    fn the_key_and_tempo_of_the_listener_count() {
        let pair = Pair::new();
        let (a, b) = (song(120.0, "8A", 0.0, between(0.0, 190.0)), song(140.0, "8A", 0.0, between(0.0, 199.0)));
        let [a, b] = pair.sides(Some(&a), Some(&b));
        assert!(!auto_mix(&a, &b, 0).unwrap().overlap.unwrap().is_beatmatched);
        let slow = KeyTempoSetting { tempo: 0.86, ..KeyTempoSetting::NEUTRAL };
        let o = auto_mix(&a, &Side { tune: slow, ..b }, 0).unwrap().overlap.unwrap();
        assert!(o.is_beatmatched);
        // The player puts both paces on top of it.
        assert!((f64::from(o.speed_b.unwrap()) - 120.0 / 140.0).abs() < 0.001);
        let higher = KeyTempoSetting { semitones: 1, ..slow };
        let o = auto_mix(&a, &Side { tune: higher, ..b }, 0).unwrap().overlap.unwrap();
        assert_eq!(o.duration_bars, Some(4), "one of them is a semitone higher now, and they clash");
    }

    #[test]
    fn keys_go_together_that_share_six_of_seven_notes() {
        for (a, b, fits) in [
            ("8A", "8A", true),
            ("8A", "8B", true),
            ("12A", "1A", true),
            ("8B", "9A", true),
            ("8A", "10A", false),
            ("8A", "", false),
        ] {
            assert_eq!(camelot_compatible(a, b), fits, "{a} and {b}");
        }
    }
}
