//! What a transition that the service sends means for our own player: `docs/spec/audio.md`, section 11.

use gravify_audio::transition::{Curve, Effect, Lane, Phrase, Room};
use gravify_audio::{Handover, Transition};
use gravify_model::{
    EqStyle, FilterFxStyle, FxEffectStyle, LoopingStyle, TransitionCurvePoint, TransitionPreset, TransitionPresetData,
    TransitionRecipe, VolumeStyle,
};
use std::sync::Arc;
use std::time::Duration;

/// How one song follows the other with this recipe.
pub(crate) fn handover(recipe: &TransitionRecipe) -> Handover {
    let preset = recipe.preset.as_ref();
    if recipe.is_preset_id_override && preset.is_some_and(|p| p.id == TransitionPreset::None && !p.has_overrides()) {
        return Handover::Direct;
    }
    let Some(overlap) = &recipe.overlap else { return Handover::Usual };
    if overlap.duration_ms == 0 {
        return Handover::Direct;
    }
    let time = |ms: i32| u64::try_from(ms).ok().map(Duration::from_millis);
    let (Some(leave), Some(enter), Some(length)) =
        (time(overlap.start_a_ms), time(overlap.start_b_ms), time(overlap.duration_ms))
    else {
        return Handover::Usual;
    };
    let mut plan = Transition::new(leave, enter, length);
    let beat = Some(overlap.bpm_a).filter(|b| b.is_finite() && *b > 0.0).map(|b| 60.0 / f64::from(b));
    if let Some(preset) = preset {
        if preset.id == TransitionPreset::Unknown && !preset.has_overrides() {
            return Handover::Usual;
        }
        apply(&mut plan, preset, beat);
    }
    let speed = |s: Option<f32>| s.map(f64::from).filter(|s| s.is_finite() && *s > 0.0);
    if let Some(new) = speed(overlap.speed_b).filter(|_| overlap.is_beatmatched) {
        plan.pace = Some(new / speed(overlap.speed_a).unwrap_or(1.0));
    }
    Handover::Mixed(Arc::new(plan))
}

fn line(from: (f32, f32), to: (f32, f32)) -> Curve {
    Curve::line(from, to)
}

fn flat(value: f32) -> Curve {
    Curve::flat(value)
}

/// 1 until this place and 0 after it, and the other way round.
fn off(at: f32) -> Curve {
    line((at, 1.0), (at, 0.0))
}

fn on(at: f32) -> Curve {
    line((at, 0.0), (at, 1.0))
}

fn falls(from: f32, to: f32) -> Curve {
    line((from, 1.0), (to, 0.0))
}

fn rises(from: f32, to: f32) -> Curve {
    line((from, 0.0), (to, 1.0))
}

