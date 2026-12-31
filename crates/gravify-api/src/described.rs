//! The long texts of podcasts and episodes: HTML with paragraphs, lists and links. See docs/spec/show-and-episode.md §2.3.

use crate::parsers::entities;
use gravify_model::TextLink;
use std::sync::Arc;

#[derive(Default)]
struct Page {
    text: String,
    links: Vec<TextLink>,
    /// Where the open link begins and where it leads.
    open: Option<(usize, Arc<str>)>,
}

impl Page {
    fn trim_line(&mut self) {
        self.text.truncate(self.text.trim_end_matches(' ').len());
    }

    /// Ends the line, `most` times in a row at most. The text never begins with an empty line.
    fn end_line(&mut self, most: usize) {
        self.trim_line();
        let ends = self.text.len() - self.text.trim_end_matches('\n').len();
        if ends < most && ends < self.text.len() {
            self.text.push('\n');
        }
    }

    fn end_paragraph(&mut self) {
        self.end_line(1);
        self.end_line(2);
    }

    /// Line breaks of the source are spaces, and a space at the start of a line is none.
    fn say(&mut self, source: &str) {
        for c in entities(source).chars() {
            let c = if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c };
            if c != ' ' || !(self.text.is_empty() || self.text.ends_with([' ', '\n'])) {
                self.text.push(c);
            }
        }
    }

    fn close_link(&mut self) {
        let Some((from, to)) = self.open.take() else { return };
        let end = self.text.trim_end().len();
        if from < end {
            self.links.push(TextLink { from, end, to });
        }
    }

    fn tag(&mut self, tag: &str) {
        let name = tag.trim_start_matches('/').split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or_default();
        match (name.to_ascii_lowercase().as_str(), tag.starts_with('/')) {
            ("br", _) => self.end_line(2),
            ("p" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6", _) => self.end_paragraph(),
            ("div" | "tr", _) | ("li", true) => self.end_line(1),
            ("li", false) => {
                self.end_line(1);
                self.text.push_str("• ");
            }
            ("a", true) => self.close_link(),
            ("a", false) => {
                self.close_link();
                self.open = target(tag).and_then(|to| address(&to)).map(|to| (self.text.len(), to));
            }
            _ => {}
        }
    }
}

/// The value of `href`.
fn target(tag: &str) -> Option<String> {
    let at = tag.find("href=")? + 5;
    let quote = tag[at..].chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let value = &tag[at + 1..];
    Some(entities(&value[..value.find(quote)?]).trim().to_owned())
}

/// Only addresses of the web and of Spotify are links. Many are written without `https://`.
fn address(to: &str) -> Option<Arc<str>> {
    if to.starts_with("spotify:") {
        return Some(to.into());
    }
    let web = |to: &str| to.starts_with("https://") || to.starts_with("http://");
    let whole = if web(to) { to.to_owned() } else { format!("https://{to}") };
    let host = whole.split("://").nth(1)?.split(['/', '?', '#']).next()?;
    let (name, end) = host.rsplit_once('.')?;
    let plain =
        |s: &str| !s.is_empty() && !s.contains(|c: char| c.is_whitespace() || matches!(c, ':' | '@' | '<' | '"'));
    let end = end.split(':').next()?;
    (plain(name) && end.chars().count() >= 2 && end.chars().all(char::is_alphabetic)).then(|| whole.as_str().into())
}

/// The text with its lines and what in it leads somewhere. Addresses that are only written count as well.
pub fn described(html: &str) -> (String, Vec<TextLink>) {
    let mut page = Page::default();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        let inside = &rest[at + 1..];
        let end =
            inside.find('>').filter(|_| inside.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!'));
        match end {
            Some(end) => {
                page.say(&rest[..at]);
                page.tag(&inside[..end]);
                rest = &inside[end + 1..];
            }
            None => {
                page.say(&rest[..=at]);
                rest = inside;
            }
        }
    }
    page.say(rest);
    page.close_link();
    let Page { mut text, mut links, .. } = page;
    text.truncate(text.trim_end().len());
    for word in text.split_whitespace() {
        let clean =
            word.trim_start_matches(['(', '[', '"', '“']).trim_end_matches(|c: char| ".,;:!?)]\"'”…".contains(c));
        let from = clean.as_ptr() as usize - text.as_ptr() as usize;
        let written = ["https://", "http://", "www."].iter().any(|start| clean.starts_with(start));
        if written && !links.iter().any(|l| l.from < from + clean.len() && from < l.end) {
            links.extend(address(clean).map(|to| TextLink { from, end: from + clean.len(), to }));
        }
    }
    links.sort_by_key(|l| l.from);
    (text, links)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(html: &str) -> Vec<(String, String)> {
        let (text, links) = described(html);
        links.iter().map(|l| (text[l.from..l.end].to_owned(), l.to.to_string())).collect()
    }

    #[test]
    fn lines_and_paragraphs_stay_apart() {
        let html = "<p>A film &#34;Blue.&#34;<br />www.example.com/&#64;one<br />two.example.com</p>\n<p><br /></p>\n<p>Second\npart </p><p> </p><p>Third</p>";
        assert_eq!(
            described(html).0,
            "A film \"Blue.\"\nwww.example.com/@one\ntwo.example.com\n\nSecond part\n\nThird"
        );
        assert_eq!(described("<ul><li>One</li><li> Two</li></ul>After").0, "• One\n• Two\n\nAfter");
        assert_eq!(described("  plain, 1 < 2 and <3  ").0, "plain, 1 < 2 and <3");
        assert_eq!(described("").0, "");
    }

    #[test]
    fn links_lead_to_the_web_and_to_spotify_only() {
        let html = r##"Ask <a href="https://a.example/x?b=1&amp;c=2" rel="nofollow">here</a>, <a href="shop.example/rogan">shop.example/rogan</a>
            <a href="javascript:alert(1)">no</a> <a href="file:///C:/x.exe">no</a> <a href="#t=12">0:12</a> <a href="mailto:me@a.example">me</a>"##;
        let to = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            links(html),
            [to("here", "https://a.example/x?b=1&c=2"), to("shop.example/rogan", "https://shop.example/rogan")]
        );
        assert_eq!(links("By <a href=\"spotify:artist:a\">One</a>."), [to("One", "spotify:artist:a")]);
        assert_eq!(
            links("See (www.example.com/@one), https://b.example/ü. Not www. or https://localhost"),
            [
                to("www.example.com/@one", "https://www.example.com/@one"),
                to("https://b.example/ü", "https://b.example/ü")
            ]
        );
    }

    #[test]
    fn broken_text_is_no_trouble() {
        for html in [
            "<",
            "<a",
            "<a href=>x</a>",
            "<a href=\"b.example>x",
            "</p></a><p>",
            "&#xffffffff;<br",
            "a<a href='c.example/d'>ü",
        ] {
            let (text, links) = described(html);
            assert!(links.iter().all(|l| text.get(l.from..l.end).is_some_and(|t| !t.is_empty())), "{html}");
        }
    }
}
