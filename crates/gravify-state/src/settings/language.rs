//! What the interface can speak.

macro_rules! languages {
    ($($variant:ident $code:literal $name:literal,)*) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum Language {
            #[default]
            $($variant,)*
        }

        impl Language {
            /// In the order of the official client: English, then by code.
            pub const ALL: &[Self] = &[$(Self::$variant),*];

            /// Also what the service is asked for: the code that the official client puts into `Accept-Language`, see
            /// "Language" in docs/spec/settings.md.
            pub const fn code(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)*
                }
            }

            /// What the language calls itself.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }
        }
    };
}

languages! {
    English "en" "English",
    Czech "cs" "Čeština",
    Danish "da" "Dansk",
    German "de" "Deutsch",
    Spanish "es" "Español",
    French "fr" "Français",
    Hungarian "hu" "Magyar",
    Indonesian "id" "Bahasa Indonesia",
    Italian "it" "Italiano",
    Japanese "ja" "日本語",
    Korean "ko" "한국어",
    Norwegian "nb" "Norsk",
    Dutch "nl" "Nederlands",
    Polish "pl" "Polski",
    Portuguese "pt-BR" "Português do Brasil",
    Romanian "ro" "Română",
    Russian "ru" "Русский",
    Swedish "sv" "Svenska",
    Turkish "tr" "Türkçe",
    Ukrainian "uk" "Українська",
    Vietnamese "vi" "Tiếng Việt",
    SimplifiedChinese "zh-CN" "简体中文",
    TraditionalChinese "zh-TW" "繁體中文",
}

impl Language {
    pub fn of(code: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|l| l.code() == code)
    }

    /// The one for somebody whose system speaks `tag`, such as `de-AT`, `zh-Hant-HK` or `pt_PT.UTF-8`.
    pub fn of_system(tag: &str) -> Option<Self> {
        let tag = tag.split(['.', '@']).next()?.replace('_', "-").to_ascii_lowercase();
        let mut parts = tag.split('-');
        Some(match parts.next()? {
            "zh" if parts.clone().any(|p| p == "hans") => Self::SimplifiedChinese,
            "zh" if parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo")) => Self::TraditionalChinese,
            "zh" => Self::SimplifiedChinese,
            // The only Portuguese there is.
            "pt" => Self::Portuguese,
            "no" | "nn" => Self::Norwegian,
            // The old code of Indonesian.
            "in" => Self::Indonesian,
            language => Self::of(language)?,
        })
    }

    /// The first of those that somebody prefers which gravify speaks.
    pub fn of_systems(tags: impl IntoIterator<Item = impl AsRef<str>>) -> Option<Self> {
        tags.into_iter().find_map(|tag| Self::of_system(tag.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_languages_stand_in_the_order_of_the_official_client() {
        let codes: Vec<_> = Language::ALL.iter().map(|l| l.code()).collect();
        assert_eq!((codes[0], codes.len()), ("en", 23));
        assert!(codes[1..].is_sorted());
        assert_eq!(Language::default(), Language::English);
        assert!(Language::ALL
            .iter()
            .all(|&l| Language::of(l.code()) == Some(l) && Language::of_system(l.code()) == Some(l)));
    }

    #[test]
    fn the_language_of_a_system_finds_ours() {
        use Language::*;
        for (tag, language) in [
            ("de-AT", Some(German)),
            ("en-GB", Some(English)),
            ("tr-TR", Some(Turkish)),
            ("es-419", Some(Spanish)),
            ("pt-PT", Some(Portuguese)),
            ("pt_BR.UTF-8", Some(Portuguese)),
            ("nn-NO", Some(Norwegian)),
            ("zh-Hans-HK", Some(SimplifiedChinese)),
            ("zh-SG", Some(SimplifiedChinese)),
            ("zh-Hant-HK", Some(TraditionalChinese)),
            ("zh_TW", Some(TraditionalChinese)),
            ("fil-PH", None),
            ("ar-EG", None),
            ("C", None),
            ("", None),
        ] {
            assert_eq!(Language::of_system(tag), language, "{tag}");
        }
        assert_eq!(Language::of_systems(["ar-EG", "fr-FR", "en-US"]), Some(French));
        assert_eq!(Language::of_systems(["ar-EG"]), None);
    }
}
