//! From the few colors of a scheme to all that the interface needs, readable whatever the scheme says.

use super::{Colors, Hex};
use gravify_model::RgbColor;

const WHITE: RgbColor = RgbColor::new(255, 255, 255);
const BLACK: RgbColor = RgbColor::new(0, 0, 0);

/// Relative luminance as WCAG defines it.
fn luminance(c: RgbColor) -> f32 {
    let channel = |v: u8| {
        let s = f32::from(v) / 255.;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    channel(c.r) * 0.2126 + channel(c.g) * 0.7152 + channel(c.b) * 0.0722
}

/// From 1 for the same color to 21 for black on white.
pub fn contrast(a: RgbColor, b: RgbColor) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn mix(a: RgbColor, b: RgbColor, part: f32) -> RgbColor {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * part).round() as u8;
    RgbColor::new(channel(a.r, b.r), channel(a.g, b.g), channel(a.b, b.b))
}

/// `ink` itself when it has this contrast on every one of `grounds`, otherwise the nearest color on the way to white or
/// black that has it. Where neither way is enough, white or black, whichever is better.
pub fn readable(ink: RgbColor, grounds: &[RgbColor], least: f32) -> RgbColor {
    let worst = |c: RgbColor| grounds.iter().map(|&g| contrast(c, g)).fold(f32::INFINITY, f32::min);
    if worst(ink) >= least {
        return ink;
    }
    let end = if worst(WHITE) >= worst(BLACK) { WHITE } else { BLACK };
    (1..=20).map(|n| mix(ink, end, n as f32 / 20.)).find(|&c| worst(c) >= least).unwrap_or(end)
}

/// A ground and everything that can stand on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    pub dark: bool,
    pub base: RgbColor,
    /// Cards, menus and fields on it.
    pub raised: RgbColor,
    /// The same under the pointer.
    pub hover: RgbColor,
    pub press: RgbColor,
    pub text: RgbColor,
    pub subdued: RgbColor,
    /// Icons that stand back.
    pub faint: RgbColor,
    pub accent: RgbColor,
    pub accent_hover: RgbColor,
    pub accent_press: RgbColor,
    pub on_accent: RgbColor,
    pub line: RgbColor,
    pub error: RgbColor,
}

/// Every color the interface draws with, by place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolved {
    /// The page, the right panel, menus and dialogs.
    pub page: Ground,
    /// The library.
    pub side: Ground,
    /// What stands on the window itself.
    pub window: Ground,
    pub player: Ground,
    pub glow: RgbColor,
}

const TEXT: f32 = 4.5;
const SIGN: f32 = 3.0;

pub fn is_dark(c: RgbColor) -> bool {
    contrast(WHITE, c) > contrast(BLACK, c)
}

/// White or black, whichever is easier to read on `ground`.
fn ink(ground: RgbColor) -> RgbColor {
    if is_dark(ground) {
        WHITE
    } else {
        BLACK
    }
}

impl Colors {
    /// `accent` takes the place of the accent of the scheme.
    pub fn resolve(&self, accent: Option<RgbColor>) -> Resolved {
        let accent = accent.unwrap_or(self.accent.0);
        let side = self.sidebar.map_or(self.panel.0, |c| c.0);
        let own_text = self.sidebar_text.filter(|_| self.sidebar.is_some()).map(|c| c.0);
        Resolved {
            page: self.ground(self.panel.0, None, accent),
            side: self.ground(side, own_text, accent),
            window: self.ground(
                self.window.0,
                own_text.filter(|_| self.window == self.sidebar.unwrap_or(self.panel)),
                accent,
            ),
            player: self.ground(self.player.unwrap_or(self.window).0, None, accent),
            glow: self.glow.map_or(mix(self.window.0, accent, 0.35), |c| c.0),
        }
    }

    fn ground(&self, base: RgbColor, text: Option<RgbColor>, accent: RgbColor) -> Ground {
        let dark = is_dark(base);
        let wanted = text.unwrap_or(self.text.0);
        // On a ground of its own color, such as a green library, the colors for the page do not fit.
        let own =
            text.is_some() || is_dark(self.panel.0) != dark || base != self.panel.0 && contrast(wanted, base) < TEXT;
        // A step towards the ink takes contrast away. Where too little would be left it goes the other way.
        let away = |from: RgbColor, part: f32| {
            let near = mix(from, ink(base), part);
            if contrast(ink(base), near) >= TEXT {
                near
            } else {
                mix(from, if dark { BLACK } else { WHITE }, part)
            }
        };
        let step = |c: Hex, part: f32| {
            if own || is_dark(c.0) != dark || contrast(ink(base), c.0) < TEXT {
                away(base, part)
            } else {
                c.0
            }
        };
        let (raised, mut hover) = (step(self.raised, 0.1), step(self.hover, 0.17));
        if contrast(raised, hover) < 1.03 {
            hover = away(raised, 0.08);
        }
        // Text stands on all of these, so one repair has to be enough for all.
        let grounds = [base, raised, hover];
        let text = readable(wanted, &grounds, TEXT);
        let subdued = if own { mix(text, base, 0.2) } else { self.subdued.0 };
        let accent = readable(accent, &grounds[..2], TEXT);
        let on_accent = ink(accent);
        let line = self.line.map(|c| c.0).filter(|_| !own);
        Ground {
            dark,
            base,
            raised,
            hover,
            press: mix(raised, if dark { BLACK } else { WHITE }, 0.2),
            text,
            subdued: readable(subdued, &grounds, TEXT),
            faint: readable(mix(subdued, base, 0.35), &grounds[..2], SIGN),
            accent,
            accent_hover: mix(accent, ink(on_accent), 0.12),
            accent_press: mix(accent, BLACK, 0.15),
            on_accent,
            line: line.unwrap_or(mix(base, ink(base), 0.1)),
            error: readable(self.error.map_or(RgbColor::from_u32(0xf3727f), |c| c.0), &grounds[..2], TEXT),
        }
    }
}
