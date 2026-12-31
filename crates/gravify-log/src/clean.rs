//! Takes out of a line what tells who the user is, what they hear, or how to get into their account.

use std::hash::{BuildHasher, RandomState};
use std::sync::OnceLock;

/// A word with so many letters and digits in a row is a key, a token or an id.
const LONGEST_NAME: usize = 20;

/// Between these stands a word that is no address and no path.
const BETWEEN: &str = "\"'<>()[]{},;|";

/// Addresses keep only their host, ids of Spotify become a short mark, a path only says what kind of file it is, and long
/// rows of letters and digits go. When it is not clear where a name ends, more goes than has to.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // The letter in front of `rest`.
    let mut before = None;
    while let Some(first) = rest.chars().next() {
        let end = if begins_path(rest, before) {
            let end = end_of_path(rest, before == Some('"'));
            out.push_str(&kind_of_file(&rest[..end]));
            end
        } else if first.is_whitespace() || BETWEEN.contains(first) {
            out.push(first);
            first.len_utf8()
        } else {
            let end = rest.find(|c: char| c.is_whitespace() || BETWEEN.contains(c)).unwrap_or(rest.len());
            // Names in an address can hold what stands between words elsewhere, so an address ends at a blank.
            let long = rest.find(|c: char| c.is_whitespace() || c == '"').unwrap_or(rest.len());
            let word = &rest[..long];
            match [word.find("://"), word.find("spotify:")].into_iter().flatten().min().filter(|at| *at < end) {
                Some(_) => {
                    let word = word.trim_end_matches([')', ']', '}', '>', ',', ';', ':', '.', '\'']);
                    out.push_str(&clean_address(word));
                    word.len()
                }
                // A path can begin within a word: "path=/home/ada".
                None => {
                    let cut = rest[..end].find('=').map(|at| at + 1);
                    let end = cut.filter(|at| begins_path(&rest[*at..], Some('='))).unwrap_or(end);
                    out.push_str(&clean_word(&rest[..end]));
                    end
                }
            }
        };
        before = rest[..end].chars().next_back();
        rest = &rest[end..];
    }
    out
}

/// `C:\`, `\\server`, `/home`, `~/` or `file:`. `before` is the letter in front of it.
fn begins_path(text: &str, before: Option<char>) -> bool {
    if before.is_some_and(|c| c.is_alphanumeric() || "./\\…~".contains(c)) {
        return false;
    }
    let mut letters = text.chars();
    match [letters.next(), letters.next(), letters.next()] {
        [Some('\\'), Some('\\'), _] | [Some('~'), Some('/' | '\\'), _] => true,
        [Some('/'), Some(c), _] => c.is_alphanumeric() || "._~".contains(c),
        [Some(drive), Some(':'), Some('/' | '\\')] => drive.is_ascii_alphabetic(),
        _ => text.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:")),
    }
}

/// A path can have blanks in it and nothing says where it ends, so without quotes all goes up to the reason behind it.
fn end_of_path(text: &str, quoted: bool) -> usize {
    if let Some(end) = text.find('"').filter(|_| quoted) {
        return end;
    }
    let line = text.find(['\r', '\n']).unwrap_or(text.len());
    let line = &text[..line];
    // Windows allows no colon in a name, the others do.
    let reason = if line.starts_with(['/', '~']) { line.rfind(": ") } else { line.find(": ") };
    // What is behind a colon in a name looks like the end of a path as well.
    let reason = reason.filter(|at| !line[*at..].contains(['/', '\\']) && ending(&line[*at..]).is_none());
    reason.unwrap_or(line.len())
}

/// The ending of a file name, when it has one.
fn ending(path: &str) -> Option<&str> {
    let (_, ending) = path.rsplit_once('.')?;
    ((1..=5).contains(&ending.len()) && ending.chars().all(|c| c.is_ascii_alphanumeric())).then_some(ending)
}

fn kind_of_file(path: &str) -> String {
    ending(path).map_or_else(|| "[path]".into(), |ending| format!("[path].{ending}"))
}

