//! Builders for the engine's unit tests.
//!
//! The engine tests used to build a `QobuzLibrary` and run `Catalog::from_qobuz`
//! over it. The crate cannot depend on the Qobuz types (that conversion lives in
//! the app), so this module carries the same builder shape and ports the same
//! dedup rules: artists by Qobuz id else name, albums by Qobuz id else
//! title+artist, tracks by Qobuz id else title+artist+album, plays and
//! popularity seeded from the release's `tracks_count`.

use std::collections::HashMap;

use crate::engine::NO_GENRE;
use crate::model::{Album, Artist, Catalog, Track};

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct TRt {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: String,
    pub album: String,
    pub album_id: String,
    pub genre: String,
    pub label: String,
    pub year: u16,
    pub duration_s: u32,
    pub hires: bool,
    pub streamable: bool,
    pub cover: Option<String>,
    pub album_tracks_count: u32,
    pub album_release_type: String,
    pub album_product_type: String,
}

impl TRt {
    pub fn new(id: &str, title: &str, artist_id: &str, artist: &str) -> Self {
        TRt {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            artist_id: artist_id.into(),
            album: "Slow Light".into(),
            album_id: "7".into(),
            genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 1998,
            duration_s: 300,
            hires: false,
            streamable: true,
            cover: None,
            album_tracks_count: 0,
            album_release_type: String::new(),
            album_product_type: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct TAlbum {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: String,
    pub genre: String,
    pub label: String,
    pub year: u16,
    pub tracks_count: u32,
    pub hires: bool,
    pub release_date: String,
    pub cover: Option<String>,
    pub release_type: String,
    pub product_type: String,
}

impl TAlbum {
    pub fn new(
        id: &str,
        title: &str,
        artist_id: &str,
        artist: &str,
        genre: &str,
        label: &str,
        year: u16,
        tracks_count: u32,
        release_type: &str,
        product_type: &str,
    ) -> Self {
        TAlbum {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            artist_id: artist_id.into(),
            genre: genre.into(),
            label: label.into(),
            year,
            tracks_count,
            hires: false,
            release_date: String::new(),
            cover: None,
            release_type: release_type.into(),
            product_type: product_type.into(),
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct TArtist {
    pub id: String,
    pub name: String,
}

#[derive(Default, Clone, Debug)]
pub struct Lib {
    pub tracks: Vec<TRt>,
    pub albums: Vec<TAlbum>,
    pub artists: Vec<TArtist>,
}

fn artist_key_of(qobuz_id: &str, name: &str) -> String {
    if !qobuz_id.is_empty() {
        format!("id:{qobuz_id}")
    } else {
        format!("n:{}", name.trim().to_lowercase())
    }
}

fn track_key_of(t: &TRt) -> String {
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

fn track_key_of_row(t: &Track) -> String {
    if !t.qobuz_id.is_empty() {
        format!("id:{}", t.qobuz_id)
    } else {
        format!("t:{}\u{1}{}", t.title.trim().to_lowercase(), t.artist_id)
    }
}

fn album_key_of(qobuz_id: &str, title: &str, artist_id: usize) -> String {
    if !qobuz_id.is_empty() {
        format!("id:{qobuz_id}")
    } else {
        format!("t:{}\u{1}{}", title.trim().to_lowercase(), artist_id)
    }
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

#[allow(clippy::too_many_arguments)]
fn ensure_album(
    albums: &mut Vec<Album>,
    key: &mut HashMap<String, usize>,
    qobuz_id: &str,
    title: &str,
    artist_id: usize,
    genre: &str,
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
        if albums[i].tracks_count == 0 && tracks_count > 0 {
            albums[i].tracks_count = tracks_count;
        }
        if albums[i].release_type.is_empty() && !release_type.trim().is_empty() {
            albums[i].release_type = release_type.trim().to_string();
        }
        if albums[i].product_type.is_empty() && !product_type.trim().is_empty() {
            albums[i].product_type = product_type.trim().to_string();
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
        parent_genre: genre.to_string(),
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
    t: &TRt,
    in_library: bool,
) -> usize {
    let k = track_key_of(t);
    if let Some(&i) = track_key.get(&k) {
        return i;
    }
    let genre = if t.genre.trim().is_empty() { NO_GENRE.to_string() } else { t.genre.clone() };
    let artist_id =
        ensure_artist(artists, artist_key, &t.artist_id, &t.artist, &genre, t.cover.clone());
    let album_id = ensure_album(
        albums,
        album_key,
        &t.album_id,
        &t.album,
        artist_id,
        &genre,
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
        genre: genre.clone(),
        parent_genre: genre,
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

impl Lib {
    pub fn into_catalog(self) -> Catalog {
        let mut artists: Vec<Artist> = Vec::new();
        let mut artist_key: HashMap<String, usize> = HashMap::new();
        let mut albums: Vec<Album> = Vec::new();
        let mut album_key: HashMap<String, usize> = HashMap::new();
        let mut tracks: Vec<Track> = Vec::new();
        let mut track_key: HashMap<String, usize> = HashMap::new();

        for a in &self.artists {
            ensure_artist(&mut artists, &mut artist_key, &a.id, &a.name, "", None);
        }
        for al in &self.albums {
            let artist_id = ensure_artist(
                &mut artists,
                &mut artist_key,
                &al.artist_id,
                &al.artist,
                &al.genre,
                None,
            );
            let id = ensure_album(
                &mut albums,
                &mut album_key,
                &al.id,
                &al.title,
                artist_id,
                &al.genre,
                &al.label,
                al.year,
                al.hires,
                al.cover.clone(),
                al.tracks_count,
                &al.release_type,
                &al.product_type,
            );
            albums[id].plays = albums[id].plays.max(al.tracks_count);
            albums[id].popularity = albums[id].popularity.max(al.tracks_count as f64);
        }
        for t in &self.tracks {
            push_track(
                &mut tracks,
                &mut track_key,
                &mut artists,
                &mut artist_key,
                &mut albums,
                &mut album_key,
                t,
                true,
            );
        }
        Catalog { tracks, albums, artists }
    }
}

/// Merge upstream candidates into a catalogue, mirroring
/// `catalog::Catalog::add_upstream_tracks`.
pub fn add_upstream(cat: &mut Catalog, tracks: &[TRt]) -> usize {
    let mut track_key: HashMap<String, usize> =
        cat.tracks.iter().map(|t| (track_key_of_row(t), t.id)).collect();
    let mut artist_key: HashMap<String, usize> = cat
        .artists
        .iter()
        .map(|a| (artist_key_of(&a.qobuz_id, &a.name), a.id))
        .collect();
    let mut album_key: HashMap<String, usize> = cat
        .albums
        .iter()
        .map(|a| (album_key_of(&a.qobuz_id, &a.title, a.artist_id), a.id))
        .collect();
    let before = cat.tracks.len();
    for t in tracks {
        push_track(
            &mut cat.tracks,
            &mut track_key,
            &mut cat.artists,
            &mut artist_key,
            &mut cat.albums,
            &mut album_key,
            t,
            false,
        );
    }
    cat.tracks.len() - before
}
