//! The people behind a song, for the card of Now Playing and for the credits dialog.
use crate::theme::{self, radius, Text, DARK};
use crate::View;
use gravify_model::{ArtistRef, CreditContributor, TrackCredits, Uri};
use gravify_state::Action;
use rust_glass::prelude::*;

pub(crate) struct Person<'a> {
    pub name: &'a str,
    pub roles: String,
    /// Only an artist of the song leads to a page and can be followed.
    pub uri: Option<&'a Uri>,
}

/// Every name once, with all its roles. Words of a role start with a capital letter.
pub(crate) fn merged<'a>(
    contributors: impl Iterator<Item = &'a CreditContributor>,
    artists: Option<&[ArtistRef]>,
) -> Vec<Person<'a>> {
    let mut all: Vec<Person> = Vec::new();
    for c in contributors.filter(|c| !c.name.is_empty()) {
        let uri = c.uri.as_ref().filter(|u| artists.is_some_and(|all| all.iter().any(|a| a.uri == **u)));
        let role = capitals(&c.role);
        match all.iter_mut().find(|p| p.name == &*c.name) {
            Some(p) => {
                p.uri = p.uri.or(uri);
                if !role.is_empty() && !p.roles.split(" • ").any(|r| r == role) {
                    if !p.roles.is_empty() {
                        p.roles.push_str(" • ");
                    }
                    p.roles.push_str(&role);
                }
            }
            None => all.push(Person { name: &c.name, roles: role, uri }),
        }
    }
    all
}

fn capitals(text: &str) -> String {
    let mut start = true;
    let up = |c: char| {
        let first = std::mem::replace(&mut start, !c.is_alphanumeric() && c != '\'');
        if first {
            c.to_uppercase().collect::<String>()
        } else {
            c.to_string()
        }
    };
    text.chars().map(up).collect()
}

/// The names on the card of Now Playing.
pub(crate) fn people<'a>(credits: &'a TrackCredits, artists: &[ArtistRef]) -> Vec<Person<'a>> {
    merged(credits.groups.iter().flat_map(|g| g.contributors.iter()), Some(artists))
}

/// A row of 60. Returns whether it opened the page of the artist.
pub(crate) fn row(ui: &mut Ui, v: &mut View, id: impl std::hash::Hash, row: Rect, person: &Person, mark: &str) -> bool {
    let mut width = row.width();
    let mut opened = false;
    let mut over = false;
    if let Some(uri) = person.uri {
        let id = ui.make_id(id);
        ui.focusable(id);
        let r = ui.interact(id, row, Sense::Click);
        if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Link, row) {
            node.label(person.name);
        }
        over = r.hovered || ui.ctx.shows_focus(id);
        if r.hovered {
            ui.painter().fill(row.expand2(vec2(8., 0.)), *radius::CARD, theme::TINTED.highlight);
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        v.mark(ui, mark, row);
        let taken = crate::panel::playing::follow(ui, v, id.with("follow"), vec2(row.max.x, row.center().y), uri);
        if r.clicked && !taken {
            v.act(Action::Open(uri.clone()));
            opened = true;
        }
        v.menu_on(ui, &r, uri, person.name, None);
        width -= 116.;
    }
    let title = v.clamped(ui, person.name, Text::Body, width, 1);
    let at = row.min + vec2(0., 8.);
    ui.painter().text(at, &title, DARK.text);
    if over {
        crate::widgets::underline(ui, Rect::from_min_size(at, title.size), DARK.text);
    }
    let role = v.fit(ui, &person.roles, Text::Small, width);
    ui.painter().text(row.min + vec2(0., 32.), &role, DARK.subdued);
    opened
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_merged_and_only_artists_of_the_song_lead_somewhere() {
        let artist = Uri::artist("a");
        let person = |name: &str, role: &str, id: Option<&str>| CreditContributor {
            name: name.into(),
            role: role.into(),
            uri: id.map(Uri::artist),
        };
        let all = [
            person("One", "main artist", Some("a")),
            person("Two", "composer", Some("b")),
            person("One", "lyricist", None),
            person("Two", "composer", None),
        ];
        let artists = [ArtistRef { uri: artist.clone(), ..Default::default() }];
        let shown = merged(all.iter(), Some(&artists));
        let of = |i: usize| (shown[i].name, shown[i].roles.as_str(), shown[i].uri);
        assert_eq!(shown.len(), 2);
        assert_eq!(of(0), ("One", "Main Artist • Lyricist", Some(&artist)));
        assert_eq!(of(1), ("Two", "Composer", None));
        assert!(merged(all.iter(), None).iter().all(|p| p.uri.is_none()), "groups after the first have no links");
    }
}