/// A word with an address of the web or of Spotify in it.
fn clean_address(word: &str) -> String {
    let web = word.find("://");
    let spotify = word.find("spotify:");
    if let Some(at) = web.filter(|at| spotify.is_none_or(|s| *at < s)) {
        let begin = word[..at].rfind(|c: char| !c.is_ascii_alphanumeric()).map_or(0, |i| i + 1);
        let begin = if word.is_char_boundary(begin) { begin } else { at };
        let (scheme, rest) = (&word[begin..at], &word[at + 3..]);
        let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
        // A proxy can have its password in front of the host, with any letters in it.
        let named = rest.matches('@').count() == host.matches('@').count();
        let host = host.rsplit('@').next().filter(|host| named && is_host(host)).unwrap_or("…");
        let more = if rest.ends_with(host) { "" } else { "/…" };
        return format!("{}{scheme}://{host}{more}", clean_word(&word[..begin]));
    }
    let Some(at) = spotify else { return clean_word(word) };
    let (_, address) = word[at..].split_once(':').unwrap_or_default();
    // "spotify:collection" and the like have nothing behind the kind.
    match address.split_once(':') {
        Some((kind, name)) if !name.is_empty() => {
            format!("{}spotify:{}:#{}", clean_word(&word[..at]), clean_word(kind), mark(name))
        }
        _ => format!("{}spotify:{}", clean_word(&word[..at]), clean_word(address)),
    }
}

/// A name with a port at most. A half of a password is not one.
fn is_host(host: &str) -> bool {
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) if !name.contains(':') || name.starts_with('[') => (name, port),
        _ => (host, "0"),
    };
    let known = |c: char| c.is_ascii_alphanumeric() || "-._[]:".contains(c);
    port.parse::<u16>().is_ok() && name.chars().all(known)
}

fn clean_word(word: &str) -> String {
    if word.contains('@') {
        // An address of somebody, or a name and a password.
        return "…@…".into();
    }
    let mut out = String::with_capacity(word.len());
    let mut row = String::new();
    for c in word.chars().map(Some).chain([None]) {
        match c {
            Some(c) if c.is_ascii_alphanumeric() || "_-+=/%~".contains(c) => row.push(c),
            _ => {
                if is_secret(&row) {
                    out.push_str(&format!("#{}", mark(&row)));
                } else {
                    out.push_str(&row);
                }
                row.clear();
                out.extend(c);
            }
        }
    }
    out
}

fn is_secret(row: &str) -> bool {
    let count = |is: fn(&char) -> bool| row.chars().filter(is).count();
    // One id in fifty has no digit in it. No word changes between large and small that often.
    let mixed = || count(char::is_ascii_uppercase) >= 6 && count(char::is_ascii_lowercase) >= 6;
    row.len() >= LONGEST_NAME && (count(char::is_ascii_digit) > 0 || row.len() >= 2 * LONGEST_NAME || mixed())
}

