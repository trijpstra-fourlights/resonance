//! Qobuz implementation of [`super::TasteProvider`].
//!
//! Routes every discovery call through the shared [`ApiCache`],
//! [`HostRateLimiter`], and [`PullBudget`], extracts all free in-payload
//! metadata (`label.id`, `label.albums_count`, `genre.id`, `genre.path`,
//! `isrc`, `upc`, `performers`, `composer`, `artist.albums_count`), and emits
//! candidates alongside generic `SignalContribution("qobuz")` records.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use resonance_search::{AcquireOutcome, CacheTiers, CircuitState, HostRateLimiter, PullBudget};
use resonance_taste::{
    label_specificity_from, is_conglomerate_name, CreditRole, LabelMetadata, PlayEvent,
    SimilarityKind, TasteProfile,
};

use crate::catalog::Catalog;
use crate::providers::{
    LabelSeed, ProviderOutput, SavedCredit, SavedEntityRef, SavedProvenance, SavedProviderSignals,
    SavedSimilarity, SeedSnapshot, TasteProvider,
};
use crate::qobuz::{
    album_tracks_from_reply, albums_from, http_status_from_error, is_not_found_error,
    parse_album_meta, parse_artist_albums, parse_artist_similar, parse_featured_albums,
    parse_genre_list, parse_label_get, radio_tracks_from, Api, QobuzLibrary, RemoteAlbum,
    RemoteTrack,
};
use crate::search_cache::{ApiCache, CacheLookup};

/// Provider identifier emitted in [`resonance_taste::SignalContribution::provider`].
pub const PROVIDER_ID: &str = "qobuz";

// ── Discovery channel constants (estimated; see mechanics.json) ──────────────

/// How many rotating album seeds `album/suggest` queries per pull.
pub const SUGGEST_SEEDS_PER_PULL: usize = 8;
/// Maximum albums requested per `label/get?extra=albums` call.
pub const LABEL_ALBUMS_LIMIT: usize = 30;
/// Maximum similar artists requested per `artist/getSimilarArtists` call.
pub const SIMILAR_ARTISTS_LIMIT: usize = 20;
/// Maximum top-scored candidate albums expanded via `album/get` per pull.
pub const SCORE_BEFORE_EXPAND_TOP_K: usize = 10;
/// Maximum tracks by the seed artist kept from any single `radio/artist` reply.
pub const RADIO_ARTIST_SELF_TRACK_CAP: usize = 2;
/// Maximum niche labels mined per pull.
pub const NICHE_LABELS_PER_PULL: usize = 2;
/// Maximum artist seeds queried on `artist/getSimilarArtists` per pull.
pub const SIMILAR_SEEDS_PER_PULL: usize = 2;
/// Maximum unowned similar artists whose discography is fetched per pull.
pub const SIMILAR_ARTISTS_EXPANDED: usize = 2;
/// Maximum featured releases requested per `album/getFeatured` shelf.
pub const FEATURED_SHELF_LIMIT: usize = 15;

/// Curated editorial shelves supported by `album/getFeatured`.
pub const FEATURED_TYPES: &[(&str, &str)] = &[
    ("press-awards", "Press Awards"),
    ("qobuzissims", "Qobuzissims"),
    ("ideal-discography", "Ideal Discography"),
    ("new-releases", "New Releases"),
];

// ── Local performers parser (0 network calls) ────────────────────────────────

/// Parse Qobuz's `"Person Name, Role1, Role2 - Person 2, Role3"` performers
/// string (plus optional `composer` field) into deduplicated
/// `(person_name, CreditRole)` pairs.
pub fn parse_performers(raw: &str, composer: &str) -> Vec<(String, CreditRole)> {
    let mut out: Vec<(String, CreditRole)> = Vec::new();
    let mut seen: HashSet<(String, CreditRole)> = HashSet::new();

    let mut push_credit = |name: &str, role: CreditRole| {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        let key = (trimmed.to_ascii_lowercase(), role.clone());
        if seen.insert(key) {
            out.push((trimmed.to_string(), role));
        }
    };

    for segment in raw.split(" - ") {
        let parts: Vec<&str> = segment
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() < 2 {
            continue;
        }
        let person = parts[0];
        for role_str in &parts[1..] {
            if let Some(role) = map_performer_role(role_str) {
                push_credit(person, role);
            }
        }
    }

    // Separate `composer` object on the track payload (often present even when
    // `performers` is empty).
    for c in composer.split(&[',', ';'][..]) {
        let c = c.trim();
        if !c.is_empty() {
            push_credit(c, CreditRole::Composer);
        }
    }

    out
}

fn map_performer_role(role: &str) -> Option<CreditRole> {
    let r = role.trim().to_ascii_lowercase();
    if r.is_empty() {
        return None;
    }
    if r.contains("producer") {
        return Some(CreditRole::Producer);
    }
    if r.contains("composer") {
        return Some(CreditRole::Composer);
    }
    if r.contains("engineer") || r.contains("mixer") || r.contains("mixing") || r.contains("mastering")
    {
        return Some(CreditRole::Engineer);
    }
    if r == "featuredartist"
        || r == "featured artist"
        || r.contains("remixer")
        || r.contains("arranger")
    {
        return Some(CreditRole::Collaborator);
    }
    None
}

/// Extract all free in-payload signals (`LabelMetadata` with `albums_count`,
/// parsed `performers` + `composer` `CreditLink`s) from a `QobuzLibrary` at
/// zero network cost.
pub fn extract_library_signals(lib: &QobuzLibrary) -> SavedProviderSignals {
    let mut sigs = SavedProviderSignals::default();
    let mut labels: HashMap<String, (String, Option<u32>)> = HashMap::new();

    let mut note_label = |name: &str, count: u32| {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        let key = trimmed.to_ascii_lowercase();
        let entry = labels
            .entry(key)
            .or_insert_with(|| (trimmed.to_string(), None));
        if count > 0 {
            entry.1 = Some(entry.1.map_or(count, |prev| prev.max(count)));
        }
    };

    for al in &lib.albums {
        note_label(&al.label, al.label_albums_count);
    }
    let all_tracks = lib
        .tracks
        .iter()
        .chain(lib.playlist_tracks.iter().flat_map(|(_, pts)| pts.iter()));
    for t in all_tracks {
        note_label(&t.label, t.label_albums_count);
        if !t.id.is_empty() {
            for (person, role) in parse_performers(&t.performers, &t.composer) {
                sigs.credits.push(SavedCredit {
                    target: SavedEntityRef::Track { qid: t.id.clone() },
                    person_name: person,
                    role,
                    via_artist_name: if t.artist.is_empty() {
                        None
                    } else {
                        Some(t.artist.clone())
                    },
                });
            }
        }
    }

    for (_, (name, count)) in labels {
        sigs.labels.push(LabelMetadata {
            label_key: name,
            total_releases: count,
            parent_group: None,
            is_conglomerate: None,
        });
    }
    sigs
}

