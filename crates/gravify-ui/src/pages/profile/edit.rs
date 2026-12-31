use super::*;
use crate::theme::{HERO_SHADOW, PHOTO_SHADE};
use gravify_state::dialogs::CoverError;
use gravify_state::Change;
use rust_glass::input::Key;

const LEGAL: &str = "By proceeding, you agree to give Spotify access to the image you choose to upload. Please make sure you have the right to upload the image.";
/// The room between two parts of the form.
const GAP: f32 = 16.;

#[derive(Default)]
pub(crate) struct Editor {
    name: String,
    required: bool,
    remove: bool,
    removed_handle: Option<u64>,
}

/// The measures that differ between the two layouts.
struct Form {
    narrow: bool,
    side: f32,
    picture: f32,
}

impl Form {
    fn new(width: f32) -> Self {
        let narrow = width < 520.;
        Self { narrow, side: if narrow { 20. } else { 24. }, picture: if narrow { 144. } else { 180. } }
    }

    /// The title has a line of 1 px below it that cannot be seen.
    fn head(&self) -> f32 {
        2. * self.side + 30.
    }

    fn height(&self, legal: f32) -> f32 {
        // The empty place for further fields keeps its gap.
        let fields = if self.narrow { GAP + 40. + 2. * GAP + 32. } else { 0. };
        self.head() + self.picture + fields + GAP + legal + self.side
    }
}

impl Editor {
    fn error(&self, v: &View) -> Option<&'static str> {
        if self.required {
            return Some("Display name is required.");
        }
        if v.app.profile_save_failed {
            return Some("Failed to save profile changes. Please try again.");
        }
        if let Some(Err(error)) = &v.app.cover {
            return Some(match error {
                CoverError::FileSize => "Image too large. Please select an image below 10MB.",
                CoverError::Small => "Image too small. Images must be at least 300x300.",
                CoverError::Big => "Image too big. Size must be less than 10000 by 10000 pixels.",
                CoverError::Format => "The file you selected isn't supported. Please choose a JPG or PNG file instead.",
                CoverError::Upload => "Failed to upload image. Please try again.",
            });
        }
        None
    }

    pub fn size(&self, ui: &mut Ui, v: &View, screen: Rect) -> Vec2 {
        let width = (screen.width() - 32.0).min(524.0);
        let form = Form::new(width);
        let legal = v.wrapped(ui, t(LEGAL), Text::Marginal, width - 2. * form.side, 4);
        let notice = if self.error(v).is_some() { 48. } else { 0. };
        vec2(width, (form.height(legal.size.y) + notice).min(screen.height() - 32.0))
    }

    pub fn draw(&mut self, ui: &mut Ui, v: &mut View, area: Rect, fresh: bool) -> bool {
        let Some(account) = v.app.store.account.view(&()).ready() else {
            return false;
        };
        if fresh {
            self.name = account.display_name.to_string();
        }
        let form = Form::new(area.width());
        let body = area.shrink(form.side);
        let mut y = area.min.y + form.head();
        if let Some(error) = self.error(v) {
            widgets::form_notice(ui, v, rect(area.min.x + 24., y, area.width() - 48., 32.), error, true);
            y += 48.0;
        }
        let cover = v.app.cover.as_ref().and_then(|c| c.as_ref().ok());
        if cover.map(|c| c.handle) != self.removed_handle {
            self.remove = false;
        }
        let images =
            if self.remove { Default::default() } else { cover.map_or(&account.images, |c| &c.preview).clone() };
        let left = if form.narrow { body.center().x - form.picture / 2. } else { body.min.x };
        let picture = rect(left, y, form.picture, form.picture);
        // Beside the picture the name, an empty place and the button are centred as one group.
        let field = if form.narrow {
            rect(body.min.x, picture.max.y + GAP, body.width(), 40.)
        } else {
            let x = picture.max.x + GAP;
            rect(x, y + 38., body.max.x - x, 40.)
        };
        let below = if form.narrow { field.max.y + 2. * GAP + 32. } else { picture.max.y };
        let legal = v.wrapped(ui, t(LEGAL), Text::Marginal, body.width(), 4);
        let legal_area = rect(body.min.x, below + GAP, legal.size.x, legal.size.y);
        ui.painter().text(legal_area.min, &legal, DARK.text);
        v.mark(ui, "legal-disclaimer", legal_area);
        // The shadow lies on the legal text, but not on the title and the fields.
        if !images.is_empty() {
            ui.painter().shadow(picture.translate(vec2(0., 4.)), form.picture / 2., 60., *HERO_SHADOW);
        }
        v.write(ui, body.min, t("Profile details"), Text::TitleSmall, DARK.text);
        widgets::picture(ui, v, picture, &images, UriKind::User, widgets::Shape::Round);
        v.mark(ui, "profile-picture", picture);
        let saving = v.app.saving_profile;
        match photo_buttons(ui, v, picture, !images.is_empty()) {
            Some(Photo::Choose) if !saving => v.act(Action::ChooseCover),
            Some(Photo::Remove) => {
                self.remove = true;
                self.removed_handle = cover.map(|c| c.handle);
            }
            _ => {}
        }
        if saving {
            let _shade = crate::theme::enter(crate::theme::Region::Media);
            ui.painter().fill(picture, form.picture / 2., OVER_MEDIA.base);
            widgets::eyes(ui, picture.center());
        }
        let enter = ui.ctx.input.take_key(Key::Enter);
        let hint = t("Add a display name");
        let response = widgets::field(ui, v, "name", field, &mut self.name, hint, widgets::Field::Text);
        widgets::field_label(ui, v, response.id, field, "Name");
        if response.changed {
            self.required = false;
            self.name.retain(|c| !c.is_control());
            let mut len = 0;
            self.name.retain(|c| {
                len += c.len_utf16();
                len <= 32
            });
        }
        v.mark(ui, "user-edit-name-input", field);
        let label = if saving { t("Save...") } else { t("Save") };
        let enabled = v.app.online && !v.app.choosing_cover && !saving;
        let width = v.text(ui, label, Text::SmallBold).size.x + 32.;
        let at = vec2(if form.narrow { body.min.x } else { body.max.x - width }, field.max.y + 2. * GAP);
        let save = ui.add_enabled(enabled, |ui| {
            widgets::button(ui, v, "save", at, label, widgets::Fill::White, widgets::Size::Small)
        });
        v.mark(ui, "Save", save.rect);
        if enabled && (save.clicked || enter) {
            let name = self.name.trim();
            if name.is_empty() {
                self.required = true;
                ui.ctx.request_repaint();
                return false;
            }
            let name = (name != &*account.display_name).then(|| name.into());
            let photo = if self.remove { Some(None) } else { cover.cloned().map(Some) };
            if name.is_none() && photo.is_none() {
                return true;
            }
            v.act(Action::Do(Change::EditProfile { user: account.uri.clone(), name, photo }));
        }
        false
    }
}

