use super::*;

/// What `Intl` of Node 24 (CLDR 48) writes in each language: three numbers, a percentage, five short numbers, "3 October",
/// "13 January 2027", "September 2027", "Tuesday, 27 April" in short, then "November 2027", "3 August 2027" and
/// "Wednesday, 24 February 2027" in long, three times of day, the form for each of [`PLURALS`], the first day of a week.
#[rustfmt::skip]
const CLDR: [(&str, [&str; 21]); 23] = [
    ("en", ["1,234", "12,345", "1,234,567", "80%", "2K", "12K", "310K", "1.2M", "2B", "Oct 3", "Jan 13, 2027", "Sep 2027", "Tue, Apr 27", "November 2027", "August 3, 2027", "Wednesday, February 24, 2027", "9:05\u{202f}AM", "8:05\u{202f}PM", "12:05\u{202f}AM", "1011111111111", "7"]),
    ("cs", ["1\u{a0}234", "12\u{a0}345", "1\u{a0}234\u{a0}567", "80\u{a0}%", "2\u{a0}tis.", "12\u{a0}tis.", "310\u{a0}tis.", "1,2\u{a0}mil.", "2\u{a0}mld.", "3. 10.", "13. 1. 2027", "září 2027", "út 27. 4.", "listopad 2027", "3. srpna 2027", "středa 24. února 2027", "9:05", "20:05", "0:05", "2012222222222", "1"]),
    ("da", ["1.234", "12.345", "1.234.567", "80\u{a0}%", "2\u{a0}t", "12\u{a0}t", "310\u{a0}t", "1,2\u{a0}mio.", "2\u{a0}mia.", "3. okt.", "13. jan. 2027", "sep. 2027", "tirs. 27. apr.", "november 2027", "3. august 2027", "onsdag den 24. februar 2027", "09.05", "20.05", "00.05", "1011111111111", "1"]),
    ("de", ["1.234", "12.345", "1.234.567", "80\u{a0}%", "2000", "12.000", "310.000", "1,2\u{a0}Mio.", "2\u{a0}Mrd.", "3. Okt.", "13. Jan. 2027", "Sept. 2027", "Di., 27. Apr.", "November 2027", "3. August 2027", "Mittwoch, 24. Februar 2027", "09:05", "20:05", "00:05", "1011111111111", "1"]),
    ("es", ["1234", "12.345", "1.234.567", "80\u{a0}%", "2\u{a0}mil", "12\u{a0}mil", "310\u{a0}mil", "1,2\u{a0}M", "2000\u{a0}M", "3 oct", "13 ene 2027", "sept 2027", "mar, 27 abr", "noviembre de 2027", "3 de agosto de 2027", "miércoles, 24 de febrero de 2027", "9:05", "20:05", "0:05", "1011111111111", "1"]),
    ("fr", ["1\u{202f}234", "12\u{202f}345", "1\u{202f}234\u{202f}567", "80\u{a0}%", "2\u{a0}k", "12\u{a0}k", "310\u{a0}k", "1,2\u{a0}M", "2\u{a0}Md", "3 oct.", "13 janv. 2027", "sept. 2027", "mar. 27 avr.", "novembre 2027", "3 août 2027", "mercredi 24 février 2027", "09:05", "20:05", "00:05", "0011111111111", "1"]),
    ("hu", ["1234", "12\u{a0}345", "1\u{a0}234\u{a0}567", "80%", "2\u{a0}E", "12\u{a0}E", "310\u{a0}E", "1,2\u{a0}M", "2\u{a0}Mrd", "okt. 3.", "2027. jan. 13.", "2027. szept.", "ápr. 27., K", "2027. november", "2027. augusztus 3.", "2027. február 24., szerda", "9:05", "20:05", "0:05", "1011111111111", "1"]),
    ("id", ["1.234", "12.345", "1.234.567", "80%", "2\u{a0}rb", "12\u{a0}rb", "310\u{a0}rb", "1,2\u{a0}jt", "2\u{a0}M", "3 Okt", "13 Jan 2027", "Sep 2027", "Sel, 27 Apr", "November 2027", "3 Agustus 2027", "Rabu, 24 Februari 2027", "09.05", "20.05", "00.05", "1011111111111", "7"]),
    ("it", ["1234", "12.345", "1.234.567", "80%", "2K", "12K", "310K", "1,2\u{a0}Mln", "2\u{a0}Mld", "3 ott", "13 gen 2027", "set 2027", "mar 27 apr", "novembre 2027", "3 agosto 2027", "mercoledì 24 febbraio 2027", "09:05", "20:05", "00:05", "1011111111111", "1"]),
    ("ja", ["1,234", "12,345", "1,234,567", "80%", "2000", "1.2万", "31万", "120万", "20億", "10月3日", "2027年1月13日", "2027年9月", "4月27日(火)", "2027年11月", "2027年8月3日", "2027年2月24日水曜日", "9:05", "20:05", "0:05", "1011111111111", "7"]),
    ("ko", ["1,234", "12,345", "1,234,567", "80%", "2천", "1.2만", "31만", "120만", "20억", "10월 3일", "2027년 1월 13일", "2027년 9월", "4월 27일 (화)", "2027년 11월", "2027년 8월 3일", "2027년 2월 24일 수요일", "오전 9:05", "오후 8:05", "오전 12:05", "1011111111111", "7"]),
    ("nb", ["1\u{a0}234", "12\u{a0}345", "1\u{a0}234\u{a0}567", "80\u{a0}%", "2k", "12k", "310k", "1,2\u{a0}mill.", "2\u{a0}mrd.", "3. okt.", "13. jan. 2027", "sep. 2027", "tir. 27. apr.", "november 2027", "3. august 2027", "onsdag 24. februar 2027", "09:05", "20:05", "00:05", "1011111111111", "1"]),
    ("nl", ["1.234", "12.345", "1.234.567", "80%", "2K", "12K", "310K", "1,2\u{a0}mln.", "2\u{a0}mld.", "3 okt", "13 jan 2027", "sep 2027", "di 27 apr", "november 2027", "3 augustus 2027", "woensdag 24 februari 2027", "09:05", "20:05", "00:05", "1011111111111", "1"]),
    ("pl", ["1234", "12\u{a0}345", "1\u{a0}234\u{a0}567", "80%", "2\u{a0}tys.", "12\u{a0}tys.", "310\u{a0}tys.", "1,2\u{a0}mln", "2\u{a0}mld", "3 paź", "13 sty 2027", "wrz 2027", "wt., 27 kwi", "listopad 2027", "3 sierpnia 2027", "środa, 24 lutego 2027", "09:05", "20:05", "00:05", "2012222122212", "1"]),
    ("pt-BR", ["1.234", "12.345", "1.234.567", "80%", "2\u{a0}mil", "12\u{a0}mil", "310\u{a0}mil", "1,2\u{a0}mi", "2\u{a0}bi", "3 de out.", "13 de jan. de 2027", "set. de 2027", "ter., 27 de abr.", "novembro de 2027", "3 de agosto de 2027", "quarta-feira, 24 de fevereiro de 2027", "09:05", "20:05", "00:05", "0011111111111", "7"]),
    ("ro", ["1.234", "12.345", "1.234.567", "80\u{a0}%", "2\u{a0}K", "12\u{a0}K", "310\u{a0}K", "1,2\u{a0}mil.", "2\u{a0}mld.", "3 oct.", "13 ian. 2027", "sept. 2027", "mar., 27 apr.", "noiembrie 2027", "3 august 2027", "miercuri, 24 februarie 2027", "09:05", "20:05", "00:05", "1011112221122", "1"]),
    ("ru", ["1\u{a0}234", "12\u{a0}345", "1\u{a0}234\u{a0}567", "80\u{a0}%", "2\u{a0}тыс.", "12\u{a0}тыс.", "310\u{a0}тыс.", "1,2\u{a0}млн", "2\u{a0}млрд", "3 окт.", "13 янв. 2027\u{202f}г.", "сент. 2027\u{202f}г.", "вт, 27 апр.", "ноябрь 2027\u{202f}г.", "3 августа 2027\u{202f}г.", "среда, 24 февраля 2027\u{202f}г.", "09:05", "20:05", "00:05", "2012220120212", "1"]),
    ("sv", ["1\u{a0}234", "12\u{a0}345", "1\u{a0}234\u{a0}567", "80\u{a0}%", "2\u{a0}tn", "12\u{a0}tn", "310\u{a0}tn", "1,2\u{a0}mn", "2\u{a0}md", "3 okt.", "13 jan. 2027", "sep. 2027", "tis 27 apr.", "november 2027", "3 augusti 2027", "onsdag 24 februari 2027", "09:05", "20:05", "00:05", "1011111111111", "1"]),
    ("tr", ["1.234", "12.345", "1.234.567", "%80", "2\u{a0}B", "12\u{a0}B", "310\u{a0}B", "1,2\u{a0}Mn", "2\u{a0}Mr", "3 Eki", "13 Oca 2027", "Eyl 2027", "27 Nis Sal", "Kasım 2027", "3 Ağustos 2027", "24 Şubat 2027 Çarşamba", "09:05", "20:05", "00:05", "1011111111111", "1"]),
    ("uk", ["1\u{a0}234", "12\u{a0}345", "1\u{a0}234\u{a0}567", "80%", "2\u{a0}тис.", "12\u{a0}тис.", "310\u{a0}тис.", "1,2\u{a0}млн", "2\u{a0}млрд", "3 жовт.", "13 січ. 2027\u{202f}р.", "вер. 2027\u{202f}р.", "вт, 27 квіт.", "листопад 2027\u{202f}р.", "3 серпня 2027\u{202f}р.", "середа, 24 лютого 2027\u{202f}р.", "09:05", "20:05", "00:05", "2012220120212", "1"]),
    ("vi", ["1.234", "12.345", "1.234.567", "80%", "2\u{a0}N", "12\u{a0}N", "310\u{a0}N", "1,2\u{a0}Tr", "2\u{a0}T", "3 thg 10", "13 thg 1, 2027", "thg 9 2027", "Thứ 3, 27 thg 4", "tháng 11 năm 2027", "3 tháng 8, 2027", "Thứ Tư, 24 tháng 2, 2027", "09:05", "20:05", "00:05", "1011111111111", "1"]),
    ("zh-CN", ["1,234", "12,345", "1,234,567", "80%", "2000", "1.2万", "31万", "120万", "20亿", "10月3日", "2027年1月13日", "2027年9月", "4月27日周二", "2027年11月", "2027年8月3日", "2027年2月24日星期三", "09:05", "20:05", "00:05", "1011111111111", "1"]),
    ("zh-TW", ["1,234", "12,345", "1,234,567", "80%", "2000", "1.2萬", "31萬", "120萬", "20億", "10月3日", "2027年1月13日", "2027年9月", "4月27日週二", "2027年11月", "2027年8月3日", "2027年2月24日 星期三", "上午9:05", "下午8:05", "上午12:05", "1011111111111", "7"]),
];

