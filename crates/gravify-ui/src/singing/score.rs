//! What is sung when. Worked out once for the lyrics of a song, without looking at how they are drawn.
//! Rules: `docs/spec/lyrics.md`, "Our lyrics".

use gravify_model::{LyricLine, Lyrics, LyricsSyncType};
use std::ops::Range;

/// The first line begins after this, or a pause comes before it.
const INTRO: u64 = 3000;
/// This much after a line whose end is known is a pause.
const SILENCE: u64 = 4000;
/// A marked pause that is shorter is not worth a line.
const SHORTEST: u64 = 1500;
/// Lines that overlap by less follow each other.
const TOGETHER: u64 = 150;
/// A syllable is held from here on.
const HELD: u64 = 800;
/// How fast something lights up of which nobody knows how long it is sung.
const AT_ONCE: u64 = 160;
/// How long the letters of a held syllable take to come down.
pub(crate) const SETTLE: u64 = 600;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Part {
    /// The lines that are sung in this time, the leading voice first.
    Lines(Range<usize>),
    Pause,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Moment {
    pub from: u64,
    pub until: u64,
    pub part: Part,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Score {
    pub synced: bool,
    pub moments: Vec<Moment>,
}

pub(crate) fn is_pause(words: &str) -> bool {
    words.chars().all(|c| c.is_whitespace() || matches!(c, '♩'..='♬' | '·' | '•' | '…'))
}

/// When the line is over, if the source says so.
fn end(line: &LyricLine) -> Option<u64> {
    line.end_ms.or_else(|| line.syllables.last()?.end_ms).filter(|end| *end > line.start_ms)
}

impl Score {
    pub fn new(lyrics: &Lyrics, duration: u64) -> Self {
        let lines = &lyrics.lines;
        if lyrics.sync_type == LyricsSyncType::Unsynced {
            let moments = (0..lines.len()).map(|i| Moment { from: 0, until: 0, part: Part::Lines(i..i + 1) }).collect();
            return Self { synced: false, moments };
        }
        let mut moments: Vec<Moment> = Vec::with_capacity(lines.len() + 2);
        // Since when nobody sings, as far as that is known.
        let mut quiet = Some(0);
        let mut at = 0;
        while at < lines.len() {
            let line = &lines[at];
            if is_pause(&line.words) {
                quiet = Some(quiet.unwrap_or(line.start_ms));
                at += 1;
                continue;
            }
            let least = if moments.is_empty() { INTRO } else { SHORTEST };
            if let Some(from) = quiet.take().filter(|from| line.start_ms >= from + least) {
                moments.push(Moment { from, until: line.start_ms, part: Part::Pause });
            }
            let mut over = end(line);
            let mut next = at + 1;
            while let Some(other) = lines.get(next).filter(|l| !is_pause(&l.words)) {
                let along = other.start_ms == line.start_ms || over.is_some_and(|o| other.start_ms + TOGETHER <= o);
                if !along {
                    break;
                }
                over = over.max(end(other));
                next += 1;
            }
            let follows = lines.get(next).map_or(duration.max(line.start_ms + 1), |l| l.start_ms);
            moments.push(Moment { from: line.start_ms, until: follows, part: Part::Lines(at..next) });
            quiet = over.filter(|o| o + SILENCE <= follows);
            at = next;
        }
        if let Some(from) = quiet.filter(|from| !moments.is_empty() && duration >= from + SHORTEST) {
            moments.push(Moment { from, until: duration, part: Part::Pause });
        }
        // A moment lasts until the next one, whatever the source says.
        for i in 1..moments.len() {
            let from = moments[i].from;
            moments[i - 1].until = moments[i - 1].until.min(from).max(moments[i - 1].from);
        }
        Self { synced: true, moments }
    }

    pub fn at(&self, ms: u64) -> Option<usize> {
        if !self.synced {
            return None;
        }
        self.moments.partition_point(|m| m.from <= ms).checked_sub(1)
    }

    /// The lines around a moment up to the pauses before and after it, for copying.
    pub fn verse(&self, moment: usize) -> Range<usize> {
        let sung = |m: &Moment| matches!(m.part, Part::Lines(_));
        let first = self.moments[..moment].iter().rposition(|m| !sung(m)).map_or(0, |i| i + 1);
        let last = self.moments[moment..].iter().position(|m| !sung(m)).map_or(self.moments.len(), |i| moment + i);
        let lines = |m: Option<&Moment>| match m.map(|m| &m.part) {
            Some(Part::Lines(lines)) => lines.clone(),
            _ => 0..0,
        };
        lines(self.moments.get(first)).start..lines(self.moments[..last].last()).end
    }
}

/// How far the light has come within a syllable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Beat {
    pub bytes: (usize, usize),
    pub part: f32,
    /// Milliseconds since it began, and how long it lasts. Only for a held one, until its letters have settled.
    pub held: Option<(f32, f32)>,
}

/// Every syllable of a line at `ms`.
pub(crate) fn beats(line: &LyricLine, ms: u64) -> impl Iterator<Item = Beat> + '_ {
    line.syllables.iter().enumerate().map(move |(i, s)| {
        let next = line.syllables.get(i + 1);
        let stop = next.map_or(line.words.len(), |n| n.start_byte);
        let until = s.end_ms.or(next.map(|n| n.start_ms)).unwrap_or(s.start_ms + AT_ONCE).max(s.start_ms + 1);
        let since = ms as f32 - s.start_ms as f32;
        let time = (until - s.start_ms) as f32;
        let held = s.end_ms.is_some_and(|e| e >= s.start_ms + HELD) && since >= 0. && since < time + SETTLE as f32;
        Beat { bytes: (s.start_byte, stop), part: (since / time).clamp(0., 1.), held: held.then_some((since, time)) }
    })
}

