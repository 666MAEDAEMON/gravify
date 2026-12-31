//! Maps Spotify's `TransitionRecipe` (`docs/spec/playlist-mixing.md` §4.3) to `rustify_audio::Blend`.
//!
//! Every server field or enum variant that `rustify_audio::Blend` cannot faithfully represent is recorded in
//! [`BlendMapping::missing`] rather than silently approximated.

use gravify_model::{
    EqStyle, FilterFxStyle, FxEffectStyle, LoopingStyle, TransitionCurvePoint, TransitionPreset, TransitionRecipe,
    VolumeStyle,
};
use rustify_audio::{Blend, Curve, EqBlend, FilterBlend, VolumeBlend};

const CURVE_POINTS: usize = 8;

/// Specific server transition features that `rustify_audio::Blend` does not support or cannot faithfully derive.
#[derive(Clone, Debug, PartialEq)]
pub enum UnmappedFeature {
    /// `overlap.speed_a != 1.0`: `Blend` only adjusts incoming track speed (`speed`), not outgoing speed.
    OutgoingSpeed(f32),
    /// `overlap.item_speed_a != 1.0` or `item_speed_b != 1.0`: per-item playlist speed overrides are not wired.
    ItemSpeedOverride { a: f64, b: f64 },
    /// Preset whose exact ingredient curves come from Spotify's internal `automixClient` catalog rather than the recipe.
    PresetCatalogDefinition(TransitionPreset),
    /// Volume style with no matching `VolumeBlend` variant.
    VolumeStyle(VolumeStyle),
    /// EQ style with no matching `EqBlend` variant.
    EqStyle(EqStyle),
    /// Legacy `filter_fx_style_override` value with no `FilterBlend` equivalent.
    FilterFxStyle(FilterFxStyle),
    /// FX style (`echo_*` / `reverb_*`) applied with default DSP gains because Spotify's internal DSP parameters are unconfirmed.
    FxDspParametersUnconfirmed(FxEffectStyle),
    /// Looping or FX style required outgoing `bpm_a`, which was absent or non-positive.
    MissingBpmForTempoEffect,
    /// Hand-drawn curve had more than `CURVE_POINTS` (8) control points, and those that matter least were left out.
    CurvePointsTruncated { lane: &'static str, count: usize },
}

/// Result of converting a server [`TransitionRecipe`] into a [`rustify_audio::Blend`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlendMapping {
    /// Mapped blend ready for `PlayerCommand::SetMix`, if an overlap should play.
    pub blend: Option<Blend>,
    /// True when the recipe explicitly disables any transition (`TransitionPreset::None` or zero overlap duration),
    /// suppressing the global crossfade fallback.
    pub disable_crossfade: bool,
    /// Server fields/styles that do not map cleanly to `rustify_audio::Blend`.
    pub missing: Vec<UnmappedFeature>,
}

/// Leaves out the points that are missed least: always the one closest to the line between its neighbours.
fn thin(points: &mut Vec<(f32, f32)>) {
    let far = |w: &[(f32, f32)]| {
        let [a, b, c] = [w[0], w[1], w[2]];
        let line = if c.0 > a.0 { a.1 + (c.1 - a.1) * (b.0 - a.0) / (c.0 - a.0) } else { a.1 };
        (b.1 - line).abs()
    };
    while points.len() > CURVE_POINTS {
        let least = points.windows(3).enumerate().min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
        points.remove(least.map_or(1, |(i, _)| i + 1));
    }
}

fn map_curve(lane: &'static str, pts: &[TransitionCurvePoint], missing: &mut Vec<UnmappedFeature>) -> Curve {
    if pts.len() < 2 {
        return Curve::default();
    }
    if pts.len() > CURVE_POINTS {
        missing.push(UnmappedFeature::CurvePointsTruncated { lane, count: pts.len() });
    }
    let mut pairs: Vec<(f32, f32)> = pts.iter().map(|p| (p.position, p.value)).collect();
    thin(&mut pairs);
    Curve::from_points(&pairs)
}