/// Build a read-only [`SeedSnapshot`] from the user's library, catalogue,
/// taste profile, and play history (using `stratified_seed_order` to rotate
/// across taste clusters).
pub fn build_seed_snapshot(
    lib: &QobuzLibrary,
    cat: &Catalog,
    profile: &TasteProfile,
    history: &[PlayEvent],
    recently_seeded: &HashSet<usize>,
    now_hour: Option<u8>,
    pull_seed: u64,
) -> SeedSnapshot {
    let lib_signals = cat.library_signals(lib);
    let order = resonance_taste::stratified_seed_order(
        cat,
        history,
        &lib_signals,
        recently_seeded,
        now_hour,
        pull_seed,
    );

    let mut album_seeds = Vec::new();
    let mut artist_seeds = Vec::new();
    let mut track_seeds = Vec::new();

    for &tid in &order {
        if let Some(t) = cat.tracks.get(tid) {
            if !t.qobuz_id.is_empty() && !track_seeds.contains(&t.qobuz_id) {
                track_seeds.push(t.qobuz_id.clone());
            }
            if let Some(al) = cat.albums.get(t.album_id) {
                if !al.qobuz_id.is_empty() && !album_seeds.contains(&al.qobuz_id) {
                    album_seeds.push(al.qobuz_id.clone());
                }
            }
            if let Some(ar) = cat.artists.get(t.artist_id) {
                if !ar.qobuz_id.is_empty() && !artist_seeds.contains(&ar.qobuz_id) {
                    artist_seeds.push(ar.qobuz_id.clone());
                }
            }
        }
    }
    // Include unexpanded saved albums and followed artists so 100% of the
    // library can seed discovery even before any track is loaded.
    for al in &lib.albums {
        if !al.id.is_empty() && !album_seeds.contains(&al.id) {
            album_seeds.push(al.id.clone());
        }
        if !al.artist_id.is_empty() && !artist_seeds.contains(&al.artist_id) {
            artist_seeds.push(al.artist_id.clone());
        }
    }
    for ar in &lib.artists {
        if !ar.id.is_empty() && !artist_seeds.contains(&ar.id) {
            artist_seeds.push(ar.id.clone());
        }
    }

    // Collect owned IDs.
    let mut owned_track_ids = HashSet::new();
    let mut owned_album_ids = HashSet::new();
    let mut owned_artist_ids = HashSet::new();
    for t in &lib.tracks {
        if !t.id.is_empty() {
            owned_track_ids.insert(t.id.clone());
        }
        if !t.album_id.is_empty() {
            owned_album_ids.insert(t.album_id.clone());
        }
        if !t.artist_id.is_empty() {
            owned_artist_ids.insert(t.artist_id.clone());
        }
    }
    for (_, pts) in &lib.playlist_tracks {
        for t in pts {
            if !t.id.is_empty() {
                owned_track_ids.insert(t.id.clone());
            }
        }
    }
    for al in &lib.albums {
        if !al.id.is_empty() {
            owned_album_ids.insert(al.id.clone());
        }
        if !al.artist_id.is_empty() {
            owned_artist_ids.insert(al.artist_id.clone());
        }
    }
    for ar in &lib.artists {
        if !ar.id.is_empty() {
            owned_artist_ids.insert(ar.id.clone());
        }
    }

    // Map liked genres and labels (lowercased) for score-before-expand.
    let liked_genres: HashMap<String, f32> = profile
        .genre
        .iter()
        .map(|(k, &v)| (k.trim().to_ascii_lowercase(), v))
        .collect();
    let liked_labels: HashMap<String, f32> = profile
        .label
        .iter()
        .map(|(k, &v)| (k.trim().to_ascii_lowercase(), v))
        .collect();

    // Rank niche labels by `profile_affinity * label_specificity`.
    let mut label_info: HashMap<String, (String, String, u32)> = HashMap::new();
    for al in &lib.albums {
        if !al.label_id.is_empty() && !al.label.is_empty() {
            let entry = label_info
                .entry(al.label_id.clone())
                .or_insert_with(|| (al.label_id.clone(), al.label.clone(), 0));
            entry.2 = entry.2.max(al.label_albums_count);
        }
    }
    for t in &lib.tracks {
        if !t.label_id.is_empty() && !t.label.is_empty() {
            let entry = label_info
                .entry(t.label_id.clone())
                .or_insert_with(|| (t.label_id.clone(), t.label.clone(), 0));
            entry.2 = entry.2.max(t.label_albums_count);
        }
    }
    let mut niche_label_seeds: Vec<LabelSeed> = label_info
        .into_values()
        .map(|(label_id, label_name, albums_count)| {
            let aff = liked_labels
                .get(&label_name.to_ascii_lowercase())
                .copied()
                .unwrap_or(0.20);
            let spec = label_specificity_from(
                is_conglomerate_name(&label_name),
                (albums_count > 0).then_some(albums_count),
            );
            LabelSeed {
                label_id,
                label_name,
                albums_count,
                priority: aff * spec,
            }
        })
        .collect();
    niche_label_seeds.sort_by(|a, b| {
        b.priority
            .total_cmp(&a.priority)
            .then_with(|| a.label_id.cmp(&b.label_id))
    });

    // Top root genre IDs from `genre_path[0]`, weighted by occurrence & affinity.
    let mut root_genre_scores: HashMap<u32, f32> = HashMap::new();
    for al in &lib.albums {
        if let Some(&root) = al.genre_path.first() {
            let w = liked_genres
                .get(&al.genre.to_ascii_lowercase())
                .copied()
                .unwrap_or(0.25);
            *root_genre_scores.entry(root).or_insert(0.0) += 0.5 + w;
        }
    }
    for t in &lib.tracks {
        if let Some(&root) = t.genre_path.first() {
            let w = liked_genres
                .get(&t.genre.to_ascii_lowercase())
                .copied()
                .unwrap_or(0.25);
            *root_genre_scores.entry(root).or_insert(0.0) += 0.25 + w;
        }
    }
    let mut root_genres: Vec<(u32, f32)> = root_genre_scores.into_iter().collect();
    root_genres.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let root_genre_ids = root_genres.into_iter().map(|(id, _)| id).collect();

    SeedSnapshot {
        album_seeds,
        artist_seeds,
        track_seeds,
        niche_label_seeds,
        root_genre_ids,
        owned_track_ids,
        owned_album_ids,
        owned_artist_ids,
        liked_genres,
        liked_labels,
        pull_seed,
    }
}

// ── QobuzTasteProvider ───────────────────────────────────────────────────────

enum CallAbort {
    BudgetExhausted,
    CircuitOpen,
    Error(String),
}

/// Qobuz discovery provider implementing [`TasteProvider`].
pub struct QobuzTasteProvider<'a> {
    api: &'a Api,
    /// Disabled in fast unit tests so rate-limiter spacing doesn't burn wall-clock
    /// milliseconds when testing with `StubUpstream`.
    sleep_on_wait: bool,
}

struct LimiterSlotGuard<'a> {
    limiter: &'a Mutex<HostRateLimiter>,
    released: bool,
}

impl<'a> LimiterSlotGuard<'a> {
    fn release_success(mut self, now_ms: u64) {
        self.released = true;
        self.limiter
            .lock()
            .expect("limiter lock")
            .release_success(now_ms, None, None);
    }

    fn release_status(mut self, now_ms: u64, status: u16) {
        self.released = true;
        self.limiter
            .lock()
            .expect("limiter lock")
            .release_status(now_ms, status, None, None, None);
    }

    fn release_network_error(mut self, now_ms: u64) {
        self.released = true;
        self.limiter
            .lock()
            .expect("limiter lock")
            .release_network_error(now_ms);
    }
}

impl Drop for LimiterSlotGuard<'_> {
    fn drop(&mut self) {
        if !self.released {
            if let Ok(mut guard) = self.limiter.lock() {
                guard.release_aborted();
            }
        }
    }
}

impl<'a> QobuzTasteProvider<'a> {
    pub fn new(api: &'a Api) -> Self {
        Self {
            api,
            sleep_on_wait: true,
        }
    }

    #[cfg(test)]
    pub fn without_sleep(api: &'a Api) -> Self {
        Self {
            api,
            sleep_on_wait: false,
        }
    }

