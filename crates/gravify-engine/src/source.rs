//! Songs and names from Spotify, and the bridge that gives the borrowed player our tokens.

use crate::core::Songs;
use crate::engine::{Answer, Source};
use crate::LocalFiles;
use gravify_api::mixing::MIX_LENS;
use gravify_api::{ContextSongs, SpotifyClient};
use gravify_model::{PlaylistItemContent, PlaylistLens, Track, Uri, UriKind};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;

pub use tokens::Tokens;

/// A playlist starts without its transitions when the server takes longer than this to say whether it is mixed.
const MIX_WAIT: Duration = Duration::from_millis(800);
/// The same for the transitions of a list that is mixed. This answer has every row of the list.
const LENS_WAIT: Duration = Duration::from_secs(2);

/// Liked Songs start without those on this PC when it takes longer than this to say where they stand.
const SAVED_WAIT: Duration = Duration::from_secs(2);

pub struct ApiSource(pub SpotifyClient);

fn songs(c: ContextSongs) -> Songs {
    Songs { name: c.name, songs: c.songs, more: c.more, ..Songs::default() }
}

/// How a playlist is mixed, when it is and the server says so in time.
async fn mixing(client: &SpotifyClient, context: &Uri) -> Option<PlaylistLens> {
    if context.kind() != UriKind::Playlist {
        return None;
    }
    // Right after a change the small answer still tells how it was before.
    if !client.mixing_just_changed(context) {
        let (lenses, mixed) = timeout(MIX_WAIT, client.playlist_mix_metadata(context)).await.ok()?.ok()?;
        if !mixed && !lenses.iter().any(|l| l == MIX_LENS) {
            return None;
        }
    }
    let lens = timeout(LENS_WAIT, client.playlist_mix_lens(context)).await.ok()?.ok()?;
    lens.mix.is_active().then_some(lens)
}

impl Source for ApiSource {
    fn resolve(&self, context: Uri) -> Answer<Songs> {
        let client = self.0.clone();
        Box::pin(async move {
            if !crate::engine::is_list(&context) {
                return Some(Songs { songs: vec![(context, None)], ..Songs::default() });
            }
            // Asked at the same time, and the music does not wait for it for long.
            let (resolved, lens) = tokio::join!(client.resolve_context(&context), mixing(&client, &context));
            let mut resolved = resolved.ok().map(songs)?;
            if let Some(lens) = lens {
                resolved.mixed = true;
                for pair in lens.items.windows(2) {
                    let (_, a_uri, a_mix) = &pair[0];
                    let (_, b_uri, b_mix) = &pair[1];
                    if let (Some(a_uri), Some(b_uri)) = (a_uri, b_uri) {
                        if let Some(recipe) = a_mix.effective_transition(a_uri, b_uri, b_mix) {
                            resolved.transitions.insert((a_uri.clone(), b_uri.clone()), recipe.clone());
                        }
                    }
                }
            }
            Some(resolved)
        })
    }

    fn page(&self, url: Arc<str>) -> Answer<Songs> {
        let client = self.0.clone();
        Box::pin(async move { client.context_page(&url).await.ok().map(songs) })
    }

    fn smart_shuffle_eligible(&self, context: Uri) -> Answer<bool> {
        let client = self.0.clone();
        Box::pin(async move { client.smart_shuffle_eligible(&context).await.ok() })
    }

    fn suggestions(&self, context: Uri, skip: Vec<Uri>) -> Answer<Vec<Track>> {
        let client = self.0.clone();
        Box::pin(async move { client.playlist_recommendations(&context, &skip, 20).await.ok().map(|page| page.items) })
    }

    fn similar(&self, context: Uri, recent: Vec<Uri>) -> Answer<Vec<Uri>> {
        let client = self.0.clone();
        Box::pin(async move {
            let found = client.similar_to(&context, &recent).await.ok()?;
            Some(found.songs.into_iter().map(|(uri, _)| uri).collect())
        })
    }

    fn names(&self, uris: Vec<Uri>) -> Answer<Vec<PlaylistItemContent>> {
        let client = self.0.clone();
        Box::pin(async move { client.decorate(&uris).await.ok() })
    }
}