/// The same for the same name until the program ends, so that a song can be followed through the log. It cannot be
/// turned back, and in the next run it is another one.
fn mark(name: &str) -> String {
    static SALT: OnceLock<RandomState> = OnceLock::new();
    format!("{:04x}", SALT.get_or_init(RandomState::new).hash_one(name) & 0xffff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_tells_who_or_what_is_left() {
        for (text, gone) in [
            ("Next(spotify:track:7xLfmCx9jcZNgzlIK7NupN)", &["7xLf"][..]),
            ("spotify:user:ada-love:playlist:37i9dQZF1DX", &["ada", "37i9"]),
            ("spotify:local:Artist+Name:Album:Song+Title:205", &["Artist", "Song"]),
            ("play spotify:local:Ada's+Band:(Live),+1:Song;'x':205, shuffle", &["Ada", "s+Band", "Live", "Song", "x'"]),
            ("spotify:search:don't,(stop)", &["don", "stop"]),
            ("https://audio-fa.scdn.co/audio/0123456789abcdef?token=exp=1767~hmac=abc", &["hmac"]),
            ("(https://api.example/search?q=Don't+Stop,(Live)&type=track)", &["Don", "Stop", "Live"]),
            ("http://ada:secret@proxy.example:8080", &["ada", "secret"]),
            ("http://ada:se/cr?et#x@proxy.example:8080", &["ada", "se", "cr", "et#"]),
            ("http://ada:se(cr),'et;@proxy.example:8080", &["ada", "se(", "cr", "et;"]),
            ("http://ada:my secret@proxy.example:8080", &["ada", "my", "secret"]),
            ("wants ada.love@mail.example back", &["ada", "love", "mail"]),
            ("Bearer BQDf3-k2_9aZxYwVuTsRqPoNmLk", &["BQDf"]),
            ("key q83vEjRW/eJCrze8/SNFZ4mrze8Q==", &["q83v", "eJCr", "SNFZ"]),
            ("id sevNkQpWxLrTmBzYcHdJfG", &["sevN"]),
            ("file 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b", &["9f86"]),
            (r"cannot open C:\Users\Ada Love\Music\a.mp3", &["Ada", "Love", "a.mp3"]),
            (r"cannot open c:/users/ada love/Music/Some Song.mp3", &["ada", "love", "Some", "Song"]),
            (r"C:\Users\ADALOV~1\AppData\Local\Temp\x", &["ADA"]),
            (r#"path: "C:\\Users\\Ada Love\\Music""#, &["Ada", "Love"]),
            (r#"Some("D:\\My Music\\Artist: x - Song.mp3"), 5"#, &["My", "Artist", "Song"]),
            (r"The icon D:\My Pictures\Ada (2).png cannot be used", &["My", "Pictures", "Ada"]),
            (r"\\NAS\Ada's music\Song, live.flac", &["NAS", "Ada", "music", "Song", "live"]),
            (r"\\?\D:\Music\Song one.flac", &["Music", "Song"]),
            ("open /home/ada love/Music/Artist: The Song.mp3", &["ada", "love", "Artist", "Song"]),
            ("path=/run/media/ada/My Music", &["ada", "Music"]),
            ("~/Music/Some Song.ogg", &["Some", "Song"]),
            ("file:///D:/My%20Music/Some Song.ogg", &["Music", "Some", "Song"]),
        ] {
            for gone in gone {
                assert!(!clean(text).contains(gone), "{text} -> {}", clean(text));
            }
        }
    }

    #[test]
    fn what_helps_to_find_a_fault_is_left() {
        for (text, left) in [
            ("https://a.b/c?d", "https://a.b/…"),
            ("wss://dealer.example", "wss://dealer.example"),
            ("http://ada:secret@proxy.example:8080", "http://proxy.example:8080"),
            ("error for url (https://a.b:443/c): timed out", "error for url (https://a.b:443/…): timed out"),
            (r"~\x.txt", "[path].txt"),
            (
                r"The icon D:\My Pictures\a.png cannot be used: Access is denied. (os error 5)",
                "The icon [path]: Access is denied. (os error 5)",
            ),
            (
                "cannot read /home/ada/x y/session.json: Permission denied (os error 13)",
                "cannot read [path].json: Permission denied (os error 13)",
            ),
            ("http status 404: no CDN URL worked", "http status 404: no CDN URL worked"),
        ] {
            assert_eq!(clean(text), left);
        }
    }

    #[test]
    fn ordinary_words_stay() {
        for text in [
            "jump to 22000 ms, landed at 21998 ms after 12 ms (format 1, 44100 Hz)",
            "spotify:collection plays, WASAPI, 48000 Hz, 2 channels",
            "audio stream error: DeviceNotAvailable",
            "gravify 0.9.1-nightly.202612312130, Windows 10.0.19045",
            "Şarkı — 1.5×",
            "44100 / 48000 Hz, 1/2, audio/ogg and either/or; Way::Music(Tune { semitones: 0, cents: 0, tempo: 1.0 })",
            "build output stream: the requested configuration is not supported (UnsupportedConfig)",
        ] {
            assert_eq!(clean(text), text);
        }
    }

    #[test]
    fn a_song_has_the_same_mark_everywhere_in_a_run() {
        let song = clean("spotify:track:abc");
        assert_eq!(clean("x=spotify:track:abc"), format!("x={song}"));
        assert_eq!(clean("a kept file goes: spotify:track:abc: damaged"), format!("a kept file goes: {song}: damaged"));
    }
}
