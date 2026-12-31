//! Songs of this PC, about which no server knows a tempo or a key. The runtime reads their tags and listens to them,
//! which takes a moment, so it is asked about one after the other and only as long as somebody wants to know.

use crate::Query;
use gravify_model::{Uri, UriKind};
use std::collections::VecDeque;

/// A question about no more songs than these is about the one that plays or is open, or the two of a transition.
const FEW: usize = 2;

pub(crate) fn is_ours(song: &Uri) -> bool {
    song.kind() == UriKind::Local
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ByEar {
    /// What is wanted now, and what a list wants. Each question is about one song.
    first: VecDeque<Query>,
    rest: VecDeque<Query>,
    /// On their way, and since when.
    asked: Vec<(Query, f64)>,
}

impl ByEar {
    /// `few` of how many songs were asked for at once.
    pub fn want(&mut self, question: Query, of: usize) {
        if of <= FEW {
            self.first.push_back(question);
        } else {
            self.rest.push_back(question);
        }
    }

    /// A list wanted to know it later, but now it plays.
    pub fn hurry(&mut self, song: &Uri) {
        if let Some(at) = self.rest.iter().position(|q| song_of(q) == Some(song)) {
            self.first.extend(self.rest.remove(at));
        }
    }

    pub fn take(&mut self, now: f64) -> Vec<Query> {
        let mut out: Vec<Query> = self.first.drain(..).collect();
        if out.is_empty() && self.asked.is_empty() {
            out.extend(self.rest.pop_front());
        }
        self.asked.extend(out.iter().map(|q| (q.clone(), now)));
        out
    }

    pub fn answered(&mut self, question: &Query) {
        self.asked.retain(|(q, _)| q != question);
    }

    /// Since when somebody listens to this song for its tempo and key.
    pub fn since(&self, song: &Uri) -> Option<f64> {
        let mine = |q: &Query| matches!(q, Query::TrackAudio(songs) if songs.first() == Some(song));
        self.asked.iter().find(|(q, _)| mine(q)).map(|(_, since)| *since)
    }

    pub fn is_done(&self) -> bool {
        self.first.is_empty() && self.rest.is_empty()
    }

    /// The list is gone. What it wanted and nobody has begun with.
    pub fn let_go(&mut self) -> VecDeque<Query> {
        std::mem::take(&mut self.rest)
    }
}

fn song_of(question: &Query) -> Option<&Uri> {
    match question {
        Query::TrackAudio(songs) | Query::TrackWaveforms(songs) => songs.first(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::Failure;
    use crate::store::Store;
    use crate::{Action, Answer, App, Event, Route, SavedPanels};
    use gravify_model::{ArtistRef, LocalSongs, Track, TrackAudioInfo};
    use std::sync::Arc;

    fn ours(n: usize) -> Uri {
        Uri::parse(&format!("spotify:local:Ada:Lake:Song{n}:200")).unwrap()
    }

    fn about(songs: &[Uri]) -> Query {
        Query::TrackAudio(songs.into())
    }

    /// It was heard.
    fn hear(store: &mut Store, question: &Query, bpm: f64, now: f64) {
        let Query::TrackAudio(songs) = question else { panic!("{question:?}") };
        let info = |song: &Uri| (song.clone(), TrackAudioInfo { bpm: Some(bpm), ..Default::default() });
        store.answer(question, Ok(Answer::TrackAudio(songs.iter().map(info).collect())), now);
    }

    #[test]
    fn a_list_is_heard_one_by_one_and_the_song_that_plays_goes_first() {
        let mut store = Store::default();
        let list: Vec<Uri> = (0..5).map(ours).collect();
        store.audio.want(&list);
        assert_eq!(store.audio.take_queries(1.0), [about(&list[..1])]);
        assert_eq!(store.audio.take_queries(1.1), [], "one at a time");
        // The fourth one begins to play, and so does one that no list has asked for.
        store.audio.want(&list[3..4]);
        store.audio.want(&[ours(9)]);
        assert_eq!(store.audio.take_queries(1.2), [about(&list[3..4]), about(&[ours(9)])]);
        assert_eq!(store.audio.listens_since(&list[3]), Some(1.2));
        assert_eq!(store.audio.listens_since(&list[2]), None, "only when somebody listens to it");
        for heard in [&list[0], &list[3], &ours(9)] {
            hear(&mut store, &about(std::slice::from_ref(heard)), 100.0, 1.5);
        }
        assert_eq!(store.audio.listens_since(&list[3]), None);
        assert_eq!(store.audio.take_queries(1.6), [about(&list[1..2])]);
        hear(&mut store, &about(&list[1..2]), 100.0, 1.7);
        assert_eq!(store.audio.take_queries(1.8), [about(&list[2..3])]);
        hear(&mut store, &about(&list[2..3]), 100.0, 1.9);
        // The fourth was heard already.
        assert_eq!(store.audio.take_queries(2.0), [about(&list[4..])]);
    }

    /// Songs of the service go to the server together, as before.
    #[test]
    fn a_mixed_list_asks_both() {
        let mut store = Store::default();
        let theirs = [Uri::track("a"), Uri::track("b"), Uri::track("c")];
        let all = [&theirs[..], &[ours(0), ours(1)]].concat();
        store.audio.want(&all);
        assert_eq!(store.audio.take_queries(0.0), [about(&theirs), about(&[ours(0)])]);
        // Nothing found is an answer too, also when it is a failure: nobody listens to the file again and again.
        store.answer(&about(&[ours(0)]), Err(Failure::Offline), 0.1);
        assert!(!store.audio.misses(&ours(0)) && !store.audio.is_asked(&ours(0)));
        assert_eq!(store.audio.take_queries(0.1), [about(&[ours(1)])]);
        store.answer(&about(&[ours(1)]), Ok(Answer::TrackAudio(Vec::new())), 0.2);
        assert!(!store.audio.misses(&ours(1)));
        for now in 1..2000 {
            assert_eq!(store.audio.take_queries(f64::from(now)), []);
        }
    }

    /// Putting a long list in order is work. It is done now and then, not for each of its songs.
    #[test]
    fn a_long_list_gets_a_new_order_now_and_then_and_once_at_the_end() {
        let mut store = Store::default();
        store.audio.want(&(0..3000).map(ours).collect::<Vec<_>>());
        let (mut now, mut heard, before) = (10.0, 0, store.audio.revision);
        while let [question] = &store.audio.take_queries(now)[..] {
            now += 0.1;
            heard += 1;
            hear(&mut store, question, 90.0, now);
        }
        assert_eq!(heard, 3000);
        let orders = store.audio.revision - before;
        assert!((100..=160).contains(&orders), "{orders} in five minutes");
        assert!((0..3000).all(|n| store.audio.get(&ours(n)).is_some()), "none is forgotten and heard twice");
        let last = store.audio.revision;
        store.audio.want(&[ours(3001)]);
        let [question] = &store.audio.take_queries(now)[..] else { panic!("one question") };
        hear(&mut store, question, 90.0, now + 0.01);
        assert_eq!(store.audio.revision, last + 1, "the last one counts at once");
    }

    #[test]
    fn leaving_the_page_ends_what_its_list_wanted() {
        let mut app = App::new(1440, &SavedPanels::default());
        let list: Vec<Uri> = (0..4).map(ours).collect();
        app.store.audio.want(&list);
        app.store.audio.take_queries(0.0);
        app.act(Action::Go(Route::Browse.into()), 1.0);
        hear(&mut app.store, &about(&list[..1]), 100.0, 1.1);
        assert_eq!(app.store.audio.take_queries(1.2), []);
        // What was not heard can be asked for again.
        assert!(!app.store.audio.misses(&list[0]) && list[1..].iter().all(|song| app.store.audio.misses(song)));
    }

    #[test]
    fn a_file_that_changed_is_heard_again() {
        let song = |ms: u64| Track {
            uri: Uri::parse(&format!("spotify:local:Ada:Lake:Fern:{}", ms / 1000)).unwrap(),
            name: "Fern".into(),
            artists: [ArtistRef { name: "Ada".into(), ..Default::default() }].into(),
            duration_ms: ms,
            playable: true,
            ..Default::default()
        };
        let fern = song(200_000).uri;
        let first = Arc::new(LocalSongs::after(&LocalSongs::default(), [song(200_000)]));
        let mut app = App::new(1440, &SavedPanels::default());
        let ask = |app: &mut App, now: f64| {
            app.store.audio.want(std::slice::from_ref(&fern));
            app.store.audio.take_queries(now)
        };
        assert_eq!(ask(&mut app, 0.0).len(), 1);
        hear(&mut app.store, &about(std::slice::from_ref(&fern)), 100.0, 0.5);
        // The first look at the folders changes nothing about a song that was heard before it ended.
        app.handle(Event::LocalFiles(first.clone()), 1.0);
        assert_eq!(ask(&mut app, 1.0), []);
        // The same name, and another file behind it.
        let mut other = LocalSongs::after(&first, [song(200_000)]);
        other.touch([&song(200_000)]);
        app.handle(Event::LocalFiles(Arc::new(other)), 2.0);
        assert_eq!(ask(&mut app, 2.0), [about(std::slice::from_ref(&fern))]);
    }

    /// The button asks about the song that plays with its line and its outline, all of them by its file.
    #[test]
    fn waveforms_come_the_same_way() {
        let mut store = Store::default();
        store.audio.want_waveforms(&[ours(0), Uri::track("a")]);
        let asked = store.audio.take_queries(0.0);
        let one = |song: Uri| Query::TrackWaveforms([song].into());
        assert_eq!(asked, [one(Uri::track("a")), one(ours(0))]);
        assert_eq!(store.audio.listens_since(&ours(0)), None, "that is not about tempo and key");
        store.answer(&one(ours(0)), Ok(Answer::TrackWaveforms(Vec::new())), 0.1);
        assert!(!store.audio.misses_waveform(&ours(0)));
    }
}
