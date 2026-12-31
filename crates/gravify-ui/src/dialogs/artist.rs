//! About the artist: pictures, numbers, links and the whole text. docs/spec/windows.md, 2.1.
use super::*;
use crate::motion::PICTURE_TURN_MS;
use crate::theme::about::{self as look, *};
use crate::words::{count, put, thousands};
use gravify_model::{ArtistFact, ArtistFactKind, ImageSet};
use gravify_state::music::ArtistDetails;
use rust_glass::widgets::scroll::scroll_content_size;

#[derive(Default)]
pub(super) struct Window {
    photo: usize,
    /// Of everything in it, as it was laid out last.
    height: Option<f32>,
}

/// How a kind of link is called and what stands before it. The server names it in capitals.
fn sign(name: &str) -> (&str, Option<Icon>) {
    let known = [
        ("FACEBOOK", "Facebook", Icon::Facebook),
        ("TWITTER", "X", Icon::X),
        ("INSTAGRAM", "Instagram", Icon::Instagram),
        ("WIKIPEDIA", "Wikipedia", Icon::ExternalLink),
        ("SOUNDBETTER", "Hire Me on SoundBetter", Icon::SoundBetter),
        ("WHATSAPP", "WhatsApp Channel", Icon::WhatsApp),
        ("TIKTOK", "TikTok", Icon::TikTok),
    ];
    match known.into_iter().find(|k| k.0.eq_ignore_ascii_case(name)) {
        Some((_, label, icon)) => (t(label), Some(icon)),
        None if name.eq_ignore_ascii_case("OTHER") => (t("Other"), None),
        None => (name, None),
    }
}

/// The whole picture in the middle of `room`.
fn contained(images: &ImageSet, room: Rect) -> Rect {
    let sizes = images.sources.iter().filter_map(|i| i.width.zip(i.height));
    let Some((w, h)) = sizes.filter(|(w, h)| *w > 0 && *h > 0).max() else { return room };
    let shape = w as f32 / h as f32;
    let size = vec2(room.width().min(room.height() * shape), room.height().min(room.width() / shape));
    Rect::from_center_size(room.center(), size)
}

/// A white sign on a dark disk, for the top of a picture.
fn disk(ui: &mut Ui, v: &mut View, id: &str, center: Vec2, icon: Icon, tip: &str) -> Response {
    let _picture = enter(Region::Media);
    let ground = Rect::from_center_size(center, Vec2::splat(DISK));
    let on = motion::fade(ui.ctx, ui.make_id((id, "disk")), ui.pointer_in(ground), motion::CONTROL_MS, Curve::EASE);
    ui.painter().fill(ground, DISK / 2., look::GROUND.lerp(DARK.base, on));
    let r = widgets::icon_button_in(ui, v, id, center, icon, 16., false, true, tip, QUIET);
    v.mark(ui, id, r.rect);
    r
}

impl Window {
    pub fn size(&self, screen: Rect) -> Vec2 {
        let most = screen.height() * HIGHEST;
        vec2(WIDTH.min(screen.width() - 32.), self.height.map_or(most, |h| h.min(most)))
    }

    /// Returns whether it asks to be closed.
    pub fn draw(&mut self, ui: &mut Ui, v: &mut View, area: Rect, uri: &Uri, fresh: bool) -> bool {
        let Some(a) = v.app.store.artists.view(uri).ready() else { return true };
        v.mark(ui, "artist-about", area);
        // It is as high as its contents, and those are only known once they were laid out.
        if self.height.is_none() {
            ui.opacity = 0.;
            ui.ctx.request_repaint();
        }
        let whole = ui.mask;
        ui.mask = ui.painter().add_mask(area, *radius::PANEL, false, Default::default());
        ui.in_rect("about", area, |ui| {
            ui.spacing = 0.;
            ScrollArea::new().id("bio").show(ui, |ui| {
                if !a.gallery.is_empty() {
                    self.gallery(ui, v, &a.gallery);
                }
                contents(ui, v, a, uri);
            });
            let height = scroll_content_size(ui, "bio").y;
            if self.height != Some(height) && height > 0. {
                self.height = Some(height);
                ui.ctx.request_repaint();
            }
        });
        ui.mask = whole;
        let at = vec2(area.max.x - 16. - DISK / 2., area.min.y + 16. + DISK / 2.);
        let close = disk(ui, v, "close-dialog", at, Icon::Close, t("Close"));
        v.mark(ui, "Close", close.rect);
        if fresh {
            ui.ctx.set_focus(Some(close.id));
        }
        close.clicked
    }

