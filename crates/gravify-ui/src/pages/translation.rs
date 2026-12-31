//! The lyrics renderer owns line layout, timing and follow state.
use super::lyrics;
use crate::{
    motion::{self, Curve},
    theme::{Text, DARK, LIGHT, TEXT_NEGATIVE},
    widgets::{self, Fill, Size},
    words::{fraction, put, t},
    View,
};
use gravify_model::{Lyrics, Track};
use gravify_state::{
    translation::{language, Intent, Phase, Provider, Secret},
    Action, Route,
};
use rust_glass::prelude::*;

fn inspect(v: &mut View) {
    let state = &v.app.translation;
    if !state.loading && state.prefs.is_none() && state.settings_error.is_none() {
        v.act(Action::Translation(Intent::Inspect));
    }
}
fn name(code: &str) -> &str {
    match code {
        "en" => "English",
        "tr" => "Türkçe",
        "es" => "Español",
        "de" => "Deutsch",
        "ja" => "日本語",
        "ko" => "한국어",
        "fr" => "Français",
        "it" => "Italiano",
        "pt" => "Português",
        "nl" => "Nederlands",
        "zh" => "中文",
        "ru" => "Русский",
        other => other,
    }
}

pub(super) fn draw(ui: &mut Ui, v: &mut View, track: &Track, text: &Lyrics) {
    let translated = lines(v, track);
    lyrics::lines(ui, v, track, text, lyrics::Format::Page, translated);
    pill(ui, v, track, text);
}

/// The lines of the song that plays in the other language, once they are there.
pub(crate) fn lines<'a>(v: &View<'a>, track: &Track) -> Option<&'a [std::sync::Arc<str>]> {
    let state = &v.app.translation;
    (state.track.as_ref() == Some(&track.uri) && !state.lines.is_empty()).then_some(state.lines.as_slice())
}