fn apply(plan: &mut Transition, preset: &TransitionPresetData, beat: Option<f64>) {
    use {EqStyle as Eq, FilterFxStyle as Filter, FxEffectStyle as Fx, TransitionPreset as Preset};
    let (cut, bass) = (VolumeStyle::Cut, Eq::BassSwap);
    let parts = |volume, eq, filter, fx| (volume, eq, filter, fx);
    let (volume, eq, filter, fx) = match preset.id {
        Preset::BassSwap => parts(VolumeStyle::None, bass, Filter::None, Fx::None),
        Preset::EqSwap => parts(VolumeStyle::None, Eq::EqSwap, Filter::None, Fx::None),
        Preset::BassAndMidSwap => parts(VolumeStyle::None, Eq::BassAndMidSwap, Filter::None, Fx::None),
        Preset::BassSwapAtEnd => parts(VolumeStyle::None, Eq::BassSwapAtEnd, Filter::None, Fx::None),
        Preset::BassSwapFilterIn => parts(VolumeStyle::None, bass, Filter::FilterIn, Fx::None),
        Preset::BassSwapFilterOut => parts(VolumeStyle::None, bass, Filter::FilterOut, Fx::None),
        Preset::BassSwapLowPassFilterIn => parts(VolumeStyle::None, bass, Filter::LowPassFilterIn, Fx::None),
        Preset::BassSwapLowPassFilterOut => parts(VolumeStyle::None, bass, Filter::LowPassFilterOut, Fx::None),
        Preset::BassSwapEcho => parts(VolumeStyle::None, bass, Filter::None, Fx::EchoHalfOutEnd),
        Preset::FilterFadeIn => parts(VolumeStyle::None, Eq::None, Filter::FilterIn, Fx::None),
        Preset::FilterFadeOut => parts(VolumeStyle::None, Eq::None, Filter::FilterOut, Fx::None),
        Preset::FilterFadeInOut => parts(VolumeStyle::None, Eq::None, Filter::FilterInFilterOut, Fx::None),
        Preset::LowPassFilterFadeInOut => {
            parts(VolumeStyle::None, Eq::None, Filter::LowPassFilterInLowPassFilterOut, Fx::None)
        }
        Preset::SimpleCut => parts(cut, Eq::None, Filter::None, Fx::None),
        Preset::ReverbCut => parts(cut, Eq::None, Filter::None, Fx::ReverbOutCentre),
        Preset::RiserCut => parts(cut, Eq::None, Filter::Riser, Fx::None),
        Preset::ReverbRiserCut => parts(cut, Eq::None, Filter::Riser, Fx::ReverbOutCentre),
        Preset::EchoCut => parts(cut, Eq::None, Filter::None, Fx::EchoHalfOutEnd),
        Preset::None | Preset::SimpleFade | Preset::Dissolve | Preset::Surge | Preset::Afterglow | Preset::Unknown => {
            parts(VolumeStyle::None, Eq::None, Filter::None, Fx::None)
        }
    };
    // These end with the song, which is in the middle of the overlap.
    let centre =
        |c: Curve| if volume == cut { Curve::new([(0.0, 0.0), (0.5, 1.0), (0.5, 0.0)]).unwrap_or(c) } else { c };
    let (known_volume, known_eq) = (|v: &VolumeStyle| *v != VolumeStyle::Unknown, |e: &Eq| *e != Eq::Unknown);
    let (known_filter, known_fx) = (|f: &Filter| *f != Filter::Unknown, |f: &Fx| *f != Fx::Unknown);
    set_volume(plan, preset.volume_style_override.filter(known_volume).unwrap_or(volume));
    set_equalizer(plan, preset.eq_style_override.filter(known_eq).unwrap_or(eq));
    let given = preset.filter_fx_style_override.filter(known_filter);
    set_filter(plan, given.unwrap_or(filter), beat);
    if given.is_none() {
        plan.noise = plan.noise.take().map(centre);
    }
    let chosen = preset.fx_style_override.filter(known_fx);
    if let Some(effect) = effect(chosen.unwrap_or(fx), beat) {
        plan.effect =
            Some(if chosen.is_none() { Effect { send: centre(effect.send.clone()), ..effect } } else { effect });
    }
    plan.phrase = preset.looping_style_override.zip(beat).and_then(|(style, beat)| {
        let (beats, halves) = match style {
            LoopingStyle::OneBeat => (1.0, false),
            LoopingStyle::TwoBeat => (2.0, false),
            LoopingStyle::FourBeat => (4.0, false),
            LoopingStyle::EightBeat => (8.0, false),
            LoopingStyle::SixteenBeat => (16.0, false),
            LoopingStyle::HalvingEnd => (4.0, true),
            LoopingStyle::None | LoopingStyle::Unknown => return None,
        };
        Some(Phrase { every: Duration::try_from_secs_f64(beats * beat).ok()?, halves })
    });
    draw(plan, preset);
}

fn set_volume(plan: &mut Transition, style: VolumeStyle) {
    use VolumeStyle as V;
    (plan.old.volume, plan.new.volume) = match style {
        V::None | V::CrossShape | V::Switcheroo | V::Unknown => (falls(0.0, 1.0).round(), rises(0.0, 1.0).round()),
        V::Crossfade => (falls(0.0, 1.0), rises(0.0, 1.0)),
        V::FullOverlap => (flat(1.0), flat(1.0)),
        V::Cut => (off(0.5), on(0.5)),
        V::SlowInSlowOut => (falls(0.5, 1.0), rises(0.0, 0.5)),
        V::SlowInFastOut => (off(0.5), rises(0.0, 0.5)),
        V::FastInSlowOut => (falls(0.5, 1.0), on(0.5)),
        V::SlowInFastOutAtEnd => (flat(1.0), rises(0.0, 1.0)),
        V::FastInAtStartSlowOut => (falls(0.0, 1.0), flat(1.0)),
        V::SlowInSemiFastOutAtEnd => (falls(0.75, 1.0), rises(0.0, 1.0)),
    };
}

fn set_equalizer(plan: &mut Transition, style: EqStyle) {
    use EqStyle as E;
    let (old, new) = (&mut plan.old, &mut plan.new);
    match style {
        E::None | E::Unknown => {}
        E::BassSwap => (old.low, new.low) = (off(0.5), on(0.5)),
        E::BassSwapAtStart => (old.low, new.low) = (falls(0.0, 0.125), rises(0.0, 0.125)),
        E::BassSwapAtEnd => (old.low, new.low) = (falls(0.875, 1.0), rises(0.875, 1.0)),
        E::MidSwap => (old.mid, new.mid) = (off(0.5), on(0.5)),
        E::HiSwap => (old.high, new.high) = (off(0.5), on(0.5)),
        E::BassAndMidSwap => {
            (old.low, new.low, old.mid, new.mid) = (off(0.5), on(0.5), off(0.5), on(0.5));
        }
        E::EqSwap => {
            let [a, b] = [1.0 / 3.0, 2.0 / 3.0];
            (old.high, old.mid, old.low) = (falls(0.0, a), falls(a, b), falls(b, 1.0));
            (new.high, new.mid, new.low) = (rises(0.0, a), rises(a, b), rises(b, 1.0));
        }
        E::BassCrossfade => (old.low, new.low) = (falls(0.0, 1.0), rises(0.0, 1.0)),
        E::BassFadeIn => new.low = rises(0.0, 1.0),
        E::BassFadeOut => old.low = falls(0.0, 1.0),
        E::StartFadeOut => old.low = falls(0.0, 0.5),
        E::BassCuts => {
            let [a, b] = [1.0 / 3.0, 2.0 / 3.0];
            let gap = Curve::new([(a, 1.0), (a, 0.0), (b, 0.0), (b, 1.0)]).unwrap_or_else(|| flat(1.0));
            (old.low, new.low) = (gap.clone(), gap);
        }
        E::NoBass => (old.low, new.low) = (flat(0.0), flat(0.0)),
    }
}

