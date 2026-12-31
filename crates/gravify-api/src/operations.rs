//! Persisted GraphQL operation catalog (operation name, kind, and SHA-256 hash).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationKind {
    Query,
    Mutation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersistedOperation {
    pub name: &'static str,
    pub kind: OperationKind,
    pub sha256: &'static str,
}

impl PersistedOperation {
    pub const fn is_query(self) -> bool {
        matches!(self.kind, OperationKind::Query)
    }
}

use OperationKind::{Mutation, Query};

pub const OP_HOME: PersistedOperation = PersistedOperation {
    name: "home",
    kind: Query,
    sha256: "b15801631eddd11480e2ffff75f2e7e68678c3f2fa4e9893829ee6b7dff1ff0b",
};
pub const OP_HOME_SECTION: PersistedOperation = PersistedOperation {
    name: "homeSection",
    kind: Query,
    sha256: "b15801631eddd11480e2ffff75f2e7e68678c3f2fa4e9893829ee6b7dff1ff0b",
};
pub const OP_FEED_BASELINE_LOOKUP: PersistedOperation = PersistedOperation {
    name: "feedBaselineLookup",
    kind: Query,
    sha256: "318190494c436b51ab995367bffc66dcdb49dfa023792c60ac15dcb6dfbec42f",
};
pub const OP_LOOKUP_CHILD_ENTITIES: PersistedOperation = PersistedOperation {
    name: "lookupChildEntities",
    kind: Query,
    sha256: "91ce02e32b19123de231dc8de91fe4b9ab84eca087d4c015549308d77fbb6d10",
};
pub const OP_WATCH_FEED_ENTITY: PersistedOperation = PersistedOperation {
    name: "watchFeedEntity",
    kind: Query,
    sha256: "d1a805f815ee0c20281330317d8c00c8fce9026686a86c38bc700ccaefb9ac5c",
};

pub const OP_BROWSE_ALL: PersistedOperation = PersistedOperation {
    name: "browseAll",
    kind: Query,
    sha256: "dbd8b55e09a58afc52eab438bc228ba28fd72ac2f2148c6c26354980e4579001",
};
pub const OP_BROWSE_PAGE: PersistedOperation = PersistedOperation {
    name: "browsePage",
    kind: Query,
    sha256: "6725ed9af4252225fb94a93debf333e019889f1e2ee732642a3285d0f342ed2d",
};
pub const OP_BROWSE_SECTION: PersistedOperation = PersistedOperation {
    name: "browseSection",
    kind: Query,
    sha256: "eec3907047e0e3b0810507547000fde97b499bb9cb8ea48ae96ea91a8a9dc220",
};