const PLURALS: [u64; 13] = [0, 1, 2, 5, 11, 12, 21, 22, 25, 101, 111, 122, 1000];

#[test]
fn numbers_dates_and_plurals_are_written_as_in_the_cldr() {
    let mut wrong = Vec::new();
    for (language, (code, cldr)) in Language::ALL.iter().zip(CLDR) {
        assert_eq!(language.code(), code);
        speak(*language);
        let m = manner();
        let plurals = PLURALS.map(|n| if m.forms > 1 { (m.form)(n) } else { usize::from(!(m.single)(n)) });
        let ours = [
            thousands(1234),
            thousands(12_345),
            thousands(1_234_567),
            percent(80),
            compact(2000),
            compact(12_000),
            compact(310_000),
            compact(1_200_000),
            compact(2_000_000_000),
            event_day("2027-10-03"),
            released("2027-01-13", false),
            calendar(8, None, Some("2027")),
            event_line("2027-04-27", ""),
            month_of(2027, 11),
            released("2027-08-03", true),
            event_long("2027-02-24", ""),
            hour_of(9, 5),
            hour_of(20, 5),
            hour_of(0, 5),
            plurals.map(|n| n.to_string()).concat(),
            (if m.from_monday { "1" } else { "7" }).to_owned(),
        ];
        for (ours, cldr) in ours.into_iter().zip(cldr) {
            // English and Turkish were here first, with a plain space before the unit.
            let cldr =
                if matches!(code, "en" | "tr") { cldr.replace(['\u{a0}', '\u{202f}'], " ") } else { cldr.into() };
            if ours != cldr {
                wrong.push(format!("{code}: {ours:?} is {cldr:?} in the CLDR"));
            }
        }
    }
    speak(Language::English);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn days_of_this_week_go_by_their_name_and_lengths_are_spelled_out() {
    let now =
        time::OffsetDateTime::parse("2026-12-29T09:00:00Z", &time::format_description::well_known::Rfc3339).unwrap();
    assert_eq!(day("2026-12-29T01:00:00Z", now), "Today");
    assert_eq!(day("2026-12-28T08:00:00Z", now), "Monday");
    assert_eq!(day("2026-12-24T08:00:00Z", now), "Dec 24");
    assert_eq!(day("2025-07-04T08:00:00Z", now), "Jul 2025");
    assert_eq!(spoken(2_203_000), "36 min 43 sec");
    assert_eq!(spoken(5_163_000), "1 hr 26 min");
    assert_eq!(spoken(7_200_000), "2 hr");
}

#[test]
fn episode_dates_name_the_year_only_when_it_is_another_one() {
    assert_eq!(published("2026-12-11T08:00:00Z", 2026), "Dec 11");
    assert_eq!(published("2026-08-05", 2026), "Aug 5");
    assert_eq!(published("2025-07-02T08:00:00Z", 2026), "Jul 2025");
    assert_eq!(published("2025-07", 2026), "Jul 2025");
    assert_eq!(published("soon", 2026), "soon");
    assert_eq!(
        [20_000, 103_421, 181_417, 3_900_000, 7_200_000].map(minutes),
        ["1 min", "2 min", "4 min", "1 hr 5 min", "2 hr"]
    );
}

#[test]
fn turkish_has_its_own_words_numbers_and_dates() {
    let now = time::OffsetDateTime::parse("2026-03-10T12:00:00Z", &time::format_description::well_known::Rfc3339)
        .unwrap()
        .unix_timestamp();
    speak(Language::Turkish);
    let words = (t("Your Library"), t("no such text"), count("{0} song", "{0} songs", 1200));
    let dates = [published("2026-12-11", 2026), published("2025-07", 2026), added("2019-12-31T10:00:00Z", now)];
    let event = event("2030-04-23", "14:05");
    speak(Language::English);
    assert_eq!(words, ("Kitaplığın", "no such text", "1.200 şarkı".into()));
    assert_eq!(dates, ["11 Ara", "Tem 2025", "31 Ara 2019"]);
    assert_eq!(event, ["Nis", "23", "Sal 14:05"]);
    assert_eq!(t("Your Library"), "Your Library");
}

/// The texts in the sources, and those the settings page and the presets take from elsewhere.
fn shown() -> Vec<String> {
    fn read(folder: &std::path::Path, out: &mut Vec<String>) {
        for path in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
            if path.is_dir() {
                read(&path, out);
            } else if !["tests.rs", "words.rs", "missing.rs"].iter().any(|name| path.ends_with(name)) {
                let all = std::fs::read_to_string(&path).unwrap().replace('\r', "");
                let text = all.split("#[cfg(test)]\nmod tests {").next().unwrap();
                for call in [" t(\"", "(t(\"", " put(\"", "(put(\"", " count(\""] {
                    let texts = text.split(call).skip(1).filter_map(|rest| rest.split('"').next());
                    out.extend(texts.filter(|t| !t.contains('\\')).map(str::to_owned));
                }
            }
        }
    }
    let mut out = Vec::new();
    read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
    for section in gravify_state::settings::SECTIONS {
        out.push(section.title.into());
        out.extend(section.rows.iter().flat_map(|r| [r.title.to_owned(), r.description.to_owned()]));
    }
    out.extend(gravify_state::settings::PRESETS.iter().map(|p| p.1.to_owned()));
    out.extend(gravify_state::theme::built_in().iter().map(|theme| theme.about.clone()));
    for one in gravify_state::builtin::BuiltIn::ALL {
        out.extend([one.name().to_owned(), one.about().to_owned()]);
    }
    out.retain(|t| t != "gravify" && t.chars().any(char::is_alphabetic));
    out.sort();
    out.dedup();
    out
}

