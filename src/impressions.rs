//! Persistent impression store — remembers which tracks, releases, and artists
//! were recently shown on taste surfaces across restarts.
//!
//! Stored atomically per signed-in account at
//! `~/.local/share/resonance/impressions-<user>.json` (via [`crate::paths::data_dir`],
//! so `--fixture` keeps its files in its own scratch folder). Capped at
//! [`resonance_taste::IMPRESSIONS_CAP`] (2,000 entries per map) and
//! [`resonance_taste::IMPRESSIONS_MAX_AGE_S`] (14 days), and wiped on sign-out
//! or "Clear all cached data".
//!
//! Entries are keyed by stable external Qobuz IDs (with name-based fallback
//! keys for records without a Qobuz ID) so impressions survive catalogue
//! rebuilds across sessions when integer catalogue indices shift.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use resonance_taste::{Impressions, IMPRESSIONS_CAP, IMPRESSIONS_MAX_AGE_S};
use serde::{Deserialize, Serialize};

use crate::catalog::{Catalog, Track};
use crate::search_cache::atomic_write;

pub const IMPRESSIONS_VERSION: u32 = 1;

/// Stable key for a track across catalogue rebuilds.
pub fn track_key(cat: &Catalog, t: &Track) -> String {
    if !t.qobuz_id.is_empty() {
        format!("q:{}", t.qobuz_id)
    } else {
        let artist = cat.artist_name(t.artist_id).trim().to_ascii_lowercase();
        let album = cat
            .albums
            .get(t.album_id)
            .map(|a| a.title.trim().to_ascii_lowercase())
            .unwrap_or_default();
        format!("n:{}|{artist}|{album}", t.title.trim().to_ascii_lowercase())
    }
}

/// Stable key for an album across catalogue rebuilds.
pub fn album_key(cat: &Catalog, album_id: usize) -> Option<String> {
    let a = cat.albums.get(album_id)?;
    if !a.qobuz_id.is_empty() {
        Some(format!("q:{}", a.qobuz_id))
    } else {
        let artist = cat.artist_name(a.artist_id).trim().to_ascii_lowercase();
        Some(format!("n:{}|{artist}", a.title.trim().to_ascii_lowercase()))
    }
}

/// Stable key for an artist across catalogue rebuilds.
pub fn artist_key(cat: &Catalog, artist_id: usize) -> Option<String> {
    let ar = cat.artists.get(artist_id)?;
    if !ar.qobuz_id.is_empty() {
        Some(format!("q:{}", ar.qobuz_id))
    } else {
        Some(format!("n:{}", ar.name.trim().to_ascii_lowercase()))
    }
}

/// Persisted shown timestamps (Unix seconds) for tracks, albums, and artists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpressionStore {
    pub version: u32,
    pub user_id: String,
    #[serde(default)]
    pub tracks: HashMap<String, u64>,
    #[serde(default)]
    pub albums: HashMap<String, u64>,
    #[serde(default)]
    pub artists: HashMap<String, u64>,
}

fn prune_timestamp_map(map: &mut HashMap<String, u64>, now_s: u64) {
    map.retain(|k, &mut ts| !k.is_empty() && now_s.saturating_sub(ts) <= IMPRESSIONS_MAX_AGE_S);
    if map.len() > IMPRESSIONS_CAP {
        // Keep the newest entries (largest timestamp); tie-break on key for determinism.
        let mut entries: Vec<(String, u64)> = map.drain().collect();
        entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        entries.truncate(IMPRESSIONS_CAP);
        *map = entries.into_iter().collect();
    }
}

impl ImpressionStore {
    pub fn new(user_id: impl Into<String>) -> Self {
        Self {
            version: IMPRESSIONS_VERSION,
            user_id: user_id.into(),
            tracks: HashMap::new(),
            albums: HashMap::new(),
            artists: HashMap::new(),
        }
    }

    /// Disk path: `<data>/impressions-<safe_user_id>.json`.
    pub fn path_for(user_id: &str) -> PathBuf {
        let safe: String = user_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        crate::paths::data_dir().join(format!("impressions-{safe}.json"))
    }

    /// Load and prune the impression store for `user_id`. Returns an empty
    /// store when missing, corrupt, or from a different user/version.
    pub fn load(user_id: &str, now_s: u64) -> Self {
        if user_id.is_empty() {
            return Self::default();
        }
        match Self::load_from(&Self::path_for(user_id), now_s) {
            Some(store) if store.user_id == user_id => store,
            _ => Self::new(user_id),
        }
    }