pub const OP_SEARCH_DESKTOP: PersistedOperation = PersistedOperation {
    name: "searchDesktop",
    kind: Query,
    sha256: "dd4baf2c2759133c5422531bda654eadd8363589991778e0496abb8b9d9a40bc",
};
pub const OP_SEARCH_TOP_RESULTS_LIST: PersistedOperation = PersistedOperation {
    name: "searchTopResultsList",
    kind: Query,
    sha256: "9b9c72708a3011ad2d446250be050e7bb195e92feb7dd31a33852b4ecfdeebbd",
};
pub const OP_SEARCH_TRACKS: PersistedOperation = PersistedOperation {
    name: "searchTracks",
    kind: Query,
    sha256: "b02683192a98dde7966b5e6655a79eeb62713eab703eda9902c932818dd52751",
};
pub const OP_SEARCH_ALBUMS: PersistedOperation = PersistedOperation {
    name: "searchAlbums",
    kind: Query,
    sha256: "202cb3305e31e5a0767ba7925f28bd728cf8f8b0217e6da43909056071cd70e9",
};
pub const OP_SEARCH_ARTISTS: PersistedOperation = PersistedOperation {
    name: "searchArtists",
    kind: Query,
    sha256: "7bf95d754fdbe32c8b161fbbe54d1ae50974900df4dce4c8f1afcbcad153224d",
};
pub const OP_SEARCH_PLAYLISTS: PersistedOperation = PersistedOperation {
    name: "searchPlaylists",
    kind: Query,
    sha256: "d520014e748f9ea44f7707d8df1819867ac1205e8b7f3e28f22fe5fc858921b1",
};
pub const OP_SEARCH_USERS: PersistedOperation = PersistedOperation {
    name: "searchUsers",
    kind: Query,
    sha256: "8f358dd82e62f61dd4ceaa9f8cd0889e644c9b707f1b724fbfb356a757cb7e5a",
};
pub const OP_SEARCH_PODCASTS: PersistedOperation = PersistedOperation {
    name: "searchPodcasts",
    kind: Query,
    sha256: "0195d9f61b43606d490bca64c3456e3593528cea6cc05c7e822c7c42beed0f4e",
};
pub const OP_SEARCH_AUDIOBOOKS: PersistedOperation = PersistedOperation {
    name: "searchAudiobooks",
    kind: Query,
    sha256: "746e53ae535715e82f62e7c9d45a40b7eba3f42e458d9b50b839c5b177e079af",
};
pub const OP_SEARCH_FULL_EPISODES: PersistedOperation = PersistedOperation {
    name: "searchFullEpisodes",
    kind: Query,
    sha256: "397a4e93a21d140d088cfd26641133c5146a2f5f08e420654868153e720f5571",
};
pub const OP_SEARCH_AUTHORS: PersistedOperation = PersistedOperation {
    name: "searchAuthors",
    kind: Query,
    sha256: "4a9d403a7cbc7e19da5520d619a865472b35382b043bfa458154e73a5c6f46bd",
};
pub const OP_SEARCH_GENRES: PersistedOperation = PersistedOperation {
    name: "searchGenres",
    kind: Query,
    sha256: "9e1c0e056c46239dd1956ea915b988913c87c04ce3dadccdb537774490266f46",
};
pub const OP_SEARCH_SUGGESTIONS: PersistedOperation = PersistedOperation {
    name: "searchSuggestions",
    kind: Query,
    sha256: "384b40abf8539c17d0627bc004f87b92b98bead65ff7173f68895633c66b1c06",
};
pub const OP_RECENT_SEARCHES: PersistedOperation = PersistedOperation {
    name: "recentSearches",
    kind: Query,
    sha256: "167ce429fb79589360d2f75a6f63eb71a08a68c8cf833f70ec291742e01cb4cc",
};
pub const OP_SAVE_RECENT_SEARCHES: PersistedOperation = PersistedOperation {
    name: "saveRecentSearches",
    kind: Mutation,
    sha256: "167ce429fb79589360d2f75a6f63eb71a08a68c8cf833f70ec291742e01cb4cc",
};
pub const OP_REMOVE_RECENT_SEARCHES: PersistedOperation = PersistedOperation {
    name: "removeRecentSearches",
    kind: Mutation,
    sha256: "167ce429fb79589360d2f75a6f63eb71a08a68c8cf833f70ec291742e01cb4cc",
};

