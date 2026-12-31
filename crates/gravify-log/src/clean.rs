//! Takes out of a line what tells who the user is, what they hear, or how to get into their account.

use std::hash::{BuildHasher, RandomState};
use std::sync::OnceLock;

/// A word with so many letters and digits in a row is a key, a token or an id.
const LONGEST_NAME: usize = 20;

/// Addresses keep only their host, ids of Spotify become a short mark, the folder of the user becomes `~`, and long rows
/// of letters and digits go.
pub fn clean(text: &str) -> String {
    let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).ok().filter(|home| home.len() > 3);
    clean_for(text, home.as_deref())
}

fn clean_for(text: &str, home: Option<&str>) -> String {
    let mut text = text.to_owned();
    if let Some(home) = home {
        // Debug output doubles each backslash.
        text = text.replace(&home.replace('\\', r"\\"), "~").replace(home, "~");
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = &text[..];
    while !rest.is_empty() {
        let end = rest.find(|c: char| c.is_whitespace() || "\"'<>()[]{},;|".contains(c)).unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        out.push_str(&clean_word(word));
        let gap = after.chars().next().map_or(0, char::len_utf8);
        out.push_str(&after[..gap]);
        rest = &after[gap..];
    }
    out
}

fn clean_word(word: &str) -> String {
    if let Some(at) = word.find("://") {
        let host = &word[at + 3..];
        let host = &host[..host.find(['/', '?', '#']).unwrap_or(host.len())];
        // A proxy can have its password in front of the host.
        let host = host.rsplit('@').next().unwrap_or(host);
        return format!("{}://{host}{}", &word[..at], if host.len() < word.len() - at - 3 { "/…" } else { "" });
    }
    if let Some(at) = word.find("spotify:") {
        let uri = &word[at..];
        let kind = uri.split(':').nth(1).unwrap_or_default();
        // "spotify:collection" and the like have nothing behind the kind.
        let Some(name) = uri.get("spotify:".len() + kind.len() + 1..).filter(|n| !n.is_empty()) else {
            return word.to_owned();
        };
        return format!("{}spotify:{kind}:#{}", &word[..at], mark(name));
    }
    let mut out = String::with_capacity(word.len());
    let mut row = String::new();
    for c in word.chars().map(Some).chain([None]) {
        match c {
            Some(c) if c.is_ascii_alphanumeric() || "_-+=".contains(c) => row.push(c),
            _ => {
                let digits = row.chars().any(|c| c.is_ascii_digit());
                let secret = row.len() >= LONGEST_NAME && (digits || row.len() >= 2 * LONGEST_NAME);
                if secret {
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
        let home = Some(r"C:\Users\Ada Love");
        let line = |text| clean_for(text, home);
        for (text, gone) in [
            ("Next(spotify:track:7xLfmCx9jcZNgzlIK7NupN)", "7xLf"),
            ("spotify:user:ada-love:playlist:37i9dQZF1DX", "ada"),
            ("spotify:local:Artist+Name:Album:Song+Title:205", "Song"),
            ("https://audio-fa.scdn.co/audio/0123456789abcdef?token=exp=1767~hmac=abc", "hmac"),
            ("http://ada:secret@proxy.example:8080", "secret"),
            ("Bearer BQDf3-k2_9aZxYwVuTsRqPoNmLk", "BQDf"),
            (r"cannot open C:\Users\Ada Love\Music\a.mp3", "Ada"),
            (r#"path: "C:\\Users\\Ada Love\\Music""#, "Ada"),
            ("file 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b", "9f86"),
        ] {
            assert!(!line(text).contains(gone), "{text} -> {}", line(text));
        }
        assert_eq!(line("https://a.b/c?d"), "https://a.b/…");
        assert_eq!(line("wss://dealer.example"), "wss://dealer.example");
        assert_eq!(line(r"C:\Users\Ada Love\x.txt"), r"~\x.txt");
    }

    #[test]
    fn ordinary_words_stay() {
        for text in [
            "jump to 22000 ms, landed at 21998 ms after 12 ms (format 1, 44100 Hz)",
            "spotify:collection plays, WASAPI, 48000 Hz, 2 channels",
            "audio stream error: DeviceNotAvailable",
            "gravify 0.9.1-nightly.202612312130, Windows 10.0.19045",
            "Şarkı — 1.5×",
        ] {
            assert_eq!(clean_for(text, None), text);
        }
    }

    #[test]
    fn a_song_has_the_same_mark_everywhere_in_a_run() {
        let song = clean_for("spotify:track:abc", None);
        assert_eq!(clean_for("x=spotify:track:abc", None), format!("x={song}"));
    }
}