    pub fn load_from(path: &Path, now_s: u64) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut store: ImpressionStore = serde_json::from_str(&text).ok()?;
        if store.version != IMPRESSIONS_VERSION {
            return None;
        }
        store.prune(now_s);
        Some(store)
    }

    pub fn save(&self) -> std::io::Result<()> {
        if self.user_id.is_empty() {
            return Ok(());
        }
        self.save_to(&Self::path_for(&self.user_id))
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let json = serde_json::to_string(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        atomic_write(path, json.as_bytes())
    }

    pub fn remove_for(user_id: &str) {
        if !user_id.is_empty() {
            let _ = std::fs::remove_file(Self::path_for(user_id));
        }
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
        self.albums.clear();
        self.artists.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.albums.is_empty() && self.artists.is_empty()
    }

    /// Drop entries older than [`IMPRESSIONS_MAX_AGE_S`] (14 days) and cap
    /// each map at [`IMPRESSIONS_CAP`] (2,000 entries, keeping newest).
    pub fn prune(&mut self, now_s: u64) {
        self.version = IMPRESSIONS_VERSION;
        prune_timestamp_map(&mut self.tracks, now_s);
        prune_timestamp_map(&mut self.albums, now_s);
        prune_timestamp_map(&mut self.artists, now_s);
    }

    /// Record raw stable keys as shown at `now_s`, then prune.
    pub fn record_shown(
        &mut self,
        track_keys: impl IntoIterator<Item = String>,
        album_keys: impl IntoIterator<Item = String>,
        artist_keys: impl IntoIterator<Item = String>,
        now_s: u64,
    ) {
        self.version = IMPRESSIONS_VERSION;
        for k in track_keys {
            if !k.is_empty() {
                self.tracks.insert(k, now_s);
            }
        }
        for k in album_keys {
            if !k.is_empty() {
                self.albums.insert(k, now_s);
            }
        }
        for k in artist_keys {
            if !k.is_empty() {
                self.artists.insert(k, now_s);
            }
        }
        self.prune(now_s);
    }

    /// Record every currently displayed track and album (and their artists)
    /// from `cat` at `now_s`.
    pub fn record_from_catalog(
        &mut self,
        cat: &Catalog,
        track_ids: &[usize],
        album_ids: &[usize],
        now_s: u64,
    ) {
        let mut t_keys = Vec::with_capacity(track_ids.len());
        let mut al_keys = Vec::with_capacity(album_ids.len() + track_ids.len());
        let mut ar_keys = Vec::with_capacity(album_ids.len() + track_ids.len());

        for &tid in track_ids {
            if let Some(t) = cat.tracks.get(tid) {
                t_keys.push(track_key(cat, t));
                if let Some(ak) = album_key(cat, t.album_id) {
                    al_keys.push(ak);
                }
                if let Some(ark) = artist_key(cat, t.artist_id) {
                    ar_keys.push(ark);
                }
            }
        }
        for &aid in album_ids {
            if let Some(a) = cat.albums.get(aid) {
                if let Some(ak) = album_key(cat, aid) {
                    al_keys.push(ak);
                }
                if let Some(ark) = artist_key(cat, a.artist_id) {
                    ar_keys.push(ark);
                }
            }
        }
        self.record_shown(t_keys, al_keys, ar_keys, now_s);
    }

    /// Convert persisted timestamps into clock-free [`Impressions`] (ages in
    /// seconds) indexed against `cat` for `resonance_taste::Recommender`.
    pub fn to_engine_impressions(&self, cat: &Catalog, now_s: u64) -> Impressions {
        if self.is_empty() {
            return Impressions::default();
        }
        let mut out = Impressions::default();
        for t in &cat.tracks {
            let k = track_key(cat, t);
            if let Some(&ts) = self.tracks.get(&k) {
                let age = now_s.saturating_sub(ts);
                if age <= IMPRESSIONS_MAX_AGE_S {
                    out.track_last_shown_age_s.insert(t.id, age);
                }
            }
        }
        for a in &cat.albums {
            if let Some(k) = album_key(cat, a.id) {
                if let Some(&ts) = self.albums.get(&k) {
                    let age = now_s.saturating_sub(ts);
                    if age <= IMPRESSIONS_MAX_AGE_S {
                        out.album_last_shown_age_s.insert(a.id, age);
                    }
                }
            }
        }
        for ar in &cat.artists {
            if let Some(k) = artist_key(cat, ar.id) {
                if let Some(&ts) = self.artists.get(&k) {
                    let age = now_s.saturating_sub(ts);
                    if age <= IMPRESSIONS_MAX_AGE_S {
                        out.artist_last_shown_age_s.insert(ar.id, age);
                    }
                }
            }
        }
        out.pruned()
    }

    fn is_recent(map: &HashMap<String, u64>, key: &str, now_s: u64) -> bool {
        map.get(key)
            .is_some_and(|&ts| now_s.saturating_sub(ts) <= IMPRESSIONS_MAX_AGE_S)
    }

    /// Count fresh, unshown upstream candidate tracks and offerable albums in
    /// `cat`, used to decide whether a background top-up is needed.
    pub fn count_unshown_upstream(
        &self,
        cat: &Catalog,
        owned_album_qids: &HashSet<String>,
        include_eps: bool,
        now_s: u64,
    ) -> (usize, usize) {
        let unshown_tracks = cat
            .tracks
            .iter()
            .filter(|t| !t.in_library && !Self::is_recent(&self.tracks, &track_key(cat, t), now_s))
            .count();

        let unshown_albums = cat
            .albums
            .iter()
            .filter(|a| {
                if !a.offers_on_album_shelf(include_eps) {
                    return false;
                }
                if !a.qobuz_id.is_empty() && owned_album_qids.contains(&a.qobuz_id) {
                    return false;
                }
                if !a.track_ids.is_empty()
                    && a.track_ids
                        .iter()
                        .any(|&tid| cat.tracks.get(tid).is_some_and(|t| t.in_library))
                {
                    return false;
                }
                album_key(cat, a.id)
                    .map(|k| !Self::is_recent(&self.albums, &k, now_s))
                    .unwrap_or(true)
            })
            .count();

        (unshown_tracks, unshown_albums)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Album, Artist, Track};

    fn test_catalog() -> Catalog {
        let mut cat = Catalog::empty();
        cat.artists.push(Artist {
            id: 0,
            qobuz_id: "ar-1".into(),
            name: "Artist One".into(),
            main_genre: "Rock".into(),
            plays: 0,
            cover: None,
        });
        cat.artists.push(Artist {
            id: 1,
            qobuz_id: "".into(),
            name: "Local Artist".into(),
            main_genre: "Jazz".into(),
            plays: 0,
            cover: None,
        });
        cat.albums.push(Album {
            id: 0,
            qobuz_id: "al-1".into(),
            title: "Upstream LP".into(),
            artist_id: 0,
            genre: "Rock".into(),
            parent_genre: "Rock".into(),
            label: "Indie".into(),
            year: 2023,
            hires: false,
            track_ids: vec![0],
            plays: 0,
            popularity: 0.0,
            cover: None,
            tracks_count: 10,
            release_type: "album".into(),
            product_type: "album".into(),
        });
        cat.albums.push(Album {
            id: 1,
            qobuz_id: "al-lib".into(),
            title: "Owned LP".into(),
            artist_id: 1,
            genre: "Jazz".into(),
            parent_genre: "Jazz".into(),
            label: "Blue".into(),
            year: 1965,
            hires: false,
            track_ids: vec![1],
            plays: 0,
            popularity: 0.0,
            cover: None,
            tracks_count: 8,
            release_type: "album".into(),
            product_type: "album".into(),
        });
        cat.tracks.push(Track {
            id: 0,
            qobuz_id: "tr-1".into(),
            title: "Track One".into(),
            artist_id: 0,
            album_id: 0,
            genre: "Rock".into(),
            parent_genre: "Rock".into(),
            label: "Indie".into(),
            year: 2023,
            duration_s: 210,
            hires: false,
            plays: 0,
            cover: None,
            in_library: false,
        });
        cat.tracks.push(Track {
            id: 1,
            qobuz_id: "tr-lib".into(),
            title: "Owned Track".into(),
            artist_id: 1,
            album_id: 1,
            genre: "Jazz".into(),
            parent_genre: "Jazz".into(),
            label: "Blue".into(),
            year: 1965,
            duration_s: 240,
            hires: false,
            plays: 0,
            cover: None,
            in_library: true,
        });
        cat
    }

    #[test]
    fn save_load_round_trip_and_corrupt_fallback() {
        let dir = std::env::temp_dir().join(format!("resonance-imp-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("impressions-u1.json");
        let now_s = 1_760_000_000;

        let mut store = ImpressionStore::new("u1");
        store.record_shown(
            vec!["q:tr-1".to_string()],
            vec!["q:al-1".to_string()],
            vec!["q:ar-1".to_string()],
            now_s - 120,
        );
        store.save_to(&path).expect("save impressions");

        let loaded = ImpressionStore::load_from(&path, now_s).expect("load impressions");
        assert_eq!(loaded.user_id, "u1");
        assert_eq!(loaded.tracks.get("q:tr-1"), Some(&(now_s - 120)));
        assert_eq!(loaded.albums.get("q:al-1"), Some(&(now_s - 120)));
        assert_eq!(loaded.artists.get("q:ar-1"), Some(&(now_s - 120)));

        // Corrupt JSON returns None cleanly.
        std::fs::write(&path, b"{not valid json").unwrap();
        assert!(ImpressionStore::load_from(&path, now_s).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pruning_enforces_14_day_age_and_2000_entry_cap() {
        let now_s = 2_000_000_000;
        let mut store = ImpressionStore::new("u1");
        // Insert an expired entry (14d + 1s old) and an exact-boundary entry (14d old).
        store
            .tracks
            .insert("q:expired".into(), now_s - IMPRESSIONS_MAX_AGE_S - 1);
        store
            .tracks
            .insert("q:boundary".into(), now_s - IMPRESSIONS_MAX_AGE_S);
        // Insert 2,100 fresh entries with increasing timestamps.
        for i in 0..2_100u64 {
            store
                .tracks
                .insert(format!("q:t-{i:04}"), now_s - (2_100 - i));
        }

        store.prune(now_s);
        assert_eq!(store.tracks.len(), IMPRESSIONS_CAP);
        assert!(!store.tracks.contains_key("q:expired"));
        assert!(!store.tracks.contains_key("q:boundary"));
        // Newest 2,000 entries (100..2100) survived; oldest 100 were dropped.
        assert!(!store.tracks.contains_key("q:t-0000"));
        assert!(store.tracks.contains_key("q:t-2099"));
    }

    #[test]
    fn converts_to_engine_impressions_and_counts_unshown_upstream() {
        let cat = test_catalog();
        let owned_albums: HashSet<String> = ["al-lib".to_string()].into_iter().collect();
        let now_s = 1_760_000_000;
        let mut store = ImpressionStore::new("u1");

        // Before recording: 1 unshown upstream track, 1 unshown upstream album.
        assert_eq!(
            store.count_unshown_upstream(&cat, &owned_albums, false, now_s),
            (1, 1)
        );

        // Record track 0 and album 0 at now_s - 300.
        store.record_from_catalog(&cat, &[0], &[0], now_s - 300);
        let imp = store.to_engine_impressions(&cat, now_s);
        assert_eq!(imp.track_last_shown_age_s.get(&0), Some(&300));
        assert_eq!(imp.album_last_shown_age_s.get(&0), Some(&300));
        assert_eq!(imp.artist_last_shown_age_s.get(&0), Some(&300));

        // Now 0 unshown upstream tracks and 0 unshown upstream albums.
        assert_eq!(
            store.count_unshown_upstream(&cat, &owned_albums, false, now_s),
            (0, 0)
        );

        // After 14d + 1s, they become unshown again.
        assert_eq!(
            store.count_unshown_upstream(&cat, &owned_albums, false, now_s + IMPRESSIONS_MAX_AGE_S),
            (1, 1)
        );

        // Clear wipes all in-memory impressions.
        store.clear();
        assert!(store.is_empty());
        assert_eq!(
            store.count_unshown_upstream(&cat, &owned_albums, false, now_s),
            (1, 1)
        );
    }

    #[test]
    fn fallback_track_key_uses_names_not_integer_indices() {
        let mut cat = test_catalog();
        cat.tracks[0].qobuz_id.clear();
        let k1 = track_key(&cat, &cat.tracks[0]);
        assert!(k1.starts_with("n:"));
        assert!(k1.contains("artist one"));
        assert!(k1.contains("upstream lp"));
        // Even if album moves to another index with same title & artist, key stays identical.
        let mut shifted = Catalog::empty();
        shifted.artists.push(cat.artists[1].clone());
        shifted.artists.push(cat.artists[0].clone());
        shifted.artists[0].id = 0;
        shifted.artists[1].id = 1;
        shifted.albums.push(cat.albums[1].clone());
        shifted.albums.push(cat.albums[0].clone());
        shifted.albums[0].id = 0;
        shifted.albums[1].id = 1;
        shifted.albums[1].artist_id = 1;
        let mut tr = cat.tracks[0].clone();
        tr.artist_id = 1;
        tr.album_id = 1;
        let k2 = track_key(&shifted, &tr);
        assert_eq!(k1, k2);
    }
}
