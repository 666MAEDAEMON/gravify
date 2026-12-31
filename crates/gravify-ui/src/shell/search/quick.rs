//! Quick Search keeps its own query while sharing the global result list.
use super::*;
pub(crate) fn quick_search(ctx: &mut Context, v: &mut View) {
    let Some(mut state) = v.local.shell.quick.take() else { return };
    let screen = ctx.screen;
    let id = Id::new("quick-search");
    let width = (screen.width() - 48.).min(600.);
    let field = rect(screen.center().x - width / 2., screen.height() * 0.15, width, 56.);
    let outside = ctx.input.pressed
        && ctx.input.pointer.is_some_and(|p| !field.contains(p) && !state.popup.is_some_and(|r| r.contains(p)));
    if v.app.dialog.is_some() || (v.local.menu.is_none() && (outside || ctx.input.take_key(Key::Escape))) {
        ctx.set_focus(Some(Id::new("main")));
        ctx.request_repaint();
        return;
    }
    ctx.clear_focus_list();
    let layer = ctx.layer(id, Order::Modal);
    let ui = &mut Ui::new(ctx, layer, id, screen);
    let back = ui.interact(id, screen, Sense::Click);
    ui.arrow(&back);
    ui.painter().fill(screen, 0., crate::theme::BACKDROP);
    ui.painter().fill(field, 8., ELEVATED.highlight);
    let composing = ui.ctx.input.preedit.is_some();
    let key = if !composing && v.local.menu.is_none() {
        [Key::Up, Key::Down, Key::Enter, Key::Left, Key::Right]
            .into_iter()
            .find(|&k| (!matches!(k, Key::Left | Key::Right) || state.selected.is_some()) && ui.ctx.input.take_key(k))
    } else {
        None
    };
    let edit = widgets::field(
        ui,
        v,
        "quick-input",
        field,
        &mut state.text,
        t("What do you want to play?"),
        widgets::Field::Filter,
    );
    if !edit.focused && v.local.menu.is_none() {
        ui.ctx.set_focus(Some(edit.id));
    }
    if edit.changed {
        state.reset()
    }
    v.mark(ui, "quick-search-input", field);
    state.open = true;
    let key = key.filter(|k| *k != Key::Enter || !state.composing);
    state.composing = composing;
    if v.app.online {
        if !composing {
            state.want(ui, v);
        }
        dropdown(ui.ctx, v, &mut state, field, key, true);
    } else {
        let notice = rect(field.min.x, field.max.y, field.width(), 96.);
        ui.painter().fill(notice, 8., ELEVATED.highlight);
        let text = v.text(ui, t("Go online to search again."), Text::Body);
        ui.painter().text_centered(notice, &text, DARK.subdued, 1.);
        v.mark(ui, "quick-search-offline", notice);
        state.popup = Some(notice);
    }
    if state.open {
        v.local.shell.quick = Some(state);
    }
}
