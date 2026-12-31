//! docs/spec/track.md
use crate::view::View;
use crate::widgets;
use gravify_model::Uri;
use gravify_state::Query;
use rust_glass::prelude::*;

/// A song has no page of its own. This asks for it, and the state goes on to its album when it is there.
pub fn draw(ui: &mut Ui, v: &mut View, uri: &Uri) {
    widgets::view(ui, v, Query::Track(uri.clone()), v.app.store.tracks.view(uri), |_, _, _| {});
}