    fn now_ms(&self, virtual_clock: &mut u64) -> u64 {
        if self.sleep_on_wait {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0)
        } else {
            *virtual_clock
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cached_get(
        &self,
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
        virtual_clock: &mut u64,
        namespace: &str,
        key: &str,
        path: &str,
        params: &[(&str, &str)],
        cache_hits: &mut u32,
        live_calls: &mut u32,
    ) -> Result<Option<serde_json::Value>, CallAbort> {
        let mut abort_reason: Option<CallAbort> = None;

        let fetch_res = cache.get_or_fetch(namespace, key, now_s, || {
            // Check circuit breaker before consuming budget so an open circuit
            // never wastes per-refresh miss tokens.
            let t0 = self.now_ms(virtual_clock);
            if limiter.lock().expect("limiter lock").circuit_state(t0) == CircuitState::Open {
                abort_reason = Some(CallAbort::CircuitOpen);
                return Err("circuit breaker open".to_string());
            }
            if !budget.try_consume() {
                abort_reason = Some(CallAbort::BudgetExhausted);
                return Err("discovery budget exhausted".to_string());
            }

            // Acquire a politeness slot from the shared HostRateLimiter.
            let slot = loop {
                let t = self.now_ms(virtual_clock);
                let outcome = limiter.lock().expect("limiter lock").try_acquire(t);
                match outcome {
                    AcquireOutcome::Granted => {
                        break LimiterSlotGuard {
                            limiter,
                            released: false,
                        };
                    }
                    AcquireOutcome::Wait { wait_ms } => {
                        if self.sleep_on_wait {
                            std::thread::sleep(Duration::from_millis(wait_ms.min(2_000)));
                        } else {
                            *virtual_clock = virtual_clock.saturating_add(wait_ms.max(1));
                        }
                    }
                    AcquireOutcome::CircuitOpen { .. } => {
                        abort_reason = Some(CallAbort::CircuitOpen);
                        return Err("circuit breaker open".to_string());
                    }
                }
            };

            let res = self.api.get_raw(path, params);
            let done_ms = self.now_ms(virtual_clock);
            match res {
                Ok(body) => {
                    slot.release_success(done_ms);
                    *live_calls += 1;
                    // Validate JSON BEFORE caching so malformed/captive-portal
                    // 200 HTML bodies never poison the tiered disk cache.
                    if let Err(e) = serde_json::from_str::<serde_json::Value>(&body) {
                        return Err(format!("{path}: {e}"));
                    }
                    Ok(Some(body))
                }
                Err(e) if is_not_found_error(&e) => {
                    slot.release_status(done_ms, 404);
                    *live_calls += 1;
                    Ok(None)
                }
                Err(e) => {
                    if let Some(code) = http_status_from_error(&e) {
                        slot.release_status(done_ms, code);
                    } else {
                        slot.release_network_error(done_ms);
                    }
                    *live_calls += 1;
                    Err(format!("{path}: {e}"))
                }
            }
        });

        match fetch_res {
            Ok(res) => {
                if res.from_cache {
                    *cache_hits += 1;
                }
                match res.lookup {
                    CacheLookup::Hit(body) => serde_json::from_str(&body)
                        .map(Some)
                        .map_err(|e| CallAbort::Error(format!("{path}: {e}"))),
                    CacheLookup::Miss | CacheLookup::Absent => Ok(None),
                }
            }
            Err(e) => Err(abort_reason.unwrap_or(CallAbort::Error(e))),
        }
    }
}

/// Deterministic rotation offset into `items` based on `pull_seed` so
/// successive refreshes rotate through untapped seeds.
fn rotate_slice<T: Clone>(items: &[T], seed: u64, count: usize) -> Vec<T> {
    if items.is_empty() || count == 0 {
        return Vec::new();
    }
    let start = (seed as usize) % items.len();
    let take = count.min(items.len());
    let mut out = Vec::with_capacity(take);
    for i in 0..take {
        out.push(items[(start + i) % items.len()].clone());
    }
    out
}

/// Score an unexpanded candidate album before spending an `album/get` call.
/// Favors genuinely new artists, niche labels matching taste, genre fit, and
/// non-generic discovery channels.
pub fn pre_score_candidate_album(
    album: &RemoteAlbum,
    channel: &str,
    seeds: &SeedSnapshot,
) -> f32 {
    let mut score = 0.0f32;
    // Brand-new artist bonus (core goal: surface unheard artists first).
    if !album.artist_id.is_empty() && !seeds.owned_artist_ids.contains(&album.artist_id) {
        score += 0.55;
    }
    // Niche label specificity × profile affinity.
    if !album.label.trim().is_empty() {
        let spec = label_specificity_from(
            is_conglomerate_name(&album.label),
            (album.label_albums_count > 0).then_some(album.label_albums_count),
        );
        let aff = seeds
            .liked_labels
            .get(&album.label.trim().to_ascii_lowercase())
            .copied()
            .unwrap_or(0.25);
        score += spec * (0.40 + aff);
    }
    // Genre fit.
    if !album.genre.trim().is_empty() {
        let g = seeds
            .liked_genres
            .get(&album.genre.trim().to_ascii_lowercase())
            .copied()
            .unwrap_or(0.0);
        score += 0.35 * (g / (g + 0.5));
    }
    // Channel bonus: niche label rosters & similar artists yield high-signal
    // adjacent discoveries.
    score += match channel {
        "label_roster" => 0.25,
        "similar_artist" => 0.22,
        "album_suggest" => 0.18,
        "editorial" => 0.15,
        _ => 0.10,
    };
    // Prefer multi-track releases over single tracks when expanding.
    if album.is_single_or_ep() {
        score -= 0.25;
    }
    score
}

impl<'a> TasteProvider for QobuzTasteProvider<'a> {
    fn id(&self) -> &str {
        PROVIDER_ID
    }