/// The switch for the translation in the lower corner.
pub(crate) fn pill(ui: &mut Ui, v: &mut View, track: &Track, text: &Lyrics) {
    inspect(v);
    let area = ui.available();
    let state = &v.app.translation;
    let current = state.track.as_ref() == Some(&track.uri);
    let Some(settings) = &state.prefs else { return };
    if language(text.language.as_deref().unwrap_or("")) == settings.target {
        return;
    }
    let phase = if current { &state.phase } else { &Phase::Off };
    let label = match phase {
        Phase::Off => t("Translate lyrics").to_owned(),
        Phase::Downloading(k, percent) => format!("{} {k} · {}", t("Downloading"), crate::words::percent(percent)),
        Phase::Translating => t("Translating…").to_owned(),
        Phase::Ready => put("Translating to {0}", name(&settings.target)),
        Phase::Failed(_) => t("Try again").to_owned(),
    };
    let id = ui.make_id("translate-lyrics");
    let visible = ui.ctx.input.pointer.is_some_and(|p| area.contains(p))
        || ui.ctx.shows_focus(id)
        || !matches!(phase, Phase::Off | Phase::Ready);
    let opacity = motion::fade(ui.ctx, id.with("visibility"), visible, motion::LYRIC_TRANSLATE_MS, Curve::EASE_OUT);
    let layout = v.text(ui, &label, Text::SmallBold);
    let w = (layout.size.x + 32.).min(area.width() - 32.);
    let x = if text.is_rtl { area.max.x - 32. - w } else { area.min.x + 32. };
    let r = rect(x, area.max.y - 64., w, 32.);
    // A dedicated popup layer keeps a press on this fixed control out of the scrolling lines.
    let layer = ui.ctx.layer(id, Order::Popup);
    // It comes and goes with the place below it.
    let (clip, opacity) = (ui.clip.intersect(area), ui.opacity * opacity);
    let mut bar = Ui::new(ui.ctx, layer, id, area);
    (bar.clip, bar.opacity) = (bar.clip.intersect(clip), opacity);
    bar.focusable(id);
    let hit = bar.interact(id, r, Sense::Click);
    if hit.hovered {
        bar.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let on = !matches!(phase, Phase::Off | Phase::Failed(_));
    let colors = if on { *LIGHT } else { *DARK };
    let alpha = if on {
        if hit.hovered {
            0.7
        } else {
            0.9
        }
    } else if hit.hovered {
        0.5
    } else {
        0.3
    };
    bar.painter().fill(r, Corner::Circular(16.), if on { LIGHT.base } else { DARK.press }.alpha(alpha));
    bar.painter().text_centered(r, &layout, colors.text, 1.);
    v.mark(&bar, "lyrics-translate", r);
    v.tip(&mut bar, &hit, if on { t("Do not translate") } else { &label });
    if hit.clicked {
        v.act(Action::Translation(Intent::Toggle(track.uri.clone())));
    }
    if let Phase::Failed(reason) = phase {
        let msg = rect(area.min.x + 24., r.min.y - 80., area.width() - 48., 72.);
        bar.painter().fill(msg, 8., DARK.base);
        let text =
            v.wrapped(&mut bar, &format!("{} · {}", t(reason), t("Settings")), Text::SmallBold, msg.width() - 24., 3);
        bar.painter().text_centered(msg, &text, DARK.text, 1.);
        let key = id.with("settings");
        bar.focusable(key);
        if bar.interact(key, msg, Sense::Click).clicked {
            v.act(Action::Go(Route::Settings.into()));
        }
        v.mark(&bar, "lyrics-translation-error", msg);
    }
}

#[derive(Default)]
pub(crate) struct Draft {
    provider: Provider,
    target: String,
    key: String,
    endpoint: String,
    initialized: bool,
}

/// Where the next part of the section goes. The page is wider than its settings.
fn place(ui: &mut Ui, at: (f32, f32), height: f32) -> Rect {
    let area = rect(at.0, ui.next_pos().y, at.1, height);
    ui.space(height + 8.);
    area
}
fn note(ui: &mut Ui, v: &View, at: (f32, f32), words: &str, style: Text, ink: Color) {
    let layout = v.wrapped(ui, words, style, at.1, 6);
    let area = place(ui, at, layout.size.y);
    ui.painter().text(area.min, &layout, ink);
}
fn field(ui: &mut Ui, v: &mut View, at: (f32, f32), id: &str, text: &mut String, label: &'static str, secret: bool) {
    let area = place(ui, (at.0, at.1.min(460.)), 40.);
    widgets::field(ui, v, id, area, text, t(label), widgets::Field::Settings { secret });
    v.mark(ui, id, area);
}

pub(super) const TITLE: &str = "Lyrics translation";

/// The part of the settings page that belongs to translations, under its heading.
pub(super) fn settings(ui: &mut Ui, v: &mut View, left: f32, width: f32) {
    inspect(v);
    let state = &v.app.translation;
    let mut draft = std::mem::take(&mut v.local.translation);
    let at = (left, width);
    if !draft.initialized {
        if let Some(settings) = &state.prefs {
            draft.target = settings.target.clone();
            draft.provider = settings.provider;
            draft.initialized = true;
        }
    }
    ui.space(8.);
    let words =
        "Spotify translations are used first. Choose a language code and a service for songs without a translation.";
    note(ui, v, at, t(words), Text::Small, DARK.subdued);
    note(ui, v, at, t("Translate to"), Text::Small, DARK.text);
    let hint = "Language code, for example en, tr or ja";
    field(ui, v, at, "translation-target", &mut draft.target, hint, false);
    for (provider, name) in [
        (Provider::Mozilla, "On this device · Mozilla"),
        (Provider::MyMemory, "MyMemory"),
        (Provider::DeepL, "DeepL"),
        (Provider::LibreTranslate, "LibreTranslate"),
    ] {
        let area = place(ui, at, 32.);
        let r = widgets::chip(ui, v, name, area.min, t(name), draft.provider == provider);
        v.mark(ui, format!("translation-provider:{provider:?}"), r.rect);
        if r.clicked && draft.provider != provider {
            draft.provider = provider;
            draft.key.clear();
            draft.endpoint.clear();
        }
    }
    let notice = match draft.provider {
        Provider::Mozilla => "Models download when needed. Lyrics stay on this device. Some languages use English as an intermediate step.",
        Provider::MyMemory => "MyMemory receives the text of each unique line and the language pair. It may store and reuse translations publicly. Daily limits apply.",
        Provider::DeepL => "DeepL receives the lyric lines, languages and your API key.",
        Provider::LibreTranslate => "The server you choose receives the lyric lines, languages and any key you enter.",
    };
    note(ui, v, at, t(notice), Text::Small, DARK.subdued);
    if draft.provider == Provider::LibreTranslate {
        field(ui, v, at, "translation-server", &mut draft.endpoint, "LibreTranslate server URL", false);
    }
    if matches!(draft.provider, Provider::DeepL | Provider::LibreTranslate) {
        field(ui, v, at, "translation-api-key", &mut draft.key, "API key", true);
        if state.prefs.as_ref().is_some_and(|p| p.provider == draft.provider && p.credentials) {
            let words = "Leave fields blank to keep the saved credentials. Switching services removes them.";
            note(ui, v, at, t(words), Text::Small, DARK.subdued);
        }
    }
    if let Some(reason) = state.settings_error {
        note(ui, v, at, t(reason), Text::Small, *TEXT_NEGATIVE);
    }
    let area = place(ui, at, 32.);
    let r = widgets::button(ui, v, "translation-save", area.min, t("Save"), Fill::Green, Size::Small);
    v.mark(ui, "translation-save", r.rect);
    if r.clicked && !state.loading {
        v.act(Action::Translation(Intent::Save {
            target: draft.target.clone(),
            provider: draft.provider,
            key: Secret(std::mem::take(&mut draft.key)),
            endpoint: Secret(std::mem::take(&mut draft.endpoint)),
        }));
    }
    if let Some(p) = &state.prefs {
        note(ui, v, at, t("Downloaded models"), Text::Small, DARK.text);
        if p.models.is_empty() {
            note(ui, v, at, t("No models downloaded"), Text::Small, DARK.subdued);
        }
        for (pair, size) in &p.models {
            let area = place(ui, at, 32.);
            let label =
                pair.replace('-', " → ") + " · " + &put("{0} MB", &fraction(&format!("{:.1}", *size as f64 / 1e6)));
            v.write(ui, area.min + vec2(0., 6.), &label, Text::Small, DARK.text);
            let x = area.max.x - v.text(ui, t("Delete"), Text::SmallBold).size.x - 32.;
            let r =
                widgets::button(ui, v, ("delete", pair), vec2(x, area.min.y), t("Delete"), Fill::Outline, Size::Small);
            v.mark(ui, format!("translation-delete:{pair}"), r.rect);
            if r.clicked && !state.loading {
                v.act(Action::Translation(Intent::Delete(pair.clone())));
            }
        }
    }
    v.local.translation = draft;
}