/// Those of the settings page, the presets, themes and extensions, however short they are. For the sources see
/// `missing.rs`.
#[test]
fn everything_with_a_name_of_its_own_has_a_turkish_one() {
    let (shown, turkish) = (shown(), table(Language::Turkish).unwrap());
    let missing: Vec<_> = shown.iter().filter(|text| !turkish.contains_key(text.as_str())).collect();
    assert!(shown.len() > 600, "{}", shown.len());
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn the_history_and_the_news_speak_turkish_and_leave_names_alone() {
    let texts = [
        "3 songs played",
        "1 episode added",
        "Album added",
        "2 days ago",
        "in 3 weeks",
        "1 hr 5 min left",
        "12 min 34 sec",
        "Finished",
        "2 w",
        "now",
        "Yesterday",
        "Sun, Mar 8",
        "Sun, Nov 30, 2025",
        "Feb 8, 2026",
        "Mira",
        "99 Luftballons",
        "3 Doors Down",
        "",
    ];
    assert_eq!(texts.map(told), texts);
    speak(Language::Turkish);
    let turkish = texts.map(told);
    speak(Language::English);
    assert_eq!(
        turkish,
        [
            "3 şarkı çalındı",
            "1 bölüm eklendi",
            "Albüm eklendi",
            "2 gün önce",
            "3 hafta sonra",
            "1 sa. 5 dk. kaldı",
            "12 dk. 34 sn.",
            "Bitti",
            "2 hf.",
            "şimdi",
            "Dün",
            "8 Mar Paz",
            "30 Kas 2025 Paz",
            "8 Şub 2026",
            "Mira",
            "99 Luftballons",
            "3 Doors Down",
            "",
        ]
    );
}

#[test]
fn b_and_b_flat_have_the_names_of_the_language() {
    let keys = |language| {
        speak(language);
        ["B", "Bm", "B♭", "B♭m", "A♭", "—"].map(|key| note(key).into_owned())
    };
    use Language::*;
    for language in [German, Norwegian, Danish, Polish, Czech, Hungarian] {
        assert_eq!(keys(language), ["H", "Hm", "B", "Bm", "A♭", "—"], "{language:?}");
    }
    assert_eq!(keys(Swedish), ["H", "Hm", "B♭", "B♭m", "A♭", "—"]);
    for language in [Russian, French, Turkish, English] {
        assert_eq!(keys(language), ["B", "Bm", "B♭", "B♭m", "A♭", "—"], "{language:?}");
    }
}

/// The forms of a text stand between these signs in its file, and only one of them belongs on the screen.
#[test]
fn no_text_shows_all_of_its_forms() {
    let numbers = [0, 1, 2, 5, 11, 21, 22, 100, 101, 1_000_000];
    for language in Language::ALL {
        speak(*language);
        for (english, _) in turkish::WORDS {
            let mut shown = vec![t(english).to_owned(), known(english).to_owned(), put(english, "x")];
            shown.extend(numbers.map(|n| count(english, english, n)));
            shown.extend(numbers.map(|n| count_short(english, n, &compact(n))));
            // What the history and the news say comes with its number in it.
            shown.extend(numbers.map(|n| told(&english.replace("{0}", &n.to_string())).into_owned()));
            shown.extend(
                numbers.map(|n| told(&format!("{} left", english.replace("{0}", &n.to_string()))).into_owned()),
            );
            assert!(shown.iter().all(|text| !text.contains('|')), "{language:?}: {shown:?}");
        }
    }
    speak(Language::Russian);
    let ago = numbers.map(|n| told(&format!("{n} minutes ago")).into_owned());
    let forms = ["{0} minute ago", "{0} minutes ago"].map(|text| translated(text).unwrap());
    speak(Language::English);
    let forms: Vec<_> = forms[1].split('|').collect();
    let wanted = [2, 0, 1, 2, 2, 0, 1, 2, 0, 2];
    assert_eq!(ago, std::array::from_fn(|i| forms[wanted[i]].replace("{0}", &numbers[i].to_string())));
}

#[test]
fn keys_and_sizes_are_called_as_on_the_computers_of_the_language() {
    let all = |language| {
        speak(language);
        [
            keys("Ctrl+N").into_owned(),
            keys("Ctrl+Right").into_owned(),
            keys("Ctrl++").into_owned(),
            size(512),
            size(2048),
        ]
    };
    assert_eq!(all(Language::English), ["Ctrl+N", "Ctrl+Right", "Ctrl++", "512 MB", "2 GB"]);
    assert_eq!(all(Language::Turkish), ["Ctrl+N", "Ctrl+Sağ", "Ctrl++", "512 MB", "2 GB"]);
    speak(Language::English);
}

#[test]
fn every_gap_is_filled_in_every_language() {
    for language in Language::ALL {
        speak(*language);
        for (english, _) in turkish::WORDS {
            let gaps = (0..3).filter(|n| english.contains(&format!("{{{n}}}"))).count();
            let filled = put(english, "<0>").replacen("{1}", "<1>", 1).replacen("{2}", "<2>", 1);
            let all = (0..gaps).all(|n| filled.matches(&format!("<{n}>")).count() == 1);
            assert!(all && !filled.contains(['{', '}']), "{language:?}: {filled}");
            let mut found: Vec<_> =
                parts(english).filter_map(|p| if let Part::Gap(n) = p { Some(n) } else { None }).collect();
            found.sort();
            assert_eq!(found, (0..gaps).collect::<Vec<_>>(), "{language:?}: {english}");
            let whole: String = parts(english)
                .map(|p| match p {
                    Part::Words(words) => words.to_owned(),
                    Part::Gap(n) => format!("{{{n}}}"),
                })
                .collect();
            assert_eq!(whole, t(english));
        }
    }
    speak(Language::English);
}

#[test]
fn a_line_ends_after_a_word_or_between_chinese_and_japanese_letters() {
    let all = |text| pieces(text).collect::<Vec<_>>();
    assert_eq!(all(" or either/or, well-known. "), [" ", "or ", "either/or, ", "well-known. "]);
    assert_eq!(all("曲を「再生」する。"), ["曲", "を", "「再", "生」", "す", "る。"]);
    assert_eq!(all("Spotifyで聴く"), ["Spotify", "で", "聴", "く"]);
    assert_eq!(all("한국어 단어"), ["한국어 ", "단어"]);
    assert_eq!(all(""), [""; 0]);
}

#[test]
fn numbers_and_times() {
    assert_eq!([0, 999, 1000, 1234567].map(thousands), ["0", "999", "1,000", "1,234,567"]);
    assert_eq!([0, 187_999, 3_723_000].map(clock), ["0:00", "3:07", "1:02:03"]);
    assert_eq!(
        (count("{0} song", "{0} songs", 1), count("{0} song", "{0} songs", 1200)),
        ("1 song".into(), "1,200 songs".into())
    );
    let rests = |seconds, again| message(&Message::Rests(seconds, again)).to_string();
    assert_eq!(rests(60, true), "Spotify is limiting new songs right now. Trying again in 60 seconds.");
    assert_eq!(rests(61, false), "Spotify is limiting new songs right now. Try again in 2 minutes.");
}

#[test]
fn an_event_has_a_month_a_day_and_a_time() {
    assert_eq!(event("2030-04-23", "14:05"), ["Apr", "23", "Tue 2:05 PM"]);
    assert_eq!(event("2030-05-01", "00:30"), ["May", "1", "Wed 12:30 AM"]);
    assert_eq!(event("2030-05-01", ""), ["May", "1", "Wed"]);
    assert_eq!(event("soon", "14:00"), ["", "", ""]);
    assert_eq!(event_line("2030-04-23", "20:00"), "Tue, Apr 23 • 8:00 PM");
    assert_eq!(event_line("2030-04-23", ""), "Tue, Apr 23");
    assert_eq!((event_day("2030-04-03"), event_day("soon")), ("Apr 3".into(), String::new()));
    assert_eq!(chosen_days("2030-04-03", "2030-04-05"), "Apr\u{a0}3 - Apr\u{a0}5");
    assert_eq!(chosen_days("2030-04-03", "2030-04-03"), "Apr 3");
    assert_eq!(event_range("2030-04-23", "2030-04-23"), "Tue, Apr 23");
    assert_eq!(event_range("2030-04-03", "2030-04-05"), "Apr 3–5");
    assert_eq!(event_range("2030-04-30", "2030-05-02"), "Apr 30–May 2");
    assert_eq!(month_of(2030, 4), "April 2030");
    assert_eq!(event_long("2027-04-23", "10:00"), "Friday, April 23, 2027 at 10:00 AM");
    assert_eq!((event_long("2027-04-23", ""), event_long("soon", "")), ("Friday, April 23, 2027".into(), "".into()));
    assert_eq!(
        [7, 999, 1000, 1250, 12_000, 310_000, 1_200_000].map(compact),
        ["7", "999", "1K", "1.2K", "12K", "310K", "1.2M"]
    );
}

#[test]
fn in_turkish_the_percent_sign_comes_before_the_number_and_after_its_sign() {
    let all = || {
        let texts = ["+12%", "−15%", "0%", "+2.5%", "124", "—"].map(percents);
        [percent(100), percent((0.8f64 * 100.).round())].into_iter().chain(texts).collect::<Vec<_>>()
    };
    assert_eq!(all(), ["100%", "80%", "+12%", "−15%", "0%", "+2.5%", "124", "—"]);
    speak(Language::Turkish);
    let turkish = all();
    speak(Language::English);
    assert_eq!(turkish, ["%100", "%80", "+%12", "−%15", "%0", "+%2.5", "124", "—"]);
}

/// Only [`percent`] knows where the sign belongs.
#[test]
fn nobody_else_writes_a_percentage() {
    fn look(folder: &std::path::Path, found: &mut Vec<String>) {
        for path in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
            if path.is_dir() {
                look(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs")
                && !path.ends_with("words.rs")
                && !folder.ends_with("words")
            {
                let all = std::fs::read_to_string(&path).unwrap().replace('\r', "");
                let text = all.split("#[cfg(test)]\nmod tests {").next().unwrap();
                let by_hand = |line: &&str| ["}%\"", "} %\"", "}%{", "0%\"."].iter().any(|t| line.contains(t));
                found.extend(text.lines().filter(by_hand).map(|line| line.trim().to_owned()));
            }
        }
    }
    let mut found = Vec::new();
    look(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
    // The code of an embedded player is HTML.
    found.retain(|line| !line.starts_with("(if self.compact { 152 }"));
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn in_turkish_the_day_comes_first_and_short_numbers_have_a_comma() {
    speak(Language::Turkish);
    let said = [
        event_line("2030-04-23", "20:00"),
        event_line("2030-04-23", ""),
        event_day("2030-04-03"),
        event_range("2030-04-23", "2030-04-23"),
        event_range("2030-04-03", "2030-04-05"),
        event_range("2030-04-30", "2030-05-02"),
        event_long("2027-04-23", "10:00"),
        event_long("2027-04-23", ""),
        event_long("soon", ""),
        compact(1250),
        compact(310_000),
        compact(1_200_000),
    ];
    speak(Language::English);
    assert_eq!(
        said,
        [
            "23 Nis Sal • 20:00",
            "23 Nis Sal",
            "3 Nis",
            "23 Nis Sal",
            "3–5 Nis",
            "30 Nis–2 Mayıs",
            "23 Nisan 2027 Cuma, 10:00",
            "23 Nisan 2027 Cuma",
            "",
            "1,2 B",
            "310 B",
            "1,2 Mn",
        ]
    );
}

#[test]
fn a_song_was_added_some_time_ago_or_on_a_day() {
    let now = time::OffsetDateTime::parse("2026-03-10T12:00:00Z", &time::format_description::well_known::Rfc3339)
        .unwrap()
        .unix_timestamp();
    for (at, text) in [
        ("2026-03-10T11:59:20Z", "40 seconds ago"),
        ("2026-03-10T11:59:00Z", "1 minute ago"),
        ("2026-03-10T10:58:00Z", "1 hour ago"),
        ("2026-03-09T12:00:00Z", "1 day ago"),
        ("2026-03-04T12:00:00Z", "6 days ago"),
        ("2026-03-02T12:00:00Z", "1 week ago"),
        ("2026-02-10T12:00:00Z", "4 weeks ago"),
        ("2026-02-08T11:00:00Z", "Feb 8, 2026"),
        ("2019-12-31T23:30:00Z", "Dec 31, 2019"),
        // Songs of old lists have no date.
        ("1970-01-01T00:00:00Z", ""),
        ("", ""),
    ] {
        assert_eq!(added(at, now), text, "{at}");
    }
}