/// How long this look of the line stays. 0 while something moves, `None` when nothing will change any more.
pub(crate) fn rests(line: &LyricLine, ms: u64) -> Option<u64> {
    let moving = beats(line, ms).any(|b| b.part > 0. && b.part < 1. || b.held.is_some());
    if moving {
        return Some(0);
    }
    line.syllables.iter().find(|s| s.start_ms >= ms).map(|s| (s.start_ms - ms).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::LyricSyllable;

    fn line(words: &str, start_ms: u64, end_ms: Option<u64>) -> LyricLine {
        LyricLine { words: words.into(), start_ms, end_ms, ..Default::default() }
    }
    fn synced(lines: Vec<LyricLine>) -> Lyrics {
        Lyrics { sync_type: LyricsSyncType::LineSynced, lines, ..Default::default() }
    }
    fn seen(score: &Score) -> Vec<(u64, u64, Option<Range<usize>>)> {
        let lines = |m: &Moment| match &m.part {
            Part::Lines(lines) => Some(lines.clone()),
            Part::Pause => None,
        };
        score.moments.iter().map(|m| (m.from, m.until, lines(m))).collect()
    }

    #[test]
    fn a_pause_is_only_where_the_source_says_so() {
        let lines = vec![
            line("one", 5000, None),
            // Nobody knows when the first line is over, so this is no pause.
            line("two", 30_000, None),
            line("♪", 34_000, None),
            line("three", 50_000, Some(52_000)),
            line("four", 60_000, None),
            line("", 64_000, None),
            line("five", 64_500, None),
            line("♪", 70_000, None),
        ];
        let score = Score::new(&synced(lines), 80_000);
        let expected = [
            (0, 5000, None),
            (5000, 30_000, Some(0..1)),
            (30_000, 34_000, Some(1..2)),
            (34_000, 50_000, None),
            (50_000, 52_000, Some(3..4)),
            (52_000, 60_000, None),
            (60_000, 64_000, Some(4..5)),
            (64_500, 70_000, Some(6..7)),
            (70_000, 80_000, None),
        ];
        assert_eq!(seen(&score), expected);
        assert_eq!(
            (score.at(0), score.at(4999), score.at(5000), score.at(79_999)),
            (Some(0), Some(0), Some(1), Some(8))
        );
    }

    #[test]
    fn a_song_that_begins_with_singing_has_no_intro() {
        let score = Score::new(&synced(vec![line("one", 2000, None)]), 9000);
        assert_eq!(seen(&score), [(2000, 9000, Some(0..1))]);
        assert_eq!(score.at(1999), None);
        assert!(Score::new(&synced(vec![line("♪", 0, None)]), 9000).moments.is_empty(), "nothing but music");
        assert!(Score::new(&synced(vec![]), 9000).moments.is_empty());
    }

    #[test]
    fn voices_that_overlap_are_one_part() {
        let lines = vec![
            line("lead", 1000, Some(5000)),
            line("oh", 3000, Some(6000)),
            line("next", 5900, None),
            line("both", 9000, None),
            line("together", 9000, None),
        ];
        let score = Score::new(&synced(lines), 12_000);
        let parts = [(1000, 5900, Some(0..2)), (5900, 9000, Some(2..3)), (9000, 12_000, Some(3..5))];
        assert_eq!(seen(&score), parts);
    }

    #[test]
    fn lyrics_without_times_have_no_moment_that_is_now() {
        let lyrics = Lyrics { lines: vec![line("one", 0, None), line("", 0, None)], ..Default::default() };
        let score = Score::new(&lyrics, 9000);
        assert_eq!((score.synced, score.moments.len(), score.at(5000)), (false, 2, None));
    }

    #[test]
    fn a_verse_ends_at_the_pauses() {
        let lines = ["a", "b", "♪", "c", "d", "e"];
        let lines = lines.iter().enumerate().map(|(i, w)| line(w, 1000 + i as u64 * 5000, None)).collect();
        let score = Score::new(&synced(lines), 40_000);
        // Moments: a, b, pause, c, d, e.
        assert_eq!((score.verse(0), score.verse(1), score.verse(4)), (0..2, 0..2, 3..6));
    }

    #[test]
    fn the_light_goes_no_further_than_the_times_do() {
        let cue = |start_byte, start_ms, end_ms| LyricSyllable { start_byte, start_ms, end_ms };
        let line = LyricLine {
            syllables: vec![cue(0, 1000, None), cue(3, 1400, Some(2600)), cue(8, 5000, None)],
            ..line("ab cdefg hij", 1000, None)
        };
        let parts = |ms| beats(&line, ms).map(|b| b.part).collect::<Vec<_>>();
        assert_eq!(parts(900), [0., 0., 0.]);
        assert_eq!(parts(1200), [0.5, 0., 0.], "until the next one begins");
        assert_eq!(parts(2000), [1., 0.5, 0.]);
        assert_eq!(parts(4000), [1., 1., 0.], "a pause within the line");
        assert_eq!(parts(5000 + AT_ONCE), [1., 1., 1.], "the end is not known, so it is not stretched");
        let held = |ms| beats(&line, ms).position(|b| b.held.is_some());
        assert_eq!((held(1200), held(2000), held(3100), held(3300), held(5100)), (None, Some(1), Some(1), None, None));
        assert_eq!((rests(&line, 400), rests(&line, 1200), rests(&line, 3100)), (Some(600), Some(0), Some(0)));
        assert_eq!((rests(&line, 3500), rests(&line, 6000)), (Some(1500), None));
        assert_eq!(beats(&line, 0).map(|b| b.bytes).collect::<Vec<_>>(), [(0, 3), (3, 8), (8, 12)]);
    }
}