/// What the page "Local Files" is called. Spotify's servers do not know this list.
const LOCAL: &str = "spotify:collection:local-files";

/// The songs of Spotify and those on this PC.
pub struct Everything {
    pub api: ApiSource,
    pub local: Arc<dyn LocalFiles>,
}

/// Puts the songs on this PC where Liked Songs show them. The server leaves them out, and so far always did.
fn put_local(found: &mut Songs, saved: Vec<(Uri, usize)>) {
    if found.songs.iter().any(|(uri, _)| uri.kind() == UriKind::Local) {
        return;
    }
    let mut saved = saved.into_iter().peekable();
    let mut all = Vec::with_capacity(found.songs.len() + saved.len());
    for (i, song) in std::mem::take(&mut found.songs).into_iter().enumerate() {
        while let Some((uri, _)) = saved.next_if(|(_, before)| *before <= i) {
            all.push((uri, None));
        }
        all.push(song);
    }
    // With more pages to come their place is not here.
    if found.more.is_empty() {
        all.extend(saved.map(|(uri, _)| (uri, None)));
    }
    found.songs = all;
}

impl Source for Everything {
    fn resolve(&self, context: Uri) -> Answer<Songs> {
        if context.is_liked_songs() {
            let (found, saved) = (self.api.resolve(context), self.local.saved());
            return Box::pin(async move {
                let (found, saved) = tokio::join!(found, timeout(SAVED_WAIT, saved));
                let mut found = found?;
                put_local(&mut found, saved.ok().flatten().unwrap_or_default());
                Some(found)
            });
        }
        if context.as_str() != LOCAL {
            return self.api.resolve(context);
        }
        let local = self.local.clone();
        Box::pin(async move {
            let songs = tokio::task::spawn_blocking(move || local.all()).await.ok()?;
            let songs = songs.into_iter().filter(|i| i.content.as_track().is_some_and(|t| t.playable));
            let songs = songs.map(|i| (i.content.uri().clone(), Some(i.uid)));
            Some(Songs { songs: songs.collect(), ..Songs::default() })
        })
    }

    fn names(&self, uris: Vec<Uri>) -> Answer<Vec<PlaylistItemContent>> {
        let (here, there): (Vec<_>, Vec<_>) = uris.into_iter().partition(|u| u.kind() == UriKind::Local);
        let named = (!there.is_empty() || here.is_empty()).then(|| self.api.names(there));
        let local = self.local.clone();
        Box::pin(async move {
            let found = tokio::task::spawn_blocking(move || local.about(&here)).await.unwrap_or_default();
            // Under the address that was asked for, which may count the seconds differently.
            let mut out: Vec<_> =
                found.into_iter().map(|(uri, t)| PlaylistItemContent::Track(Box::new(Track { uri, ..t }))).collect();
            if let Some(named) = named {
                out.extend(named.await?);
            }
            Some(out)
        })
    }

    fn page(&self, url: Arc<str>) -> Answer<Songs> {
        self.api.page(url)
    }

    fn similar(&self, context: Uri, recent: Vec<Uri>) -> Answer<Vec<Uri>> {
        self.api.similar(context, recent)
    }

    fn smart_shuffle_eligible(&self, context: Uri) -> Answer<bool> {
        self.api.smart_shuffle_eligible(context)
    }

    fn suggestions(&self, context: Uri, skip: Vec<Uri>) -> Answer<Vec<Track>> {
        self.api.suggestions(context, skip)
    }
}

mod tokens {
    use gravify_api::{SecretString, SessionManager};
    use rustify_core::auth::{TokenAnswer, TokenSource};
    use rustify_core::SpotifyError;

    /// Our session is the only one that refreshes the login. The borrowed engine asks it for tokens.
    pub struct Tokens(pub SessionManager);

    /// Without what the server said beside the number: the text is written down, and it can name the account.
    fn failed(e: gravify_api::ApiError) -> SpotifyError {
        use gravify_api::ApiError::{Forbidden, HttpStatus};
        let said = match e {
            Forbidden { .. } => "the login was refused (HTTP 403)".into(),
            HttpStatus { status, .. } => format!("no new login (HTTP {status})"),
            e => e.to_string(),
        };
        SpotifyError::Io(std::io::Error::other(said))
    }