pub const OP_GET_TRACK: PersistedOperation = PersistedOperation {
    name: "getTrack",
    kind: Query,
    sha256: "e7b1bf4e95cb3d733d48b442f93006e9712fd504e8b88d7a82e6e3bac9306a6b",
};
pub const OP_NPV_TRACK_SUPPLEMENTAL: PersistedOperation = PersistedOperation {
    name: "npvV2TrackSupplementalSections",
    kind: Query,
    sha256: "c6872e5de609e2ef41dac4d652de4f4b89a372dfbedb147d675043fb2c34d065",
};
pub const OP_GET_ALBUM: PersistedOperation = PersistedOperation {
    name: "getAlbum",
    kind: Query,
    sha256: "0b6ce3511e1b02e4a40fa95440f992acbe85080eb308af9194322d708fc1914f",
};
pub const OP_QUERY_ALBUM_TRACKS: PersistedOperation = PersistedOperation {
    name: "queryAlbumTracks",
    kind: Query,
    sha256: "0b6ce3511e1b02e4a40fa95440f992acbe85080eb308af9194322d708fc1914f",
};
pub const OP_QUERY_ALBUM_MERCH: PersistedOperation = PersistedOperation {
    name: "queryAlbumMerch",
    kind: Query,
    sha256: "3ef44ed6f17be67299538fe77faffab4075aeaf9e1085f10fc835592266711b5",
};
pub const OP_ARTIST_OVERVIEW: PersistedOperation = PersistedOperation {
    name: "queryArtistOverview",
    kind: Query,
    sha256: "eafb1620d783ece118e72fbfede2b0064483e029d3c1aafafa1c2de0e25a89e7",
};
pub const OP_ARTIST_DISCOGRAPHY_OVERVIEW: PersistedOperation = PersistedOperation {
    name: "queryArtistDiscographyOverview",
    kind: Query,
    sha256: "5e07d323febb57b4a56a42abbf781490e58764aa45feb6e3dc0591564fc56599",
};
pub const OP_ARTIST_DISCOGRAPHY_ALL: PersistedOperation = PersistedOperation {
    name: "queryArtistDiscographyAll",
    kind: Query,
    sha256: "5e07d323febb57b4a56a42abbf781490e58764aa45feb6e3dc0591564fc56599",
};
pub const OP_ARTIST_DISCOGRAPHY_ALBUMS: PersistedOperation = PersistedOperation {
    name: "queryArtistDiscographyAlbums",
    kind: Query,
    sha256: "5e07d323febb57b4a56a42abbf781490e58764aa45feb6e3dc0591564fc56599",
};
pub const OP_ARTIST_DISCOGRAPHY_SINGLES: PersistedOperation = PersistedOperation {
    name: "queryArtistDiscographySingles",
    kind: Query,
    sha256: "5e07d323febb57b4a56a42abbf781490e58764aa45feb6e3dc0591564fc56599",
};
pub const OP_ARTIST_DISCOGRAPHY_COMPILATIONS: PersistedOperation = PersistedOperation {
    name: "queryArtistDiscographyCompilations",
    kind: Query,
    sha256: "5e07d323febb57b4a56a42abbf781490e58764aa45feb6e3dc0591564fc56599",
};
pub const OP_ARTIST_APPEARS_ON: PersistedOperation = PersistedOperation {
    name: "queryArtistAppearsOn",
    kind: Query,
    sha256: "9a4bb7a20d6720fe52d7b47bc001cfa91940ddf5e7113761460b4a288d18a4c1",
};
pub const OP_ARTIST_RELATED: PersistedOperation = PersistedOperation {
    name: "queryArtistRelated",
    kind: Query,
    sha256: "3d031d6cb22a2aa7c8d203d49b49df731f58b1e2799cc38d9876d58771aa66f3",
};
pub const OP_ARTIST_FEATURING: PersistedOperation = PersistedOperation {
    name: "queryArtistFeaturing",
    kind: Query,
    sha256: "20842d6d9d2d28ef945984b68cb927bb33edd00eab84a8da1667def21f1f2c54",
};

pub const OP_FETCH_PLAYLIST: PersistedOperation = PersistedOperation {
    name: "fetchPlaylist",
    kind: Query,
    sha256: "9d10e82a075b6d371a5a8161fc8b1b802ca55971d52bb79d127a0251a432c57e",
};
pub const OP_FETCH_LIBRARY_TRACKS: PersistedOperation = PersistedOperation {
    name: "fetchLibraryTracks",
    kind: Query,
    sha256: "087278b20b743578a6262c2b0b4bcd20d879c503cc359a2285baf083ef944240",
};
pub const OP_LIBRARY_V3: PersistedOperation = PersistedOperation {
    name: "libraryV3",
    kind: Query,
    sha256: "83c39c86ce0bd2f045ba068154ef1bf7a75483951fa1c7f1bf28a77b9540f38c",
};

pub const OP_ACCOUNT_ATTRIBUTES: PersistedOperation = PersistedOperation {
    name: "accountAttributes",
    kind: Query,
    sha256: "be4ce359daee01463ddb8e77536220e108e3d28105e12199f244d7a5954e9d14",
};
pub const OP_PROFILE_ATTRIBUTES: PersistedOperation = PersistedOperation {
    name: "profileAttributes",
    kind: Query,
    sha256: "08ffb4730af3746e04a8301396f20875dbbce10c75243803091a9274eacc8ac0",
};
pub const OP_USER_TOP_CONTENT: PersistedOperation = PersistedOperation {
    name: "userTopContent",
    kind: Query,
    sha256: "61b7353d3625780022dbc63d459eb64cd609e7e5e2a820f9160d65030efe2e15",
};

