//! The catalogue the app works on — built from the signed-in Qobuz account.
//!
//! The first build of this invented a synthetic catalogue. The person was clear
//! that it must work only with a Qobuz account and that every screen must be
//! based on the account's own played and saved music, so no invented data is
//! left: `Catalog::from_qobuz` turns the account's library
//! (`favorite/getUserFavorites` for tracks, albums and artists, plus
//! `playlist/getUserPlaylists` and the expanded playlist tracks) into the same
//! track / album / artist / playlist tables the taste engine and the search
//! index work on. `Catalog::empty` is the state before that library has loaded.
//!
//! The field names keep the shape of the original's `TrackDto`, `AlbumDto` and
//! `played_track` columns: genre plus parent genre, label, release year,
//! duration, a popularity figure. `qobuz_id` is the real Qobuz id, so a row can
//! be favourited or streamed for real; `cover` is the CDN URL the app draws.

use std::collections::HashMap;

use crate::qobuz::{QobuzLibrary, RemoteAlbum, RemoteTrack};

// The catalogue model itself is shared with the phone through the engine crate.
// Re-exported here so the rest of the app names `catalog::Track` and so on, and
// so the Qobuz conversion below keeps its home.
pub use resonance_taste::model::{Album, Artist, Catalogue, Track};

#[derive(Clone, Debug)]
pub struct Playlist {
    pub id: usize,
    pub qobuz_id: String,
    pub title: String,
    pub description: String,
    pub tag: String,
    pub track_ids: Vec<usize>,
    pub cover: Option<String>,
}

pub struct Catalog {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub playlists: Vec<Playlist>,
    pub genres: Vec<String>,
}

impl Catalogue for Catalog {
    fn tracks(&self) -> &[Track] {
        &self.tracks
    }
    fn albums(&self) -> &[Album] {
        &self.albums
    }
    fn artists(&self) -> &[Artist] {
        &self.artists
    }
    fn artist_name(&self, id: usize) -> &str {
        Catalog::artist_name(self, id)
    }
}

/// The genre a track with no genre reported is filed under, shared with the engine.
pub use resonance_taste::NO_GENRE;