    #[test]
    fn what_the_server_said_about_the_login_stays_out_of_the_error() {
        let message = || "somebody@example.com is locked".to_string();
        for (e, status) in [
            (gravify_api::ApiError::Forbidden { message: message() }, "403"),
            (gravify_api::ApiError::HttpStatus { status: 500, message: message() }, "500"),
        ] {
            let said = failed(e).to_string();
            assert!(said.contains(status) && !said.contains("somebody"), "{said}");
        }
    }

    impl TokenSource for Tokens {
        fn token(&self) -> TokenAnswer<'_> {
            Box::pin(async move { self.0.access_token().await.map(|t| t.expose().to_owned()).map_err(failed) })
        }

        fn replace(&self, refused: String) -> TokenAnswer<'_> {
            Box::pin(async move {
                let refused = SecretString::new(refused);
                self.0.refresh_after_unauthorized(&refused).await.map(|t| t.expose().to_owned()).map_err(failed)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_api::transport::{Transport, TransportRequest, TransportResponse};
    use gravify_api::wire::{write_bytes_field, write_string_field};
    use gravify_api::ApiError;
    use gravify_model::PlaylistItem;

    /// A playlist that is mixed. The answer with its transitions takes `lens`.
    struct Slow {
        lens: Duration,
        /// The small answer says that it is mixed.
        told: bool,
    }

    fn part(fields: &[(u32, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (number, bytes) in fields {
            write_bytes_field(&mut out, *number, bytes);
        }
        out
    }

    #[async_trait::async_trait]
    impl Transport for Slow {
        async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
            let body = if request.url.contains("/context-resolve/") {
                br#"{"pages": [{"tracks": [{"uri": "spotify:track:a"}, {"uri": "spotify:track:b"}]}]}"#.to_vec()
            } else if request.url.contains("/extended-metadata/") && !self.told {
                Vec::new()
            } else if request.url.contains("/extended-metadata/") {
                let mut lens = Vec::new();
                write_string_field(&mut lens, 1, MIX_LENS);
                let row = part(&[(2, b"spotify:playlist:p"), (3, &part(&[(2, &lens)]))]);
                // Field 2 of the group says which question it answers: the lenses, 170.
                let group = [&[0x10, 0xaa, 0x01][..], &part(&[(3, &row)])].concat();
                part(&[(2, &group)])
            } else {
                tokio::time::sleep(self.lens).await;
                part(&[(3, &part(&[(12, &part(&[(1, b"mix"), (2, b"true")]))]))])
            };
            Ok(TransportResponse { status: 200, content_type: None, headers: Vec::new(), body })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_music_does_not_wait_long_for_the_transitions() {
        for (takes, mixed) in [(1, true), (30, false)] {
            let source = ApiSource(SpotifyClient::new(Arc::new(Slow { lens: Duration::from_secs(takes), told: true })));
            let began = tokio::time::Instant::now();
            let songs = source.resolve(Uri::playlist("p")).await.unwrap();
            assert_eq!((songs.songs.len(), songs.mixed), (2, mixed));
            assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
        }
    }

    /// One song, whose length the asking program counts one second longer.
    struct Folder;

    impl LocalFiles for Folder {
        fn all(&self) -> Vec<PlaylistItem> {
            let song = |name: &str, playable| {
                let uri = Uri::parse(&format!("spotify:local:::{name}:3")).unwrap();
                let track = Track { uri, name: name.into(), playable, ..Track::default() };
                PlaylistItem { uid: name.into(), content: PlaylistItemContent::Track(Box::new(track)), ..blank() }
            };
            vec![song("Mine", true), song("Damaged", false)]
        }
        fn find(&self, _: &Uri) -> Option<std::path::PathBuf> {
            None
        }
        fn about(&self, uris: &[Uri]) -> Vec<(Uri, Track)> {
            let mine = Track { name: "Mine".into(), duration_ms: 3000, ..Track::default() };
            uris.iter().map(|uri| (uri.clone(), mine.clone())).collect()
        }
    }

    /// Saved songs on this PC, which are known after some seconds.
    struct Saved(u64, Vec<(Uri, usize)>);

    impl LocalFiles for Saved {
        fn all(&self) -> Vec<PlaylistItem> {
            Vec::new()
        }
        fn find(&self, _: &Uri) -> Option<std::path::PathBuf> {
            None
        }
        fn about(&self, _: &[Uri]) -> Vec<(Uri, Track)> {
            Vec::new()
        }
        fn saved(&self) -> Answer<Vec<(Uri, usize)>> {
            let (takes, songs) = (Duration::from_secs(self.0), self.1.clone());
            Box::pin(async move {
                tokio::time::sleep(takes).await;
                Some(songs)
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn liked_songs_play_with_those_on_this_pc_where_the_list_has_them() {
        let song = |name: &str| Uri::parse(&format!("spotify:local:::{name}:3")).unwrap();
        let resolve = async |takes, context: Uri| {
            let saved = vec![(song("New"), 0), (song("X"), 1), (song("Y"), 1), (song("Old"), 9)];
            let server = Slow { lens: Duration::ZERO, told: false };
            let api = ApiSource(SpotifyClient::new(Arc::new(server)));
            let source = Everything { api, local: Arc::new(Saved(takes, saved)) };
            let songs = source.resolve(context).await.unwrap().songs;
            songs.into_iter().map(|(uri, _)| uri).collect::<Vec<_>>()
        };
        let liked = || Uri::parse("spotify:collection:tracks").unwrap();
        let (a, b) = (Uri::track("a"), Uri::track("b"));
        let whole = [song("New"), a.clone(), song("X"), song("Y"), b.clone(), song("Old")];
        assert_eq!(resolve(1, liked()).await, whole);
        assert_eq!(resolve(1, Uri::playlist("p")).await, [a.clone(), b.clone()], "no other list");
        let began = tokio::time::Instant::now();
        assert_eq!(resolve(60, liked()).await, [a.clone(), b.clone()], "the music does not wait for long");
        assert!(began.elapsed() < Duration::from_secs(3));
        // Another page would come between, and a list that has them itself stays as it is.
        let mut part = Songs { songs: vec![(a.clone(), None)], more: vec!["next".into()], ..Songs::default() };
        put_local(&mut part, vec![(song("X"), 0), (song("Old"), 9)]);
        assert_eq!(part.songs, [(song("X"), None), (a, None)]);
        put_local(&mut part, vec![(song("New"), 0)]);
        assert_eq!(part.songs.len(), 2);
    }

    fn blank() -> PlaylistItem {
        let content = PlaylistItemContent::Track(Box::default());
        PlaylistItem { uid: "".into(), added_at: None, added_by: None, content, mix: Default::default() }
    }

    #[tokio::test]
    async fn the_songs_of_this_pc_are_a_list_with_names_and_the_server_is_not_asked() {
        struct Nobody;
        #[async_trait::async_trait]
        impl Transport for Nobody {
            async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
                panic!("asked for {}", request.url)
            }
        }
        let api = ApiSource(SpotifyClient::new(Arc::new(Nobody)));
        let source = Everything { api, local: Arc::new(Folder) };
        let songs = source.resolve(Uri::parse(LOCAL).unwrap()).await.unwrap().songs;
        let mine = Uri::parse("spotify:local:::Mine:3").unwrap();
        assert_eq!(songs, [(mine, Some("Mine".into()))], "only what plays");
        let asked = Uri::parse("spotify:local:::Mine:4").unwrap();
        let names = source.names(vec![asked.clone()]).await.unwrap();
        let PlaylistItemContent::Track(song) = &names[0] else { panic!() };
        assert_eq!((&song.uri, &*song.name, song.duration_ms), (&asked, "Mine", 3000));
    }

    /// Mix is turned on and the list is played at once. The small answer does not know of it yet.
    #[tokio::test(start_paused = true)]
    async fn a_list_that_was_just_changed_plays_as_it_is_now() {
        let client = SpotifyClient::new(Arc::new(Slow { lens: Duration::from_millis(100), told: false }));
        let source = ApiSource(client.clone());
        let list = Uri::playlist("p");
        assert!(!source.resolve(list.clone()).await.unwrap().mixed);
        client.set_playlist_mix(&list, "r", gravify_model::MixAction::OwnerToggle(true)).await.unwrap();
        assert!(source.resolve(list).await.unwrap().mixed);
    }
}
