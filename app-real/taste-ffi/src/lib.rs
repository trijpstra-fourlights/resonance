//! The Kotlin/Android face of `resonance-taste`.
//!
//! This crate holds no scoring logic: it converts the records the phone sends
//! into the engine's model, calls the engine, and converts the answers back.
//! The Kotlin generated from it (`taste-ffi/bindgen.sh`) is checked in under
//! `android/taste/src/main/java/com/resonance/music/taste/ffi/`, in the `:taste`
//! Android library module the phone app and the published AAR share.

uniffi::setup_scaffolding!();

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use resonance_taste as rt;

// ── records ─────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, uniffi::Record)]
pub struct Track {
    pub id: i32,
    pub qobuz_id: String,
    pub title: String,
    pub artist_id: i32,
    pub album_id: i32,
    pub genre: String,
    pub parent_genre: String,
    pub label: String,
    pub year: i32,
    pub duration_s: i32,
    pub hires: bool,
    pub plays: i32,
    pub cover: Option<String>,
    pub in_library: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Album {
    pub id: i32,
    pub qobuz_id: String,
    pub title: String,
    pub artist_id: i32,
    pub genre: String,
    pub parent_genre: String,
    pub label: String,
    pub year: i32,
    pub hires: bool,
    pub track_ids: Vec<i32>,
    pub plays: i32,
    pub popularity: f64,
    pub cover: Option<String>,
    pub tracks_count: i32,
    pub release_type: String,
    pub product_type: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Artist {
    pub id: i32,
    pub qobuz_id: String,
    pub name: String,
    pub main_genre: String,
    pub plays: i32,
    pub cover: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CatalogData {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
}

#[derive(Clone, Copy, Debug, uniffi::Enum)]
pub enum PlaySource {
    Library,
    Suggestion,
    Search,
    LibrarySeed,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct PlayEvent {
    pub track_id: i32,
    pub age_s: i64,
    pub completed: bool,
    pub source: PlaySource,
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct RatingSettings {
    pub rolling_day_count: i32,
    pub launched_at_decay_day_count: i64,
    pub max_launches: i32,
    pub max_plays: i32,
    pub last_launch_weight: i32,
    pub launch_count_weight: i32,
    pub play_count_weight: i32,
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct Tuning {
    pub exploration_share: f32,
    pub already_played_penalty: f32,
    pub novelty_weight: f32,
    pub diversity_weight: f32,
    pub upstream_track_bonus: f32,
    pub max_per_artist: i32,
    pub album_already_played_penalty: f32,
    pub album_upstream_bonus: f32,
    pub max_albums_per_artist: i32,
    pub include_eps_in_albums: bool,
    pub album_level_new_discoveries: bool,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum Reason {
    UpstreamTrack,
    LabelReturning { label: String },
    ArtistPlayed { artist: String },
    Era { decade: i32 },
    GenreAffinity { genre: String, affinity: f32 },
    OutsideUsual,
    PopularInCatalogue,
    CatalogueRelease,
    StretchOutside,
    StretchFromQobuzTrack,
    UpstreamRelease,
    ReleaseLabelReturning { label: String },
    ReleaseArtistPlayed { artist: String },
    ReleaseEra { decade: i32 },
    ReleaseGenreAffinity { genre: String, affinity: f32 },
    ReleaseTracksToExplore { count: i32 },
    LessLikeWavedAway,
    StretchFromQobuzRelease,
    WholeReleaseOfTrack,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Suggestion {
    pub track_id: i32,
    pub score: f32,
    pub reasons: Vec<Reason>,
    pub exploratory: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AlbumSuggestion {
    pub album_id: i32,
    pub score: f32,
    pub reasons: Vec<Reason>,
    pub exploratory: bool,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum ShelfEntry {
    Track {
        track_id: i32,
        suggestion: Suggestion,
    },
    Release {
        album_id: i32,
        track_ids: Vec<i32>,
        first_track_id: i32,
        reason: Reason,
        exploratory: bool,
    },
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct RatedItem {
    pub track_id: i32,
    pub rating: i32,
    pub breakdown: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Weight {
    pub key: String,
    pub value: f32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ArtistWeight {
    pub artist_id: i32,
    pub value: f32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct EraWeight {
    pub decade: i32,
    pub value: f32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Profile {
    pub genre: Vec<Weight>,
    pub parent: Vec<Weight>,
    pub artist: Vec<ArtistWeight>,
    pub label: Vec<Weight>,
    pub era: Vec<EraWeight>,
    pub plays: i32,
    pub window_plays: i32,
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct Window {
    pub start: i32,
    pub end: i32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SeedPlan {
    pub albums: Vec<String>,
    pub artists: Vec<String>,
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct Constants {
    pub rolling_window_days: i64,
    pub launch_decay_days: i64,
    pub max_launches: i32,
    pub max_plays: i32,
    pub last_launch_weight: i32,
    pub launch_count_weight: i32,
    pub play_count_weight: i32,
    pub rating_ceiling: f32,
    pub suggestion_limit_history: i32,
    pub suggestion_limit_mix: i32,
    pub suggestion_batch: i32,
    pub autoplay_limit: i32,
    pub tracks_to_analyse: i32,
    pub listened_window: i32,
    pub radio_seeds_per_kind: i32,
    pub rating_history_page: i32,
    pub play_history_page: i32,
    pub mix_artist_pool: i32,
    pub mix_tracks_per_artist: i32,
    pub played_track_query_cap: i32,
    pub album_suggestion_limit: i32,
    pub album_dial_size: i32,
    pub max_albums_per_artist: i32,
    pub max_per_artist: i32,
    pub artists_to_unlock: i32,
    pub suggestion_pages_kept: i32,
    pub exclude_queued_tracks: bool,
    pub exclude_seed_tracks: bool,
    pub exploration_share: f32,
    pub max_exploration: f32,
    pub already_played_penalty: f32,
    pub novelty_weight: f32,
    pub diversity_weight: f32,
    pub upstream_novelty_weight: f32,
    pub album_already_played_penalty: f32,
    pub album_upstream_bonus: f32,
    pub album_unplayable_penalty: f32,
    pub waved_away_artist_penalty: f32,
    pub waved_away_genre_penalty: f32,
}

// ── conversions into the engine model ───────────────────────────────────────

fn to_track(t: Track) -> rt::Track {
    rt::Track {
        id: t.id.max(0) as usize,
        qobuz_id: t.qobuz_id,
        title: t.title,
        artist_id: t.artist_id.max(0) as usize,
        album_id: t.album_id.max(0) as usize,
        genre: t.genre,
        parent_genre: t.parent_genre,
        label: t.label,
        year: t.year.clamp(0, u16::MAX as i32) as u16,
        duration_s: t.duration_s.max(0) as u32,
        hires: t.hires,
        plays: t.plays.max(0) as u32,
        cover: t.cover,
        in_library: t.in_library,
    }
}

fn to_album(a: Album) -> rt::Album {
    rt::Album {
        id: a.id.max(0) as usize,
        qobuz_id: a.qobuz_id,
        title: a.title,
        artist_id: a.artist_id.max(0) as usize,
        genre: a.genre,
        parent_genre: a.parent_genre,
        label: a.label,
        year: a.year.clamp(0, u16::MAX as i32) as u16,
        hires: a.hires,
        track_ids: a
            .track_ids
            .iter()
            .filter(|i| **i >= 0)
            .map(|i| *i as usize)
            .collect(),
        plays: a.plays.max(0) as u32,
        popularity: a.popularity,
        cover: a.cover,
        tracks_count: a.tracks_count.max(0) as u32,
        release_type: a.release_type,
        product_type: a.product_type,
    }
}

fn to_artist(a: Artist) -> rt::Artist {
    rt::Artist {
        id: a.id.max(0) as usize,
        qobuz_id: a.qobuz_id,
        name: a.name,
        main_genre: a.main_genre,
        plays: a.plays.max(0) as u32,
        cover: a.cover,
    }
}

fn to_catalog(c: CatalogData) -> rt::Catalog {
    rt::Catalog {
        tracks: c.tracks.into_iter().map(to_track).collect(),
        albums: c.albums.into_iter().map(to_album).collect(),
        artists: c.artists.into_iter().map(to_artist).collect(),
    }
}

fn to_event(e: PlayEvent) -> rt::PlayEvent {
    rt::PlayEvent {
        track_id: e.track_id.max(0) as usize,
        age_s: e.age_s.max(0) as u64,
        completed: e.completed,
        source: match e.source {
            PlaySource::Library => rt::PlaySource::Library,
            PlaySource::Suggestion => rt::PlaySource::Suggestion,
            PlaySource::Search => rt::PlaySource::Search,
            PlaySource::LibrarySeed => rt::PlaySource::LibrarySeed,
        },
    }
}

fn to_rating(r: RatingSettings) -> rt::RatingSettings {
    rt::RatingSettings {
        rolling_day_count: r.rolling_day_count,
        launched_at_decay_day_count: r.launched_at_decay_day_count,
        max_launches: r.max_launches,
        max_plays: r.max_plays,
        last_launch_weight: r.last_launch_weight,
        launch_count_weight: r.launch_count_weight,
        play_count_weight: r.play_count_weight,
    }
}

fn to_tuning(t: Tuning) -> rt::Tuning {
    rt::Tuning {
        exploration_share: t.exploration_share,
        already_played_penalty: t.already_played_penalty,
        novelty_weight: t.novelty_weight,
        diversity_weight: t.diversity_weight,
        upstream_track_bonus: t.upstream_track_bonus,
        max_per_artist: t.max_per_artist.max(0) as usize,
        album_already_played_penalty: t.album_already_played_penalty,
        album_upstream_bonus: t.album_upstream_bonus,
        max_albums_per_artist: t.max_albums_per_artist.max(0) as usize,
        include_eps_in_albums: t.include_eps_in_albums,
        album_level_new_discoveries: t.album_level_new_discoveries,
    }
}

fn id_set(ids: &[i32]) -> HashSet<usize> {
    ids.iter()
        .filter(|i| **i >= 0)
        .map(|i| *i as usize)
        .collect()
}

fn id_list(ids: &[i32]) -> Vec<usize> {
    ids.iter()
        .filter(|i| **i >= 0)
        .map(|i| *i as usize)
        .collect()
}

// ── conversions back to the phone ──────────────────────────────────────────

fn from_reason(r: &rt::Reason) -> Reason {
    match r {
        rt::Reason::UpstreamTrack => Reason::UpstreamTrack,
        rt::Reason::LabelReturning { label } => Reason::LabelReturning {
            label: label.clone(),
        },
        rt::Reason::ArtistPlayed { artist } => Reason::ArtistPlayed {
            artist: artist.clone(),
        },
        rt::Reason::Era { decade } => Reason::Era {
            decade: *decade as i32,
        },
        rt::Reason::GenreAffinity { genre, affinity } => Reason::GenreAffinity {
            genre: genre.clone(),
            affinity: *affinity,
        },
        rt::Reason::OutsideUsual => Reason::OutsideUsual,
        rt::Reason::PopularInCatalogue => Reason::PopularInCatalogue,
        rt::Reason::CatalogueRelease => Reason::CatalogueRelease,
        rt::Reason::StretchOutside => Reason::StretchOutside,
        rt::Reason::StretchFromQobuzTrack => Reason::StretchFromQobuzTrack,
        rt::Reason::UpstreamRelease => Reason::UpstreamRelease,
        rt::Reason::ReleaseLabelReturning { label } => Reason::ReleaseLabelReturning {
            label: label.clone(),
        },
        rt::Reason::ReleaseArtistPlayed { artist } => Reason::ReleaseArtistPlayed {
            artist: artist.clone(),
        },
        rt::Reason::ReleaseEra { decade } => Reason::ReleaseEra {
            decade: *decade as i32,
        },
        rt::Reason::ReleaseGenreAffinity { genre, affinity } => Reason::ReleaseGenreAffinity {
            genre: genre.clone(),
            affinity: *affinity,
        },
        rt::Reason::ReleaseTracksToExplore { count } => Reason::ReleaseTracksToExplore {
            count: *count as i32,
        },
        rt::Reason::LessLikeWavedAway => Reason::LessLikeWavedAway,
        rt::Reason::StretchFromQobuzRelease => Reason::StretchFromQobuzRelease,
        rt::Reason::WholeReleaseOfTrack => Reason::WholeReleaseOfTrack,
    }
}

fn from_suggestion(s: rt::Suggestion) -> Suggestion {
    Suggestion {
        track_id: s.track_id as i32,
        score: s.score,
        reasons: s.reasons.iter().map(from_reason).collect(),
        exploratory: s.exploratory,
    }
}

fn from_album_suggestion(s: rt::AlbumSuggestion) -> AlbumSuggestion {
    AlbumSuggestion {
        album_id: s.album_id as i32,
        score: s.score,
        reasons: s.reasons.iter().map(from_reason).collect(),
        exploratory: s.exploratory,
    }
}

fn from_shelf(e: rt::ShelfEntry) -> ShelfEntry {
    match e {
        rt::ShelfEntry::Track {
            track_id,
            suggestion,
        } => ShelfEntry::Track {
            track_id: track_id as i32,
            suggestion: from_suggestion(suggestion),
        },
        rt::ShelfEntry::Release {
            album_id,
            track_ids,
            first_track_id,
            reason,
            exploratory,
        } => ShelfEntry::Release {
            album_id: album_id as i32,
            track_ids: track_ids.iter().map(|i| *i as i32).collect(),
            first_track_id: first_track_id as i32,
            reason: from_reason(&reason),
            exploratory,
        },
    }
}

fn from_profile(p: rt::TasteProfile) -> Profile {
    let mut genre: Vec<Weight> = p
        .genre
        .into_iter()
        .map(|(key, value)| Weight { key, value })
        .collect();
    genre.sort_by(|a, b| a.key.cmp(&b.key));
    let mut parent: Vec<Weight> = p
        .parent
        .into_iter()
        .map(|(key, value)| Weight { key, value })
        .collect();
    parent.sort_by(|a, b| a.key.cmp(&b.key));
    let mut label: Vec<Weight> = p
        .label
        .into_iter()
        .map(|(key, value)| Weight { key, value })
        .collect();
    label.sort_by(|a, b| a.key.cmp(&b.key));
    let mut artist: Vec<ArtistWeight> = p
        .artist
        .into_iter()
        .map(|(artist_id, value)| ArtistWeight {
            artist_id: artist_id as i32,
            value,
        })
        .collect();
    artist.sort_by_key(|a| a.artist_id);
    let mut era: Vec<EraWeight> = p
        .era
        .into_iter()
        .map(|(decade, value)| EraWeight {
            decade: decade as i32,
            value,
        })
        .collect();
    era.sort_by_key(|e| e.decade);
    Profile {
        genre,
        parent,
        artist,
        label,
        era,
        plays: p.plays as i32,
        window_plays: p.window_plays as i32,
    }
}

// ── the object ──────────────────────────────────────────────────────────────

struct State {
    catalog: rt::Catalog,
    tuning: rt::Tuning,
    rating: rt::RatingSettings,
}

#[derive(uniffi::Object)]
pub struct Engine {
    state: Mutex<State>,
}

#[uniffi::export]
impl Engine {
    #[uniffi::constructor]
    pub fn new(catalog: CatalogData, tuning: Tuning, rating: RatingSettings) -> Arc<Self> {
        Arc::new(Engine {
            state: Mutex::new(State {
                catalog: to_catalog(catalog),
                tuning: to_tuning(tuning),
                rating: to_rating(rating),
            }),
        })
    }

    /// Replace the catalogue after the account's library or the upstream
    /// candidates changed. The engine is built once per catalogue change, not
    /// once per call.
    pub fn update_catalog(&self, catalog: CatalogData) {
        self.state.lock().expect("engine lock").catalog = to_catalog(catalog);
    }

    pub fn set_tuning(&self, tuning: Tuning) {
        self.state.lock().expect("engine lock").tuning = to_tuning(tuning);
    }

    pub fn set_rating(&self, rating: RatingSettings) {
        self.state.lock().expect("engine lock").rating = to_rating(rating);
    }

    pub fn profile(&self, history: Vec<PlayEvent>) -> Profile {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        from_profile(rt::TasteProfile::build(&state.catalog, &history))
    }

    pub fn suggest(
        &self,
        history: Vec<PlayEvent>,
        n: i32,
        skip: Vec<i32>,
        dismissed: Vec<i32>,
    ) -> Vec<Suggestion> {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        let profile = rt::TasteProfile::build(&state.catalog, &history);
        let rec = rt::Recommender::with_settings(&state.catalog, state.tuning, state.rating);
        rec.suggest_skipping(
            &state.catalog,
            &profile,
            &history,
            n.max(0) as usize,
            &id_set(&skip),
            &id_set(&dismissed),
        )
        .into_iter()
        .map(from_suggestion)
        .collect()
    }

    pub fn suggest_albums(
        &self,
        history: Vec<PlayEvent>,
        n: i32,
        dismissed: Vec<i32>,
    ) -> Vec<AlbumSuggestion> {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        let profile = rt::TasteProfile::build(&state.catalog, &history);
        let rec = rt::Recommender::with_settings(&state.catalog, state.tuning, state.rating);
        rec.suggest_albums(
            &state.catalog,
            &profile,
            &history,
            n.max(0) as usize,
            &id_set(&dismissed),
        )
        .into_iter()
        .map(from_album_suggestion)
        .collect()
    }

    pub fn cold_start(&self, n: i32, skip: Vec<i32>, dismissed: Vec<i32>) -> Vec<Suggestion> {
        let state = self.state.lock().expect("engine lock");
        let rec = rt::Recommender::with_settings(&state.catalog, state.tuning, state.rating);
        rec.cold_start(
            &state.catalog,
            n.max(0) as usize,
            &id_set(&skip),
            &id_set(&dismissed),
        )
        .into_iter()
        .map(from_suggestion)
        .collect()
    }

    pub fn cold_start_albums(&self, n: i32, dismissed: Vec<i32>) -> Vec<AlbumSuggestion> {
        let state = self.state.lock().expect("engine lock");
        let profile = rt::TasteProfile::build(&state.catalog, &[]);
        let rec = rt::Recommender::with_settings(&state.catalog, state.tuning, state.rating);
        rec.suggest_albums(
            &state.catalog,
            &profile,
            &[],
            n.max(0) as usize,
            &id_set(&dismissed),
        )
        .into_iter()
        .map(from_album_suggestion)
        .collect()
    }

    pub fn mix(
        &self,
        history: Vec<PlayEvent>,
        excluded: Vec<i32>,
        target: i32,
        seed: i64,
    ) -> Vec<i32> {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        rt::mix_from_history(
            &state.catalog,
            &history,
            &id_list(&excluded),
            target.max(0) as usize,
            seed as u64,
        )
        .into_iter()
        .map(|t| t as i32)
        .collect()
    }

    pub fn top_rated(&self, history: Vec<PlayEvent>, n: i32) -> Vec<RatedItem> {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        rt::top_rated_items(&state.catalog, &history, n.max(0) as usize, state.rating)
            .into_iter()
            .map(|r| RatedItem {
                track_id: r.track_id as i32,
                rating: r.rating as i32,
                breakdown: r.breakdown,
            })
            .collect()
    }

    pub fn shelf_entries(
        &self,
        history: Vec<PlayEvent>,
        n: i32,
        skip: Vec<i32>,
        dismissed: Vec<i32>,
    ) -> Vec<ShelfEntry> {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        let profile = rt::TasteProfile::build(&state.catalog, &history);
        let rec = rt::Recommender::with_settings(&state.catalog, state.tuning, state.rating);
        rec.shelf_entries(
            &state.catalog,
            &profile,
            &history,
            n.max(0) as usize,
            &id_set(&skip),
            &id_set(&dismissed),
        )
        .into_iter()
        .map(from_shelf)
        .collect()
    }
}

// ── free functions ──────────────────────────────────────────────────────────

#[uniffi::export]
pub fn item_rating(rating: RatingSettings, age_s: i64, launches: i32, plays: i32) -> f32 {
    rt::item_rating(
        to_rating(rating),
        age_s.max(0) as u64,
        launches.max(0) as u32,
        plays.max(0) as u32,
    )
}

#[uniffi::export]
pub fn item_rating_breakdown(
    rating: RatingSettings,
    age_s: i64,
    launches: i32,
    plays: i32,
) -> String {
    rt::item_rating_breakdown(
        to_rating(rating),
        age_s.max(0) as u64,
        launches.max(0) as u32,
        plays.max(0) as u32,
    )
}

#[uniffi::export]
pub fn suggestion_window(queue_len: i32) -> Window {
    let w = rt::suggestion_window(queue_len.max(0) as usize);
    Window {
        start: w.start as i32,
        end: w.end as i32,
    }
}

#[uniffi::export]
pub fn seed_track_ids(history: Vec<PlayEvent>) -> Vec<i32> {
    let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
    let mut ids: Vec<i32> = rt::seed_track_ids(&history)
        .into_iter()
        .map(|t| t as i32)
        .collect();
    ids.sort_unstable();
    ids
}

#[uniffi::export]
pub fn radio_seed_plan(album_ids: Vec<String>, artist_ids: Vec<String>) -> SeedPlan {
    let (albums, artists) = rt::radio_seed_plan(&album_ids, &artist_ids);
    SeedPlan { albums, artists }
}

#[uniffi::export]
pub fn constants() -> Constants {
    Constants {
        rolling_window_days: rt::ROLLING_WINDOW_DAYS as i64,
        launch_decay_days: rt::LAUNCH_DECAY_DAYS as i64,
        max_launches: rt::MAX_LAUNCHES as i32,
        max_plays: rt::MAX_PLAYS as i32,
        last_launch_weight: rt::LAST_LAUNCH_WEIGHT as i32,
        launch_count_weight: rt::LAUNCH_COUNT_WEIGHT as i32,
        play_count_weight: rt::PLAY_COUNT_WEIGHT as i32,
        rating_ceiling: rt::RATING_CEILING,
        suggestion_limit_history: rt::SUGGESTION_LIMIT_HISTORY as i32,
        suggestion_limit_mix: rt::SUGGESTION_LIMIT_MIX as i32,
        suggestion_batch: rt::SUGGESTION_BATCH as i32,
        autoplay_limit: rt::AUTOPLAY_LIMIT as i32,
        tracks_to_analyse: rt::TRACKS_TO_ANALYSE as i32,
        listened_window: rt::LISTENED_WINDOW as i32,
        radio_seeds_per_kind: rt::RADIO_SEEDS_PER_KIND as i32,
        rating_history_page: rt::RATING_HISTORY_PAGE as i32,
        play_history_page: rt::PLAY_HISTORY_PAGE as i32,
        mix_artist_pool: rt::MIX_ARTIST_POOL as i32,
        mix_tracks_per_artist: rt::MIX_TRACKS_PER_ARTIST as i32,
        played_track_query_cap: rt::PLAYED_TRACK_QUERY_CAP as i32,
        album_suggestion_limit: rt::ALBUM_SUGGESTION_LIMIT as i32,
        album_dial_size: rt::ALBUM_DIAL_SIZE as i32,
        max_albums_per_artist: rt::MAX_ALBUMS_PER_ARTIST as i32,
        max_per_artist: rt::MAX_PER_ARTIST as i32,
        artists_to_unlock: rt::ARTISTS_TO_UNLOCK as i32,
        suggestion_pages_kept: rt::SUGGESTION_PAGES_KEPT as i32,
        exclude_queued_tracks: rt::EXCLUDE_QUEUED_TRACKS,
        exclude_seed_tracks: rt::EXCLUDE_SEED_TRACKS,
        exploration_share: rt::EXPLORATION_SHARE,
        max_exploration: rt::MAX_EXPLORATION,
        already_played_penalty: rt::ALREADY_PLAYED_PENALTY,
        novelty_weight: rt::NOVELTY_WEIGHT,
        diversity_weight: rt::DIVERSITY_WEIGHT,
        upstream_novelty_weight: rt::UPSTREAM_NOVELTY_WEIGHT,
        album_already_played_penalty: rt::ALBUM_ALREADY_PLAYED_PENALTY,
        album_upstream_bonus: rt::ALBUM_UPSTREAM_BONUS,
        album_unplayable_penalty: rt::ALBUM_UNPLAYABLE_PENALTY,
        waved_away_artist_penalty: rt::WAVED_AWAY_ARTIST_PENALTY,
        waved_away_genre_penalty: rt::WAVED_AWAY_GENRE_PENALTY,
    }
}

// ── shared search engine ─────────────────────────────────────────────────────
//
// The desktop and the phone run the same `resonance-search` code. These records
// and objects are the phone's face of it: the index over the catalogue the
// phone already sends to the taste engine, the merge/ranker for a live reply,
// and the API-brake state machines.

use resonance_search as rs;

#[derive(Clone, Copy, Debug, uniffi::Enum)]
pub enum SearchKind {
    Track,
    Album,
    Artist,
    Playlist,
}

fn to_search_kind(k: SearchKind) -> rs::Kind {
    match k {
        SearchKind::Track => rs::Kind::Track,
        SearchKind::Album => rs::Kind::Album,
        SearchKind::Artist => rs::Kind::Artist,
        SearchKind::Playlist => rs::Kind::Playlist,
    }
}

fn from_search_kind(k: rs::Kind) -> SearchKind {
    match k {
        rs::Kind::Track => SearchKind::Track,
        rs::Kind::Album => SearchKind::Album,
        rs::Kind::Artist => SearchKind::Artist,
        rs::Kind::Playlist => SearchKind::Playlist,
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SearchHit {
    pub kind: SearchKind,
    pub id: i32,
    pub score: f32,
    pub matched_fields: Vec<String>,
    pub exact_phrase: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SearchFacet {
    pub value: String,
    pub count: i32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SearchResults {
    pub hits: Vec<SearchHit>,
    pub by_kind: Vec<SearchFacet>,
    pub by_genre: Vec<SearchFacet>,
    pub by_author: Vec<SearchFacet>,
    pub took_query: String,
}

fn from_results(res: rs::Results) -> SearchResults {
    SearchResults {
        hits: res
            .hits
            .into_iter()
            .map(|h| SearchHit {
                kind: from_search_kind(h.kind),
                id: h.id as i32,
                score: h.score,
                matched_fields: h.matched_fields.iter().map(|s| (*s).to_string()).collect(),
                exact_phrase: h.exact_phrase,
            })
            .collect(),
        by_kind: res
            .by_kind
            .into_iter()
            .map(|(value, count)| SearchFacet {
                value: value.to_string(),
                count: count as i32,
            })
            .collect(),
        by_genre: res
            .by_genre
            .into_iter()
            .map(|(value, count)| SearchFacet {
                value,
                count: count as i32,
            })
            .collect(),
        by_author: res
            .by_author
            .into_iter()
            .map(|(value, count)| SearchFacet {
                value,
                count: count as i32,
            })
            .collect(),
        took_query: res.took_query,
    }
}

/// The phone's local index. Built once per catalogue change, exactly like the
/// desktop's `SearchIndex`, so the two copies match the same query the same way.
#[derive(uniffi::Object)]
pub struct SearchEngine {
    index: Mutex<rs::SearchIndex>,
}

#[uniffi::export]
impl SearchEngine {
    #[uniffi::constructor]
    pub fn new(catalog: CatalogData) -> Arc<Self> {
        let cat = to_catalog(catalog);
        Arc::new(SearchEngine {
            index: Mutex::new(rs::SearchIndex::build(&cat)),
        })
    }

    pub fn update_catalog(&self, catalog: CatalogData) {
        let cat = to_catalog(catalog);
        *self.index.lock().expect("search lock") = rs::SearchIndex::build(&cat);
    }

    pub fn search(
        &self,
        catalog: CatalogData,
        query: String,
        kind: Option<SearchKind>,
        genre: Option<String>,
    ) -> SearchResults {
        let cat = to_catalog(catalog);
        let index = self.index.lock().expect("search lock");
        from_results(index.search(&cat, &query, kind.map(to_search_kind), genre.as_deref()))
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SearchCandidate {
    pub kind: SearchKind,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_id: String,
    pub artist_id: String,
    pub label: String,
    pub genre: String,
    pub year: i32,
    pub duration_s: i32,
    pub hires: bool,
    pub cover: Option<String>,
    pub in_library: bool,
    pub library_id: Option<i32>,
    pub plays: i32,
    pub group_pos: Option<i32>,
    pub top_pos: Option<i32>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SearchStory {
    pub id: String,
    pub title: String,
    pub description: String,
    pub authors: String,
    pub rubrics: String,
    pub image: Option<String>,
    pub display_date: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SearchRemoteGroups {
    pub tracks: Vec<SearchCandidate>,
    pub albums: Vec<SearchCandidate>,
    pub artists: Vec<SearchCandidate>,
    pub playlists: Vec<SearchCandidate>,
    pub stories: Vec<SearchStory>,
    pub top: Vec<SearchCandidate>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SearchRanked {
    pub candidate: SearchCandidate,
    pub quality: f32,
    pub score: f32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SearchPage {
    pub top: Option<SearchRanked>,
    pub tracks: Vec<SearchRanked>,
    pub albums: Vec<SearchRanked>,
    pub artists: Vec<SearchRanked>,
    pub playlists: Vec<SearchRanked>,
    pub stories: Vec<SearchStory>,
}

fn to_candidate(c: SearchCandidate) -> rs::Candidate {
    rs::Candidate {
        kind: to_search_kind(c.kind),
        id: c.id,
        title: c.title,
        artist: c.artist,
        album: c.album,
        album_id: c.album_id,
        artist_id: c.artist_id,
        label: c.label,
        genre: c.genre,
        year: c.year.clamp(0, u16::MAX as i32) as u16,
        duration_s: c.duration_s.max(0) as u32,
        hires: c.hires,
        cover: c.cover,
        in_library: c.in_library,
        library_id: c.library_id.filter(|i| *i >= 0).map(|i| i as usize),
        plays: c.plays.max(0) as u32,
        group_pos: c.group_pos.filter(|i| *i >= 0).map(|i| i as usize),
        top_pos: c.top_pos.filter(|i| *i >= 0).map(|i| i as usize),
    }
}

fn from_candidate(c: rs::Candidate) -> SearchCandidate {
    SearchCandidate {
        kind: from_search_kind(c.kind),
        id: c.id,
        title: c.title,
        artist: c.artist,
        album: c.album,
        album_id: c.album_id,
        artist_id: c.artist_id,
        label: c.label,
        genre: c.genre,
        year: c.year as i32,
        duration_s: c.duration_s as i32,
        hires: c.hires,
        cover: c.cover,
        in_library: c.in_library,
        library_id: c.library_id.map(|i| i as i32),
        plays: c.plays as i32,
        group_pos: c.group_pos.map(|i| i as i32),
        top_pos: c.top_pos.map(|i| i as i32),
    }
}

fn from_story(s: rs::Story) -> SearchStory {
    SearchStory {
        id: s.id,
        title: s.title,
        description: s.description,
        authors: s.authors,
        rubrics: s.rubrics,
        image: s.image,
        display_date: s.display_date,
    }
}

fn to_story(s: SearchStory) -> rs::Story {
    rs::Story {
        id: s.id,
        title: s.title,
        description: s.description,
        authors: s.authors,
        rubrics: s.rubrics,
        image: s.image,
        display_date: s.display_date,
    }
}

fn from_ranked(r: rs::Ranked) -> SearchRanked {
    SearchRanked {
        candidate: from_candidate(r.candidate),
        quality: r.quality,
        score: r.score,
    }
}

#[uniffi::export]
pub fn rank_search(
    query: String,
    library: Vec<SearchCandidate>,
    remote: SearchRemoteGroups,
) -> SearchPage {
    let library: Vec<rs::Candidate> = library.into_iter().map(to_candidate).collect();
    let remote = rs::RemoteGroups {
        tracks: remote.tracks.into_iter().map(to_candidate).collect(),
        albums: remote.albums.into_iter().map(to_candidate).collect(),
        artists: remote.artists.into_iter().map(to_candidate).collect(),
        playlists: remote.playlists.into_iter().map(to_candidate).collect(),
        stories: remote.stories.into_iter().map(to_story).collect(),
        top: remote.top.into_iter().map(to_candidate).collect(),
    };
    let page = rs::rank(&query, &library, &remote);
    SearchPage {
        top: page.top.map(from_ranked),
        tracks: page.tracks.into_iter().map(from_ranked).collect(),
        albums: page.albums.into_iter().map(from_ranked).collect(),
        artists: page.artists.into_iter().map(from_ranked).collect(),
        playlists: page.playlists.into_iter().map(from_ranked).collect(),
        stories: page.stories.into_iter().map(from_story).collect(),
    }
}

#[uniffi::export]
pub fn search_quality(query: String, candidate: SearchCandidate) -> f32 {
    rs::quality_of(&query, &to_candidate(candidate))
}

#[uniffi::export]
pub fn search_cache_key(query: String) -> String {
    rs::cache_key(&query)
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct SearchConstants {
    pub debounce_ms: u64,
    pub min_query: i32,
    pub ttl_s: u64,
    pub search_cache_entries: i32,
    pub entity_cache_entries: i32,
}

#[uniffi::export]
pub fn search_constants() -> SearchConstants {
    SearchConstants {
        debounce_ms: rs::DEFAULT_DEBOUNCE_MS,
        min_query: rs::DEFAULT_MIN_QUERY as i32,
        ttl_s: rs::TTL_S,
        search_cache_entries: rs::SEARCH_CACHE_ENTRIES as i32,
        entity_cache_entries: rs::ENTITY_CACHE_ENTRIES as i32,
    }
}

/// The phone's copy of the shared throttle. The timer job is the app's; the rule
/// is here, so "one request in flight" and "only the latest settled query" mean
/// the same thing on both copies.
#[derive(uniffi::Object)]
pub struct SearchThrottle {
    inner: Mutex<rs::Throttle>,
}

#[uniffi::export]
impl SearchThrottle {
    #[uniffi::constructor]
    pub fn new(debounce_ms: u64, min_query: i32) -> Arc<Self> {
        Arc::new(SearchThrottle {
            inner: Mutex::new(rs::Throttle::new(debounce_ms, min_query.max(1) as usize)),
        })
    }

    pub fn edited(&self, now_ms: u64, query: String) {
        self.inner
            .lock()
            .expect("throttle lock")
            .edited(now_ms, &query);
    }

    pub fn submit(&self, now_ms: u64, query: String) {
        self.inner
            .lock()
            .expect("throttle lock")
            .submit(now_ms, &query);
    }

    /// The next query to send, or `None`. `cached` is the caller's cache check.
    pub fn poll(&self, now_ms: u64, cached: bool) -> Option<String> {
        self.inner
            .lock()
            .expect("throttle lock")
            .poll(now_ms, |_| cached)
    }

    pub fn finished(&self) {
        self.inner.lock().expect("throttle lock").finished();
    }

    pub fn in_flight(&self) -> Option<String> {
        self.inner
            .lock()
            .expect("throttle lock")
            .in_flight()
            .map(|s| s.to_string())
    }

    pub fn waiting(&self) -> Option<String> {
        self.inner
            .lock()
            .expect("throttle lock")
            .waiting()
            .map(|s| s.to_string())
    }

    pub fn has_pending(&self) -> bool {
        self.inner.lock().expect("throttle lock").has_pending()
    }

    pub fn wait_ms(&self, now_ms: u64) -> Option<u64> {
        self.inner.lock().expect("throttle lock").wait_ms(now_ms)
    }

    pub fn forget(&self) {
        self.inner.lock().expect("throttle lock").forget();
    }
}
