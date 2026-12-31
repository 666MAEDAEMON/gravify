//! The rule for "Auto" as it was until 30 December 2026, to compare with.

use gravify_model::*;

pub fn recipe(
    a: &Uri,
    a_ms: u64,
    a_audio: Option<&TrackAudioInfo>,
    b: &Uri,
    b_ms: u64,
    b_audio: Option<&TrackAudioInfo>,
) -> TransitionRecipe {
    let tempo = |i: Option<&TrackAudioInfo>| i.and_then(|i| i.bpm);
    let most = (a_ms / 5).min(b_ms / 5).min(35_000);
    let mut o = TransitionOverlap {
        track_a_uri: a.as_str().into(),
        track_b_uri: b.as_str().into(),
        duration_ms: most.min(8000) as i32,
        ..Default::default()
    };
    let mut id = TransitionPreset::SimpleFade;
    if let (Some(x), Some(y)) = (tempo(a_audio), tempo(b_audio)) {
        (o.bpm_a, o.bpm_b) = (x as f32, y as f32);
        let near = [x / y, 2.0 * x / y, 0.5 * x / y].into_iter().find(|r| (0.92..=1.08).contains(r));
        if let Some(ratio) = near {
            let bar = 240_000.0 / x;
            let bars = [8, 4].into_iter().find(|n| f64::from(*n) * bar <= most as f64).unwrap_or(2);
            o.duration_ms = (f64::from(bars) * bar) as i32;
            (o.duration_bars, o.is_beatmatched, o.speed_b) = (Some(bars), true, Some(ratio as f32));
            let key = |i: Option<&TrackAudioInfo>| i.and_then(|i| i.key.clone()).map(|k| k.camelot);
            let fits = key(a_audio).zip(key(b_audio)).is_some_and(|(x, y)| {
                let [(n, letter), (m, other)] = [&x, &y].map(|k| k.split_at(k.len() - 1));
                camelot_compatible(&x, &y) && (n == m || letter == other)
            });
            id = if fits { TransitionPreset::EqSwap } else { TransitionPreset::BassSwap };
        }
    }
    o.start_a_ms = a_ms as i32 - o.duration_ms;
    TransitionRecipe {
        overlap: Some(o),
        preset: Some(TransitionPresetData { id, ..Default::default() }),
        ..Default::default()
    }
}