fn set_filter(plan: &mut Transition, style: FilterFxStyle, beat: Option<f64>) {
    use FilterFxStyle as F;
    let (opens, closes) = (falls(0.0, 1.0), rises(0.0, 1.0));
    let (old, new) = (&mut plan.old, &mut plan.new);
    match style {
        F::None | F::Unknown => {}
        F::FilterIn => new.high_pass = opens,
        F::FilterOut => old.high_pass = closes,
        F::FilterInFilterOut => (new.high_pass, old.high_pass) = (opens, closes),
        F::LowPassFilterIn => new.low_pass = opens,
        F::LowPassFilterOut => old.low_pass = closes,
        F::LowPassFilterInLowPassFilterOut => (new.low_pass, old.low_pass) = (opens, closes),
        F::FilterInLowPassFilterOut => (new.high_pass, old.low_pass) = (opens, closes),
        F::LowPassFilterInFilterOut => (new.low_pass, old.high_pass) = (opens, closes),
        F::HighPassFilterHalfOut => old.high_pass = line((0.0, 0.0), (1.0, 0.5)),
        F::NoiseOutEnd => plan.noise = Some(rises(0.5, 1.0)),
        F::Riser => plan.noise = Some(closes),
        F::ReverbRiser => (plan.noise, plan.effect) = (Some(closes), effect(FxEffectStyle::ReverbOutEnd, beat)),
        F::Reverb => plan.effect = effect(FxEffectStyle::ReverbOutEnd, beat),
        F::Echo => plan.effect = effect(FxEffectStyle::EchoHalfOutEnd, beat),
        F::EchoAtEnd => {
            let late = |e| Effect { send: rises(0.5, 1.0), ..e };
            plan.effect = effect(FxEffectStyle::EchoHalfOutEnd, beat).map(late);
        }
    }
}

fn effect(style: FxEffectStyle, beat: Option<f64>) -> Option<Effect> {
    use FxEffectStyle as X;
    let (beats, again, rings) = match style {
        X::None | X::Unknown => return None,
        X::ReverbCutEnd | X::ReverbOutEnd => {
            let rings = style == X::ReverbOutEnd;
            return Some(Effect { room: Room::Reverb, level: 0.5, send: rises(0.0, 1.0), rings });
        }
        X::ReverbOutCentre => {
            let send = Curve::new([(0.0, 0.0), (0.5, 1.0), (0.5, 0.0)])?;
            return Some(Effect { room: Room::Reverb, level: 0.5, send, rings: true });
        }
        X::EchoHalfCutEnd => (0.5, 0.4, false),
        X::EchoHalfOutEnd => (0.5, 0.4, true),
        X::Echo3QCutEnd => (0.75, 0.4, false),
        X::Echo3QOutEnd => (0.75, 0.4, true),
        X::Echo1CutEnd => (1.0, 0.4, false),
        X::Echo1OutEnd => (1.0, 0.4, true),
        X::DelayHalfCutEnd => (0.5, 0.0, false),
        X::Delay3QCutEnd => (0.75, 0.0, false),
    };
    let every = Duration::try_from_secs_f64(beats * beat?).ok()?;
    Some(Effect { room: Room::Echo { every, again }, level: 0.5, send: rises(0.0, 1.0), rings })
}

/// Curves that somebody has drawn.
fn draw(plan: &mut Transition, preset: &TransitionPresetData) {
    let drawn = |points: &[TransitionCurvePoint]| Curve::new(points.iter().map(|p| (p.position, p.value)));
    let turned = |points: &[TransitionCurvePoint]| Curve::new(points.iter().map(|p| (p.position, 1.0 - p.value)));
    let sides: [(&mut Lane, _, _, _); 2] = [
        (&mut plan.old, &preset.volume_out_curve, &preset.eq_out_curve, &preset.filter_out_curve),
        (&mut plan.new, &preset.volume_in_curve, &preset.eq_in_curve, &preset.filter_in_curve),
    ];
    for (lane, volume, bass, filter) in sides {
        if let Some(curve) = drawn(volume) {
            lane.volume = curve;
        }
        if let Some(curve) = drawn(bass) {
            lane.low = curve;
        }
        // The height is the tone at which the filter stands.
        if let Some(curve) = drawn(filter).filter(|_| lane.high_pass != flat(0.0)) {
            lane.high_pass = curve;
        }
        if let Some(curve) = turned(filter).filter(|_| lane.low_pass != flat(0.0)) {
            lane.low_pass = curve;
        }
    }
}