enum Photo {
    Choose,
    Remove,
}

/// Two texts with a pencil between them, over the picture while the pointer or the keyboard is on it.
fn photo_buttons(ui: &mut Ui, v: &mut View, picture: Rect, shaded: bool) -> Option<Photo> {
    let words = ["Choose photo", "Remove photo"];
    let ids = words.map(|w| ui.make_id(w));
    let shown = ui.pointer_in(picture) || ids.iter().any(|id| ui.ctx.shows_focus(*id));
    let _shade = shaded.then(|| crate::theme::enter(crate::theme::Region::Media));
    if shown && shaded {
        ui.painter().fill(picture, picture.width() / 2., PHOTO_SHADE);
    }
    if shown {
        // The line of the pencil is 5 px higher than its drawing, so everything stands a little above the middle.
        ui.painter().icon(picture.center() - vec2(0., 2.5), 38., Icon::PencilLong, DARK.text);
    }
    let mut asked = None;
    for (i, word) in words.into_iter().enumerate() {
        let text = v.text(ui, t(word), Text::Body);
        let y = if i == 0 { -30.5 - text.size.y } else { 30.5 };
        let place = Rect::from_min_size(picture.center() + vec2(-text.size.x / 2., y), text.size);
        let r = hit(ui, word, place);
        if !shown {
            continue;
        }
        ui.painter().text(place.min, &text, DARK.text);
        if r.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            widgets::underline(ui, place, DARK.text);
        }
        v.mark(ui, word, place);
        if r.clicked {
            asked = Some(if i == 0 { Photo::Choose } else { Photo::Remove });
        }
    }
    asked
}
