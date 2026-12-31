use super::Catalog;
use gravify_ext::{ThemeSpec, ThemeTokenValue};
use gravify_model::RgbColor;
use gravify_state::theme::{Colors, Hex};

/// The colors an extension wrote. They go over those of the chosen theme, and the theme keeps them readable.
#[derive(Default)]
pub(crate) struct Palette(Option<ThemeSpec>);

/// Transparent colors are left out: they would let anything through.
fn value(t: &ThemeSpec, key: &str) -> Option<Hex> {
    let ThemeTokenValue::Color(code) = t.tokens.get(key)? else { return None };
    let digits = code.trim_start_matches('#');
    if digits.len() == 8 && !digits.to_lowercase().ends_with("ff") {
        return None;
    }
    digits.bytes().all(|b| b.is_ascii_hexdigit()).then(|| RgbColor::from_hex(digits)).flatten().map(Hex)
}

impl Palette {
    pub(super) fn from_catalog(c: &Catalog) -> Self {
        Self(c.installed.values().filter(|a| a.running).flat_map(|a| &a.themes).next().cloned())
    }

    /// `None` when no extension changes anything.
    pub fn over(&self, colors: &Colors) -> Option<Colors> {
        let theme = self.0.as_ref()?;
        let mut colors = colors.clone();
        for (key, place) in [
            ("bg.base", &mut colors.panel),
            ("bg.elevated", &mut colors.raised),
            ("bg.highlight", &mut colors.hover),
            ("text.primary", &mut colors.text),
            ("text.secondary", &mut colors.subdued),
            ("accent.primary", &mut colors.accent),
        ] {
            if let Some(color) = value(theme, key) {
                *place = color;
            }
        }
        Some(colors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_state::theme::{contrast, original};

    #[test]
    fn low_contrast_or_transparent_colors_cannot_hide_text() {
        let t = ThemeSpec {
            id: "bad".into(),
            name: "bad".into(),
            tokens: [
                ("text.primary", "#121212"),
                ("accent.primary", "#000"),
                ("text.secondary", "#11111111"),
                ("bg.elevated", "#102030"),
            ]
            .map(|(key, s)| (key.to_string(), ThemeTokenValue::Color(s.into())))
            .into(),
        };
        let own = &original().schemes[0].colors;
        assert!(Palette::default().over(own).is_none());
        let colors = Palette(Some(t)).over(own).unwrap();
        assert_eq!((colors.raised, colors.subdued), (Hex::new(0x102030), own.subdued));
        let page = colors.resolve(None).page;
        assert_eq!(page.raised, RgbColor::from_u32(0x102030));
        for ground in [page.base, page.raised, page.hover] {
            for ink in [page.text, page.subdued] {
                assert!(contrast(ink, ground) >= 4.5);
            }
        }
        assert!(contrast(page.accent, page.raised) >= 4.5);
    }
}