pub const OP_WHATS_NEW: PersistedOperation = PersistedOperation {
    name: "queryWhatsNewFeed",
    kind: Query,
    sha256: "d889c8c936ab192af8ced595427f5ba2acdf63478fdc0a181c8d477f8322630e",
};
pub const OP_WHATS_NEW_DOT: PersistedOperation = PersistedOperation {
    name: "whatsNewFeedNewItems",
    kind: Query,
    sha256: "d889c8c936ab192af8ced595427f5ba2acdf63478fdc0a181c8d477f8322630e",
};
pub const OP_WHATS_NEW_SEEN: PersistedOperation = PersistedOperation {
    name: "SetItemsStateInWhatsNewFeed",
    kind: Mutation,
    sha256: "d889c8c936ab192af8ced595427f5ba2acdf63478fdc0a181c8d477f8322630e",
};

pub const OP_SHOW_METADATA_V2: PersistedOperation = PersistedOperation {
    name: "queryShowMetadataV2",
    kind: Query,
    sha256: "7bf63b90dd8f0390e0973bf9ad40ee340732153ee45d942d251183aaa35d4714",
};
pub const OP_PODCAST_EPISODES: PersistedOperation = PersistedOperation {
    name: "queryPodcastEpisodes",
    kind: Query,
    sha256: "3539d746cf882f3909660de40b4ef472b3f5893a0761d617c282541de5d412c5",
};
pub const OP_BOOK_CHAPTERS: PersistedOperation = PersistedOperation {
    name: "queryBookChapters",
    kind: Query,
    sha256: "8f342d1c624755901657fa65cbb80dd3bacbcca2f6d802f570ae3269d59a403e",
};
pub const OP_GET_EPISODE_OR_CHAPTER: PersistedOperation = PersistedOperation {
    name: "getEpisodeOrChapter",
    kind: Query,
    sha256: "ba44ed60ac53e1dee63e6a9afd961ed14ecfd222fe5a1c0d8864172be1508266",
};

pub const OP_TRACK_CREDITS: PersistedOperation = PersistedOperation {
    name: "queryTrackCreditsGroupedModal",
    kind: Query,
    sha256: "c5ac6204bd7548b8c191923166af82bd119ae3ac6d775354d56ed0dbe54bba3d",
};

pub const OP_FETCH_EXTRACTED_COLORS: PersistedOperation = PersistedOperation {
    name: "fetchExtractedColors",
    kind: Query,
    sha256: "36e90fcaea00d47c695fce31874efeb2519b97d4cd0ee1abfb4f8dc9348596ea",
};
pub const OP_DYNAMIC_COLORS_BY_URIS: PersistedOperation = PersistedOperation {
    name: "getDynamicColorsByUris",
    kind: Query,
    sha256: "f0f112945d6d745bd8ff790317bbf8d310036da75df33130490e9d6dc96c59d9",
};
pub const OP_EXTRACTED_COLOR_TRACK: PersistedOperation = PersistedOperation {
    name: "fetchExtractedColorForTrackEntity",
    kind: Query,
    sha256: "b2d6d99fb6237952dfa6638385f9c6085f1b1fb9d0468753ca6ad98ff45adc6f",
};
pub const OP_EXTRACTED_COLOR_ALBUM: PersistedOperation = PersistedOperation {
    name: "fetchExtractedColorForAlbumEntity",
    kind: Query,
    sha256: "b2d6d99fb6237952dfa6638385f9c6085f1b1fb9d0468753ca6ad98ff45adc6f",
};
pub const OP_EXTRACTED_COLOR_ARTIST: PersistedOperation = PersistedOperation {
    name: "fetchExtractedColorForArtistEntity",
    kind: Query,
    sha256: "b2d6d99fb6237952dfa6638385f9c6085f1b1fb9d0468753ca6ad98ff45adc6f",
};
pub const OP_EXTRACTED_COLOR_PLAYLIST: PersistedOperation = PersistedOperation {
    name: "fetchExtractedColorForPlaylistEntity",
    kind: Query,
    sha256: "b2d6d99fb6237952dfa6638385f9c6085f1b1fb9d0468753ca6ad98ff45adc6f",
};
pub const OP_EXTRACTED_COLOR_PODCAST: PersistedOperation = PersistedOperation {
    name: "fetchExtractedColorForPodcastEntity",
    kind: Query,
    sha256: "b2d6d99fb6237952dfa6638385f9c6085f1b1fb9d0468753ca6ad98ff45adc6f",
};
pub const OP_EXTRACTED_COLOR_EPISODE: PersistedOperation = PersistedOperation {
    name: "fetchExtractedColorForEpisodeEntity",
    kind: Query,
    sha256: "b2d6d99fb6237952dfa6638385f9c6085f1b1fb9d0468753ca6ad98ff45adc6f",
};

