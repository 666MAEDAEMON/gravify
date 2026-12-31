//! The questions and changes of the pages about live events. See docs/spec/concerts.md.

use gravify_api::concerts::NotInterested;
use gravify_api::{ApiError, SpotifyClient};
use gravify_state::concerts::{Ask, Change, Found};

pub async fn fetch(client: &SpotifyClient, ask: &Ask) -> Result<Found, ApiError> {
    match ask {
        Ask::Concert(uri) => client.concert(uri).await.map(|c| Found::Concert(Box::new(c))),
        Ask::Places(id) => client.concert_places(id.as_deref()).await.map(|p| Found::Places(Box::new(p))),
        Ask::Home => client.user_place().await.map(Found::Home),
        Ask::Find(text) => client.find_places(text).await.map(Found::List),
        Ask::Count(filter) => client.concert_count(filter).await.map(Found::Count),
        Ask::Tour(artist) => client.artist_concerts(artist).await.map(|tour| Found::Tour(Box::new(tour))),
        Ask::Genres(at, genre) => client.concert_genres(at, genre.as_ref()).await.map(Found::Genres),
        Ask::Feed(filter) => client.concert_feed(filter, None).await.map(|f| Found::Feed(Box::new(f))),
        Ask::More(filter, page) => client.concert_feed(filter, Some(page)).await.map(|f| Found::Feed(Box::new(f))),
    }
}

pub async fn apply(client: &SpotifyClient, change: &Change) -> Result<(), ApiError> {
    match change {
        Change::Place(to) => client.save_place(to.as_ref().map(|at| &*at.id)).await,
        Change::Save { concert, to } => client.save_concert(concert, *to).await,
        Change::Hide { concert, artist, to } => {
            let what = artist.as_ref().map_or(NotInterested::Event(concert), NotInterested::Artist);
            client.concert_not_interested(what, *to).await
        }
    }
}
