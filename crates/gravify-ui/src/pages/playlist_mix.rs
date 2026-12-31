//! Playlist mixing controls and dialogs kept outside `playlist.rs`.
//! Behavior: `docs/spec/playlist-mixing.md`.

use super::music::Bar;
use crate::icons::Icon;
use crate::theme::{Text, DARK, GREEN, OVER_MEDIA, TINTED};
use crate::view::View;
use crate::widgets::{self, Column, Entry};
use crate::words::t;
use gravify_model::{MixAction, Playlist};
use gravify_state::music::{MixColumn, Setting, Settings as MusicSettings, Sort};
use gravify_state::{Action, Change, Dialog, RightPanel};
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::prelude::*;

/// Draws the owner Mix pill button (`toolbar-mix`) in the playlist toolbar (`71860`, `dwp-tuna.css`).
/// Active state animates the dark branded pill (`#1a1a1af2`) with 0.6 s ease-in glow rim.
pub(super) fn toolbar_mix_button(ui: &mut Ui, v: &mut View, p: &Playlist, at: Vec2) -> Response {
    use crate::motion::{fade, Curve};
    let active = p.mix.is_active();
    let enabled = v.app.online;
    let label = t("Mix");
    let tip = if active { t("Turn off mixing") } else { t("Turn on mixing") };
    let r = ui.add_enabled(enabled, |ui| {
        let text = v.text(ui, label, Text::SmallBold);
        let area = rect(at.x, at.y, (text.size.x + 52.).round(), 32.);
        let id = ui.make_id("toolbar-mix");
        if let Some(node) = ui.access(id, Role::Button, area) {
            node.label(label);
            node.toggled(active);
        }
        ui.focusable(id);
        let r = ui.interact(id, area, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        } else if !ui.enabled && ui.pointer_in(area) {
            ui.ctx.cursor = Cursor::NotAllowed;
        }
        let shown = widgets::grown(ui, &r, area);
        let scale = shown.height() / area.height();
        let corner = Corner::Circular(shown.height() / 2.);
        let opacity = ui.opacity
            * if !ui.enabled {
                crate::theme::DISABLED
            } else if r.held {
                crate::theme::PRESSED
            } else {
                1.
            };
        // Active branded overlay with 0.6 s ease-in opacity transition + glowing rim (`71860`, `dwp-tuna.css`).
        let glow = fade(ui.ctx, id.with("branded"), active, 600.0, Curve::EASE_IN);
        let boost = if r.hovered || ui.ctx.shows_focus(r.id) { 1.15 } else { 1.0 };
        // Base off pill (`TINTED.base`, stays 10% white on hover while growing 1.04x).
        let mut painter = ui.painter();
        painter.opacity = opacity;
        let back = if r.held { TINTED.press } else { TINTED.base };
        painter.fill(shown, corner, back);

        if glow > 0.001 {
            // Outer shimmer ring (`.JIqCOijixAeXgc0t6i4D`, inset: -3px).
            let outer = shown.expand(3.0);
            painter.stroke(
                outer,
                Corner::Circular(outer.height() / 2.),
                1.0,
                crate::theme::HAIR.alpha((0.28 * glow * boost).min(1.0)),
            );
            // Inner glow halo + gradient rim (`.GJ0slYMHZTSDEsW1VHE1`, box-shadow: 0 0 2px #fff9).
            let halo = shown.expand(2.0);
            painter.fill(
                halo,
                Corner::Circular(halo.height() / 2.),
                crate::theme::HAIR.alpha((0.32 * glow * boost).min(1.0)),
            );
            // Dark branded fill (`#1a1a1af2`) and subdued 1px border (`#818181`, `.JLOqv2dPTfya55YRGzCu`).
            painter.fill(shown, corner, Color::hex(0x1a1a1a).alpha((0xf2 as f32 / 255.) * glow));
            painter.stroke(shown, corner, 1.0, Color::hex(0x818181).alpha(glow));
        }

        // The branded ground is dark in every theme.
        let ink = DARK.text.lerp(OVER_MEDIA.text, glow);
        painter.icon(vec2(shown.min.x + 20. * scale, shown.center().y), 16. * scale, Icon::Mix, ink);
        let text_box = rect(
            shown.min.x + 36. * scale,
            shown.min.y,
            (shown.max.x - (shown.min.x + 36. * scale) - 16. * scale).max(0.),
            shown.height(),
        );
        painter.text_centered(text_box, &text, ink, scale);
        if ui.enabled && ui.ctx.shows_focus(r.id) {
            ui.painter().stroke(shown.expand(3.), Corner::Circular(shown.height() / 2. + 3.), 2., DARK.text);
        }
        if ui.enabled {
            v.tip(ui, &r, tip);
        }
        r
    });
    v.mark(ui, "toolbar-mix", r.rect);
    if active {
        v.mark(ui, "toolbar-mix-active", r.rect);
    }
    if r.clicked {
        click_owner_mix(v, p);
    }
    r
}