pub const OP_ARE_ENTITIES_IN_LIBRARY: PersistedOperation = PersistedOperation {
    name: "areEntitiesInLibrary",
    kind: Query,
    sha256: "134337999233cc6fdd6b1e6dbf94841409f04a946c5c7b744b09ba0dfe5a85ed",
};
pub const OP_ADD_TO_LIBRARY: PersistedOperation = PersistedOperation {
    name: "addToLibrary",
    kind: Mutation,
    sha256: "896ebcb47815681340860d121cb5d494e157e2a78d3950385cd54e0393c67148",
};
pub const OP_REMOVE_FROM_LIBRARY: PersistedOperation = PersistedOperation {
    name: "removeFromLibrary",
    kind: Mutation,
    sha256: "896ebcb47815681340860d121cb5d494e157e2a78d3950385cd54e0393c67148",
};
pub const OP_PIN_LIBRARY_ITEM: PersistedOperation = PersistedOperation {
    name: "pinLibraryItem",
    kind: Mutation,
    sha256: "896ebcb47815681340860d121cb5d494e157e2a78d3950385cd54e0393c67148",
};
pub const OP_UNPIN_LIBRARY_ITEM: PersistedOperation = PersistedOperation {
    name: "unpinLibraryItem",
    kind: Mutation,
    sha256: "896ebcb47815681340860d121cb5d494e157e2a78d3950385cd54e0393c67148",
};

pub const OP_IS_FOLLOWING_USERS: PersistedOperation = PersistedOperation {
    name: "isFollowingUsers",
    kind: Query,
    sha256: "c00e0cb6c7766e7230fc256cf4fe07aec63b53d1160a323940fce7b664e95596",
};
pub const OP_FOLLOW_USERS: PersistedOperation = PersistedOperation {
    name: "followUsers",
    kind: Mutation,
    sha256: "c00e0cb6c7766e7230fc256cf4fe07aec63b53d1160a323940fce7b664e95596",
};
pub const OP_UNFOLLOW_USERS: PersistedOperation = PersistedOperation {
    name: "unfollowUsers",
    kind: Mutation,
    sha256: "c00e0cb6c7766e7230fc256cf4fe07aec63b53d1160a323940fce7b664e95596",
};

pub const OP_ADD_TO_PLAYLIST: PersistedOperation = PersistedOperation {
    name: "addToPlaylist",
    kind: Mutation,
    sha256: "b907ad6b088d5bf7680fa81198996d58398c2d55dfcdf59fcc959e0be98a418a",
};
pub const OP_REMOVE_FROM_PLAYLIST: PersistedOperation = PersistedOperation {
    name: "removeFromPlaylist",
    kind: Mutation,
    sha256: "b907ad6b088d5bf7680fa81198996d58398c2d55dfcdf59fcc959e0be98a418a",
};
pub const OP_MOVE_ITEMS_IN_PLAYLIST: PersistedOperation = PersistedOperation {
    name: "moveItemsInPlaylist",
    kind: Mutation,
    sha256: "b907ad6b088d5bf7680fa81198996d58398c2d55dfcdf59fcc959e0be98a418a",
};

pub const OP_ALBUM_PRERELEASE: PersistedOperation = PersistedOperation {
    name: "albumPreRelease",
    kind: Query,
    sha256: "e1a5537a42c3b8a687f10ae865c3b6776d6d797f8c0c272b2d40dc159a8e1a94",
};
pub const OP_ALBUM_PRERELEASE_TRACKS: PersistedOperation = PersistedOperation {
    name: "albumPreReleaseTracks",
    kind: Query,
    sha256: "dfbdcf2688995adc2c2196fcdd7802b2a5137a2549b361aa7fb23cd6493f4672",
};