impl Catalog {
    /// Nothing loaded yet — the state the window starts in, before an account
    /// has signed in and its library has been read.
    pub fn empty() -> Catalog {
        Catalog {
            tracks: Vec::new(),
            albums: Vec::new(),
            artists: Vec::new(),
            playlists: Vec::new(),
            genres: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.albums.is_empty() && self.artists.is_empty()
    }

    /// Build the catalogue from the signed-in account's library. Artists the
    /// account follows come first, then its saved albums, then its saved tracks
    /// and the tracks of its expanded playlists — each record deduplicated by
    /// Qobuz id, so the same artist or album is one row however often it occurs.
    pub fn from_qobuz(lib: &QobuzLibrary) -> Catalog {
        Self::from_qobuz_with_genres(lib, &HashMap::new())
    }

    /// Like [`Catalog::from_qobuz`], resolving each record's `genre_path[0]`
    /// against `genre_parents` (from `genre/list`) so localized genres receive
    /// their real Qobuz parent genre instead of duplicating `genre`.
    pub fn from_qobuz_with_genres(
        lib: &QobuzLibrary,
        genre_parents: &HashMap<u32, String>,
    ) -> Catalog {
        let mut artists: Vec<Artist> = Vec::new();
        let mut artist_key: HashMap<String, usize> = HashMap::new();
        let mut albums: Vec<Album> = Vec::new();
        let mut album_key: HashMap<String, usize> = HashMap::new();
        let mut tracks: Vec<Track> = Vec::new();
        let mut track_key: HashMap<String, usize> = HashMap::new();

        for a in &lib.artists {
            ensure_artist(&mut artists, &mut artist_key, &a.id, &a.name, "", a.cover.clone());
        }
        for al in &lib.albums {
            let parent = resolve_parent_genre(&al.genre, &al.genre_path, genre_parents);
            let artist_id =
                ensure_artist(&mut artists, &mut artist_key, &al.artist_id, &al.artist, &al.genre, None);
            let id = ensure_album(
                &mut albums,
                &mut album_key,
                &al.id,
                &al.title,
                artist_id,
                &al.genre,
                &parent,
                &al.label,
                al.year,
                al.hires,
                al.cover.clone(),
                al.tracks_count,
                &al.release_type,
                &al.product_type,
            );
            // the album's track count stands in for a popularity figure until
            // the app can see a play count of its own
            albums[id].plays = albums[id].plays.max(al.tracks_count);
            // `popularity` is the column the original orders albums by
            // (classes3.dex album table @0x7f965e): seed it from the same
            // catalogue-wide figure the server would send.
            albums[id].popularity = albums[id].popularity.max(al.tracks_count as f64);
        }
        for t in &lib.tracks {
            push_track(
                &mut tracks, &mut track_key, &mut artists, &mut artist_key, &mut albums, &mut album_key, t,
                true, genre_parents,
            );
        }
        for (_, pts) in &lib.playlist_tracks {
            for t in pts {
                push_track(
                    &mut tracks, &mut track_key, &mut artists, &mut artist_key, &mut albums, &mut album_key,
                    t, true, genre_parents,
                );
            }
        }

        let mut playlists: Vec<Playlist> = Vec::new();
        for p in &lib.playlists {
            // The original drops a playlist the account holds with no tracks
            // from the set it hands to the suggestion engine: `Lllc;->g`
            // (classes3.dex @012e–013c) reads `PlaylistDomain.b:Ljava/lang/Integer;`
            // — the `tracksCount` field, named in `PlaylistDomain;->toString`
            // (classes3.dex) — and keeps the playlist only when that count is
            // non-zero (`iget-object v6, v6, PlaylistDomain;->b:…;` then
            // `if-nez v6, :013d`). A playlist with nothing in it is not carried
            // into the library here either: it has nothing to play, search or
            // recommend.
            if p.tracks_count == 0 {
                continue;
            }
            let ids: Vec<usize> = lib
                .playlist_tracks
                .iter()
                .find(|(pid, _)| pid == &p.id)
                .map(|(_, pts)| {
                    pts.iter().filter_map(|t| track_key.get(&track_key_of(t)).copied()).collect()
                })
                .unwrap_or_default();
            playlists.push(Playlist {
                id: playlists.len(),
                qobuz_id: p.id.clone(),
                title: p.title.clone(),
                description: if p.owner.is_empty() {
                    "a playlist on your Qobuz account".to_string()
                } else {
                    format!("a Qobuz playlist by {}", p.owner)
                },
                tag: "Qobuz".to_string(),
                track_ids: ids,
                cover: p.cover.clone(),
            });
        }

        let genres = genres_of(&tracks);

        Catalog { tracks, albums, artists, playlists, genres }
    }

    /// Merge candidate tracks that came from an *upstream* Qobuz source
    /// (`album/suggest` and the album's own `album/get`) rather than the
    /// account's library.
    pub fn add_upstream_tracks(&mut self, tracks: &[RemoteTrack]) -> usize {
        self.add_upstream_tracks_with_genres(tracks, &HashMap::new())
    }

    /// Merge candidate tracks using `genre_parents` (from `genre/list`) for
    /// real localized parent genres.
    pub fn add_upstream_tracks_with_genres(
        &mut self,
        tracks: &[RemoteTrack],
        genre_parents: &HashMap<u32, String>,
    ) -> usize {
        let mut track_key: HashMap<String, usize> =
            self.tracks.iter().map(|t| (track_key_of_row(t), t.id)).collect();
        let mut artist_key: HashMap<String, usize> = self
            .artists
            .iter()
            .map(|a| (artist_key_of(&a.qobuz_id, &a.name), a.id))
            .collect();
        let mut album_key: HashMap<String, usize> = self
            .albums
            .iter()
            .map(|a| (album_key_of(&a.qobuz_id, &a.title, a.artist_id), a.id))
            .collect();

        let before = self.tracks.len();
        for t in tracks {
            push_track(
                &mut self.tracks,
                &mut track_key,
                &mut self.artists,
                &mut artist_key,
                &mut self.albums,
                &mut album_key,
                t,
                false,
                genre_parents,
            );
        }
        let added = self.tracks.len() - before;
        if added > 0 {
            self.genres = genres_of(&self.tracks);
        }
        added
    }

    /// Merge unexpanded candidate albums (from `album/suggest`, `label/get`,
    /// `artist/get?extra=albums`, `album/getFeatured`) directly into the
    /// catalogue without requiring their tracks to be expanded first.
    ///
    /// Returns how many new album rows were added.
    pub fn add_upstream_albums_with_genres(
        &mut self,
        albums_in: &[RemoteAlbum],
        genre_parents: &HashMap<u32, String>,
    ) -> usize {
        let mut artist_key: HashMap<String, usize> = self
            .artists
            .iter()
            .map(|a| (artist_key_of(&a.qobuz_id, &a.name), a.id))
            .collect();
        let mut album_key: HashMap<String, usize> = self
            .albums
            .iter()
            .map(|a| (album_key_of(&a.qobuz_id, &a.title, a.artist_id), a.id))
            .collect();

        let before = self.albums.len();
        for al in albums_in {
            if al.id.is_empty() && al.title.trim().is_empty() {
                continue;
            }
            let genre = if al.genre.trim().is_empty() {
                NO_GENRE.to_string()
            } else {
                al.genre.clone()
            };
            let parent = resolve_parent_genre(&genre, &al.genre_path, genre_parents);
            let artist_id = ensure_artist(
                &mut self.artists,
                &mut artist_key,
                &al.artist_id,
                &al.artist,
                &genre,
                None,
            );
            let id = ensure_album(
                &mut self.albums,
                &mut album_key,
                &al.id,
                &al.title,
                artist_id,
                &genre,
                &parent,
                &al.label,
                al.year,
                al.hires,
                al.cover.clone(),
                al.tracks_count,
                &al.release_type,
                &al.product_type,
            );
            if self.albums[id].popularity <= 0.0 && al.tracks_count > 0 {
                self.albums[id].popularity = al.tracks_count as f64;
            }
        }
        self.albums.len() - before
    }

    /// Build [`resonance_taste::LibrarySignals`] from the account's library:
    /// every saved album (including unexpanded ones), every followed artist
    /// (including those with 0 loaded tracks), and playlist track membership
    /// counts.
    pub fn library_signals(&self, lib: &QobuzLibrary) -> resonance_taste::LibrarySignals {
        let album_by_qid: HashMap<&str, usize> = self
            .albums
            .iter()
            .filter(|a| !a.qobuz_id.is_empty())
            .map(|a| (a.qobuz_id.as_str(), a.id))
            .collect();
        let artist_by_qid: HashMap<&str, usize> = self
            .artists
            .iter()
            .filter(|a| !a.qobuz_id.is_empty())
            .map(|a| (a.qobuz_id.as_str(), a.id))
            .collect();

        let mut saved_album_ids = Vec::new();
        for al in &lib.albums {
            if let Some(&id) = album_by_qid.get(al.id.as_str()) {
                if !saved_album_ids.contains(&id) {
                    saved_album_ids.push(id);
                }
            }
        }
        let mut followed_artist_ids = Vec::new();
        for ar in &lib.artists {
            if let Some(&id) = artist_by_qid.get(ar.id.as_str()) {
                if !followed_artist_ids.contains(&id) {
                    followed_artist_ids.push(id);
                }
            }
        }
        let mut playlist_counts: HashMap<usize, u32> = HashMap::new();
        for p in &self.playlists {
            let mut seen_in_p = std::collections::HashSet::new();
            for &tid in &p.track_ids {
                if seen_in_p.insert(tid) {
                    *playlist_counts.entry(tid).or_insert(0) += 1;
                }
            }
        }
        let mut playlist_track_counts: Vec<(usize, u32)> = playlist_counts.into_iter().collect();
        playlist_track_counts.sort_unstable_by_key(|&(tid, _)| tid);

        resonance_taste::LibrarySignals {
            saved_album_ids,
            followed_artist_ids,
            playlist_track_counts,
        }
    }

    /// How many rows in the catalogue came from an upstream Qobuz source rather
    /// than the account's library.
    pub fn upstream_count(&self) -> usize {
        self.tracks.iter().filter(|t| !t.in_library).count()
    }

    /// How many releases may be offered on the album shelf
    /// (see `Album::is_released_album`).
    pub fn released_albums(&self) -> usize {
        self.albums.iter().filter(|a| a.is_released_album()).count()
    }

    /// How many releases may be offered on the album shelf *given whether EPs
    /// are wanted there* — the count the album shelf's own line reports, so it
    /// matches what the shelf will actually offer (see
    /// `Album::offers_on_album_shelf`).
    pub fn offerable_albums(&self, include_eps: bool) -> usize {
        self.albums
            .iter()
            .filter(|a| a.offers_on_album_shelf(include_eps))
            .count()
    }

    /// How many *EPs* the catalogue holds — counted off Qobuz's own
    /// `release_type`, so a screen can say how many extra releases the EP
    /// setting would add to the shelf.
    pub fn ep_releases(&self) -> usize {
        self.albums.iter().filter(|a| a.is_ep()).count()
    }

    /// Releases Qobuz has not described at all — no kind and no size — so no
    /// screen can say whether they are albums or singles. They are held back
    /// from the album shelf rather than guessed at, and counted here so a screen
    /// can say so out loud instead of staying silent about it.
    pub fn undescribed_releases(&self) -> usize {
        self.albums
            .iter()
            .filter(|a| {
                a.release_type.trim().is_empty()
                    && a.product_type.trim().is_empty()
                    && a.tracks_count == 0
            })
            .count()
    }

    /// The catalogue index of a Qobuz track id, if it is in the library.
    pub fn index_of_qobuz_track(&self, qobuz_id: &str) -> Option<usize> {
        self.tracks.iter().position(|t| t.qobuz_id == qobuz_id)
    }

    pub fn artist_name(&self, id: usize) -> &str {
        self.artists.get(id).map(|a| a.name.as_str()).unwrap_or("—")
    }
    pub fn album(&self, id: usize) -> &Album {
        &self.albums[id]
    }
    pub fn album_title(&self, id: usize) -> &str {
        self.albums.get(id).map(|a| a.title.as_str()).unwrap_or("—")
    }
    pub fn fmt_duration(s: u32) -> String {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// The key an artist is deduplicated by: the Qobuz id when there is one, else
/// the name lower-cased.
fn artist_key_of(qobuz_id: &str, name: &str) -> String {
    if !qobuz_id.is_empty() {
        format!("id:{qobuz_id}")
    } else {
        format!("n:{}", name.trim().to_lowercase())
    }
}

/// The key a track is deduplicated by.
fn track_key_of(t: &RemoteTrack) -> String {
    if !t.id.is_empty() {
        format!("id:{}", t.id)
    } else {
        format!(
            "t:{}\u{1}{}\u{1}{}",
            t.title.trim().to_lowercase(),
            t.artist.trim().to_lowercase(),
            t.album_id
        )
    }
}

/// The key a catalogue row is deduplicated by, matching `track_key_of` for the
/// rows that carry a real Qobuz id (the case that matters when an upstream
/// candidate is merged into a catalogue that already holds the record).
fn track_key_of_row(t: &Track) -> String {
    if !t.qobuz_id.is_empty() {
        format!("id:{}", t.qobuz_id)
    } else {
        format!("t:{}\u{1}{}", t.title.trim().to_lowercase(), t.artist_id)
    }
}

/// The key an album is deduplicated by, shared by `ensure_album` and the
/// upstream merge so a record pulled from a Qobuz suggestion lands on the same
/// album row the library already has.
fn album_key_of(qobuz_id: &str, title: &str, artist_id: usize) -> String {
    if !qobuz_id.is_empty() {
        format!("id:{qobuz_id}")
    } else {
        format!("t:{}\u{1}{}", title.trim().to_lowercase(), artist_id)
    }
}

/// The distinct genres carried by a set of rows, in the same order
/// `Catalog::from_qobuz` builds them — the list the Discover chips offer.
fn genres_of(tracks: &[Track]) -> Vec<String> {
    let mut genres: Vec<String> = tracks
        .iter()
        .map(|t| t.genre.clone())
        .filter(|g| !g.is_empty() && g != NO_GENRE)
        .collect();
    genres.sort();
    genres.dedup();
    genres
}

fn ensure_artist(
    artists: &mut Vec<Artist>,
    key: &mut HashMap<String, usize>,
    qobuz_id: &str,
    name: &str,
    genre: &str,
    cover: Option<String>,
) -> usize {
    let k = artist_key_of(qobuz_id, name);
    if let Some(&i) = key.get(&k) {
        if artists[i].main_genre.is_empty() && !genre.is_empty() {
            artists[i].main_genre = genre.to_string();
        }
        if artists[i].cover.is_none() {
            artists[i].cover = cover;
        }
        return i;
    }
    let id = artists.len();
    artists.push(Artist {
        id,
        qobuz_id: qobuz_id.to_string(),
        name: if name.trim().is_empty() { "Unknown artist".to_string() } else { name.to_string() },
        main_genre: genre.to_string(),
        plays: 0,
        cover,
    });
    key.insert(k, id);
    id
}

/// Resolve a genre's localized parent genre from Qobuz's `genre.path`
/// (`[root_id, ..., leaf_id]`) and the `genre/list` root map. Falls back to
/// `genre` when no root id matches.
pub fn resolve_parent_genre(
    genre: &str,
    genre_path: &[u32],
    genre_parents: &HashMap<u32, String>,
) -> String {
    if let Some(root_id) = genre_path.first() {
        if let Some(parent) = genre_parents.get(root_id) {
            if !parent.trim().is_empty() {
                return parent.clone();
            }
        }
    }
    genre.to_string()
}

#[allow(clippy::too_many_arguments)]
fn ensure_album(
    albums: &mut Vec<Album>,
    key: &mut HashMap<String, usize>,
    qobuz_id: &str,
    title: &str,
    artist_id: usize,
    genre: &str,
    parent_genre: &str,
    label: &str,
    year: u16,
    hires: bool,
    cover: Option<String>,
    tracks_count: u32,
    release_type: &str,
    product_type: &str,
) -> usize {
    let k = album_key_of(qobuz_id, title, artist_id);
    if let Some(&i) = key.get(&k) {
        // A row first built from a track may have arrived without the
        // release's own metadata; fill it in when a richer record follows.
        if albums[i].tracks_count == 0 && tracks_count > 0 {
            albums[i].tracks_count = tracks_count;
        }
        if albums[i].release_type.is_empty() && !release_type.trim().is_empty() {
            albums[i].release_type = release_type.trim().to_string();
        }
        if albums[i].product_type.is_empty() && !product_type.trim().is_empty() {
            albums[i].product_type = product_type.trim().to_string();
        }
        if (albums[i].parent_genre.is_empty() || albums[i].parent_genre == albums[i].genre)
            && !parent_genre.trim().is_empty()
            && parent_genre != albums[i].genre
        {
            albums[i].parent_genre = parent_genre.to_string();
        }
        if albums[i].label.is_empty() && !label.trim().is_empty() {
            albums[i].label = label.to_string();
        }
        if albums[i].year == 0 && year > 0 {
            albums[i].year = year;
        }
        if albums[i].cover.is_none() && cover.is_some() {
            albums[i].cover = cover;
        }
        return i;
    }
    let id = albums.len();
    albums.push(Album {
        id,
        qobuz_id: qobuz_id.to_string(),
        title: if title.trim().is_empty() { "Single".to_string() } else { title.to_string() },
        artist_id,
        genre: genre.to_string(),
        parent_genre: if parent_genre.trim().is_empty() {
            genre.to_string()
        } else {
            parent_genre.to_string()
        },
        label: label.to_string(),
        year,
        hires,
        track_ids: Vec::new(),
        plays: 0,
        popularity: 0.0,
        cover,
        tracks_count,
        release_type: release_type.trim().to_string(),
        product_type: product_type.trim().to_string(),
    });
    key.insert(k, id);
    id
}

#[allow(clippy::too_many_arguments)]
fn push_track(
    tracks: &mut Vec<Track>,
    track_key: &mut HashMap<String, usize>,
    artists: &mut Vec<Artist>,
    artist_key: &mut HashMap<String, usize>,
    albums: &mut Vec<Album>,
    album_key: &mut HashMap<String, usize>,
    t: &RemoteTrack,
    in_library: bool,
    genre_parents: &HashMap<u32, String>,
) -> usize {
    let k = track_key_of(t);
    if let Some(&i) = track_key.get(&k) {
        return i;
    }
    let genre = if t.genre.trim().is_empty() { NO_GENRE.to_string() } else { t.genre.clone() };
    let parent_genre = resolve_parent_genre(&genre, &t.genre_path, genre_parents);
    let artist_id =
        ensure_artist(artists, artist_key, &t.artist_id, &t.artist, &genre, t.cover.clone());
    let album_id = ensure_album(
        albums,
        album_key,
        &t.album_id,
        &t.album,
        artist_id,
        &genre,
        &parent_genre,
        &t.label,
        t.year,
        t.hires,
        t.cover.clone(),
        t.album_tracks_count,
        &t.album_release_type,
        &t.album_product_type,
    );
    let id = tracks.len();
    if albums[album_id].cover.is_none() {
        albums[album_id].cover = t.cover.clone();
    }
    if t.hires {
        albums[album_id].hires = true;
    }
    albums[album_id].track_ids.push(id);
    tracks.push(Track {
        id,
        qobuz_id: t.id.clone(),
        title: t.title.clone(),
        artist_id,
        album_id,
        genre,
        parent_genre,
        label: t.label.clone(),
        year: t.year,
        duration_s: t.duration_s,
        hires: t.hires,
        plays: 0,
        cover: t.cover.clone(),
        in_library,
    });
    track_key.insert(k, id);
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qobuz::{RemoteAlbum, RemoteArtist, RemotePlaylist};
    use crate::search::SearchIndex;

    fn track(id: &str, title: &str, artist_id: &str, artist: &str, album_id: &str, album: &str) -> RemoteTrack {
        RemoteTrack {
            id: id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            artist_id: artist_id.to_string(),
            album: album.to_string(),
            album_id: album_id.to_string(),
            genre: "Neo-Soul".to_string(),
            label: "Northline".to_string(),
            year: 1998,
            duration_s: 301,
            hires: false,
            streamable: true,
            cover: Some(format!("https://cdn/{album_id}.jpg")),
            album_tracks_count: 0,
            album_release_type: String::new(),
            album_product_type: String::new(),
            ..Default::default()
        }
    }

    #[test]
    fn an_empty_catalogue_has_nothing_in_it() {
        let c = Catalog::empty();
        assert!(c.is_empty());
        assert_eq!(c.artist_name(0), "—");
    }

    /// Measured on this account's own saved albums (2026-11-10): Qobuz's
    /// `favorite/getUserFavorites?type=albums` reply carries `tracks_count` for
    /// every release but **no** `release_type` at all — 150 of 150 empty. So the
    /// rule that decides "is this a single?" has to work with an empty type: it
    /// falls back to the count, and only an exact 1 makes a single. Counting the
    /// tracks this app holds instead is what made a twelve-track record of which
    /// one track is saved look like a single.
    #[test]
    fn a_saved_album_without_a_release_type_is_not_a_single() {
        let mut lib = QobuzLibrary::default();
        lib.albums.push(RemoteAlbum {
            id: "alb1".into(),
            title: "Under Tangled Silence".into(),
            artist: "Djrum".into(),
            artist_id: "9".into(),
            genre: "Electronic".into(),
            label: "Houndstooth".into(),
            year: 2025,
            tracks_count: 11,
            hires: false,
            release_date: "2025-05-02".into(),
            cover: None,
            release_type: String::new(),
            product_type: String::new(),
            ..Default::default()
        });
        // exactly one of its eleven tracks is saved here
        lib.tracks.push(track("t1", "Untitled 1", "9", "Djrum", "alb1", "Under Tangled Silence"));

        let cat = Catalog::from_qobuz(&lib);
        let a = &cat.albums[0];
        assert_eq!(a.track_ids.len(), 1, "one track of it is loaded");
        assert!(!a.is_single_or_ep(), "an empty release_type must not make it a single");
        assert!(a.is_released_album(), "…and it may be offered as an album");
        assert_eq!(a.kind_label(), "album");
        assert_eq!(a.size(), 11, "it reports the release's own size");

        // A real one-track release with no type is still a single.
        lib.albums[0].tracks_count = 1;
        let cat = Catalog::from_qobuz(&lib);
        assert!(cat.albums[0].is_single_or_ep());
        assert!(!cat.albums[0].is_released_album());
        assert_eq!(cat.albums[0].kind_label(), "single");
    }

    /// The library maps one-to-one: two tracks of the same album and artist
    /// share one album row and one artist row, and the covers and Qobuz ids
    /// survive so a row can be streamed or favourited for real.
    #[test]
    fn a_qobuz_library_becomes_the_catalogue() {
        let mut lib = QobuzLibrary::default();
        lib.artists.push(RemoteArtist {
            id: "55123".into(),
            name: "Ada Larkin".into(),
            albums_count: 2,
            cover: None,
        });
        lib.albums.push(RemoteAlbum {
            id: "alb777".into(),
            title: "Slow Light".into(),
            artist: "Ada Larkin".into(),
            artist_id: "55123".into(),
            genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 1998,
            tracks_count: 9,
            hires: false,
            release_date: "1998-04-11".into(),
            cover: Some("https://cdn/alb777.jpg".into()),
            release_type: "album".into(),
            product_type: "album".into(),
            ..Default::default()
        });
        lib.tracks.push(track("900001", "Orange Sky", "55123", "Ada Larkin", "alb777", "Slow Light"));
        lib.tracks.push(track("900002", "Slow Light", "55123", "Ada Larkin", "alb777", "Slow Light"));
        lib.playlists.push(RemotePlaylist {
            id: "42".into(),
            title: "Late Night".into(),
            tracks_count: 1,
            owner: "ada".into(),
            cover: None,
        });
        lib.playlist_tracks
            .push(("42".into(), vec![track("900002", "Slow Light", "55123", "Ada Larkin", "alb777", "Slow Light")]));

        let cat = Catalog::from_qobuz(&lib);
        assert_eq!(cat.tracks.len(), 2, "both saved tracks are in the catalogue");
        assert_eq!(cat.albums.len(), 1, "one album for the two tracks");
        assert_eq!(cat.artists.len(), 1, "one artist, deduplicated by Qobuz id");
        assert_eq!(cat.albums[0].track_ids, vec![0, 1]);
        assert_eq!(cat.tracks[0].qobuz_id, "900001");
        assert_eq!(cat.tracks[0].year, 1998);
        assert_eq!(cat.tracks[0].cover.as_deref(), Some("https://cdn/alb777.jpg"));
        assert_eq!(cat.index_of_qobuz_track("900002"), Some(1));
        // the playlist's tracks are already in the catalogue, so it points at them
        assert_eq!(cat.playlists[0].track_ids, vec![1]);
        assert_eq!(cat.playlists[0].qobuz_id, "42");
        assert_eq!(cat.genres, vec!["Neo-Soul".to_string()]);
    }

    /// The original drops a playlist with no tracks from the set it feeds the
    /// suggestion engine (`Lllc;->g`, classes3.dex @012e–013c, reads
    /// `PlaylistDomain.tracksCount` and keeps the entry only when it is not 0).
    #[test]
    fn a_playlist_with_no_tracks_is_not_carried_over() {
        let mut lib = QobuzLibrary::default();
        lib.tracks.push(track("1", "Kept", "55123", "Ada Larkin", "alb777", "Slow Light"));
        lib.playlists.push(RemotePlaylist {
            id: "empty".into(),
            title: "Nothing Here".into(),
            tracks_count: 0,
            owner: "ada".into(),
            cover: None,
        });
        lib.playlists.push(RemotePlaylist {
            id: "42".into(),
            title: "Late Night".into(),
            tracks_count: 1,
            owner: "ada".into(),
            cover: None,
        });
        lib.playlist_tracks
            .push(("42".into(), vec![track("1", "Kept", "55123", "Ada Larkin", "alb777", "Slow Light")]));

        let cat = Catalog::from_qobuz(&lib);
        assert_eq!(cat.playlists.len(), 1, "the zero-track playlist is dropped");
        assert_eq!(cat.playlists[0].qobuz_id, "42");
        assert_eq!(cat.playlists[0].track_ids, vec![0]);
    }

    /// A record the API returned without a genre still gets a taste dimension.
    #[test]
    fn a_track_with_no_genre_is_filed_under_a_placeholder() {
        let mut lib = QobuzLibrary::default();
        let mut t = track("1", "Untitled", "", "Anon", "", "");
        t.genre = String::new();
        t.label = String::new();
        t.year = 0;
        lib.tracks.push(t);
        let cat = Catalog::from_qobuz(&lib);
        assert_eq!(cat.tracks[0].genre, NO_GENRE);
        assert_eq!(cat.artists[0].name, "Anon");
        assert_eq!(cat.albums[0].title, "Single");
        assert!(cat.genres.is_empty(), "the placeholder is not offered as a genre");
    }

    /// An upstream candidate (`album/suggest`) joins the catalogue as a row the
    /// account does not hold: it keeps its Qobuz id and cover, is marked
    /// `in_library = false`, and a suggestion that is really a record already in
    /// the library is not added a second time.
    #[test]
    fn an_upstream_suggestion_joins_the_catalogue_once() {
        let mut lib = QobuzLibrary::default();
        lib.tracks
            .push(track("900001", "Orange Sky", "55123", "Ada Larkin", "alb777", "Slow Light"));
        let mut cat = Catalog::from_qobuz(&lib);
        assert!(cat.tracks[0].in_library, "a saved track is a library row");
        assert_eq!(cat.upstream_count(), 0);

        let upstream = vec![
            track("900099", "New Season", "77000", "Ivo Renn", "alb999", "Far Field"),
            // the same record the library already holds: not added again
            track("900001", "Orange Sky", "55123", "Ada Larkin", "alb777", "Slow Light"),
        ];
        assert_eq!(cat.add_upstream_tracks(&upstream), 1, "only the new record is added");
        assert_eq!(cat.tracks.len(), 2);
        assert!(!cat.tracks[1].in_library, "the upstream row is not a library row");
        assert_eq!(cat.tracks[1].qobuz_id, "900099");
        assert_eq!(cat.tracks[1].cover.as_deref(), Some("https://cdn/alb999.jpg"));
        assert_eq!(cat.upstream_count(), 1);
        // a second pass adds nothing
        assert_eq!(cat.add_upstream_tracks(&upstream), 0);
    }

    /// The report that started this: a shelf of "albums" that each held one
    /// track. Qobuz's album object carries the release's own `tracks_count`,
    /// and that — not the number of its tracks this app loaded — is the size
    /// of the record. A saved album with one track expanded here is a
    /// nine-track album, not a single.
    #[test]
    fn a_release_reports_its_own_size_not_the_tracks_loaded() {
        let mut lib = QobuzLibrary::default();
        lib.albums.push(RemoteAlbum {
            id: "alb777".into(),
            title: "Slow Light".into(),
            artist: "Ada Larkin".into(),
            artist_id: "55123".into(),
            genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 1998,
            tracks_count: 9,
            hires: false,
            release_date: "1998-04-11".into(),
            cover: None,
            release_type: "album".into(),
            product_type: "album".into(),
            ..Default::default()
        });
        // only one of the nine tracks is in the account's saved tracks
        lib.tracks.push(track("900001", "Orange Sky", "55123", "Ada Larkin", "alb777", "Slow Light"));

        let cat = Catalog::from_qobuz(&lib);
        let al = &cat.albums[0];
        assert_eq!(al.track_ids.len(), 1, "one track is loaded here");
        assert_eq!(al.size(), 9, "but the release itself holds nine");
        assert!(!al.is_single_or_ep(), "an album is not a single because one track is loaded");
        assert!(al.is_released_album());
        assert_eq!(al.kind_label(), "album");
    }

    /// Qobuz calls a single a "release" too, and that is what put one-track
    /// entries on the album shelf. `release_type` and a track count of 1 are
    /// what tell them apart.
    #[test]
    fn a_one_track_release_is_a_single() {
        let mut lib = QobuzLibrary::default();
        lib.albums.push(RemoteAlbum {
            id: "alb1".into(),
            title: "Blue Hour".into(),
            artist: "Ada Larkin".into(),
            artist_id: "55123".into(),
            genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 2024,
            tracks_count: 1,
            hires: false,
            release_date: "2024-02-02".into(),
            cover: None,
            release_type: "single".into(),
            product_type: "single".into(),
            ..Default::default()
        });
        lib.tracks.push(track("900010", "Blue Hour", "55123", "Ada Larkin", "alb1", "Blue Hour"));

        let cat = Catalog::from_qobuz(&lib);
        let al = &cat.albums[0];
        assert_eq!(al.size(), 1);
        assert!(al.is_single_or_ep());
        assert!(!al.is_released_album(), "a single is never offered as an album");
        assert_eq!(al.kind_label(), "single");
    }

    /// A single can carry more than one file (an edit and a remix), so the
    /// type wins over the count; the original's own buckets put EPs with singles
    /// (`release_type_ep_single`), so an EP is not offered as an album either;
    /// and a release Qobuz has not described at all is never *guessed* to be an
    /// album — that guess is what put one-track "albums" on the shelf.
    #[test]
    fn release_kind_follows_qobuz_type_before_the_count() {
        let mut single = Album {
            id: 0,
            qobuz_id: "a".into(),
            title: "Blue Hour".into(),
            artist_id: 0,
            genre: "Neo-Soul".into(),
            parent_genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 2024,
            hires: false,
            track_ids: vec![0, 1],
            plays: 0,
            popularity: 0.0,
            cover: None,
            tracks_count: 2,
            release_type: "single".into(),
            product_type: String::new(),
        };
        assert!(single.is_single_or_ep(), "a two-file single is still a single");
        assert!(!single.is_released_album());

        // Qobuz's own product kind says single even where its finer
        // `release_type` says album — measured live: a five-track release with
        // `release_type = "album", product_type = "single"`.
        single.release_type = "album".into();
        single.product_type = "single".into();
        single.tracks_count = 5;
        assert!(single.is_single_or_ep(), "product_type=single is Qobuz's own word for it");
        assert!(!single.is_released_album());

        // An EP is filed with the singles by the original's own resources.
        single.product_type = "album".into();
        single.release_type = "epmini".into();
        assert!(single.is_single_or_ep(), "a five-track epmini is an EP");
        assert!(!single.is_released_album());
        assert_eq!(single.kind_label(), "EP");

        // Nothing described the release at all: no kind, no size. Held back
        // rather than guessed at.
        single.release_type.clear();
        single.product_type.clear();
        single.tracks_count = 0;
        assert!(!single.is_single_or_ep(), "no metadata is not evidence of a single");
        assert!(!single.is_released_album(), "and it is not evidence of an album either");
        assert!(single.known_size().is_none(), "…so it has no size to report");
    }

    /// The person's own words: "albums that only have *a single track* should be
    /// included". A genuine album that carries one track is an album, because
    /// Qobuz says so — the number of tracks loaded here or on the release itself
    /// is not what decides it.
    #[test]
    fn a_one_track_album_qobuz_calls_an_album_is_offered() {
        let al = Album {
            id: 0,
            qobuz_id: "a".into(),
            title: "One Long Piece".into(),
            artist_id: 0,
            genre: "Modern Classical".into(),
            parent_genre: "Modern Classical".into(),
            label: "Northline".into(),
            year: 2023,
            hires: false,
            track_ids: vec![0],
            plays: 0,
            popularity: 0.0,
            cover: None,
            tracks_count: 1,
            release_type: "album".into(),
            product_type: "album".into(),
        };
        assert!(!al.is_single_or_ep());
        assert!(al.is_released_album(), "a one-track album is still an album");
        assert_eq!(al.known_size(), Some(1));
        assert_eq!(al.kind_label(), "album");
    }

    /// The search screen's list is built once per change of input, not once per
    /// frame. The window is redrawn at the display's own rate — the person
    /// measured "the list being rebuilt 200 times a second" — so this is the
    /// difference between one search pass and two hundred for a query nobody
    /// touched. Same code the screen runs (`app::SearchCache::refreshed`).
    #[test]
    fn the_result_list_is_built_once_however_many_frames_are_drawn() {
        let mut lib = QobuzLibrary::default();
        lib.albums.push(RemoteAlbum {
            id: "alb777".into(),
            title: "Slow Light".into(),
            artist: "Ada Larkin".into(),
            artist_id: "55123".into(),
            genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 1998,
            tracks_count: 9,
            hires: false,
            release_date: "1998-04-11".into(),
            cover: None,
            release_type: "album".into(),
            product_type: "album".into(),
            ..Default::default()
        });
        for (id, title) in [("900001", "Orange Sky"), ("900002", "Slow Light"), ("900003", "Neon Harbour")] {
            lib.tracks.push(track(id, title, "55123", "Ada Larkin", "alb777", "Slow Light"));
        }
        let cat = Catalog::from_qobuz(&lib);
        let index = SearchIndex::build(&cat);

        // 120 frames of the search screen, with nothing touched.
        let mut cache: Option<crate::app::SearchCache> = None;
        for _ in 0..120 {
            cache = crate::app::SearchCache::refreshed(
                cache,
                &index,
                &cat,
                "neon",
                crate::search::Sort::Relevance,
                None,
                None,
                1,
            );
        }
        let cache = cache.expect("a list was built");
        assert_eq!(cache.rebuilds, 1, "a query nobody touched is searched once, not once a frame");
        assert!(
            cache
                .hits
                .iter()
                .any(|h| h.kind == crate::search::Kind::Track && cat.tracks[h.id].title == "Neon Harbour"),
            "and the track is still found"
        );

        // A changed query is one more rebuild; a redraw after it is not. The
        // query changes once, at frame 60, and stays changed.
        let mut cache = Some(cache);
        for frame in 0..120 {
            let query = if frame < 60 { "neon" } else { "harbur" };
            cache = crate::app::SearchCache::refreshed(
                cache,
                &index,
                &cat,
                query,
                crate::search::Sort::Relevance,
                None,
                None,
                1,
            );
        }
        let cache = cache.expect("a list was built");
        assert_eq!(cache.rebuilds, 2, "one rebuild per change, not one per frame");
        assert!(
            cache
                .hits
                .iter()
                .any(|h| h.kind == crate::search::Kind::Track && cat.tracks[h.id].title == "Neon Harbour"),
            "'harbur' still matches 'Neon Harbour' through a typo"
        );

        // A rebuilt index is a real change: the cached list is not served.
        let mut cache = Some(cache);
        cache = crate::app::SearchCache::refreshed(
            cache,
            &index,
            &cat,
            "harbur",
            crate::search::Sort::Relevance,
            None,
            None,
            2,
        );
        assert_eq!(cache.expect("a list was built").rebuilds, 3);
    }
}