/// Handles a click on the owner Mix button (`71860`, `33069`).
pub(super) fn click_owner_mix(v: &mut View, p: &Playlist) {
    if p.mix.is_active() {
        if v.app.panels.right_panel.open() == Some(RightPanel::EditTransition) && v.local.edit_transition.is_dirty() {
            v.local.edit_transition.pending = None;
            v.act(Action::ShowDialog(Some(Dialog::MixUnsavedChanges { playlist: p.uri.clone(), turn_off_mix: true })));
            return;
        }
        v.act(Action::Do(Change::SetPlaylistMix {
            playlist: p.uri.clone(),
            action: MixAction::OwnerToggle(false),
            revision: p.revision.clone(),
        }));
    } else if v.app.music.by != Sort::Custom {
        v.act(Action::ShowDialog(Some(Dialog::MixSortConfirm {
            playlist: p.uri.clone(),
            disables_video: false,
            changes_sort: true,
        })));
    } else {
        v.act(Action::Do(Change::SetPlaylistMix {
            playlist: p.uri.clone(),
            action: MixAction::OwnerToggle(true),
            revision: p.revision.clone(),
        }));
    }
}

/// What a press on Mix does in a playlist of somebody else. A list that its owner has mixed can be left as it was, from
/// its menu only. For any other list there is a button too.
pub(crate) fn foreign_mix(mix: &gravify_model::PlaylistMix) -> MixAction {
    if (mix.mixed || mix.opted_out) && !mix.auto_mix_on {
        MixAction::OptOut(!mix.opted_out)
    } else {
        MixAction::AutoMix(!mix.auto_mix_on)
    }
}

/// Draws the non-owner AutoMix icon button (`mix-button`) in the action bar (`68418`, `dwp-tuna.css`).
pub(super) fn action_bar_mix_button(actions: &mut Bar, ui: &mut Ui, v: &mut View, p: &Playlist) {
    let active = p.mix.is_active();
    let tip = if active { t("Turn off mixing") } else { t("Turn on mixing") };
    let r = actions.icon(ui, v, "mix-button", Icon::Mix, active, v.app.online, tip);
    if active {
        // Active 4x4 circular dot centered at the bottom (`dwp-tuna.css`, `.Zr1MhYWusl39K67ikuFo:after`).
        let dot = Rect::from_center_size(vec2(r.rect.center().x, r.rect.max.y - 2.), Vec2::splat(4.));
        ui.painter().fill(dot, Corner::Circular(2.), *GREEN);
        v.mark(ui, "mix-button-active", r.rect);
    }
    if r.clicked {
        let action = foreign_mix(&p.mix);
        v.act(Action::Do(Change::SetPlaylistMix { playlist: p.uri.clone(), action, revision: p.revision.clone() }));
    }
}

/// Returns a sort menu entry, disabling non-custom choices when the playlist is mixed (`70020`, `80282`).
pub(super) fn sort_entry(label: &str, mode: Sort, current: Sort, descending: bool, liked: bool, mixed: bool) -> Entry {
    if mixed && mode != Sort::Custom {
        return Entry::Item { label: label.into(), icon: None, enabled: false, action: Action::ShowDialog(None) };
    }
    let icon = if mode == Sort::Custom {
        Icon::Check
    } else if descending || (liked && current == Sort::Added) {
        Icon::Descending
    } else {
        Icon::Ascending
    };
    super::music::choice(label, (current == mode).then_some(icon), Setting::Sort(mode))
}

/// Column order and visibility for standard vs mixed (and collaborative) playlists (`51234`, `29700`, `82378`).
pub(super) fn playlist_columns(state: &MusicSettings, mixed: bool, collaborative: bool) -> Vec<Column> {
    const MIXED_LIST: &[Column] = &[
        Column::Index,
        Column::Title,
        Column::Bpm,
        Column::Key,
        Column::Waveform,
        Column::Album,
        Column::AddedBy,
        Column::AddedAt,
        Column::Duration,
    ];
    const MIXED_COMPACT: &[Column] = &[
        Column::Index,
        Column::Title,
        Column::Artist,
        Column::Bpm,
        Column::Key,
        Column::Album,
        Column::AddedBy,
        Column::AddedAt,
        Column::Duration,
    ];
    const STD_LIST: &[Column] = &[
        Column::Index,
        Column::Title,
        Column::Album,
        Column::AddedBy,
        Column::AddedAt,
        Column::Bpm,
        Column::Key,
        Column::Waveform,
        Column::Duration,
    ];
    const STD_COMPACT: &[Column] = &[
        Column::Index,
        Column::Title,
        Column::Artist,
        Column::Album,
        Column::AddedBy,
        Column::AddedAt,
        Column::Bpm,
        Column::Key,
        Column::Duration,
    ];
    let base = match (mixed, state.compact) {
        (true, false) => MIXED_LIST,
        (true, true) => MIXED_COMPACT,
        (false, false) => STD_LIST,
        (false, true) => STD_COMPACT,
    };
    base.iter()
        .copied()
        .filter(|c| match c {
            Column::Album => !state.hidden_columns.contains(&Sort::Album),
            Column::AddedBy => collaborative,
            Column::Duration => !state.hidden_columns.contains(&Sort::Duration),
            Column::AddedAt => !state.hidden_columns.contains(&Sort::Added),
            Column::Bpm => state.mix_column_visible(MixColumn::Bpm, mixed),
            Column::Key => state.mix_column_visible(MixColumn::Key, mixed),
            Column::Waveform => state.mix_column_visible(MixColumn::Waveform, mixed),
            _ => true,
        })
        .collect()
}