    fn gallery(&mut self, ui: &mut Ui, v: &mut View, pictures: &[ImageSet]) {
        let width = ui.available_width();
        let room = ui.allocate(vec2(width, (width * 9. / 16.).round()));
        let last = pictures.len() - 1;
        self.photo = self.photo.min(last);
        let back = self.photo > 0 && !ui.inert && ui.ctx.input.take_key(Key::Left);
        let on = self.photo < last && !ui.inert && ui.ctx.input.take_key(Key::Right);
        let id = ui.make_id("gallery");
        let at = motion::transition(ui.ctx, id, self.photo as f32, PICTURE_TURN_MS, Curve::EASE);
        ui.painter().fill(room, 0., Color::BLACK);
        for (i, images) in pictures.iter().enumerate().take(last.min(at as usize + 1) + 1).skip(at as usize) {
            let place = room.translate(vec2((i as f32 - at) * width, 0.));
            if place.intersects(&room) {
                let shown = contained(images, place);
                widgets::picture(ui, v, shown, images, UriKind::Artist, widgets::Shape::Square(0.));
                v.mark(ui, "gallery-picture", shown);
            }
        }
        for next in [self.photo.checked_sub(1), Some(self.photo + 1)].into_iter().flatten().filter(|i| *i <= last) {
            v.pictures.ahead(ui.ctx, &pictures[next], contained(&pictures[next], room).size());
        }
        let edge = 48. + DISK / 2.;
        let mut to = self.photo + usize::from(on) - usize::from(back);
        if self.photo > 0 {
            let at = vec2(room.min.x + edge, room.center().y);
            to -= usize::from(disk(ui, v, "gallery-previous", at, Icon::ChevronLeft, t("Previous")).clicked && !back);
        }
        if self.photo < last {
            let at = vec2(room.max.x - edge, room.center().y);
            to += usize::from(disk(ui, v, "gallery-next", at, Icon::ChevronRight, t("Next")).clicked && !on);
        }
        if to != self.photo {
            self.photo = to;
            ui.ctx.request_repaint();
        }
    }
}

fn link(ui: &mut Ui, id: &str, area: Rect, label: &str) -> Response {
    let id = ui.make_id(id);
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Link, area) {
        node.label = label.into();
    }
    ui.focus_ring(id, area, 2.);
    r
}