/// The same transition between songs that are played at `paces`. The places in the songs stay, and the time in between
/// goes by the first song, as its beats do.
pub fn at_paces(mut blend: Blend, paces: [f32; 2]) -> Blend {
    let [first, second] = paces.map(f64::from);
    let time = |ms: f64| (ms / first).round();
    blend.length_ms = time(blend.length_ms as f64) as u64;
    blend.loop_ms = time(f64::from(blend.loop_ms)) as u32;
    blend.echo_ms = time(f64::from(blend.echo_ms)) as u32;
    // Without a common beat it is just a speed, and the song has one of its own.
    if blend.bars > 0 || blend.speed != 1.0 {
        blend.speed = (f64::from(blend.speed) * first / second) as f32;
    }
    if !(0.9..=1.1).contains(&blend.speed) {
        (blend.speed, blend.bars) = (1.0, 0);
    }
    blend
}

/// Converts a decoded [`TransitionRecipe`] into a [`BlendMapping`] for tracks of lengths `from_ms` and `to_ms`.
pub fn recipe_to_blend(recipe: &TransitionRecipe, from_ms: u64, to_ms: u64) -> BlendMapping {
    let mut out = BlendMapping::default();

    let is_explicit_none = recipe
        .preset
        .as_ref()
        .is_some_and(|p| p.id == TransitionPreset::None && !p.has_overrides() && recipe.is_preset_id_override);
    if is_explicit_none {
        out.disable_crossfade = true;
        return out;
    }

    let Some(overlap) = &recipe.overlap else {
        return out;
    };
    if overlap.duration_ms <= 0 {
        out.disable_crossfade = true;
        return out;
    }

    let leave_ms = overlap.start_a_ms.max(0) as u64;
    let enter_ms = overlap.start_b_ms.max(0) as u64;
    let mut length_ms = overlap.duration_ms as u64;
    if from_ms > 0 {
        length_ms = length_ms.min(from_ms.saturating_sub(leave_ms));
    }
    if to_ms > 0 {
        length_ms = length_ms.min(to_ms.saturating_sub(enter_ms));
    }
    if length_ms == 0 {
        out.disable_crossfade = true;
        return out;
    }

    if let Some(sa) = overlap.speed_a.filter(|s| s.is_finite() && (*s - 1.0).abs() > 0.001) {
        out.missing.push(UnmappedFeature::OutgoingSpeed(sa));
    }
    let norm_speed = |s: f64| if s.is_finite() && s > 0.0 { s } else { 1.0 };
    let (isa, isb) = (norm_speed(overlap.item_speed_a), norm_speed(overlap.item_speed_b));
    if (isa - 1.0).abs() > 0.001 || (isb - 1.0).abs() > 0.001 {
        out.missing.push(UnmappedFeature::ItemSpeedOverride { a: isa, b: isb });
    }

    let speed = if overlap.is_beatmatched {
        // Whether that is too much is known when the tempos of the listener are: see `at_paces`.
        overlap.speed_b.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0)
    } else {
        1.0
    };
    let bars = if overlap.is_beatmatched {
        overlap.duration_bars.filter(|&b| b > 0).map_or(0, |b| b.min(u8::MAX as i32) as u8)
    } else {
        0
    };

    let mut blend = Blend { leave_ms, enter_ms, length_ms, bars, speed, ..Blend::default() };

    let beat_ms = (overlap.bpm_a.is_finite() && overlap.bpm_a > 0.0).then(|| 60_000.0 / overlap.bpm_a);

    if let Some(preset) = &recipe.preset {
        // Base preset defaults when explicit ingredient overrides are absent.
        match preset.id {
            TransitionPreset::None | TransitionPreset::SimpleFade => {
                blend.volume = VolumeBlend::Smooth;
            }
            TransitionPreset::SimpleCut => {
                blend.volume = VolumeBlend::Cut;
            }
            TransitionPreset::EqSwap => {
                blend.eq = EqBlend::EqSwap;
            }
            TransitionPreset::BassSwap => {
                blend.eq = EqBlend::BassSwap;
            }
            TransitionPreset::BassSwapAtEnd => {
                blend.eq = EqBlend::BassSwapAtEnd;
            }
            TransitionPreset::BassSwapFilterIn => {
                blend.eq = EqBlend::BassSwap;
                blend.filter = FilterBlend::HighPassIn;
            }
            TransitionPreset::BassSwapFilterOut => {
                blend.eq = EqBlend::BassSwap;
                blend.filter = FilterBlend::HighPass;
            }
            TransitionPreset::BassSwapLowPassFilterIn => {
                blend.eq = EqBlend::BassSwap;
                blend.filter = FilterBlend::LowPassIn;
            }
            TransitionPreset::BassSwapLowPassFilterOut => {
                blend.eq = EqBlend::BassSwap;
                blend.filter = FilterBlend::LowPass;
            }
            TransitionPreset::FilterFadeIn => {
                blend.filter = FilterBlend::HighPassIn;
            }
            TransitionPreset::FilterFadeOut => {
                blend.filter = FilterBlend::HighPass;
            }
            TransitionPreset::FilterFadeInOut => {
                blend.filter = FilterBlend::HighPassInHighPass;
            }
            TransitionPreset::LowPassFilterFadeInOut => {
                blend.filter = FilterBlend::LowPassInLowPass;
            }
            // Presets whose multi-ingredient DSP definitions live in Spotify's internal automixClient catalog.
            other @ (TransitionPreset::BassSwapEcho
            | TransitionPreset::BassAndMidSwap
            | TransitionPreset::ReverbCut
            | TransitionPreset::RiserCut
            | TransitionPreset::ReverbRiserCut
            | TransitionPreset::EchoCut
            | TransitionPreset::Dissolve
            | TransitionPreset::Surge
            | TransitionPreset::Afterglow
            | TransitionPreset::Unknown) => {
                if !preset.has_overrides() {
                    out.missing.push(UnmappedFeature::PresetCatalogDefinition(other));
                }
            }
        }

        // Explicit style overrides take precedence over preset defaults.
        if let Some(vol) = preset.volume_style_override {
            match vol {
                VolumeStyle::None | VolumeStyle::CrossShape => blend.volume = VolumeBlend::Smooth,
                VolumeStyle::Crossfade => blend.volume = VolumeBlend::Linear,
                VolumeStyle::FullOverlap => blend.volume = VolumeBlend::Overlap,
                VolumeStyle::Cut => blend.volume = VolumeBlend::Cut,
                VolumeStyle::SlowInSlowOut => blend.volume = VolumeBlend::FadeInFadeOut,
                VolumeStyle::FastInAtStartSlowOut => blend.volume = VolumeBlend::CutInFadeOut,
                VolumeStyle::SlowInFastOutAtEnd => blend.volume = VolumeBlend::FadeInCutOut,
                VolumeStyle::SlowInSemiFastOutAtEnd => blend.volume = VolumeBlend::FadeInFastOut,
                VolumeStyle::SlowInFastOut => blend.volume = VolumeBlend::SlowInFastOut,
                VolumeStyle::Switcheroo => blend.volume = VolumeBlend::Switcheroo,
                other @ (VolumeStyle::FastInSlowOut | VolumeStyle::Unknown) => {
                    out.missing.push(UnmappedFeature::VolumeStyle(other));
                }
            }
        }

        if let Some(eq) = preset.eq_style_override {
            match eq {
                EqStyle::None => blend.eq = EqBlend::None,
                EqStyle::EqSwap => blend.eq = EqBlend::EqSwap,
                EqStyle::BassSwap => blend.eq = EqBlend::BassSwap,
                EqStyle::BassSwapAtEnd => blend.eq = EqBlend::BassSwapAtEnd,
                EqStyle::BassSwapAtStart => blend.eq = EqBlend::BassSwapAtStart,
                EqStyle::BassCuts => blend.eq = EqBlend::BassCuts,
                EqStyle::NoBass => blend.eq = EqBlend::NoBass,
                EqStyle::StartFadeOut => blend.eq = EqBlend::StartFadeOut,
                EqStyle::BassFadeOut => blend.eq = EqBlend::BassFadeOut,
                other => out.missing.push(UnmappedFeature::EqStyle(other)),
            }
        }

        if let Some(filter) = preset.filter_fx_style_override {
            match filter {
                FilterFxStyle::None => blend.filter = FilterBlend::None,
                FilterFxStyle::LowPassFilterOut => blend.filter = FilterBlend::LowPass,
                FilterFxStyle::FilterOut => blend.filter = FilterBlend::HighPass,
                FilterFxStyle::LowPassFilterIn => blend.filter = FilterBlend::LowPassIn,
                FilterFxStyle::FilterIn => blend.filter = FilterBlend::HighPassIn,
                FilterFxStyle::LowPassFilterInLowPassFilterOut => blend.filter = FilterBlend::LowPassInLowPass,
                FilterFxStyle::LowPassFilterInFilterOut => blend.filter = FilterBlend::LowPassInHighPass,
                FilterFxStyle::FilterInFilterOut => blend.filter = FilterBlend::HighPassInHighPass,
                FilterFxStyle::FilterInLowPassFilterOut => blend.filter = FilterBlend::HighPassInLowPass,
                FilterFxStyle::HighPassFilterHalfOut => blend.filter = FilterBlend::HighPassHalf,
                FilterFxStyle::NoiseOutEnd => blend.filter = FilterBlend::NoiseOutEnd,
                other => out.missing.push(UnmappedFeature::FilterFxStyle(other)),
            }
        }

        if let Some(fx) = preset.fx_style_override {
            match fx {
                FxEffectStyle::None => {}
                FxEffectStyle::ReverbOutCentre => {
                    blend.reverb_amount = 0.5;
                    blend.reverb_centre = true;
                    out.missing.push(UnmappedFeature::FxDspParametersUnconfirmed(fx));
                }
                FxEffectStyle::ReverbCutEnd => {
                    blend.reverb_amount = 0.5;
                    blend.reverb_cut = true;
                    out.missing.push(UnmappedFeature::FxDspParametersUnconfirmed(fx));
                }
                FxEffectStyle::ReverbOutEnd => {
                    blend.reverb_amount = 0.5;
                    out.missing.push(UnmappedFeature::FxDspParametersUnconfirmed(fx));
                }
                FxEffectStyle::EchoHalfCutEnd
                | FxEffectStyle::EchoHalfOutEnd
                | FxEffectStyle::Echo3QCutEnd
                | FxEffectStyle::Echo3QOutEnd
                | FxEffectStyle::Echo1CutEnd
                | FxEffectStyle::Echo1OutEnd
                | FxEffectStyle::DelayHalfCutEnd
                | FxEffectStyle::Delay3QCutEnd => {
                    if let Some(bms) = beat_ms {
                        let (beats, feedback, cut) = match fx {
                            FxEffectStyle::EchoHalfCutEnd => (0.5, 0.4, true),
                            FxEffectStyle::EchoHalfOutEnd => (0.5, 0.4, false),
                            FxEffectStyle::Echo3QCutEnd => (0.75, 0.4, true),
                            FxEffectStyle::Echo3QOutEnd => (0.75, 0.4, false),
                            FxEffectStyle::Echo1CutEnd => (1.0, 0.4, true),
                            FxEffectStyle::Echo1OutEnd => (1.0, 0.4, false),
                            FxEffectStyle::DelayHalfCutEnd => (0.5, 0.0, true),
                            FxEffectStyle::Delay3QCutEnd => (0.75, 0.0, true),
                            _ => (0.5, 0.0, false),
                        };
                        blend.echo_ms = (bms * beats).round() as u32;
                        blend.echo_amount = 0.5;
                        blend.echo_feedback = feedback;
                        blend.echo_cut = cut;
                        out.missing.push(UnmappedFeature::FxDspParametersUnconfirmed(fx));
                    } else {
                        out.missing.push(UnmappedFeature::MissingBpmForTempoEffect);
                    }
                }
                FxEffectStyle::Unknown => {
                    out.missing.push(UnmappedFeature::FxDspParametersUnconfirmed(fx));
                }
            }
        }

        if let Some(looping) = preset.looping_style_override {
            match looping {
                LoopingStyle::None => {}
                LoopingStyle::OneBeat
                | LoopingStyle::TwoBeat
                | LoopingStyle::FourBeat
                | LoopingStyle::EightBeat
                | LoopingStyle::SixteenBeat
                | LoopingStyle::HalvingEnd => {
                    if let Some(bms) = beat_ms {
                        let (beats, halve) = match looping {
                            LoopingStyle::OneBeat => (1.0, false),
                            LoopingStyle::TwoBeat => (2.0, false),
                            LoopingStyle::FourBeat => (4.0, false),
                            LoopingStyle::EightBeat => (8.0, false),
                            LoopingStyle::SixteenBeat => (16.0, false),
                            LoopingStyle::HalvingEnd => (4.0, true),
                            _ => (0.0, false),
                        };
                        blend.loop_ms = (bms * beats).round() as u32;
                        blend.halve_loop = halve;
                    } else {
                        out.missing.push(UnmappedFeature::MissingBpmForTempoEffect);
                    }
                }
                LoopingStyle::Unknown => {}
            }
        }

        blend.volume_out = map_curve("volume_out", &preset.volume_out_curve, &mut out.missing);
        blend.volume_in = map_curve("volume_in", &preset.volume_in_curve, &mut out.missing);
        blend.eq_out = map_curve("eq_out", &preset.eq_out_curve, &mut out.missing);
        blend.eq_in = map_curve("eq_in", &preset.eq_in_curve, &mut out.missing);
        blend.filter_out = map_curve("filter_out", &preset.filter_out_curve, &mut out.missing);
        blend.filter_in = map_curve("filter_in", &preset.filter_in_curve, &mut out.missing);
    }

    out.blend = Some(blend);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::{TransitionOverlap, TransitionPresetData};

    #[test]
    fn a_transition_keeps_its_place_and_its_beat_at_another_tempo() {
        let blend = Blend {
            leave_ms: 100_000,
            enter_ms: 4000,
            length_ms: 8000,
            loop_ms: 500,
            echo_ms: 250,
            bars: 4,
            speed: 1.02,
            ..Default::default()
        };
        assert_eq!(at_paces(blend, [1., 1.]), blend);
        let fast = at_paces(blend, [1.25, 1.25]);
        assert_eq!((fast.leave_ms, fast.enter_ms), (100_000, 4000));
        assert_eq!((fast.length_ms, fast.loop_ms, fast.echo_ms, fast.bars), (6400, 400, 200, 4));
        assert!((fast.speed - 1.02).abs() < 1e-6, "both are faster, so nothing is between them");
        assert!((at_paces(blend, [1.05, 1.]).speed - 1.071).abs() < 1e-5, "the next one follows the beat");
        let apart = at_paces(blend, [0.5, 1.]);
        assert_eq!((apart.speed, apart.bars, apart.length_ms), (1., 0, 16_000), "too far apart for one beat");
        let free = at_paces(Blend { bars: 0, speed: 1., ..blend }, [1.05, 1.]);
        assert_eq!(free.speed, 1., "a transition without a beat bends nothing");
    }

    /// With Key & tempo the listener may have brought both to one beat. The recipe names the bend without that.
    #[test]
    fn songs_that_the_listener_brought_to_one_beat_keep_it() {
        let recipe = |speed_b| TransitionRecipe {
            overlap: Some(TransitionOverlap {
                start_a_ms: 170_000,
                duration_ms: 16_000,
                speed_b: Some(speed_b),
                duration_bars: Some(8),
                is_beatmatched: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let at = |speed, paces| at_paces(recipe_to_blend(&recipe(speed), 200_000, 200_000).blend.unwrap(), paces);
        let slow = at(120.0 / 140.0, [1.0, 0.86]);
        assert!((slow.speed - 0.9967).abs() < 1e-3 && slow.bars == 8, "{slow:?}");
        let fast = at(1.4, [1.0, 1.4]);
        assert!((fast.speed - 1.0).abs() < 1e-3 && fast.bars == 8, "{fast:?}");
        let apart = at(120.0 / 140.0, [1.0, 1.0]);
        assert_eq!((apart.speed, apart.bars), (1.0, 0), "too far apart for one beat");
        for odd in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(at(odd, [1.0, 1.0]).speed, 1.0);
        }
    }

    #[test]
    fn maps_beatmatched_recipe_styles_and_curves_into_blend() {
        let recipe = TransitionRecipe {
            overlap: Some(TransitionOverlap {
                start_a_ms: 170_000,
                start_b_ms: 6_000,
                duration_ms: 16_000,
                speed_a: Some(1.0),
                speed_b: Some(1.03),
                duration_bars: Some(8),
                is_beatmatched: true,
                bpm_a: 120.0,
                bpm_b: 116.5,
                item_speed_a: 1.0,
                item_speed_b: 1.0,
                ..Default::default()
            }),
            preset: Some(TransitionPresetData {
                id: TransitionPreset::BassSwapLowPassFilterIn,
                volume_style_override: Some(VolumeStyle::FullOverlap),
                eq_style_override: Some(EqStyle::BassSwapAtEnd),
                filter_fx_style_override: Some(FilterFxStyle::LowPassFilterIn),
                looping_style_override: Some(LoopingStyle::FourBeat),
                volume_out_curve: vec![
                    TransitionCurvePoint { position: 0.0, value: 1.0 },
                    TransitionCurvePoint { position: 1.0, value: 0.0 },
                ],
                ..Default::default()
            }),
            is_preset_id_override: true,
            ..Default::default()
        };

        let mapped = recipe_to_blend(&recipe, 200_000, 180_000);
        assert!(!mapped.disable_crossfade);
        assert!(mapped.missing.is_empty());
        let b = mapped.blend.expect("mapped blend");
        assert_eq!(b.leave_ms, 170_000);
        assert_eq!(b.enter_ms, 6_000);
        assert_eq!(b.length_ms, 16_000);
        assert_eq!(b.bars, 8);
        assert!((b.speed - 1.03).abs() < 1e-6);
        assert_eq!(b.volume, VolumeBlend::Overlap);
        assert_eq!(b.eq, EqBlend::BassSwapAtEnd);
        assert_eq!(b.filter, FilterBlend::LowPassIn);
        assert_eq!(b.loop_ms, 2_000);
        assert!(b.volume_out.is_active());
    }

    /// Bent curves of the official client come as many short lines.
    #[test]
    fn a_curve_with_many_points_keeps_its_ends_and_its_shape() {
        let height = |n: f32| 1.0 - n * n * (3.0 - 2.0 * n);
        let mut points: Vec<_> = (0..=12).map(|i| i as f32 / 12.0).map(|n| (n, height(n))).collect();
        thin(&mut points);
        assert_eq!((points.len(), points[0], points[7]), (CURVE_POINTS, (0.0, 1.0), (1.0, 0.0)));
        for n in 0..=100 {
            let at = n as f32 / 100.0;
            let i = points.iter().rposition(|p| p.0 <= at).unwrap().min(points.len() - 2);
            let (a, b) = (points[i], points[i + 1]);
            let got = a.1 + (b.1 - a.1) * (at - a.0) / (b.0 - a.0);
            assert!((got - height(at)).abs() < 0.03, "{got} at {at}");
        }
    }

    #[test]
    fn none_preset_disables_crossfade_fallback() {
        let recipe = TransitionRecipe {
            overlap: Some(TransitionOverlap { start_a_ms: 180_000, duration_ms: 0, ..Default::default() }),
            preset: Some(TransitionPresetData { id: TransitionPreset::None, ..Default::default() }),
            is_preset_id_override: true,
            ..Default::default()
        };
        let mapped = recipe_to_blend(&recipe, 200_000, 200_000);
        assert!(mapped.blend.is_none());
        assert!(mapped.disable_crossfade);
    }

    #[test]
    fn unmapped_server_fields_are_reported_explicitly() {
        let recipe = TransitionRecipe {
            overlap: Some(TransitionOverlap {
                start_a_ms: 160_000,
                start_b_ms: 0,
                duration_ms: 12_000,
                speed_a: Some(0.96),
                item_speed_a: 1.05,
                item_speed_b: 1.0,
                ..Default::default()
            }),
            preset: Some(TransitionPresetData {
                id: TransitionPreset::Dissolve,
                eq_style_override: Some(EqStyle::BassAndMidSwap),
                filter_fx_style_override: Some(FilterFxStyle::Riser),
                ..Default::default()
            }),
            is_preset_id_override: true,
            ..Default::default()
        };
        let mapped = recipe_to_blend(&recipe, 200_000, 200_000);
        assert!(mapped.blend.is_some());
        assert!(mapped.missing.contains(&UnmappedFeature::OutgoingSpeed(0.96)));
        assert!(mapped.missing.contains(&UnmappedFeature::ItemSpeedOverride { a: 1.05, b: 1.0 }));
        assert!(mapped.missing.contains(&UnmappedFeature::EqStyle(EqStyle::BassAndMidSwap)));
        assert!(mapped.missing.contains(&UnmappedFeature::FilterFxStyle(FilterFxStyle::Riser)));
    }

    #[test]
    fn every_offered_preset_ingredient_and_auto_default_maps_cleanly_to_blend() {
        use gravify_model::{auto_mix, MusicalKey, PlaylistItemMix, Side, TrackAudioInfo, Uri};

        // An effect is heard, with strengths of our own: those of the official client are not known.
        let mapped = |r: &TransitionRecipe| {
            let mut m = recipe_to_blend(r, 200_000, 200_000);
            m.missing.retain(|f| !matches!(f, UnmappedFeature::FxDspParametersUnconfirmed(_)));
            m
        };
        let base_overlap = |bpm_a: f32| TransitionOverlap {
            start_a_ms: 170_000,
            start_b_ms: 0,
            duration_ms: 12_000,
            bpm_a,
            bpm_b: bpm_a,
            ..Default::default()
        };

        for preset in TransitionPreset::SUPPORTED_DESKTOP {
            let r = TransitionRecipe {
                overlap: Some(base_overlap(120.0)),
                preset: Some(TransitionPresetData { id: preset, ..Default::default() }),
                is_preset_id_override: true,
                ..Default::default()
            };
            let m = recipe_to_blend(&r, 200_000, 200_000);
            assert!(m.missing.is_empty(), "{preset:?} had unmapped features: {:?}", m.missing);
            assert!(m.blend.is_some(), "{preset:?} produced no blend");
        }

        assert!(VolumeStyle::SUPPORTED_MENU.iter().all(|s| VolumeStyle::MENU.contains(s)), "offered nowhere else");
        for vol in VolumeStyle::SUPPORTED_MENU {
            let r = TransitionRecipe {
                overlap: Some(base_overlap(0.0)),
                preset: Some(TransitionPresetData { volume_style_override: Some(vol), ..Default::default() }),
                ..Default::default()
            };
            let m = recipe_to_blend(&r, 200_000, 200_000);
            assert!(m.missing.is_empty(), "{vol:?} had unmapped features: {:?}", m.missing);
        }

        for eq in EqStyle::MENU {
            let r = TransitionRecipe {
                overlap: Some(base_overlap(0.0)),
                preset: Some(TransitionPresetData { eq_style_override: Some(eq), ..Default::default() }),
                ..Default::default()
            };
            let m = recipe_to_blend(&r, 200_000, 200_000);
            assert!(m.missing.is_empty(), "{eq:?} had unmapped features: {:?}", m.missing);
        }

        for flt in FilterFxStyle::MENU {
            let r = TransitionRecipe {
                overlap: Some(base_overlap(0.0)),
                preset: Some(TransitionPresetData { filter_fx_style_override: Some(flt), ..Default::default() }),
                ..Default::default()
            };
            let m = recipe_to_blend(&r, 200_000, 200_000);
            assert!(m.missing.is_empty(), "{flt:?} had unmapped features: {:?}", m.missing);
        }

        for fx in FxEffectStyle::SUPPORTED_NO_BPM {
            let r = TransitionRecipe {
                overlap: Some(base_overlap(0.0)),
                preset: Some(TransitionPresetData { fx_style_override: Some(fx), ..Default::default() }),
                ..Default::default()
            };
            let m = mapped(&r);
            assert!(m.missing.is_empty(), "{fx:?} without BPM had unmapped features: {:?}", m.missing);
        }

        for fx in FxEffectStyle::MENU {
            let r = TransitionRecipe {
                overlap: Some(base_overlap(124.0)),
                preset: Some(TransitionPresetData { fx_style_override: Some(fx), ..Default::default() }),
                ..Default::default()
            };
            let m = mapped(&r);
            assert!(m.missing.is_empty(), "{fx:?} with BPM had unmapped features: {:?}", m.missing);
        }

        for lp in LoopingStyle::MENU {
            let r = TransitionRecipe {
                overlap: Some(base_overlap(124.0)),
                preset: Some(TransitionPresetData { looping_style_override: Some(lp), ..Default::default() }),
                ..Default::default()
            };
            let m = recipe_to_blend(&r, 200_000, 200_000);
            assert!(m.missing.is_empty(), "{lp:?} with BPM had unmapped features: {:?}", m.missing);
        }

        // What gravify chooses by itself, with everything known and with nothing: see `gravify_model::auto_mix`.
        let mix = PlaylistItemMix::default();
        let known = |bpm: f64, key: &str| TrackAudioInfo {
            bpm: Some(bpm),
            key: Some(MusicalKey { camelot: key.into(), ..Default::default() }),
            ..Default::default()
        };
        let (x, y) = (Uri::track("a"), Uri::track("b"));
        let (first, fits, clashes) = (known(124.0, "8A"), known(88.0, "9A"), known(88.0, "3B"));
        for (a, b) in [(None, None), (Some(&first), Some(&fits)), (Some(&first), Some(&clashes))] {
            let side = |uri, audio| Side {
                uri,
                uid: "",
                long_ms: 200_000,
                mix: &mix,
                audio,
                tune: Default::default(),
                album: None,
            };
            let m = mapped(&auto_mix(&side(&x, a), &side(&y, b), 0).unwrap());
            assert!(m.missing.is_empty(), "{:?}", m.missing);
            let blend = m.blend.unwrap();
            assert_eq!(blend.eq, EqBlend::BassSwap, "never two of them");
            assert!(blend.volume_in.is_active() && blend.volume_out.is_active());
        }
    }
}
