//! How each language writes numbers, dates and times, from CLDR 48. Two are as they were before: English writes the time
//! with a plain space before AM, Turkish the long name of May also where the others are short.

use gravify_state::settings::Language;

pub(super) struct Manner {
    /// Stands between the thousands, from the number `group_from` on.
    pub group: &'static str,
    pub group_from: u64,
    pub decimal: &'static str,
    /// The decimal mark in percentages, decibels and megabytes. Turkish has a point there so far.
    pub fraction: &'static str,
    /// What stands before and after the number of a percentage.
    pub percent: [&'static str; 2],
    /// Where a short number changes its unit, the largest first: "1.2M".
    pub units: &'static [(u64, &'static str)],

    /// Whether so many of something take the word for a single one.
    pub single: fn(u64) -> bool,
    /// What B and B flat are called.
    pub b: [&'static str; 2],
    /// Which of the `forms` between `|` a number takes.
    pub form: fn(u64) -> usize,
    #[cfg_attr(not(test), allow(dead_code))]
    pub forms: usize,

    pub from_monday: bool,
    /// Between hours and minutes, and whether an hour before ten has a zero.
    pub time: &'static str,
    pub zero: bool,
    /// The two halves of a day in languages that count to twelve, around `{t}`.
    pub halves: Option<[&'static str; 2]>,

    /// Follows the number of a day, also twice in "3.–5."
    pub day: &'static str,
    /// Names, with `|` between them: short ones beside a day (`{m}`) and alone (`{a}`), long ones beside a day (`{l}`) and
    /// alone (`{s}`).
    pub months: [&'static str; 4],
    /// From Monday on: short, long.
    pub weekdays: [&'static str; 2],
    pub month_day: &'static str,
    pub month_day_year: &'static str,
    pub month_year: &'static str,
    /// `{0}` is the date.
    pub weekday_date: &'static str,
    pub long_date: &'static str,
    pub long_month_year: &'static str,
    pub long_weekday_date: &'static str,
}

/// What most of them have in common.
const MOST: Manner = Manner {
    group: ".",
    group_from: 1000,
    decimal: ",",
    fraction: ",",
    percent: ["", "%"],
    units: &[],
    single: |n| n == 1,
    b: ["B", "B♭"],
    form: |_| 0,
    forms: 1,
    from_monday: true,
    time: ":",
    zero: true,
    halves: None,
    day: "",
    months: [""; 4],
    weekdays: [""; 2],
    month_day: "{d} {m}",
    month_day_year: "{d} {m} {y}",
    month_year: "{a} {y}",
    weekday_date: "{w} {0}",
    long_date: "{d} {l} {y}",
    long_month_year: "{s} {y}",
    long_weekday_date: "{w} {0}",
};

/// What Japanese and Chinese have in common.
const EASTERN: Manner = Manner {
    group: ",",
    decimal: ".",
    fraction: ".",
    day: "日",
    months: ["1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月"; 4],
    weekdays: ["", "星期一|星期二|星期三|星期四|星期五|星期六|星期日"],
    month_day: "{m}{d}",
    month_day_year: "{y}年{m}{d}",
    month_year: "{y}年{a}",
    weekday_date: "{0}{w}",
    long_date: "{y}年{l}{d}",
    long_month_year: "{y}年{s}",
    long_weekday_date: "{0}{w}",
    ..MOST
};

/// Russian and Ukrainian: 1 and 21, 2 to 4 and 22 to 24, all others. 11 to 14 belong to the others.
const fn eastern_slavic(n: u64) -> usize {
    match (n % 10, n % 100) {
        (_, 11..=14) => 2,
        (1, _) => 0,
        (2..=4, _) => 1,
        _ => 2,
    }
}

const ENGLISH: Manner = Manner {
    group: ",",
    decimal: ".",
    fraction: ".",
    units: &[(1_000_000_000, "B"), (1_000_000, "M"), (1000, "K")],
    from_monday: false,
    zero: false,
    halves: Some(["{t} AM", "{t} PM"]),
    months: [
        "Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec",
        "Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec",
        "January|February|March|April|May|June|July|August|September|October|November|December",
        "January|February|March|April|May|June|July|August|September|October|November|December",
    ],
    weekdays: ["Mon|Tue|Wed|Thu|Fri|Sat|Sun", "Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday"],
    month_day: "{m} {d}",
    month_day_year: "{m} {d}, {y}",
    weekday_date: "{w}, {0}",
    long_date: "{l} {d}, {y}",
    long_weekday_date: "{w}, {0}",
    ..MOST
};

const TURKISH: Manner = Manner {
    fraction: ".",
    percent: ["%", ""],
    units: &[(1_000_000_000, " Mr"), (1_000_000, " Mn"), (1000, " B")],
    months: [
        "Oca|Şub|Mar|Nis|Mayıs|Haz|Tem|Ağu|Eyl|Eki|Kas|Ara",
        "Oca|Şub|Mar|Nis|Mayıs|Haz|Tem|Ağu|Eyl|Eki|Kas|Ara",
        "Ocak|Şubat|Mart|Nisan|Mayıs|Haziran|Temmuz|Ağustos|Eylül|Ekim|Kasım|Aralık",
        "Ocak|Şubat|Mart|Nisan|Mayıs|Haziran|Temmuz|Ağustos|Eylül|Ekim|Kasım|Aralık",
    ],
    weekdays: ["Pzt|Sal|Çar|Per|Cum|Cmt|Paz", "Pazartesi|Salı|Çarşamba|Perşembe|Cuma|Cumartesi|Pazar"],
    weekday_date: "{0} {w}",
    long_weekday_date: "{0} {w}",
    ..MOST
};

const CZECH: Manner = Manner {
    b: ["H", "B"],
    group: "\u{a0}",
    percent: ["", "\u{a0}%"],
    units: &[(1_000_000_000, "\u{a0}mld."), (1_000_000, "\u{a0}mil."), (1000, "\u{a0}tis.")],
    form: |n| match n {
        1 => 0,
        2..=4 => 1,
        _ => 2,
    },
    forms: 3,
    zero: false,
    day: ".",
    months: [
        "1.|2.|3.|4.|5.|6.|7.|8.|9.|10.|11.|12.",
        "led|úno|bře|dub|kvě|čvn|čvc|srp|zář|říj|lis|pro",
        "ledna|února|března|dubna|května|června|července|srpna|září|října|listopadu|prosince",
        "leden|únor|březen|duben|květen|červen|červenec|srpen|září|říjen|listopad|prosinec",
    ],
    weekdays: ["po|út|st|čt|pá|so|ne", "pondělí|úterý|středa|čtvrtek|pátek|sobota|neděle"],
    month_year: "{s} {y}",
    ..MOST
};

const DANISH: Manner = Manner {
    b: ["H", "B"],
    percent: ["", "\u{a0}%"],
    units: &[(1_000_000_000, "\u{a0}mia."), (1_000_000, "\u{a0}mio."), (1000, "\u{a0}t")],
    time: ".",
    day: ".",
    months: [
        "jan.|feb.|mar.|apr.|maj|jun.|jul.|aug.|sep.|okt.|nov.|dec.",
        "jan.|feb.|mar.|apr.|maj|jun.|jul.|aug.|sep.|okt.|nov.|dec.",
        "januar|februar|marts|april|maj|juni|juli|august|september|oktober|november|december",
        "januar|februar|marts|april|maj|juni|juli|august|september|oktober|november|december",
    ],
    weekdays: ["man.|tirs.|ons.|tors.|fre.|lør.|søn.", "mandag|tirsdag|onsdag|torsdag|fredag|lørdag|søndag"],
    long_weekday_date: "{w} den {0}",
    ..MOST
};

/// German has no short form for thousands.
const GERMAN: Manner = Manner {
    b: ["H", "B"],
    percent: ["", "\u{a0}%"],
    units: &[(1_000_000_000, "\u{a0}Mrd."), (1_000_000, "\u{a0}Mio.")],
    day: ".",
    months: [
        "Jan.|Feb.|März|Apr.|Mai|Juni|Juli|Aug.|Sept.|Okt.|Nov.|Dez.",
        "Jan.|Feb.|März|Apr.|Mai|Juni|Juli|Aug.|Sept.|Okt.|Nov.|Dez.",
        "Januar|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember",
        "Januar|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember",
    ],
    weekdays: ["Mo.|Di.|Mi.|Do.|Fr.|Sa.|So.", "Montag|Dienstag|Mittwoch|Donnerstag|Freitag|Samstag|Sonntag"],
    weekday_date: "{w}, {0}",
    long_weekday_date: "{w}, {0}",
    ..MOST
};

/// Spanish says "1200 M" for a thousand million.
const SPANISH: Manner = Manner {
    group_from: 10_000,
    percent: ["", "\u{a0}%"],
    units: &[(1_000_000, "\u{a0}M"), (1000, "\u{a0}mil")],
    zero: false,
    months: [
        "ene|feb|mar|abr|may|jun|jul|ago|sept|oct|nov|dic",
        "ene|feb|mar|abr|may|jun|jul|ago|sept|oct|nov|dic",
        "enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|octubre|noviembre|diciembre",
        "enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|octubre|noviembre|diciembre",
    ],
    weekdays: ["lun|mar|mié|jue|vie|sáb|dom", "lunes|martes|miércoles|jueves|viernes|sábado|domingo"],
    weekday_date: "{w}, {0}",
    long_date: "{d} de {l} de {y}",
    long_month_year: "{s} de {y}",
    long_weekday_date: "{w}, {0}",
    ..MOST
};

const FRENCH: Manner = Manner {
    group: "\u{202f}",
    percent: ["", "\u{a0}%"],
    units: &[(1_000_000_000, "\u{a0}Md"), (1_000_000, "\u{a0}M"), (1000, "\u{a0}k")],
    single: |n| n < 2,
    months: [
        "janv.|févr.|mars|avr.|mai|juin|juil.|août|sept.|oct.|nov.|déc.",
        "janv.|févr.|mars|avr.|mai|juin|juil.|août|sept.|oct.|nov.|déc.",
        "janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre",
        "janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre",
    ],
    weekdays: ["lun.|mar.|mer.|jeu.|ven.|sam.|dim.", "lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche"],
    ..MOST
};

const HUNGARIAN: Manner = Manner {
    b: ["H", "B"],
    group: "\u{a0}",
    group_from: 10_000,
    units: &[(1_000_000_000, "\u{a0}Mrd"), (1_000_000, "\u{a0}M"), (1000, "\u{a0}E")],
    zero: false,
    months: [
        "jan.|febr.|márc.|ápr.|máj.|jún.|júl.|aug.|szept.|okt.|nov.|dec.",
        "jan.|febr.|márc.|ápr.|máj.|jún.|júl.|aug.|szept.|okt.|nov.|dec.",
        "január|február|március|április|május|június|július|augusztus|szeptember|október|november|december",
        "január|február|március|április|május|június|július|augusztus|szeptember|október|november|december",
    ],
    weekdays: ["H|K|Sze|Cs|P|Szo|V", "hétfő|kedd|szerda|csütörtök|péntek|szombat|vasárnap"],
    month_day: "{m} {d}.",
    month_day_year: "{y}. {m} {d}.",
    month_year: "{y}. {a}",
    weekday_date: "{0}, {w}",
    long_date: "{y}. {l} {d}.",
    long_month_year: "{y}. {s}",
    long_weekday_date: "{0}, {w}",
    ..MOST
};

const INDONESIAN: Manner = Manner {
    units: &[(1_000_000_000, "\u{a0}M"), (1_000_000, "\u{a0}jt"), (1000, "\u{a0}rb")],
    from_monday: false,
    time: ".",
    months: [
        "Jan|Feb|Mar|Apr|Mei|Jun|Jul|Agu|Sep|Okt|Nov|Des",
        "Jan|Feb|Mar|Apr|Mei|Jun|Jul|Agu|Sep|Okt|Nov|Des",
        "Januari|Februari|Maret|April|Mei|Juni|Juli|Agustus|September|Oktober|November|Desember",
        "Januari|Februari|Maret|April|Mei|Juni|Juli|Agustus|September|Oktober|November|Desember",
    ],
    weekdays: ["Sen|Sel|Rab|Kam|Jum|Sab|Min", "Senin|Selasa|Rabu|Kamis|Jumat|Sabtu|Minggu"],
    weekday_date: "{w}, {0}",
    long_weekday_date: "{w}, {0}",
    ..MOST
};

const ITALIAN: Manner = Manner {
    group_from: 10_000,
    units: &[(1_000_000_000, "\u{a0}Mld"), (1_000_000, "\u{a0}Mln"), (1000, "K")],
    months: [
        "gen|feb|mar|apr|mag|giu|lug|ago|set|ott|nov|dic",
        "gen|feb|mar|apr|mag|giu|lug|ago|set|ott|nov|dic",
        "gennaio|febbraio|marzo|aprile|maggio|giugno|luglio|agosto|settembre|ottobre|novembre|dicembre",
        "gennaio|febbraio|marzo|aprile|maggio|giugno|luglio|agosto|settembre|ottobre|novembre|dicembre",
    ],
    weekdays: ["lun|mar|mer|gio|ven|sab|dom", "lunedì|martedì|mercoledì|giovedì|venerdì|sabato|domenica"],
    ..MOST
};

const JAPANESE: Manner = Manner {
    units: &[(100_000_000, "億"), (10_000, "万")],
    from_monday: false,
    zero: false,
    weekdays: ["月|火|水|木|金|土|日", "月曜日|火曜日|水曜日|木曜日|金曜日|土曜日|日曜日"],
    weekday_date: "{0}({w})",
    ..EASTERN
};

const KOREAN: Manner = Manner {
    units: &[(100_000_000, "억"), (10_000, "만"), (1000, "천")],
    from_monday: false,
    zero: false,
    halves: Some(["오전 {t}", "오후 {t}"]),
    day: "일",
    months: ["1월|2월|3월|4월|5월|6월|7월|8월|9월|10월|11월|12월"; 4],
    weekdays: ["월|화|수|목|금|토|일", "월요일|화요일|수요일|목요일|금요일|토요일|일요일"],
    month_day: "{m} {d}",
    month_day_year: "{y}년 {m} {d}",
    month_year: "{y}년 {a}",
    weekday_date: "{0} ({w})",
    long_date: "{y}년 {l} {d}",
    long_month_year: "{y}년 {s}",
    long_weekday_date: "{0} {w}",
    ..EASTERN
};

const NORWEGIAN: Manner = Manner {
    b: ["H", "B"],
    group: "\u{a0}",
    percent: ["", "\u{a0}%"],
    units: &[(1_000_000_000, "\u{a0}mrd."), (1_000_000, "\u{a0}mill."), (1000, "k")],
    day: ".",
    months: [
        "jan.|feb.|mars|apr.|mai|juni|juli|aug.|sep.|okt.|nov.|des.",
        "jan.|feb.|mars|apr.|mai|juni|juli|aug.|sep.|okt.|nov.|des.",
        "januar|februar|mars|april|mai|juni|juli|august|september|oktober|november|desember",
        "januar|februar|mars|april|mai|juni|juli|august|september|oktober|november|desember",
    ],
    weekdays: ["man.|tir.|ons.|tor.|fre.|lør.|søn.", "mandag|tirsdag|onsdag|torsdag|fredag|lørdag|søndag"],
    ..MOST
};

const DUTCH: Manner = Manner {
    units: &[(1_000_000_000, "\u{a0}mld."), (1_000_000, "\u{a0}mln."), (1000, "K")],
    months: [
        "jan|feb|mrt|apr|mei|jun|jul|aug|sep|okt|nov|dec",
        "jan|feb|mrt|apr|mei|jun|jul|aug|sep|okt|nov|dec",
        "januari|februari|maart|april|mei|juni|juli|augustus|september|oktober|november|december",
        "januari|februari|maart|april|mei|juni|juli|augustus|september|oktober|november|december",
    ],
    weekdays: ["ma|di|wo|do|vr|za|zo", "maandag|dinsdag|woensdag|donderdag|vrijdag|zaterdag|zondag"],
    ..MOST
};

const POLISH: Manner = Manner {
    b: ["H", "B"],
    group: "\u{a0}",
    group_from: 10_000,
    units: &[(1_000_000_000, "\u{a0}mld"), (1_000_000, "\u{a0}mln"), (1000, "\u{a0}tys.")],
    // 21 belongs to the others here.
    form: |n| if n == 1 { 0 } else { [2, 1, 2][eastern_slavic(n)] },
    forms: 3,
    months: [
        "sty|lut|mar|kwi|maj|cze|lip|sie|wrz|paź|lis|gru",
        "sty|lut|mar|kwi|maj|cze|lip|sie|wrz|paź|lis|gru",
        "stycznia|lutego|marca|kwietnia|maja|czerwca|lipca|sierpnia|września|października|listopada|grudnia",
        "styczeń|luty|marzec|kwiecień|maj|czerwiec|lipiec|sierpień|wrzesień|październik|listopad|grudzień",
    ],
    weekdays: ["pon.|wt.|śr.|czw.|pt.|sob.|niedz.", "poniedziałek|wtorek|środa|czwartek|piątek|sobota|niedziela"],
    weekday_date: "{w}, {0}",
    long_weekday_date: "{w}, {0}",
    ..MOST
};

const PORTUGUESE: Manner = Manner {
    units: &[(1_000_000_000, "\u{a0}bi"), (1_000_000, "\u{a0}mi"), (1000, "\u{a0}mil")],
    single: |n| n < 2,
    from_monday: false,
    months: [
        "jan.|fev.|mar.|abr.|mai.|jun.|jul.|ago.|set.|out.|nov.|dez.",
        "jan.|fev.|mar.|abr.|mai.|jun.|jul.|ago.|set.|out.|nov.|dez.",
        "janeiro|fevereiro|março|abril|maio|junho|julho|agosto|setembro|outubro|novembro|dezembro",
        "janeiro|fevereiro|março|abril|maio|junho|julho|agosto|setembro|outubro|novembro|dezembro",
    ],
    weekdays: [
        "seg.|ter.|qua.|qui.|sex.|sáb.|dom.",
        "segunda-feira|terça-feira|quarta-feira|quinta-feira|sexta-feira|sábado|domingo",
    ],
    month_day: "{d} de {m}",
    month_day_year: "{d} de {m} de {y}",
    month_year: "{a} de {y}",
    weekday_date: "{w}, {0}",
    long_date: "{d} de {l} de {y}",
    long_month_year: "{s} de {y}",
    long_weekday_date: "{w}, {0}",
    ..MOST
};

const ROMANIAN: Manner = Manner {
    percent: ["", "\u{a0}%"],
    units: &[(1_000_000_000, "\u{a0}mld."), (1_000_000, "\u{a0}mil."), (1000, "\u{a0}K")],
    form: |n| match (n, n % 100) {
        (1, _) => 0,
        (0, _) | (_, 1..=19) => 1,
        _ => 2,
    },
    forms: 3,
    months: [
        "ian.|feb.|mar.|apr.|mai|iun.|iul.|aug.|sept.|oct.|nov.|dec.",
        "ian.|feb.|mar.|apr.|mai|iun.|iul.|aug.|sept.|oct.|nov.|dec.",
        "ianuarie|februarie|martie|aprilie|mai|iunie|iulie|august|septembrie|octombrie|noiembrie|decembrie",
        "ianuarie|februarie|martie|aprilie|mai|iunie|iulie|august|septembrie|octombrie|noiembrie|decembrie",
    ],
    weekdays: ["lun.|mar.|mie.|joi|vin.|sâm.|dum.", "luni|marți|miercuri|joi|vineri|sâmbătă|duminică"],
    weekday_date: "{w}, {0}",
    long_weekday_date: "{w}, {0}",
    ..MOST
};

const RUSSIAN: Manner = Manner {
    group: "\u{a0}",
    percent: ["", "\u{a0}%"],
    units: &[(1_000_000_000, "\u{a0}млрд"), (1_000_000, "\u{a0}млн"), (1000, "\u{a0}тыс.")],
    form: eastern_slavic,
    forms: 3,
    months: [
        "янв.|февр.|мар.|апр.|мая|июн.|июл.|авг.|сент.|окт.|нояб.|дек.",
        "янв.|февр.|март|апр.|май|июнь|июль|авг.|сент.|окт.|нояб.|дек.",
        "января|февраля|марта|апреля|мая|июня|июля|августа|сентября|октября|ноября|декабря",
        "январь|февраль|март|апрель|май|июнь|июль|август|сентябрь|октябрь|ноябрь|декабрь",
    ],
    weekdays: ["пн|вт|ср|чт|пт|сб|вс", "понедельник|вторник|среда|четверг|пятница|суббота|воскресенье"],
    month_day_year: "{d} {m} {y}\u{202f}г.",
    month_year: "{a} {y}\u{202f}г.",
    weekday_date: "{w}, {0}",
    long_date: "{d} {l} {y}\u{202f}г.",
    long_month_year: "{s} {y}\u{202f}г.",
    long_weekday_date: "{w}, {0}",
    ..MOST
};

const SWEDISH: Manner = Manner {
    b: ["H", "B♭"],
    group: "\u{a0}",
    percent: ["", "\u{a0}%"],
    units: &[(1_000_000_000, "\u{a0}md"), (1_000_000, "\u{a0}mn"), (1000, "\u{a0}tn")],
    months: [
        "jan.|feb.|mars|apr.|maj|juni|juli|aug.|sep.|okt.|nov.|dec.",
        "jan.|feb.|mars|apr.|maj|juni|juli|aug.|sep.|okt.|nov.|dec.",
        "januari|februari|mars|april|maj|juni|juli|augusti|september|oktober|november|december",
        "januari|februari|mars|april|maj|juni|juli|augusti|september|oktober|november|december",
    ],
    weekdays: ["mån|tis|ons|tors|fre|lör|sön", "måndag|tisdag|onsdag|torsdag|fredag|lördag|söndag"],
    ..MOST
};

const UKRAINIAN: Manner = Manner {
    group: "\u{a0}",
    units: &[(1_000_000_000, "\u{a0}млрд"), (1_000_000, "\u{a0}млн"), (1000, "\u{a0}тис.")],
    form: eastern_slavic,
    forms: 3,
    months: [
        "січ.|лют.|бер.|квіт.|трав.|черв.|лип.|серп.|вер.|жовт.|лист.|груд.",
        "січ.|лют.|бер.|квіт.|трав.|черв.|лип.|серп.|вер.|жовт.|лист.|груд.",
        "січня|лютого|березня|квітня|травня|червня|липня|серпня|вересня|жовтня|листопада|грудня",
        "січень|лютий|березень|квітень|травень|червень|липень|серпень|вересень|жовтень|листопад|грудень",
    ],
    weekdays: ["пн|вт|ср|чт|пт|сб|нд", "понеділок|вівторок|середа|четвер|пʼятниця|субота|неділя"],
    month_day_year: "{d} {m} {y}\u{202f}р.",
    month_year: "{a} {y}\u{202f}р.",
    weekday_date: "{w}, {0}",
    long_date: "{d} {l} {y}\u{202f}р.",
    long_month_year: "{s} {y}\u{202f}р.",
    long_weekday_date: "{w}, {0}",
    ..MOST
};

const VIETNAMESE: Manner = Manner {
    units: &[(1_000_000_000, "\u{a0}T"), (1_000_000, "\u{a0}Tr"), (1000, "\u{a0}N")],
    months: [
        "thg 1|thg 2|thg 3|thg 4|thg 5|thg 6|thg 7|thg 8|thg 9|thg 10|thg 11|thg 12",
        "thg 1|thg 2|thg 3|thg 4|thg 5|thg 6|thg 7|thg 8|thg 9|thg 10|thg 11|thg 12",
        "tháng 1|tháng 2|tháng 3|tháng 4|tháng 5|tháng 6|tháng 7|tháng 8|tháng 9|tháng 10|tháng 11|tháng 12",
        "tháng 1|tháng 2|tháng 3|tháng 4|tháng 5|tháng 6|tháng 7|tháng 8|tháng 9|tháng 10|tháng 11|tháng 12",
    ],
    weekdays: ["Thứ 2|Thứ 3|Thứ 4|Thứ 5|Thứ 6|Thứ 7|CN", "Thứ Hai|Thứ Ba|Thứ Tư|Thứ Năm|Thứ Sáu|Thứ Bảy|Chủ Nhật"],
    month_day_year: "{d} {m}, {y}",
    weekday_date: "{w}, {0}",
    long_date: "{d} {l}, {y}",
    long_month_year: "{s} năm {y}",
    long_weekday_date: "{w}, {0}",
    ..MOST
};

const SIMPLIFIED: Manner = Manner {
    units: &[(100_000_000, "亿"), (10_000, "万")],
    weekdays: ["周一|周二|周三|周四|周五|周六|周日", EASTERN.weekdays[1]],
    ..EASTERN
};

const TRADITIONAL: Manner = Manner {
    units: &[(100_000_000, "億"), (10_000, "萬")],
    from_monday: false,
    zero: false,
    halves: Some(["上午{t}", "下午{t}"]),
    weekdays: ["週一|週二|週三|週四|週五|週六|週日", EASTERN.weekdays[1]],
    long_weekday_date: "{0} {w}",
    ..EASTERN
};

pub(super) fn of(language: Language) -> &'static Manner {
    use Language::*;
    match language {
        English => &ENGLISH,
        Czech => &CZECH,
        Danish => &DANISH,
        German => &GERMAN,
        Spanish => &SPANISH,
        French => &FRENCH,
        Hungarian => &HUNGARIAN,
        Indonesian => &INDONESIAN,
        Italian => &ITALIAN,
        Japanese => &JAPANESE,
        Korean => &KOREAN,
        Norwegian => &NORWEGIAN,
        Dutch => &DUTCH,
        Polish => &POLISH,
        Portuguese => &PORTUGUESE,
        Romanian => &ROMANIAN,
        Russian => &RUSSIAN,
        Swedish => &SWEDISH,
        Turkish => &TURKISH,
        Ukrainian => &UKRAINIAN,
        Vietnamese => &VIETNAMESE,
        SimplifiedChinese => &SIMPLIFIED,
        TraditionalChinese => &TRADITIONAL,
    }
}