/// The numbers, cities and links on the left and the text on the right.
fn contents(ui: &mut Ui, v: &mut View, a: &ArtistDetails, uri: &Uri) {
    let start = ui.next_pos() + Vec2::splat(PADDING);
    let room = ui.available_width() - 2. * PADDING;
    let numbers = [(a.followers, t("Followers")), (a.monthly_listeners, t("Monthly Listeners"))]
        .map(|(n, label)| (v.text(ui, &thousands(n), Text::TitleMedium), v.text(ui, label, Text::Small)));
    // The text gives way to a long number, but not to a long name.
    let widest = numbers.iter().fold(0f32, |w, (n, label)| w.max(n.size.x).max(label.size.x));
    let left = (room - TEXT_WIDTH).max(widest + PADDING);
    let right = room - left;
    let fit = left - 16.;
    let mut at = start;
    if let Some(rank) = a.rank.filter(|r| *r > 0) {
        rank_disk(ui, v, at, rank);
        at.y += 80. + PADDING;
    }
    for (number, label) in &numbers {
        ui.painter().text(at, number, DARK.text);
        at.y += number.size.y;
        ui.painter().text(at, label, DARK.subdued);
        at.y += label.size.y + PADDING;
    }
    for city in &a.top_cities {
        let name = v.fit(ui, &format!("{}, {}", city.city, city.country), Text::SmallBold, fit);
        ui.painter().text(at, &name, DARK.text);
        let label = count("{0} listener", "{0} listeners", city.listeners);
        v.write(ui, at + vec2(0., 20.), &label, Text::Small, DARK.subdued);
        at.y += 56.;
    }
    if !a.external_links.is_empty() {
        at.y += if a.top_cities.is_empty() { 0. } else { 8. };
        for (i, link) in a.external_links.iter().enumerate() {
            let (name, icon) = sign(&link.name);
            let r = widgets::signed_link(ui, v, ("social", i), at, icon, name, fit, DARK.text.fade(QUIET.a));
            v.mark(ui, "artist-link", r.rect);
            if r.clicked {
                v.act(Action::OpenUrl(link.url.to_string()))
            }
            at.y += 40.;
        }
    }
    // Every group on the left has its own room below.
    at.y += if a.external_links.is_empty() && a.top_cities.is_empty() { 0. } else { 16. };
    let line = v.text(ui, t("Report"), Text::SmallBold);
    let place = rect(at.x, at.y, line.size.x + 8. + 16., 20.);
    let r = link(ui, "artist-report", place, t("Report"));
    let color = if r.hovered { DARK.text } else { DARK.subdued };
    ui.painter().text(vec2(at.x, place.center().y - line.size.y / 2.), &line, color);
    ui.painter().icon(vec2(place.max.x - 8., place.center().y), 16., Icon::ExternalLink, color);
    v.mark(ui, "artist-report", place);
    if r.clicked && v.app.online {
        v.act(Action::OpenUrl(uri.report_page()))
    }
    at.y = place.max.y;
    let mut end = start.y - 4.;
    let bio = ui.layout_text(&a.bio, &Text::Body.style(v.narrow).wrap(right));
    v.mark(ui, "artist-bio", Rect::from_min_size(vec2(start.x + left, end), bio.size));
    ui.painter().text(vec2(start.x + left, end), &bio, DARK.subdued);
    let key = ui.make_id("bio-links");
    widgets::text_links(ui, v, key, (&a.bio, &a.bio_links), &bio, vec2(start.x + left, end));
    end += bio.size.y;
    if a.bio_own {
        end += 32.;
        let face = rect(start.x + left, end, 32., 32.);
        widgets::picture(ui, v, face, &a.avatar, UriKind::Artist, widgets::Shape::Round);
        let line = v.fit(ui, &put("Posted By {0}", &a.name), Text::Small, right - 40.);
        ui.painter().text(vec2(face.max.x + 8., face.center().y - line.size.y / 2.), &line, DARK.subdued);
        v.mark(ui, "artist-author", face);
        end = face.max.y;
    }
    v.act(Action::Want(Query::ArtistFacts(uri.clone())));
    if let Some(all) = v.app.store.artist_facts.view(uri).ready().filter(|f| !f.is_empty()) {
        end += if a.bio.is_empty() { 0. } else { 32. };
        end = facts(ui, v, vec2(start.x + left, end), right, all, true);
    }
    ui.space(at.y.max(end) - start.y + 2. * PADDING);
}

