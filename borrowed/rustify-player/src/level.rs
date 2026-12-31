//! Plays all songs equally loud, as Spotify does.
use super::*;

/// What a song is multiplied by when nobody has said or measured how loud it is.
fn guess(uri: &str, wanted: VolumeLevel) -> f32 {
    let speech = uri.starts_with("spotify:episode:");
    (if speech { Loudness::SPEECH } else { Loudness::TYPICAL }).gain(wanted)
}

impl Engine {
    /// What to multiply a song by.
    pub(super) fn gain(&self, uri: &str) -> f32 {
        let Some(wanted) = self.normalize else { return 1. };
        let Some(known) = self.known_level(uri) else { return guess(uri, wanted) };
        let whole = self.queue.context_uri.starts_with("spotify:album:");
        known.album.filter(|_| whole).unwrap_or(known.song).gain(wanted)
    }

    fn known_level(&self, uri: &str) -> Option<SongLoudness> {
        self.levels.get(uri).or_else(|| self.levels.get(&known_relink(uri)?))
    }

    pub(super) fn apply_gain(&mut self) {
        self.levels_seen = self.levels.serial();
        let (Some(player), Some(now)) = (&self.player, &self.state.now_playing) else { return };
        let next = self.coming.as_ref().map_or(1., |c| self.gain(&c.track.uri));
        player.set_gain(self.gain(&now.uri), next);
    }

    pub(super) fn follow_levels(&mut self) {
        if self.levels.serial() != self.levels_seen {
            self.apply_gain()
        }
    }

    /// Listens through a cached song whose loudness is not known, next to playback. Songs
    /// that come from Spotify now bring theirs along.
    pub(super) fn measure(&mut self, uri: &str) {
        if self.normalize.is_none() || self.measured.contains(uri) || self.known_level(uri).is_some() {
            return;
        }
        let (cache, levels, files) = (self.cache.clone(), self.levels.clone(), self.files.clone());
        let file = cache.open(uri).or_else(|| cache.open(&known_relink(uri)?));
        if file.is_none() && !is_local(uri) {
            return;
        }
        self.measured.insert(uri.into());
        let uri = uri.to_owned();
        std::thread::spawn(move || {
            let audio = match file {
                Some((_, file)) => StreamDecoder::cached(file).ok(),
                None => open_local(&files, &uri).ok().map(|(_, audio)| audio),
            };
            let measured = audio.and_then(rustify_audio::measure);
            if let Some(song) = measured.and_then(|(level, peak)| Loudness::new(level, peak)) {
                levels.note(&uri, SongLoudness { song, album: None })
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(name: &str) -> (Engine, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("player-level-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::new(&dir, 1 << 20);
        let loader = Loader::new(ApiClient::new("test"), cache.clone(), String::new()).unwrap();
        (Engine::new(Default::default(), mpsc::channel().1, loader, cache, Arc::new(EqShared::new())), dir)
    }

    #[test]
    fn songs_get_equally_loud_and_an_album_stays_as_it_was_made() {
        let (mut engine, dir) = engine("gain");
        let db = |engine: &Engine, uri| (20. * engine.gain(uri).log10() * 100.).round() / 100.;
        let loud = |level| Loudness { level, peak: 0. };
        engine.levels.note("loud", SongLoudness { song: loud(-6.), album: Some(loud(-9.)) });
        engine.levels.note("soft", SongLoudness { song: loud(-13.), album: Some(loud(-9.)) });
        assert_eq!((db(&engine, "loud"), db(&engine, "soft")), (-8., -1.));
        // Nobody knows it yet, so it is played like most songs.
        assert_eq!((db(&engine, "new"), db(&engine, "spotify:episode:new")), (-6., 0.));
        engine.queue.context_uri = "spotify:album:a".into();
        assert_eq!((db(&engine, "loud"), db(&engine, "soft")), (-5., -5.));
        engine.queue.context_uri.clear();
        engine.normalize = Some(VolumeLevel::Quiet);
        assert_eq!(db(&engine, "loud"), -13.);
        engine.normalize = None;
        assert_eq!((engine.gain("loud"), engine.gain("new")), (1., 1.));
        let _ = std::fs::remove_dir_all(dir);
    }
}