    fn discover(
        &self,
        seeds: &SeedSnapshot,
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
    ) -> ProviderOutput {
        let mut out = ProviderOutput {
            provider_id: PROVIDER_ID.to_string(),
            ..Default::default()
        };
        let mut vclock = now_s.saturating_mul(1_000);
        let mut aborted = false;

        // Track candidate albums with their discovery channel for score-before-expand.
        let mut candidate_albums: Vec<(RemoteAlbum, String)> = Vec::new();
        let mut seen_album_ids: HashSet<String> = HashSet::new();
        let mut seen_track_ids: HashSet<String> = HashSet::new();

        let mut push_album = |al: RemoteAlbum, channel: &str, editorial_shelf: Option<&str>, sigs: &mut SavedProviderSignals| {
            if al.id.is_empty() || seeds.owned_album_ids.contains(&al.id) {
                return;
            }
            if !al.label.trim().is_empty() {
                sigs.labels.push(LabelMetadata {
                    label_key: al.label.clone(),
                    total_releases: (al.label_albums_count > 0).then_some(al.label_albums_count),
                    parent_group: None,
                    is_conglomerate: None,
                });
            }
            sigs.provenance.push(SavedProvenance {
                target: SavedEntityRef::Album { qid: al.id.clone() },
                channel: channel.to_string(),
                editorial_shelf: editorial_shelf.map(str::to_string),
            });
            if seen_album_ids.insert(al.id.clone()) {
                candidate_albums.push((al, channel.to_string()));
            }
        };

        let mut push_track = |t: RemoteTrack, channel: &str, out_tracks: &mut Vec<RemoteTrack>, sigs: &mut SavedProviderSignals| {
            if t.id.is_empty() || !t.streamable || seeds.owned_track_ids.contains(&t.id) {
                return;
            }
            if !t.label.trim().is_empty() {
                sigs.labels.push(LabelMetadata {
                    label_key: t.label.clone(),
                    total_releases: (t.label_albums_count > 0).then_some(t.label_albums_count),
                    parent_group: None,
                    is_conglomerate: None,
                });
            }
            for (person, role) in parse_performers(&t.performers, &t.composer) {
                sigs.credits.push(SavedCredit {
                    target: SavedEntityRef::Track { qid: t.id.clone() },
                    person_name: person,
                    role,
                    via_artist_name: if t.artist.is_empty() {
                        None
                    } else {
                        Some(t.artist.clone())
                    },
                });
            }
            sigs.provenance.push(SavedProvenance {
                target: SavedEntityRef::Track { qid: t.id.clone() },
                channel: channel.to_string(),
                editorial_shelf: None,
            });
            if seen_track_ids.insert(t.id.clone()) {
                out_tracks.push(t);
            }
        };

        // 1. `genre/list` (30d cache) — localized root parent genre map.
        match self.cached_get(
            cache,
            limiter,
            budget,
            now_s,
            &mut vclock,
            CacheTiers::QOBUZ_GENRE_LIST,
            "root",
            "genre/list",
            &[],
            &mut out.cache_hits,
            &mut out.live_calls,
        ) {
            Ok(Some(v)) => {
                out.genre_parents = parse_genre_list(&v);
            }
            Ok(None) => {}
            Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => aborted = true,
            Err(CallAbort::Error(e)) => out.notes.push(e),
        }

        // 2. Niche-label roster mining (`label/get`, 14d cache).
        if !aborted {
            let label_seeds =
                rotate_slice(&seeds.niche_label_seeds, seeds.pull_seed, NICHE_LABELS_PER_PULL);
            let lim = LABEL_ALBUMS_LIMIT.to_string();
            for ls in &label_seeds {
                match self.cached_get(
                    cache,
                    limiter,
                    budget,
                    now_s,
                    &mut vclock,
                    CacheTiers::QOBUZ_LABEL,
                    &ls.label_id,
                    "label/get",
                    &[
                        ("label_id", ls.label_id.as_str()),
                        ("extra", "albums"),
                        ("limit", lim.as_str()),
                    ],
                    &mut out.cache_hits,
                    &mut out.live_calls,
                ) {
                    Ok(Some(v)) => {
                        let (label_meta, albums) = parse_label_get(&v);
                        if !label_meta.name.is_empty() {
                            out.signals.labels.push(LabelMetadata {
                                label_key: label_meta.name,
                                total_releases: (label_meta.albums_count > 0)
                                    .then_some(label_meta.albums_count),
                                parent_group: None,
                                is_conglomerate: None,
                            });
                        }
                        for al in albums {
                            push_album(al, "label_roster", None, &mut out.signals);
                        }
                    }
                    Ok(None) => {}
                    Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => {
                        aborted = true;
                        break;
                    }
                    Err(CallAbort::Error(e)) => out.notes.push(e),
                }
            }
        }

        // 3. Similar artists (`artist/getSimilarArtists`, 14d cache) + top unowned
        //    similar artists' discographies (`artist/get?extra=albums`, 7d cache).
        if !aborted {
            let sim_seeds =
                rotate_slice(&seeds.artist_seeds, seeds.pull_seed, SIMILAR_SEEDS_PER_PULL);
            let lim = SIMILAR_ARTISTS_LIMIT.to_string();
            let mut unowned_similar_ids: Vec<String> = Vec::new();

            for artist_id in &sim_seeds {
                match self.cached_get(
                    cache,
                    limiter,
                    budget,
                    now_s,
                    &mut vclock,
                    CacheTiers::QOBUZ_SIMILAR_ARTISTS,
                    artist_id,
                    "artist/getSimilarArtists",
                    &[("artist_id", artist_id.as_str()), ("limit", lim.as_str())],
                    &mut out.cache_hits,
                    &mut out.live_calls,
                ) {
                    Ok(Some(v)) => {
                        let similar = parse_artist_similar(&v);
                        let n = similar.len().max(1) as f32;
                        for (idx, ar) in similar.into_iter().enumerate() {
                            if ar.id.is_empty() || ar.id == *artist_id {
                                continue;
                            }
                            let weight = (1.0 - (idx as f32) / (n + 2.0)).clamp(0.3, 0.95);
                            out.signals.similarity_edges.push(SavedSimilarity {
                                seed: SavedEntityRef::Artist {
                                    qid: artist_id.clone(),
                                },
                                candidate: SavedEntityRef::Artist { qid: ar.id.clone() },
                                weight,
                                kind: SimilarityKind::SimilarArtist,
                            });
                            if !seeds.owned_artist_ids.contains(&ar.id)
                                && !unowned_similar_ids.contains(&ar.id)
                            {
                                unowned_similar_ids.push(ar.id);
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => {
                        aborted = true;
                        break;
                    }
                    Err(CallAbort::Error(e)) => out.notes.push(e),
                }
            }

            if !aborted {
                for sim_id in unowned_similar_ids.iter().take(SIMILAR_ARTISTS_EXPANDED) {
                    match self.cached_get(
                        cache,
                        limiter,
                        budget,
                        now_s,
                        &mut vclock,
                        CacheTiers::QOBUZ_ARTIST,
                        sim_id,
                        "artist/get",
                        &[("artist_id", sim_id.as_str()), ("extra", "albums")],
                        &mut out.cache_hits,
                        &mut out.live_calls,
                    ) {
                        Ok(Some(v)) => {
                            for al in parse_artist_albums(&v).into_iter().take(6) {
                                push_album(al, "similar_artist", None, &mut out.signals);
                            }
                        }
                        Ok(None) => {}
                        Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => {
                            aborted = true;
                            break;
                        }
                        Err(CallAbort::Error(e)) => out.notes.push(e),
                    }
                }
            }
        }

        // 4. Score-before-expand `album/suggest` (7d cache, rotating seeds).
        if !aborted {
            let suggest_seeds =
                rotate_slice(&seeds.album_seeds, seeds.pull_seed, SUGGEST_SEEDS_PER_PULL);
            let lim = crate::qobuz::SIMILAR_ALBUMS_PER_REPLY.to_string();
            for seed_album_id in &suggest_seeds {
                match self.cached_get(
                    cache,
                    limiter,
                    budget,
                    now_s,
                    &mut vclock,
                    CacheTiers::QOBUZ_ALBUM_SUGGEST,
                    seed_album_id,
                    "album/suggest",
                    &[
                        ("album_id", seed_album_id.as_str()),
                        ("limit", lim.as_str()),
                    ],
                    &mut out.cache_hits,
                    &mut out.live_calls,
                ) {
                    Ok(Some(v)) => {
                        for al in albums_from(&v)
                            .into_iter()
                            .take(crate::qobuz::SIMILAR_ALBUMS_PER_REPLY)
                        {
                            push_album(al, "album_suggest", None, &mut out.signals);
                        }
                    }
                    Ok(None) => {}
                    Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => {
                        aborted = true;
                        break;
                    }
                    Err(CallAbort::Error(e)) => out.notes.push(e),
                }
            }
        }

        // 5. Genre-targeted `album/getFeatured` (24h cache), replacing untargeted global charts.
        if !aborted && !seeds.root_genre_ids.is_empty() {
            let (shelf_type, shelf_label) =
                FEATURED_TYPES[(seeds.pull_seed as usize) % FEATURED_TYPES.len()];
            let genre_id = seeds.root_genre_ids[0];
            let gid_str = genre_id.to_string();
            let lim = FEATURED_SHELF_LIMIT.to_string();
            let fkey = format!("{shelf_type}:{genre_id}");
            match self.cached_get(
                cache,
                limiter,
                budget,
                now_s,
                &mut vclock,
                CacheTiers::QOBUZ_FEATURED,
                &fkey,
                "album/getFeatured",
                &[
                    ("type", shelf_type),
                    ("genre_id", gid_str.as_str()),
                    ("limit", lim.as_str()),
                ],
                &mut out.cache_hits,
                &mut out.live_calls,
            ) {
                Ok(Some(v)) => {
                    for al in parse_featured_albums(&v) {
                        push_album(al, "editorial", Some(shelf_label), &mut out.signals);
                    }
                }
                Ok(None) => {}
                Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => aborted = true,
                Err(CallAbort::Error(e)) => out.notes.push(e),
            }
        }

        // 6. Radio channels (24h cache): `radio/album`, `radio/track`, and
        //    filtered `radio/artist` (self-tracks capped at <= 2 per reply).
        if !aborted {
            if let Some(alb_seed) = rotate_slice(&seeds.album_seeds, seeds.pull_seed, 1).first() {
                match self.cached_get(
                    cache,
                    limiter,
                    budget,
                    now_s,
                    &mut vclock,
                    CacheTiers::QOBUZ_RADIO_ALBUM,
                    alb_seed,
                    "radio/album",
                    &[("album_id", alb_seed.as_str())],
                    &mut out.cache_hits,
                    &mut out.live_calls,
                ) {
                    Ok(Some(v)) => {
                        for t in radio_tracks_from(&v) {
                            push_track(t, "radio", &mut out.tracks, &mut out.signals);
                        }
                    }
                    Ok(None) => {}
                    Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => aborted = true,
                    Err(CallAbort::Error(e)) => out.notes.push(e),
                }
            }
        }

        if !aborted {
            if let Some(trk_seed) = rotate_slice(&seeds.track_seeds, seeds.pull_seed, 1).first() {
                match self.cached_get(
                    cache,
                    limiter,
                    budget,
                    now_s,
                    &mut vclock,
                    CacheTiers::QOBUZ_RADIO_TRACK,
                    trk_seed,
                    "radio/track",
                    &[("track_id", trk_seed.as_str())],
                    &mut out.cache_hits,
                    &mut out.live_calls,
                ) {
                    Ok(Some(v)) => {
                        for t in radio_tracks_from(&v) {
                            push_track(t, "radio", &mut out.tracks, &mut out.signals);
                        }
                    }
                    Ok(None) => {}
                    Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => aborted = true,
                    Err(CallAbort::Error(e)) => out.notes.push(e),
                }
            }
        }

        if !aborted {
            let radio_artists = rotate_slice(&seeds.artist_seeds, seeds.pull_seed.wrapping_add(1), 2);
            let lim = crate::qobuz::UPSTREAM_RADIO_LIMIT.to_string();
            for artist_seed in &radio_artists {
                match self.cached_get(
                    cache,
                    limiter,
                    budget,
                    now_s,
                    &mut vclock,
                    CacheTiers::QOBUZ_RADIO_ARTIST,
                    artist_seed,
                    "radio/artist",
                    &[
                        ("artist_id", artist_seed.as_str()),
                        ("limit", lim.as_str()),
                    ],
                    &mut out.cache_hits,
                    &mut out.live_calls,
                ) {
                    Ok(Some(v)) => {
                        let mut self_count = 0usize;
                        for t in radio_tracks_from(&v) {
                            if !t.artist_id.is_empty() && t.artist_id == *artist_seed {
                                if self_count >= RADIO_ARTIST_SELF_TRACK_CAP {
                                    continue;
                                }
                                self_count += 1;
                            }
                            push_track(t, "radio", &mut out.tracks, &mut out.signals);
                        }
                    }
                    Ok(None) => {}
                    Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => {
                        aborted = true;
                        break;
                    }
                    Err(CallAbort::Error(e)) => out.notes.push(e),
                }
            }
        }

        // 7. Score-before-expand: keep ALL unexpanded candidate albums in
        //    `out.albums`, and only call `album/get` (30d shared cache) for the
        //    top-scoring diverse albums (at most 1 per artist, <= SCORE_BEFORE_EXPAND_TOP_K).
        let mut ranked_candidates: Vec<(f32, usize)> = candidate_albums
            .iter()
            .enumerate()
            .map(|(idx, (al, ch))| (pre_score_candidate_album(al, ch, seeds), idx))
            .collect();
        ranked_candidates.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| candidate_albums[a.1].0.id.cmp(&candidate_albums[b.1].0.id))
        });

        let mut expanded_artists: HashSet<String> = HashSet::new();
        let mut to_expand: Vec<(usize, String)> = Vec::new();
        for &(_, idx) in &ranked_candidates {
            if to_expand.len() >= SCORE_BEFORE_EXPAND_TOP_K {
                break;
            }
            let (ref al, ref ch) = candidate_albums[idx];
            let akey = if !al.artist_id.is_empty() {
                al.artist_id.clone()
            } else {
                al.artist.to_ascii_lowercase()
            };
            if !akey.is_empty() && !expanded_artists.insert(akey) {
                continue;
            }
            to_expand.push((idx, ch.clone()));
        }

        if !aborted {
            for (idx, channel) in to_expand {
                let album_id = candidate_albums[idx].0.id.clone();
                match self.cached_get(
                    cache,
                    limiter,
                    budget,
                    now_s,
                    &mut vclock,
                    CacheTiers::QOBUZ_ALBUM,
                    &album_id,
                    "album/get",
                    &[("album_id", album_id.as_str())],
                    &mut out.cache_hits,
                    &mut out.live_calls,
                ) {
                    Ok(Some(v)) => {
                        // Refresh album metadata with full `album/get` details
                        // (release_type, product_type, label.albums_count, genre.path).
                        let full_album = parse_album_meta(&v);
                        if !full_album.id.is_empty() {
                            candidate_albums[idx].0 = full_album;
                        }
                        for t in album_tracks_from_reply(&v) {
                            push_track(t, &channel, &mut out.tracks, &mut out.signals);
                        }
                    }
                    Ok(None) => {}
                    Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => break,
                    Err(CallAbort::Error(e)) => out.notes.push(e),
                }
            }
        }

        // Preserve ALL unexpanded + expanded candidate albums in priority order.
        out.albums = ranked_candidates
            .into_iter()
            .map(|(_, idx)| candidate_albums[idx].0.clone())
            .collect();

        cache.flush();
        out
    }
}

fn canonical_artist_match_key(name: &str) -> String {
    let norm = resonance_metabrainz::normalize_name(name);
    norm.strip_prefix("the ").unwrap_or(&norm).trim().to_string()
}

fn alnum_artist_match_key(name: &str) -> String {
    canonical_artist_match_key(name)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn pick_best_artist_match(
    query: &str,
    candidates: &[crate::qobuz::RemoteArtist],
) -> Option<crate::qobuz::RemoteArtist> {
    let target = canonical_artist_match_key(query);
    if target.is_empty() {
        return None;
    }
    // 1. Exact normalized match, preferring the artist entry with the most albums.
    if let Some(exact) = candidates
        .iter()
        .filter(|a| !a.id.is_empty() && canonical_artist_match_key(&a.name) == target)
        .max_by_key(|a| a.albums_count)
    {
        return Some(exact.clone());
    }
    // 2. Exact punctuation-insensitive match (e.g. "Neu!" vs "Neu", "A.R. Kane" vs "AR Kane"),
    //    never arbitrary substring prefixes like "Can" -> "Candlemass".
    let target_alnum = alnum_artist_match_key(query);
    if target_alnum.len() >= 2 {
        if let Some(alnum) = candidates
            .iter()
            .filter(|a| !a.id.is_empty() && alnum_artist_match_key(&a.name) == target_alnum)
            .max_by_key(|a| a.albums_count)
        {
            return Some(alnum.clone());
        }
    }
    None
}

impl<'a> QobuzTasteProvider<'a> {
    /// Budgeted resolution of up to `max_leads` (default 3–5) triangulated
    /// unowned [`resonance_metabrainz::ArtistLead`]s via cached
    /// `qobuz/resolve` (30d positive / 14d negative on miss) + `catalog/search`
    /// + `artist/get?extra=albums` (7d cache).
    ///
    /// Keeps `resonance-metabrainz` 100% catalog-agnostic: MetaBrainz emits
    /// artist leads, and the active catalog provider (`QobuzTasteProvider`)
    /// resolves them to playable releases and emits generic `SimilarityEdge`s /
    /// `CreditLink`s under the originating provider IDs (`"listenbrainz"` /
    /// `"musicbrainz"`).
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_artist_leads(
        &self,
        leads: &[resonance_metabrainz::ArtistLead],
        seeds: &SeedSnapshot,
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
        max_leads: usize,
    ) -> ProviderOutput {
        let mut out = ProviderOutput {
            provider_id: PROVIDER_ID.to_string(),
            ..Default::default()
        };
        let cap = max_leads.min(resonance_metabrainz::MAX_ARTIST_LEADS_HARD_CAP);
        if cap == 0 || leads.is_empty() {
            return out;
        }
        let mut vclock = now_s.saturating_mul(1_000);
        let mut seen_albums: HashSet<String> = HashSet::new();
        let mut seen_tracks: HashSet<String> = HashSet::new();
        let mut resolved_count = 0usize;

        for lead in leads {
            if resolved_count >= cap {
                break;
            }
            let name = lead.artist_name.trim();
            let norm_key = resonance_metabrainz::normalize_name(name);
            if norm_key.is_empty() {
                continue;
            }

            // 1. Resolve artist name -> Qobuz artist_id via `qobuz/resolve`
            //    (30d positive / 14d negative cache on miss).
            let mut aborted = false;
            let resolved_artist: Option<(String, String)> = match cache.get_or_fetch(
                CacheTiers::QOBUZ_RESOLVE,
                &norm_key,
                now_s,
                || {
                    let t0 = self.now_ms(&mut vclock);
                    if limiter.lock().expect("limiter lock").circuit_state(t0) == CircuitState::Open
                    {
                        aborted = true;
                        return Err("circuit breaker open".to_string());
                    }
                    if !budget.try_consume() {
                        aborted = true;
                        return Err("discovery budget exhausted".to_string());
                    }
                    let slot = loop {
                        let t = self.now_ms(&mut vclock);
                        match limiter.lock().expect("limiter lock").try_acquire(t) {
                            AcquireOutcome::Granted => {
                                break LimiterSlotGuard {
                                    limiter,
                                    released: false,
                                };
                            }
                            AcquireOutcome::Wait { wait_ms } => {
                                if self.sleep_on_wait {
                                    std::thread::sleep(Duration::from_millis(wait_ms.min(2_000)));
                                } else {
                                    vclock = vclock.saturating_add(wait_ms.max(1));
                                }
                            }
                            AcquireOutcome::CircuitOpen { .. } => {
                                aborted = true;
                                return Err("circuit breaker open".to_string());
                            }
                        }
                    };

                    let res = self.api.get_raw("catalog/search", &[("query", name), ("limit", "5")]);
                    let done_ms = self.now_ms(&mut vclock);
                    match res {
                        Ok(body) => {
                            slot.release_success(done_ms);
                            out.live_calls += 1;
                            let v: serde_json::Value = serde_json::from_str(&body)
                                .map_err(|e| format!("catalog/search: {e}"))?;
                            let artists = parse_artist_similar(&v);
                            if let Some(best) = pick_best_artist_match(name, &artists) {
                                let stored = serde_json::json!({
                                    "artist_id": best.id,
                                    "name": best.name,
                                });
                                Ok(Some(stored.to_string()))
                            } else {
                                // Negative-cache miss for 14 days so unresolvable
                                // leads are not re-searched every refresh.
                                Ok(None)
                            }
                        }
                        Err(e) if is_not_found_error(&e) => {
                            slot.release_status(done_ms, 404);
                            out.live_calls += 1;
                            Ok(None)
                        }
                        Err(e) => {
                            if let Some(code) = http_status_from_error(&e) {
                                slot.release_status(done_ms, code);
                            } else {
                                slot.release_network_error(done_ms);
                            }
                            out.live_calls += 1;
                            Err(format!("catalog/search: {e}"))
                        }
                    }
                },
            ) {
                Ok(fetch) => {
                    if fetch.from_cache {
                        out.cache_hits += 1;
                    }
                    match fetch.lookup {
                        CacheLookup::Hit(body) => serde_json::from_str::<serde_json::Value>(&body)
                            .ok()
                            .and_then(|v| {
                                let id = v.get("artist_id")?.as_str()?.trim().to_string();
                                let n = v
                                    .get("name")
                                    .and_then(|x| x.as_str())
                                    .unwrap_or(name)
                                    .to_string();
                                if id.is_empty() { None } else { Some((id, n)) }
                            }),
                        CacheLookup::Miss | CacheLookup::Absent => None,
                    }
                }
                Err(e) => {
                    if aborted {
                        break;
                    }
                    out.notes.push(e);
                    None
                }
            };

            let Some((artist_qid, _artist_name)) = resolved_artist else {
                continue;
            };
            if seeds.owned_artist_ids.contains(&artist_qid) {
                continue;
            }
            resolved_count += 1;

            // 2. Emit generic co-listen / band-connection signals under their
            //    originating provider IDs (`listenbrainz` / `musicbrainz`).
            let has_lb = lead
                .providers
                .iter()
                .any(|p| p == resonance_metabrainz::PROVIDER_LISTENBRAINZ);
            if has_lb {
                let lb_sigs = out
                    .extra_provider_signals
                    .entry(resonance_metabrainz::PROVIDER_LISTENBRAINZ.to_string())
                    .or_default();
                for seed_qid in &lead.seed_local_artist_ids {
                    if !seed_qid.is_empty() && seed_qid != &artist_qid {
                        lb_sigs.similarity_edges.push(SavedSimilarity {
                            seed: SavedEntityRef::Artist {
                                qid: seed_qid.clone(),
                            },
                            candidate: SavedEntityRef::Artist {
                                qid: artist_qid.clone(),
                            },
                            weight: lead.max_score.clamp(0.2, 0.95),
                            kind: SimilarityKind::CoListen,
                        });
                    }
                }
            }
            if let Some(ref member) = lead.via_band_member {
                let mb_sigs = out
                    .extra_provider_signals
                    .entry(resonance_metabrainz::PROVIDER_MUSICBRAINZ.to_string())
                    .or_default();
                mb_sigs.credits.push(SavedCredit {
                    target: SavedEntityRef::Artist {
                        qid: artist_qid.clone(),
                    },
                    person_name: member.clone(),
                    role: CreditRole::BandMember,
                    via_artist_name: lead.seed_artist_names.first().cloned(),
                });
            }

            // 3. Fetch artist's discography via cached `artist/get?extra=albums` (7d).
            let channel = if lead.via_band_member.is_some() && !has_lb {
                "band_connection"
            } else {
                "co_listen"
            };
            match self.cached_get(
                cache,
                limiter,
                budget,
                now_s,
                &mut vclock,
                CacheTiers::QOBUZ_ARTIST,
                &artist_qid,
                "artist/get",
                &[("artist_id", artist_qid.as_str()), ("extra", "albums")],
                &mut out.cache_hits,
                &mut out.live_calls,
            ) {
                Ok(Some(v)) => {
                    let albums: Vec<RemoteAlbum> = parse_artist_albums(&v)
                        .into_iter()
                        .filter(|al| !al.id.is_empty() && !seeds.owned_album_ids.contains(&al.id))
                        .take(4)
                        .collect();
                    let top_album_id = albums.first().map(|a| a.id.clone());
                    for al in albums {
                        if !al.label.trim().is_empty() {
                            out.signals.labels.push(LabelMetadata {
                                label_key: al.label.clone(),
                                total_releases: (al.label_albums_count > 0)
                                    .then_some(al.label_albums_count),
                                parent_group: None,
                                is_conglomerate: None,
                            });
                        }
                        out.signals.provenance.push(SavedProvenance {
                            target: SavedEntityRef::Album { qid: al.id.clone() },
                            channel: channel.to_string(),
                            editorial_shelf: None,
                        });
                        if seen_albums.insert(al.id.clone()) {
                            out.albums.push(al);
                        }
                    }
                    // Expand the top album via cached `album/get` (30d) if budget allows
                    // so the new artist also gets playable track candidates immediately.
                    if let Some(alb_id) = top_album_id {
                        match self.cached_get(
                            cache,
                            limiter,
                            budget,
                            now_s,
                            &mut vclock,
                            CacheTiers::QOBUZ_ALBUM,
                            &alb_id,
                            "album/get",
                            &[("album_id", alb_id.as_str())],
                            &mut out.cache_hits,
                            &mut out.live_calls,
                        ) {
                            Ok(Some(av)) => {
                                for t in album_tracks_from_reply(&av) {
                                    if t.id.is_empty()
                                        || !t.streamable
                                        || seeds.owned_track_ids.contains(&t.id)
                                    {
                                        continue;
                                    }
                                    out.signals.provenance.push(SavedProvenance {
                                        target: SavedEntityRef::Track { qid: t.id.clone() },
                                        channel: channel.to_string(),
                                        editorial_shelf: None,
                                    });
                                    if seen_tracks.insert(t.id.clone()) {
                                        out.tracks.push(t);
                                    }
                                }
                            }
                            Ok(None) => {}
                            Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => break,
                            Err(CallAbort::Error(e)) => out.notes.push(e),
                        }
                    }
                }
                Ok(None) => {}
                Err(CallAbort::BudgetExhausted | CallAbort::CircuitOpen) => break,
                Err(CallAbort::Error(e)) => out.notes.push(e),
            }
        }

        cache.flush();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::CandidatePool;
    use crate::stub::{self, StubUpstream};
    use resonance_search::HostKind;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "resonance-qobuz-provider-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn fixture(name: &str) -> String {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("could not read fixture {}: {e}", path.display()))
    }

    #[test]
    fn performers_parser_extracts_producers_composers_engineers_and_collaborators() {
        let raw = "Djrum, MainArtist, Producer - Felix Manuel, Composer, Lyricist, Arranger - \
                   Zosia Jagodzinska, Composer - Evren Göknar, StudioPersonnel, Mastering Engineer - \
                   FRANKIE BEVERLY, FeaturedArtist, Composer";
        let credits = parse_performers(raw, "Felix Manuel");
        assert!(credits.contains(&("Djrum".to_string(), CreditRole::Producer)));
        assert!(credits.contains(&("Felix Manuel".to_string(), CreditRole::Composer)));
        assert!(credits.contains(&("Felix Manuel".to_string(), CreditRole::Collaborator)));
        assert!(credits.contains(&("Zosia Jagodzinska".to_string(), CreditRole::Composer)));
        assert!(credits.contains(&("Evren Göknar".to_string(), CreditRole::Engineer)));
        assert!(credits.contains(&("FRANKIE BEVERLY".to_string(), CreditRole::Collaborator)));
        assert!(credits.contains(&("FRANKIE BEVERLY".to_string(), CreditRole::Composer)));
        // Deduplicated: Felix Manuel Composer appears only once despite also being in `composer`.
        let fm_comp = credits
            .iter()
            .filter(|(n, r)| n == "Felix Manuel" && *r == CreditRole::Composer)
            .count();
        assert_eq!(fm_comp, 1);
    }

    #[test]
    fn captured_live_qobuz_fixtures_parse_all_metadata_cleanly() {
        // 1. genre/list
        let gl: serde_json::Value = serde_json::from_str(&fixture("qobuz_genre_list.json")).unwrap();
        let genres = parse_genre_list(&gl);
        assert_eq!(genres.get(&64).map(String::as_str), Some("Electronic"));
        assert_eq!(genres.get(&112).map(String::as_str), Some("Pop/Rock"));
        assert_eq!(genres.get(&10).map(String::as_str), Some("Klassiek"));

        // 2. label/get
        let lg: serde_json::Value = serde_json::from_str(&fixture("qobuz_label_get.json")).unwrap();
        let (label, label_albums) = parse_label_get(&lg);
        assert_eq!(label.id, "6660130");
        assert_eq!(label.name, "Houndstooth");
        assert!(label.albums_count > 0);
        assert!(!label_albums.is_empty());
        assert_eq!(label_albums[0].label_id, "6660130");
        assert!(label_albums[0].label_albums_count > 0);
        assert!(!label_albums[0].genre_path.is_empty());
        assert!(!label_albums[0].upc.is_empty());

        // 3. artist/getSimilarArtists
        let sa: serde_json::Value =
            serde_json::from_str(&fixture("qobuz_artist_similar.json")).unwrap();
        let similar = parse_artist_similar(&sa);
        assert_eq!(similar.len(), 4);
        assert_eq!(similar[0].name, "Squarepusher");
        assert_eq!(similar[0].id, "53272");
        assert!(similar[0].albums_count > 0);

        // 4. radio/album & radio/track
        let ra: serde_json::Value = serde_json::from_str(&fixture("qobuz_radio_album.json")).unwrap();
        let ra_tracks = radio_tracks_from(&ra);
        assert_eq!(ra_tracks.len(), 4);
        assert!(!ra_tracks[0].artist.is_empty());
        assert!(!ra_tracks[0].isrc.is_empty());
        assert!(!ra_tracks[0].genre_path.is_empty());
        assert!(ra_tracks[0].streamable);

        let rt: serde_json::Value = serde_json::from_str(&fixture("qobuz_radio_track.json")).unwrap();
        let rt_tracks = radio_tracks_from(&rt);
        assert_eq!(rt_tracks.len(), 4);
        assert!(!rt_tracks[0].artist.is_empty());

        // 5. album/getFeatured
        let ft: serde_json::Value =
            serde_json::from_str(&fixture("qobuz_album_featured.json")).unwrap();
        let featured = parse_featured_albums(&ft);
        assert_eq!(featured.len(), 3);
        assert_eq!(featured[0].genre_path.first().copied(), Some(64));
        assert!(featured[0].label_albums_count > 0);
    }

    #[test]
    fn paginated_favorites_and_count_keyed_playlist_cache_work_offline() {
        let dir = temp_dir("paginated-sync");
        let cache = ApiCache::new(dir.clone());

        // Page 1 (150 tracks, total 152) and Page 2 (2 tracks)
        let make_tracks = |start: usize, n: usize| -> Vec<serde_json::Value> {
            (start..start + n)
                .map(|i| {
                    serde_json::json!({
                        "id": i,
                        "title": format!("Track {i}"),
                        "duration": 200,
                        "streamable": true,
                        "isrc": format!("USRC2400{i:04}"),
                        "performers": "Ada, MainArtist, Producer",
                        "performer": {"id": 100 + i, "name": format!("Artist {i}")},
                        "album": {
                            "id": format!("alb-{i}"),
                            "title": format!("Album {i}"),
                            "tracks_count": 10,
                            "genre": {"id": 67, "name": "Drum 'n' bass", "path": [64, 67]},
                            "label": {"id": 77, "name": "Tiny Tape", "albums_count": 18}
                        }
                    })
                })
                .collect()
        };
        let page1 = serde_json::json!({
            "tracks": {"total": 152, "limit": 150, "offset": 0, "items": make_tracks(1, 150)}
        })
        .to_string();
        let page2 = serde_json::json!({
            "tracks": {"total": 152, "limit": 150, "offset": 150, "items": make_tracks(151, 2)}
        })
        .to_string();
        let albums_page = serde_json::json!({
            "albums": {"total": 1, "limit": 150, "offset": 0, "items": [{
                "id": "saved-alb-1",
                "title": "Saved Unexpanded",
                "tracks_count": 9,
                "upc": "1234567890",
                "artist": {"id": 500, "name": "Unexpanded Artist", "albums_count": 5},
                "genre": {"id": 65, "name": "Ambient", "path": [64, 65]},
                "label": {"id": 88, "name": "Erased Tapes", "albums_count": 120}
            }]}
        })
        .to_string();
        let artists_page = serde_json::json!({
            "artists": {"total": 1, "limit": 150, "offset": 0, "items": [{
                "id": 900,
                "name": "Followed Only",
                "albums_count": 12
            }]}
        })
        .to_string();
        let playlists_page = serde_json::json!({
            "playlists": {"items": [{
                "id": 42,
                "name": "Late Night",
                "tracks_count": 2,
                "owner": {"name": "listener"}
            }]}
        })
        .to_string();
        let playlist_tracks = serde_json::json!({
            "tracks": {"items": make_tracks(500, 2)}
        })
        .to_string();

        let stub = StubUpstream::new()
            .route("type=tracks&limit=150&offset=0", page1)
            .route("type=tracks&limit=150&offset=150", page2)
            .route("type=albums", albums_page)
            .route("type=artists", artists_page)
            .route("playlist/getUserPlaylists", playlists_page)
            .route("playlist/get", playlist_tracks);
        let api = stub::api("app", Some("tok"), &stub);

        let lib1 = QobuzLibrary::load_with_cache(&api, &cache, 1_000);
        assert_eq!(lib1.tracks.len(), 152, "paginated across both pages");
        assert_eq!(lib1.albums.len(), 1);
        assert_eq!(lib1.artists.len(), 1);
        assert_eq!(lib1.playlist_tracks.len(), 1);
        assert_eq!(lib1.playlist_tracks[0].1.len(), 2);
        let pl_calls_first = stub
            .asked()
            .iter()
            .filter(|a| a.url.contains("playlist/get?"))
            .count();
        assert_eq!(pl_calls_first, 1);

        // Second load with same playlist tracks_count=2 costs 0 playlist/get calls!
        let lib2 = QobuzLibrary::load_with_cache(&api, &cache, 1_100);
        assert_eq!(lib2.playlist_tracks.len(), 1);
        let pl_calls_second = stub
            .asked()
            .iter()
            .filter(|a| a.url.contains("playlist/get?"))
            .count();
        assert_eq!(
            pl_calls_second, 1,
            "unchanged playlist must be served from count-keyed cache with 0 extra calls"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn qobuz_provider_routes_through_cache_limiter_budget_and_caps_radio_self_tracks() {
        let dir = temp_dir("provider-full");
        let cache = ApiCache::new(dir.clone());
        let limiter = Mutex::new(HostRateLimiter::for_host(HostKind::QobuzDiscovery));

        // Radio artist reply containing 5 tracks by the seed artist (902548) + 2 by other artists.
        let radio_artist_body = serde_json::json!({
            "algorithm": "radio",
            "tracks": {
                "items": [
                    {"id": 1001, "title": "Self 1", "duration": 200, "artists": [{"id": 902548, "name": "Djrum"}], "album": {"id": "ra1", "title": "A1", "genre": {"id": 65, "name": "Ambient", "path": [64, 65]}, "label": {"id": 1, "name": "Houndstooth"}}},
                    {"id": 1002, "title": "Self 2", "duration": 200, "artists": [{"id": 902548, "name": "Djrum"}], "album": {"id": "ra1", "title": "A1", "genre": {"id": 65, "name": "Ambient", "path": [64, 65]}, "label": {"id": 1, "name": "Houndstooth"}}},
                    {"id": 1003, "title": "Self 3", "duration": 200, "artists": [{"id": 902548, "name": "Djrum"}], "album": {"id": "ra1", "title": "A1", "genre": {"id": 65, "name": "Ambient", "path": [64, 65]}, "label": {"id": 1, "name": "Houndstooth"}}},
                    {"id": 1004, "title": "Self 4", "duration": 200, "artists": [{"id": 902548, "name": "Djrum"}], "album": {"id": "ra1", "title": "A1", "genre": {"id": 65, "name": "Ambient", "path": [64, 65]}, "label": {"id": 1, "name": "Houndstooth"}}},
                    {"id": 2001, "title": "Other 1", "duration": 210, "artists": [{"id": 7777, "name": "Brand New Artist"}], "album": {"id": "ra2", "title": "A2", "genre": {"id": 65, "name": "Ambient", "path": [64, 65]}, "label": {"id": 2, "name": "Niche Wax"}}}
                ]
            }
        })
        .to_string();

        let artist_albums_body = serde_json::json!({
            "id": 53272,
            "name": "Squarepusher",
            "albums_count": 98,
            "albums": {
                "items": [{
                    "id": "sq-alb-1",
                    "title": "Ultravisitor",
                    "tracks_count": 15,
                    "release_type": "album",
                    "product_type": "album",
                    "genre": {"id": 67, "name": "Drum 'n' bass", "path": [64, 67]},
                    "label": {"id": 10, "name": "Warp Records", "albums_count": 400},
                    "release_date_original": "2004-03-08"
                }]
            }
        })
        .to_string();

        let album_suggest_body = serde_json::json!({
            "albums": {
                "items": [
                    {
                        "id": "sug-indie-1",
                        "title": "Micro Indie Gem",
                        "tracks_count": 10,
                        "release_type": "album",
                        "product_type": "album",
                        "artist": {"id": 8888, "name": "Unheard Indie"},
                        "genre": {"id": 65, "name": "Ambient", "path": [64, 65]},
                        "label": {"id": 99, "name": "Tiny Cassette", "albums_count": 12},
                        "release_date_original": "2024-01-10"
                    },
                    {
                        "id": "sug-major-2",
                        "title": "Major Pop",
                        "tracks_count": 10,
                        "release_type": "album",
                        "product_type": "album",
                        "artist": {"id": 902548, "name": "Djrum"},
                        "genre": {"id": 112, "name": "Pop/Rock", "path": [112]},
                        "label": {"id": 100, "name": "Universal Music UK", "albums_count": 9000},
                        "release_date_original": "2024-01-10"
                    }
                ]
            }
        })
        .to_string();

        let album_get_body = serde_json::json!({
            "id": "sug-indie-1",
            "title": "Micro Indie Gem",
            "tracks_count": 10,
            "release_type": "album",
            "product_type": "album",
            "artist": {"id": 8888, "name": "Unheard Indie", "albums_count": 3},
            "genre": {"id": 65, "name": "Ambient", "path": [64, 65]},
            "label": {"id": 99, "name": "Tiny Cassette", "albums_count": 12},
            "release_date_original": "2024-01-10",
            "tracks": {
                "items": [{
                    "id": 99001,
                    "title": "Opening Drift",
                    "duration": 240,
                    "streamable": true,
                    "isrc": "GBIND2400001",
                    "performers": "Unheard Indie, MainArtist - Sam Producer, Producer"
                }]
            }
        })
        .to_string();

        let stub = StubUpstream::new()
            .route("genre/list", fixture("qobuz_genre_list.json"))
            .route("label/get", fixture("qobuz_label_get.json"))
            .route("artist/getSimilarArtists", fixture("qobuz_artist_similar.json"))
            .route("artist/get?", artist_albums_body)
            .route("album/suggest", album_suggest_body)
            .route("album/getFeatured", fixture("qobuz_album_featured.json"))
            .route("radio/album", fixture("qobuz_radio_album.json"))
            .route("radio/track", fixture("qobuz_radio_track.json"))
            .route("radio/artist", radio_artist_body)
            .route("album/get?app_id=app&album_id=sug-indie-1", album_get_body)
            .route_fail("album/get?", "HTTP 404 No result matching given argument");

        let api = stub::api("app", Some("tok"), &stub);
        let provider = QobuzTasteProvider::without_sleep(&api);

        let mut owned_artists = HashSet::new();
        owned_artists.insert("902548".to_string());
        let mut liked_genres = HashMap::new();
        liked_genres.insert("ambient".to_string(), 1.0);
        let seeds = SeedSnapshot {
            album_seeds: vec!["i652ck8sys9gc".to_string()],
            artist_seeds: vec!["902548".to_string()],
            track_seeds: vec!["318712270".to_string()],
            niche_label_seeds: vec![LabelSeed {
                label_id: "6660130".to_string(),
                label_name: "Houndstooth".to_string(),
                albums_count: 320,
                priority: 0.8,
            }],
            root_genre_ids: vec![64],
            owned_track_ids: HashSet::new(),
            owned_album_ids: HashSet::new(),
            owned_artist_ids: owned_artists,
            liked_genres,
            liked_labels: HashMap::new(),
            pull_seed: 0,
        };

        // First pull: live calls stay strictly inside the 20-miss budget.
        let mut budget1 = PullBudget::qobuz_discovery();
        let out1 = provider.discover(&seeds, &cache, &limiter, &mut budget1, 10_000);
        assert!(out1.live_calls <= 20, "live_calls={} exceeded budget", out1.live_calls);
        assert_eq!(out1.genre_parents.get(&64).map(String::as_str), Some("Electronic"));
        assert!(!out1.albums.is_empty(), "candidate albums collected");
        assert!(!out1.tracks.is_empty(), "candidate tracks collected");
        assert!(!out1.signals.similarity_edges.is_empty(), "similar artist edges emitted");
        assert!(
            out1.signals.credits.iter().any(|c| c.person_name == "Sam Producer" && c.role == CreditRole::Producer),
            "performers parsed into Producer CreditLink"
        );
        // Verify radio/artist self-track cap <= 2 for seed artist 902548!
        let self_radio_tracks = out1
            .tracks
            .iter()
            .filter(|t| matches!(t.id.as_str(), "1001" | "1002" | "1003" | "1004"))
            .count();
        assert_eq!(
            self_radio_tracks, RADIO_ARTIST_SELF_TRACK_CAP,
            "radio/artist must cap seed-artist self-tracks at 2"
        );
        // Score-before-expand ranks unheard niche indie gem above owned-artist major album.
        let pos_indie = out1.albums.iter().position(|a| a.id == "sug-indie-1").unwrap();
        let pos_major = out1.albums.iter().position(|a| a.id == "sug-major-2").unwrap();
        assert!(pos_indie < pos_major, "unheard niche indie album should outrank known-artist major");

        let total_calls_after_first = stub.times_asked();

        // Second pull with same seeds inside cache TTL: 0 live calls (100% cache + negative cache hits)!
        let mut budget2 = PullBudget::qobuz_discovery();
        let out2 = provider.discover(&seeds, &cache, &limiter, &mut budget2, 10_060);
        assert_eq!(out2.live_calls, 0, "second pull inside TTL must make 0 live calls");
        assert_eq!(budget2.spent(), 0);
        assert_eq!(stub.times_asked(), total_calls_after_first);
        assert!(out2.cache_hits > 0);

        // Persistent candidate pool round-trips and prunes aged/fatigued items.
        let pool_path = dir.join("candidates-u1.json");
        let mut pool = CandidatePool::new("u1");
        pool.merge_output(&out1, &HashSet::new(), &HashSet::new(), 10_000);
        assert!(!pool.tracks.is_empty());
        assert!(!pool.albums.is_empty());
        pool.save_to(&pool_path).expect("atomic save");
        let mut reloaded = CandidatePool::load_from(&pool_path).expect("reload");
        assert_eq!(reloaded.tracks.len(), pool.tracks.len());
        assert_eq!(reloaded.albums.len(), pool.albums.len());
        assert_eq!(reloaded.genre_parents.get(&64).map(String::as_str), Some("Electronic"));

        // Newly owned tracks/albums are evicted from the existing pool on merge.
        let mut owned_t = HashSet::new();
        let mut owned_a = HashSet::new();
        if let Some(first_t) = reloaded.tracks.first() {
            owned_t.insert(first_t.track.id.clone());
        }
        if let Some(first_a) = reloaded.albums.first() {
            owned_a.insert(first_a.album.id.clone());
        }
        reloaded.merge_output(&ProviderOutput::default(), &owned_t, &owned_a, 10_200);
        assert!(reloaded.tracks.iter().all(|t| !owned_t.contains(&t.track.id)));
        assert!(reloaded.albums.iter().all(|a| !owned_a.contains(&a.album.id)));

        // After 31 days without refresh, old candidates expire cleanly.
        reloaded.prune(10_000 + crate::providers::CANDIDATE_MAX_AGE_S + 1);
        assert!(reloaded.tracks.is_empty());
        assert!(reloaded.albums.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_status_parser_never_misclassifies_ports_or_ids_and_radio_honors_rights() {
        assert_eq!(http_status_from_error("HTTP 404: No result"), Some(404));
        assert_eq!(http_status_from_error("HTTP 429: Too Many Requests"), Some(429));
        assert_eq!(http_status_from_error("status 503 service unavailable"), Some(503));
        assert_eq!(
            http_status_from_error(
                "https://www.qobuz.com:443/api.json/0.2/label/get?label_id=503: Connection Failed"
            ),
            None,
            "port :443 and label_id=503 in transport errors must never parse as HTTP status codes"
        );
        assert_eq!(
            http_status_from_error("album/get?album_id=404: timed out after 500 ms"),
            None,
            "album_id=404 must never be negative-cached as HTTP 404"
        );
        assert!(!is_not_found_error("https://qobuz.com:443/album/404: dns failure"));

        // radio_tracks_from honors rights.streamable = false and rights.hires_streamable = true.
        let radio = serde_json::json!({
            "tracks": {
                "items": [
                    {
                        "id": 1,
                        "title": "Unstreamable Radio",
                        "duration": 200,
                        "rights": {"streamable": false, "hires_streamable": false},
                        "artists": [{"id": 10, "name": "A"}]
                    },
                    {
                        "id": 2,
                        "title": "HiRes Radio",
                        "duration": 200,
                        "rights": {"streamable": true, "hires_streamable": true},
                        "audio_info": {"maximum_bit_depth": 24},
                        "artists": [{"id": 11, "name": "B"}]
                    }
                ]
            }
        });
        let parsed = radio_tracks_from(&radio);
        assert_eq!(parsed.len(), 2);
        assert!(!parsed[0].streamable, "rights.streamable: false must be honored");
        assert!(parsed[1].streamable);
        assert!(parsed[1].hires, "rights.hires_streamable: true must set hires");
    }

    #[test]
    fn malformed_200_never_poisons_cache_and_open_circuit_never_burns_budget() {
        let dir = temp_dir("malformed-and-circuit");
        let cache = ApiCache::new(dir.clone());
        let limiter = Mutex::new(HostRateLimiter::for_host(HostKind::QobuzDiscovery));

        let stub = StubUpstream::new()
            .route("genre/list", "<html>Captive Portal</html>");
        let api = stub::api("app", Some("tok"), &stub);
        let provider = QobuzTasteProvider::without_sleep(&api);

        let seeds = SeedSnapshot {
            album_seeds: vec![],
            artist_seeds: vec![],
            track_seeds: vec![],
            ..Default::default()
        };
        let mut budget = PullBudget::qobuz_discovery();
        let out = provider.discover(&seeds, &cache, &limiter, &mut budget, 10_000);
        assert!(!out.notes.is_empty(), "malformed HTML should be reported as a note");
        assert_eq!(
            cache.get(CacheTiers::QOBUZ_GENRE_LIST, "root", 10_001),
            CacheLookup::Absent,
            "malformed 200 HTML must NOT poison ApiCache"
        );
        assert_eq!(limiter.lock().unwrap().in_flight(), 0);

        // Trip the circuit breaker; subsequent discover must spend 0 budget tokens!
        {
            let mut l = limiter.lock().unwrap();
            assert_eq!(l.try_acquire(10_000_500), AcquireOutcome::Granted);
            l.release_status(10_000_550, 429, None, None, None);
        }
        let mut budget_open = PullBudget::qobuz_discovery();
        let _ = provider.discover(&seeds, &cache, &limiter, &mut budget_open, 10_001);
        assert_eq!(
            budget_open.spent(),
            0,
            "open circuit breaker must not consume per-refresh PullBudget tokens"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