/// What the service says about the artist, each with its sign. Returns where it ends. `card` puts a ground behind it.
pub(crate) fn facts(ui: &mut Ui, v: &mut View, at: Vec2, width: f32, all: &[ArtistFact], card: bool) -> f32 {
    const ROW: f32 = 24.;
    let edge = if card { 16. } else { 0. };
    let (from, wide) = (at + Vec2::splat(edge), width - 2. * edge);
    let more = t("Learn more");
    let verified = put(
        "This artist has grown an active fanbase to be eligible for review and has met Spotify's criteria for profile authenticity. {0}",
        more,
    );
    let style = Text::Small.style(v.narrow).wrap(wide - 24.);
    let lines: Vec<_> = all
        .iter()
        .map(|fact| {
            let verifies = fact.kind == ArtistFactKind::Verified;
            (fact.kind, ui.layout_text(if verifies { &verified } else { &fact.text }, &style))
        })
        .collect();
    let height = 24. + lines.iter().map(|(_, l)| ROW + l.size.y).sum::<f32>();
    let area = rect(at.x, at.y, width, height + 2. * edge);
    if card {
        ui.painter().fill(area, *radius::PANEL, *FACTS);
    }
    v.mark(ui, "artist-facts", area);
    let title = v.text(ui, t("Artist details"), Text::BodyBold);
    ui.painter().text(vec2(from.x, from.y + 12. - title.size.y / 2.), &title, DARK.text);
    let beta = v.text(ui, t("Beta"), Text::SmallBold);
    let tag = rect(from.x + title.size.x + 8., from.y, beta.size.x + 12., 24.);
    ui.painter().fill(tag, *radius::BASE, ACCENT.base);
    ui.painter().text_centered(tag, &beta, ACCENT.text, 1.);
    let mut y = from.y + 24.;
    for (kind, line) in lines {
        y += ROW;
        let (icon, color) = match kind {
            ArtistFactKind::Verified => (Icon::Verified, *GREEN),
            ArtistFactKind::Releases => (Icon::Note, DARK.subdued),
            ArtistFactKind::EditorialPlaylists => (Icon::PlaylistContext, DARK.subdued),
            ArtistFactKind::Tours => (Icon::Ticket, DARK.subdued),
            ArtistFactKind::Registered => (Icon::UserNote, DARK.subdued),
            ArtistFactKind::FreshFinds => (Icon::Star, DARK.subdued),
        };
        ui.painter().icon(vec2(from.x + 8., y + 9.), 16., icon, color);
        let origin = vec2(from.x + 24., y);
        ui.painter().text(origin, &line, DARK.subdued);
        let words = (kind == ArtistFactKind::Verified).then(|| verified.rfind(more)).flatten();
        if let Some((start, (left, right))) = words.and_then(|s| Some((s, line.span(s, s + more.len())?))) {
            let (_, top, tall) = line.caret(start);
            let place = rect(origin.x + left, origin.y + top, right - left, tall);
            let r = link(ui, "verified-more", place, more);
            let color = if r.hovered { DARK.text } else { DARK.subdued };
            widgets::underline(ui, place, color);
            v.mark(ui, "verified-more", place);
            if r.clicked {
                v.act(Action::OpenUrl(VERIFIED_HELP.into()));
            }
        }
        y += line.size.y;
    }
    area.max.y
}

const VERIFIED_HELP: &str = "https://support.spotify.com/article/verified-by-spotify/";

/// The place among all artists. The card on the page has it too.
pub(crate) fn rank_disk(ui: &mut Ui, v: &mut View, at: Vec2, rank: u32) {
    let disk = Rect::from_min_size(at, Vec2::splat(80.));
    ui.painter().fill(disk, 40., ARTIST_RANK);
    let n = v.text(ui, &format!("#{}", thousands(rank.into())), Text::TitleSmall);
    ui.painter().text_centered(disk.translate(vec2(0., -8.)), &n, Color::WHITE, 1.);
    let title = v.text(ui, t("in the world"), Text::Marginal);
    ui.painter().text_centered(disk.translate(vec2(0., 14.)), &title, Color::WHITE, 1.);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_have_the_names_people_know() {
        assert_eq!(sign("TWITTER").0, "X");
        assert_eq!(sign("SOUNDBETTER").0, "Hire Me on SoundBetter");
        assert!(sign("INSTAGRAM").1.is_some() && sign("OTHER").1.is_none());
        assert_eq!(sign("Blog").0, "Blog");
    }

    #[test]
    fn a_picture_is_shown_whole() {
        let of = |w, h| {
            let image = gravify_model::Image { url: "x".into(), width: Some(w), height: Some(h) };
            contained(&ImageSet { sources: [image].into() }, rect(0., 0., 768., 432.))
        };
        assert_eq!(of(1600, 900), rect(0., 0., 768., 432.));
        assert_eq!(of(500, 500), rect(168., 0., 432., 432.));
        assert_eq!(of(2000, 500), rect(0., 120., 768., 192.));
    }
}
