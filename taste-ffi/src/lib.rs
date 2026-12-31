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
    /// The person moved on early: `classify_listen` said `Skipped` for this
    /// play. A skip adds nothing to the taste and teaches an aversion against
    /// the track, its artist and its genre (the engine's `skipped_*`). Added
    /// 2026-12-14 for the person's report ("as few skips as possible"). Placed
    /// after the four original fields and defaulted, so a Kotlin call that
    /// names or positions only those four still compiles and means "not
    /// skipped". A row that says both `completed` and `skipped` is read as a
    /// skip.
    #[uniffi(default = false)]
    pub skipped: bool,
    /// The local hour of day (0..=23) the play started at, from the phone's
    /// own clock and time zone; `null` when unknown. An hour outside 0..=23 is
    /// read as unknown, not wrapped. Last and defaulted for the same reason as
    /// `skipped`. Weighs plays made around the hour set with
    /// `Engine::set_now_hour` more (the engine's `time_of_day_factor`).
    #[uniffi(default = None)]
    pub local_hour: Option<i32>,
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
    /// The most of a track batch (and of the album shelf) that may be music
    /// the account already holds: the engine's `LIBRARY_SHARE` (0.25), this
    /// rebuild's own choice, estimated — the report of 2026-12-14 was that the
    /// taste list "still suggests a lot from my saved albums/tracks". Last and
    /// defaulted to the engine's number, so every existing Kotlin `Tuning(...)`
    /// call keeps compiling and keeps the engine's default.
    #[uniffi(default = 0.25)]
    pub library_share: f32,
    /// How much a batch's order follows smooth transitions against the raw
    /// score rank (0 = score order, 1 = transitions only within the look-ahead
    /// window): the engine's `FLOW_WEIGHT` (0.6), estimated. Defaulted like
    /// `library_share`.
    #[uniffi(default = 0.6)]
    pub flow: f32,
    /// Maximum share of a discovery batch that may come from already-known
    /// artists (`KNOWN_ARTIST_SHARE` = 0.25 by default, ensuring ≥75% brand-new
    /// artists when candidates exist). Defaulted so every existing Kotlin
    /// `Tuning(...)` call keeps compiling.
    #[uniffi(default = 0.25)]
    pub known_artist_share: f32,
}

/// What one play turned out to be: the engine's `ListenOutcome`, decided by
/// [`classify_listen`] — one rule for the desktop and the phone, so a skip on
/// either copy teaches the engine the same thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ListenOutcome {
    /// Heard to the end (or near enough): write `completed = true`.
    Completed,
    /// Heard in part: `completed = false, skipped = false`.
    Partial,
    /// Moved on early: `completed = false, skipped = true`.
    Skipped,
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
    NicheLabel {
        label: String,
        releases_count: Option<i32>,
    },
    SharedCollaborator {
        name: String,
        role: String,
        via_artist: String,
    },
    BandConnection {
        member: String,
        via_artist: String,
    },
    CoListenedWith {
        via_artists: Vec<String>,
        provider: String,
    },
    TagMatch {
        tags: Vec<String>,
    },
    EditorialPick {
        shelf: String,
        genre: String,
        provider: String,
    },
}

// ── provider-agnostic signal contract ───────────────────────────────────────

#[derive(Clone, Copy, Debug, uniffi::Enum)]
pub enum EntityTarget {
    Track { id: i32 },
    Album { id: i32 },
    Artist { id: i32 },
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct LabelMetadata {
    pub label_key: String,
    #[uniffi(default = None)]
    pub total_releases: Option<i32>,
    #[uniffi(default = None)]
    pub parent_group: Option<String>,
    #[uniffi(default = None)]
    pub is_conglomerate: Option<bool>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct WeightedTag {
    pub name: String,
    pub weight: f32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct EntityTags {
    pub target: EntityTarget,
    pub tags: Vec<WeightedTag>,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum CreditRole {
    Producer,
    Engineer,
    Composer,
    BandMember,
    Founder,
    Collaborator,
    Other { role: String },
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CreditLink {
    pub target: EntityTarget,
    pub person_name: String,
    pub role: CreditRole,
    #[uniffi(default = None)]
    pub via_artist_name: Option<String>,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum SimilarityKind {
    CoListen,
    SimilarArtist,
    RelatedGraph,
    Custom { name: String },
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SimilarityEdge {
    pub seed: EntityTarget,
    pub candidate: EntityTarget,
    pub weight: f32,
    pub kind: SimilarityKind,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CandidateProvenance {
    pub target: EntityTarget,
    pub channel: String,
    #[uniffi(default = None)]
    pub editorial_shelf: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SignalContribution {
    #[uniffi(default = "")]
    pub provider: String,
    #[uniffi(default = [])]
    pub labels: Vec<LabelMetadata>,
    #[uniffi(default = [])]
    pub entity_tags: Vec<EntityTags>,
    #[uniffi(default = [])]
    pub credits: Vec<CreditLink>,
    #[uniffi(default = [])]
    pub similarity_edges: Vec<SimilarityEdge>,
    #[uniffi(default = [])]
    pub provenance: Vec<CandidateProvenance>,
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct PlaylistTrackCount {
    pub track_id: i32,
    pub count: i32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct LibrarySignals {
    #[uniffi(default = [])]
    pub saved_album_ids: Vec<i32>,
    #[uniffi(default = [])]
    pub followed_artist_ids: Vec<i32>,
    #[uniffi(default = [])]
    pub playlist_track_counts: Vec<PlaylistTrackCount>,
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct ImpressionEntry {
    pub id: i32,
    pub age_s: i64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Impressions {
    #[uniffi(default = [])]
    pub tracks: Vec<ImpressionEntry>,
    #[uniffi(default = [])]
    pub albums: Vec<ImpressionEntry>,
    #[uniffi(default = [])]
    pub artists: Vec<ImpressionEntry>,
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
    // ── the taste rework of 2026-12-14 (skips, flow, time of day, library
    //    share); every one is this rebuild's own choice, estimated ──
    pub library_share: f32,
    pub flow_weight: f32,
    pub flow_window: i32,
    pub time_of_day_weight: f32,
    pub skipped_track_penalty: f32,
    pub skipped_artist_penalty: f32,
    pub skipped_genre_penalty: f32,
    pub album_skipped_track_share: f32,
    pub source_weight_library: f32,
    pub source_weight_search: f32,
    pub source_weight_suggestion: f32,
    pub partial_play_weight: f32,
    pub library_seed_weight: f32,
    pub seed_fade_plays: f32,
    pub skip_early_s: i32,
    pub skip_fraction: f32,
    pub completed_fraction: f32,
    pub completed_tail_s: i32,
    pub unknown_duration_completed_s: i32,
    pub known_artist_share: f32,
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

/// An hour of day the phone sent, as the engine reads it: 0..=23, anything
/// else unknown (never wrapped — a 24 or a -1 is a bug upstream, not a time).
fn to_hour(h: Option<i32>) -> Option<u8> {
    h.filter(|h| (0..=23).contains(h)).map(|h| h as u8)
}

fn to_event(e: PlayEvent) -> rt::PlayEvent {
    rt::PlayEvent {
        track_id: e.track_id.max(0) as usize,
        age_s: e.age_s.max(0) as u64,
        // the engine's contract: a skipped row is never also completed
        completed: e.completed && !e.skipped,
        source: match e.source {
            PlaySource::Library => rt::PlaySource::Library,
            PlaySource::Suggestion => rt::PlaySource::Suggestion,
            PlaySource::Search => rt::PlaySource::Search,
            PlaySource::LibrarySeed => rt::PlaySource::LibrarySeed,
        },
        skipped: e.skipped,
        local_hour: to_hour(e.local_hour),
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
        library_share: t.library_share,
        flow: t.flow,
        known_artist_share: t.known_artist_share,
    }
}

fn to_target(t: EntityTarget) -> Option<rt::EntityTarget> {
    match t {
        EntityTarget::Track { id } if id >= 0 => Some(rt::EntityTarget::Track { id: id as usize }),
        EntityTarget::Album { id } if id >= 0 => Some(rt::EntityTarget::Album { id: id as usize }),
        EntityTarget::Artist { id } if id >= 0 => {
            Some(rt::EntityTarget::Artist { id: id as usize })
        }
        _ => None,
    }
}

fn to_credit_role(r: CreditRole) -> rt::CreditRole {
    match r {
        CreditRole::Producer => rt::CreditRole::Producer,
        CreditRole::Engineer => rt::CreditRole::Engineer,
        CreditRole::Composer => rt::CreditRole::Composer,
        CreditRole::BandMember => rt::CreditRole::BandMember,
        CreditRole::Founder => rt::CreditRole::Founder,
        CreditRole::Collaborator => rt::CreditRole::Collaborator,
        CreditRole::Other { role } => rt::CreditRole::Other { role },
    }
}

fn to_similarity_kind(k: SimilarityKind) -> rt::SimilarityKind {
    match k {
        SimilarityKind::CoListen => rt::SimilarityKind::CoListen,
        SimilarityKind::SimilarArtist => rt::SimilarityKind::SimilarArtist,
        SimilarityKind::RelatedGraph => rt::SimilarityKind::RelatedGraph,
        SimilarityKind::Custom { name } => rt::SimilarityKind::Custom { name },
    }
}

fn to_signal_contribution(s: SignalContribution) -> rt::SignalContribution {
    rt::SignalContribution {
        provider: s.provider,
        labels: s
            .labels
            .into_iter()
            .map(|l| rt::LabelMetadata {
                label_key: l.label_key,
                total_releases: l.total_releases.filter(|v| *v >= 0).map(|v| v as u32),
                parent_group: l.parent_group,
                is_conglomerate: l.is_conglomerate,
            })
            .collect(),
        entity_tags: s
            .entity_tags
            .into_iter()
            .filter_map(|et| {
                Some(rt::EntityTags {
                    target: to_target(et.target)?,
                    tags: et
                        .tags
                        .into_iter()
                        .map(|wt| rt::WeightedTag {
                            name: wt.name,
                            weight: wt.weight,
                        })
                        .collect(),
                })
            })
            .collect(),
        credits: s
            .credits
            .into_iter()
            .filter_map(|c| {
                Some(rt::CreditLink {
                    target: to_target(c.target)?,
                    person_name: c.person_name,
                    role: to_credit_role(c.role),
                    via_artist_name: c.via_artist_name,
                })
            })
            .collect(),
        similarity_edges: s
            .similarity_edges
            .into_iter()
            .filter_map(|e| {
                Some(rt::SimilarityEdge {
                    seed: to_target(e.seed)?,
                    candidate: to_target(e.candidate)?,
                    weight: e.weight,
                    kind: to_similarity_kind(e.kind),
                })
            })
            .collect(),
        provenance: s
            .provenance
            .into_iter()
            .filter_map(|p| {
                Some(rt::CandidateProvenance {
                    target: to_target(p.target)?,
                    channel: p.channel,
                    editorial_shelf: p.editorial_shelf,
                })
            })
            .collect(),
    }
}

fn to_library_signals(s: LibrarySignals) -> rt::LibrarySignals {
    rt::LibrarySignals {
        saved_album_ids: id_list(&s.saved_album_ids),
        followed_artist_ids: id_list(&s.followed_artist_ids),
        playlist_track_counts: s
            .playlist_track_counts
            .into_iter()
            .filter(|p| p.track_id >= 0 && p.count > 0)
            .map(|p| (p.track_id as usize, p.count as u32))
            .collect(),
    }
}

fn to_impressions(i: Impressions) -> rt::Impressions {
    let conv = |entries: Vec<ImpressionEntry>| {
        let mut out: std::collections::HashMap<usize, u64> = std::collections::HashMap::new();
        for e in entries {
            if e.id < 0 {
                continue;
            }
            let age = e.age_s.max(0) as u64;
            out.entry(e.id as usize)
                .and_modify(|prev| *prev = (*prev).min(age))
                .or_insert(age);
        }
        out
    };
    rt::Impressions {
        track_last_shown_age_s: conv(i.tracks),
        album_last_shown_age_s: conv(i.albums),
        artist_last_shown_age_s: conv(i.artists),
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
        rt::Reason::NicheLabel {
            label,
            releases_count,
        } => Reason::NicheLabel {
            label: label.clone(),
            releases_count: releases_count.map(|c| c as i32),
        },
        rt::Reason::SharedCollaborator {
            name,
            role,
            via_artist,
        } => Reason::SharedCollaborator {
            name: name.clone(),
            role: role.clone(),
            via_artist: via_artist.clone(),
        },
        rt::Reason::BandConnection { member, via_artist } => Reason::BandConnection {
            member: member.clone(),
            via_artist: via_artist.clone(),
        },
        rt::Reason::CoListenedWith {
            via_artists,
            provider,
        } => Reason::CoListenedWith {
            via_artists: via_artists.clone(),
            provider: provider.clone(),
        },
        rt::Reason::TagMatch { tags } => Reason::TagMatch { tags: tags.clone() },
        rt::Reason::EditorialPick {
            shelf,
            genre,
            provider,
        } => Reason::EditorialPick {
            shelf: shelf.clone(),
            genre: genre.clone(),
            provider: provider.clone(),
        },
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
    /// The phone's current local hour (0..=23), set with
    /// [`Engine::set_now_hour`]; `None` until set. Every profile the engine
    /// builds passes it to `TasteProfile::build_with_signals`, so the engine
    /// stays without a clock of its own.
    now_hour: Option<u8>,
    /// The variety seed of the next batches (see `resonance_taste::variety`),
    /// set with [`Engine::set_variety_seed`]; 0 until set, which is the old,
    /// fixed ranking.
    seed: u64,
    /// Pluggable provider-agnostic signal contributions keyed by provider id.
    signals: rt::SignalStore,
    /// Saved albums (including unexpanded), followed artists, playlist counts.
    library_signals: rt::LibrarySignals,
    /// Recently-shown impression ages for impression fatigue.
    impressions: rt::Impressions,
}

impl State {
    fn build_profile(&self, history: &[rt::PlayEvent]) -> rt::TasteProfile {
        rt::TasteProfile::build_with_signals(
            &self.catalog,
            history,
            self.now_hour,
            &self.library_signals,
            &self.signals,
        )
    }

    fn build_recommender(&self) -> rt::Recommender {
        rt::Recommender::with_settings(&self.catalog, self.tuning, self.rating)
            .with_seed(self.seed)
            .with_signals(self.signals.clone())
            .with_impressions(self.impressions.clone())
    }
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
                now_hour: None,
                seed: 0,
                signals: rt::SignalStore::new(),
                library_signals: rt::LibrarySignals::default(),
                impressions: rt::Impressions::default(),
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

    /// Tell the engine the phone's current local hour (0..=23), or `null` to
    /// forget it. Plays made around this hour weigh more in every profile
    /// built afterwards (the engine's `time_of_day_factor`); an hour outside
    /// 0..=23 is treated as unknown. The phone calls it before each ranking —
    /// the person asked for the taste list to "adapt better to the time of
    /// day" (report of 2026-12-14).
    pub fn set_now_hour(&self, hour: Option<i32>) {
        self.state.lock().expect("engine lock").now_hour = to_hour(hour);
    }

    /// The variety seed every ranking afterwards uses (see the shared
    /// `variety_seed`): the phone rolls a salt at start-up and on a new batch,
    /// and mixes in the day and the part of the day. 0 is no variety.
    pub fn set_variety_seed(&self, seed: i64) {
        self.state.lock().expect("engine lock").seed = seed as u64;
    }

    /// Register or replace one provider's [`SignalContribution`] (labels,
    /// tags, credits, similarity edges, candidate provenance). Keyed by an
    /// opaque provider string (e.g. `"qobuz"`, `"musicbrainz"`, `"custom"`).
    pub fn set_signals(&self, provider: String, signals: SignalContribution) {
        self.state
            .lock()
            .expect("engine lock")
            .signals
            .set_provider(provider, to_signal_contribution(signals));
    }

    /// Remove all signals previously supplied by `provider`.
    pub fn remove_signals(&self, provider: String) {
        self.state
            .lock()
            .expect("engine lock")
            .signals
            .remove_provider(&provider);
    }

    /// Clear all provider signal contributions.
    pub fn clear_signals(&self) {
        self.state.lock().expect("engine lock").signals.clear();
    }

    /// Provide library-level signals beyond loaded tracks (unexpanded saved
    /// albums, followed artists, playlist membership counts).
    pub fn set_library_signals(&self, signals: LibrarySignals) {
        self.state.lock().expect("engine lock").library_signals = to_library_signals(signals);
    }

    /// Provide recently-shown impression ages (in seconds) for impression fatigue.
    pub fn set_impressions(&self, impressions: Impressions) {
        self.state.lock().expect("engine lock").impressions = to_impressions(impressions).pruned();
    }

    pub fn profile(&self, history: Vec<PlayEvent>) -> Profile {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        from_profile(state.build_profile(&history))
    }

    pub fn suggest(
        &self,
        history: Vec<PlayEvent>,
        n: i32,
        skip: Vec<i32>,
        dismissed: Vec<i32>,
    ) -> Vec<Suggestion> {
        self.suggest_excluding(history, n, skip, dismissed, Vec::new())
    }

    /// Track suggestions with prior-batch exclusions (`exclude_tracks`).
    pub fn suggest_excluding(
        &self,
        history: Vec<PlayEvent>,
        n: i32,
        skip: Vec<i32>,
        dismissed: Vec<i32>,
        exclude_tracks: Vec<i32>,
    ) -> Vec<Suggestion> {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        let profile = state.build_profile(&history);
        let rec = state.build_recommender();
        rec.suggest_excluding(
            &state.catalog,
            &profile,
            &history,
            n.max(0) as usize,
            &id_set(&skip),
            &id_set(&dismissed),
            &id_set(&exclude_tracks),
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
        self.suggest_albums_excluding(history, n, dismissed, Vec::new())
    }

    /// Album suggestions with prior-batch exclusions (`exclude_albums`).
    pub fn suggest_albums_excluding(
        &self,
        history: Vec<PlayEvent>,
        n: i32,
        dismissed: Vec<i32>,
        exclude_albums: Vec<i32>,
    ) -> Vec<AlbumSuggestion> {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        let profile = state.build_profile(&history);
        let rec = state.build_recommender();
        rec.suggest_albums_excluding(
            &state.catalog,
            &profile,
            &history,
            n.max(0) as usize,
            &id_set(&dismissed),
            &id_set(&exclude_albums),
        )
        .into_iter()
        .map(from_album_suggestion)
        .collect()
    }

    pub fn cold_start(&self, n: i32, skip: Vec<i32>, dismissed: Vec<i32>) -> Vec<Suggestion> {
        let state = self.state.lock().expect("engine lock");
        let rec = state.build_recommender();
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
        let profile = rt::TasteProfile::build_for(&state.catalog, &[], state.now_hour);
        let rec = state.build_recommender();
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
        self.shelf_entries_excluding(history, n, skip, dismissed, Vec::new(), Vec::new())
    }

    /// Collapsing shelf entries with prior-batch track and album exclusions.
    pub fn shelf_entries_excluding(
        &self,
        history: Vec<PlayEvent>,
        n: i32,
        skip: Vec<i32>,
        dismissed: Vec<i32>,
        exclude_tracks: Vec<i32>,
        exclude_albums: Vec<i32>,
    ) -> Vec<ShelfEntry> {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        let profile = state.build_profile(&history);
        let rec = state.build_recommender();
        rec.shelf_entries_excluding(
            &state.catalog,
            &profile,
            &history,
            n.max(0) as usize,
            &id_set(&skip),
            &id_set(&dismissed),
            &id_set(&exclude_tracks),
            &id_set(&exclude_albums),
        )
        .into_iter()
        .map(from_shelf)
        .collect()
    }

    /// Stratified upstream seed track indices across taste clusters,
    /// incorporating `library_signals` and demoting `recently_seeded`.
    pub fn stratified_seeds(
        &self,
        history: Vec<PlayEvent>,
        recently_seeded: Vec<i32>,
        seed: i64,
    ) -> Vec<i32> {
        let state = self.state.lock().expect("engine lock");
        let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
        rt::stratified_seed_order(
            &state.catalog,
            &history,
            &state.library_signals,
            &id_set(&recently_seeded),
            state.now_hour,
            seed as u64,
        )
        .into_iter()
        .map(|t| t as i32)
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

/// Classify one play from how long it was listened to and how long the track
/// is, in whole seconds: the engine's `classify_listen`, the one rule both
/// copies share (`SKIP_EARLY_S`, `SKIP_FRACTION`, `COMPLETED_FRACTION`,
/// `COMPLETED_TAIL_S`, `UNKNOWN_DURATION_COMPLETED_S`). `Int` rather than
/// `UInt` on the Kotlin side, like every other count of this API; a negative
/// reading is 0 (nothing heard, or an unknown duration).
#[uniffi::export]
pub fn classify_listen(listened_s: i32, duration_s: i32) -> ListenOutcome {
    match rt::classify_listen(listened_s.max(0) as u32, duration_s.max(0) as u32) {
        rt::ListenOutcome::Completed => ListenOutcome::Completed,
        rt::ListenOutcome::Partial => ListenOutcome::Partial,
        rt::ListenOutcome::Skipped => ListenOutcome::Skipped,
    }
}

/// The engine's `time_of_day_factor`: the weight multiplier of a play made at
/// `event_hour` when it is now `now_hour`. Hours are read modulo 24 (so -1 is
/// 23).
#[uniffi::export]
pub fn time_of_day_factor(event_hour: i32, now_hour: i32) -> f32 {
    rt::time_of_day_factor(
        event_hour.rem_euclid(24) as u8,
        now_hour.rem_euclid(24) as u8,
    )
}

/// The seed of one batch from a salt, the local day number and the local hour
/// (only its part of the day counts). See `resonance_taste::variety_seed`.
#[uniffi::export]
pub fn variety_seed(salt: i64, local_day: i64, hour: i32) -> i64 {
    rt::variety_seed(salt as u64, local_day.max(0) as u64, hour.rem_euclid(24) as u8) as i64
}

/// The catalogue indices the Qobuz pull should be seeded from, best first: a
/// seeded draw weighted by recency and by how near the play's hour is to
/// `now_hour`. See `resonance_taste::upstream_seed_order`.
#[uniffi::export]
pub fn upstream_seed_order(history: Vec<PlayEvent>, now_hour: Option<i32>, seed: i64) -> Vec<i32> {
    let history: Vec<rt::PlayEvent> = history.into_iter().map(to_event).collect();
    rt::upstream_seed_order(&history, to_hour(now_hour), seed as u64)
        .into_iter()
        .map(|t| t as i32)
        .collect()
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
        library_share: rt::LIBRARY_SHARE,
        flow_weight: rt::FLOW_WEIGHT,
        flow_window: rt::FLOW_WINDOW as i32,
        time_of_day_weight: rt::TIME_OF_DAY_WEIGHT,
        skipped_track_penalty: rt::SKIPPED_TRACK_PENALTY,
        skipped_artist_penalty: rt::SKIPPED_ARTIST_PENALTY,
        skipped_genre_penalty: rt::SKIPPED_GENRE_PENALTY,
        album_skipped_track_share: rt::ALBUM_SKIPPED_TRACK_SHARE,
        source_weight_library: rt::SOURCE_WEIGHT_LIBRARY,
        source_weight_search: rt::SOURCE_WEIGHT_SEARCH,
        source_weight_suggestion: rt::SOURCE_WEIGHT_SUGGESTION,
        partial_play_weight: rt::PARTIAL_PLAY_WEIGHT,
        library_seed_weight: rt::LIBRARY_SEED_WEIGHT,
        seed_fade_plays: rt::SEED_FADE_PLAYS,
        skip_early_s: rt::SKIP_EARLY_S as i32,
        skip_fraction: rt::SKIP_FRACTION,
        completed_fraction: rt::COMPLETED_FRACTION,
        completed_tail_s: rt::COMPLETED_TAIL_S as i32,
        unknown_duration_completed_s: rt::UNKNOWN_DURATION_COMPLETED_S as i32,
        known_artist_share: rt::KNOWN_ARTIST_SHARE,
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

// ── shared politeness layer (rate limiter, circuit breaker, budget, cache tiers) ─

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum HostKind {
    QobuzDiscovery,
    ListenBrainz,
    MusicBrainz,
}

fn to_host_kind(h: HostKind) -> rs::HostKind {
    match h {
        HostKind::QobuzDiscovery => rs::HostKind::QobuzDiscovery,
        HostKind::ListenBrainz => rs::HostKind::ListenBrainz,
        HostKind::MusicBrainz => rs::HostKind::MusicBrainz,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CircuitState {
    Closed,
    Open,
    HalfOpen,
}

fn from_circuit_state(s: rs::CircuitState) -> CircuitState {
    match s {
        rs::CircuitState::Closed => CircuitState::Closed,
        rs::CircuitState::Open => CircuitState::Open,
        rs::CircuitState::HalfOpen => CircuitState::HalfOpen,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AcquireOutcome {
    Granted,
    Wait { wait_ms: u64 },
    CircuitOpen { retry_after_ms: u64 },
}

fn from_acquire(o: rs::AcquireOutcome) -> AcquireOutcome {
    match o {
        rs::AcquireOutcome::Granted => AcquireOutcome::Granted,
        rs::AcquireOutcome::Wait { wait_ms } => AcquireOutcome::Wait { wait_ms },
        rs::AcquireOutcome::CircuitOpen { retry_after_ms } => {
            AcquireOutcome::CircuitOpen { retry_after_ms }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CacheTierPolicy {
    pub positive_ttl_s: u64,
    pub negative_ttl_s: u64,
    pub max_entries: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PolitenessConstants {
    pub qobuz_max_concurrency: i32,
    pub qobuz_min_interval_ms: u64,
    pub qobuz_refresh_miss_budget: i32,
    pub listenbrainz_min_interval_ms: u64,
    pub musicbrainz_min_interval_ms: u64,
    pub circuit_breaker_failure_threshold: i32,
    pub circuit_breaker_open_ms: u64,
    pub circuit_breaker_rate_limit_open_ms: u64,
}

#[uniffi::export]
pub fn politeness_constants() -> PolitenessConstants {
    PolitenessConstants {
        qobuz_max_concurrency: rs::QOBUZ_DISCOVERY_MAX_CONCURRENCY as i32,
        qobuz_min_interval_ms: rs::QOBUZ_DISCOVERY_MIN_INTERVAL_MS,
        qobuz_refresh_miss_budget: rs::QOBUZ_REFRESH_MISS_BUDGET as i32,
        listenbrainz_min_interval_ms: rs::LISTENBRAINZ_MIN_INTERVAL_MS,
        musicbrainz_min_interval_ms: rs::MUSICBRAINZ_MIN_INTERVAL_MS,
        circuit_breaker_failure_threshold: rs::CIRCUIT_BREAKER_FAILURE_THRESHOLD as i32,
        circuit_breaker_open_ms: rs::CIRCUIT_BREAKER_OPEN_MS,
        circuit_breaker_rate_limit_open_ms: rs::CIRCUIT_BREAKER_RATE_LIMIT_OPEN_MS,
    }
}

#[uniffi::export]
pub fn cache_tier_policy(namespace: String) -> CacheTierPolicy {
    let p = rs::CacheTiers::for_namespace(&namespace);
    CacheTierPolicy {
        positive_ttl_s: p.positive_ttl_s,
        negative_ttl_s: p.negative_ttl_s,
        max_entries: p.max_entries as i32,
    }
}

#[uniffi::export]
pub fn cache_filename_hex(key: String) -> String {
    rs::cache_filename_hex(&key)
}

#[derive(uniffi::Object)]
pub struct HostLimiter {
    inner: Mutex<rs::HostRateLimiter>,
}

#[uniffi::export]
impl HostLimiter {
    #[uniffi::constructor]
    pub fn new(host: HostKind) -> Arc<Self> {
        Arc::new(HostLimiter {
            inner: Mutex::new(rs::HostRateLimiter::for_host(to_host_kind(host))),
        })
    }

    pub fn try_acquire(&self, now_ms: u64) -> AcquireOutcome {
        from_acquire(self.inner.lock().expect("limiter lock").try_acquire(now_ms))
    }

    pub fn release_success(
        &self,
        now_ms: u64,
        remaining_header: Option<String>,
        reset_in_header: Option<String>,
    ) {
        self.inner.lock().expect("limiter lock").release_success(
            now_ms,
            remaining_header.as_deref(),
            reset_in_header.as_deref(),
        );
    }

    pub fn release_status(
        &self,
        now_ms: u64,
        status: i32,
        retry_after_header: Option<String>,
        remaining_header: Option<String>,
        reset_in_header: Option<String>,
    ) {
        self.inner.lock().expect("limiter lock").release_status(
            now_ms,
            status.clamp(0, u16::MAX as i32) as u16,
            retry_after_header.as_deref(),
            remaining_header.as_deref(),
            reset_in_header.as_deref(),
        );
    }

    pub fn release_network_error(&self, now_ms: u64) {
        self.inner
            .lock()
            .expect("limiter lock")
            .release_network_error(now_ms);
    }

    pub fn release_aborted(&self) {
        self.inner.lock().expect("limiter lock").release_aborted();
    }

    pub fn circuit_state(&self, now_ms: u64) -> CircuitState {
        from_circuit_state(
            self.inner
                .lock()
                .expect("limiter lock")
                .circuit_state(now_ms),
        )
    }

    pub fn in_flight(&self) -> i32 {
        self.inner.lock().expect("limiter lock").in_flight() as i32
    }

    pub fn reset(&self) {
        self.inner.lock().expect("limiter lock").reset();
    }
}

#[derive(uniffi::Object)]
pub struct DiscoveryBudget {
    inner: Mutex<rs::PullBudget>,
}

#[uniffi::export]
impl DiscoveryBudget {
    #[uniffi::constructor]
    pub fn new(max_misses: i32) -> Arc<Self> {
        Arc::new(DiscoveryBudget {
            inner: Mutex::new(rs::PullBudget::new(max_misses.max(0) as u32)),
        })
    }

    pub fn try_consume(&self) -> bool {
        self.inner.lock().expect("budget lock").try_consume()
    }

    pub fn remaining(&self) -> i32 {
        self.inner.lock().expect("budget lock").remaining() as i32
    }

    pub fn spent(&self) -> i32 {
        self.inner.lock().expect("budget lock").spent() as i32
    }

    pub fn exhausted(&self) -> bool {
        self.inner.lock().expect("budget lock").exhausted()
    }
}

// ── tests ───────────────────────────────────────────────────────────────────
//
// The FFI holds no scoring logic, so these tests check only the *conversion*:
// that what the phone sends (a skip, an hour, the two new tuning knobs, the
// current hour) reaches the engine unchanged, and that the free functions the
// phone calls are the engine's own rule, not a copy. Added with the taste
// rework of 2026-12-14 (the person's report: "as few skips as possible", a
// better flow, "adapt better to the time of day").
#[cfg(test)]
mod tests {
    use super::*;

    fn event(track_id: i32, skipped: bool, local_hour: Option<i32>) -> PlayEvent {
        PlayEvent {
            track_id,
            age_s: 3_600,
            completed: !skipped,
            source: PlaySource::Library,
            skipped,
            local_hour,
        }
    }

    fn track(id: i32, artist_id: i32, genre: &str) -> Track {
        Track {
            id,
            qobuz_id: format!("q{id}"),
            title: format!("t{id}"),
            artist_id,
            album_id: id,
            genre: genre.to_string(),
            parent_genre: genre.to_string(),
            label: format!("l{id}"),
            year: 2000,
            duration_s: 240,
            hires: false,
            plays: 0,
            cover: None,
            in_library: true,
        }
    }

    fn artist(id: i32) -> Artist {
        Artist {
            id,
            qobuz_id: format!("a{id}"),
            name: format!("artist {id}"),
            main_genre: String::new(),
            plays: 0,
            cover: None,
        }
    }

    fn tuning() -> Tuning {
        Tuning {
            exploration_share: rt::EXPLORATION_SHARE,
            already_played_penalty: rt::ALREADY_PLAYED_PENALTY,
            novelty_weight: rt::NOVELTY_WEIGHT,
            diversity_weight: rt::DIVERSITY_WEIGHT,
            upstream_track_bonus: 0.0,
            max_per_artist: rt::MAX_PER_ARTIST as i32,
            album_already_played_penalty: rt::ALBUM_ALREADY_PLAYED_PENALTY,
            album_upstream_bonus: rt::ALBUM_UPSTREAM_BONUS,
            max_albums_per_artist: rt::MAX_ALBUMS_PER_ARTIST as i32,
            include_eps_in_albums: false,
            album_level_new_discoveries: false,
            library_share: 0.4,
            flow: 0.1,
            known_artist_share: rt::KNOWN_ARTIST_SHARE,
        }
    }

    fn rating() -> RatingSettings {
        RatingSettings {
            rolling_day_count: rt::ROLLING_WINDOW_DAYS as i32,
            launched_at_decay_day_count: rt::LAUNCH_DECAY_DAYS as i64,
            max_launches: rt::MAX_LAUNCHES as i32,
            max_plays: rt::MAX_PLAYS as i32,
            last_launch_weight: rt::LAST_LAUNCH_WEIGHT as i32,
            launch_count_weight: rt::LAUNCH_COUNT_WEIGHT as i32,
            play_count_weight: rt::PLAY_COUNT_WEIGHT as i32,
        }
    }

    #[test]
    fn a_play_event_carries_its_skip_and_its_hour_into_the_engine() {
        let e = to_event(event(3, true, Some(7)));
        assert!(e.skipped);
        assert!(!e.completed);
        assert_eq!(e.local_hour, Some(7));
        assert_eq!(to_event(event(3, false, Some(0))).local_hour, Some(0));
        assert_eq!(to_event(event(3, false, Some(23))).local_hour, Some(23));
        // an hour the phone could not have meant is unknown, not wrapped
        assert_eq!(to_event(event(3, false, Some(24))).local_hour, None);
        assert_eq!(to_event(event(3, false, Some(-1))).local_hour, None);
        assert_eq!(to_event(event(3, false, None)).local_hour, None);
        // a row that says both "completed" and "skipped" is a skip
        let both = PlayEvent {
            completed: true,
            ..event(3, true, None)
        };
        let both = to_event(both);
        assert!(both.skipped && !both.completed);
    }

    #[test]
    fn the_tuning_carries_the_library_share_and_the_flow() {
        let t = to_tuning(tuning());
        assert_eq!(t.library_share, 0.4);
        assert_eq!(t.flow, 0.1);
    }

    #[test]
    fn classify_listen_is_the_engines_rule() {
        for (listened, duration) in [
            (0, 0),
            (29, 0),
            (30, 0),
            (240, 0),
            (29, 40),
            (31, 40),
            (100, 300),
            (149, 300),
            (150, 300),
            (254, 300),
            (255, 300),
            (290, 300),
        ] {
            let ours = classify_listen(listened, duration);
            let engine = rt::classify_listen(listened as u32, duration as u32);
            let expected = match engine {
                rt::ListenOutcome::Completed => ListenOutcome::Completed,
                rt::ListenOutcome::Partial => ListenOutcome::Partial,
                rt::ListenOutcome::Skipped => ListenOutcome::Skipped,
            };
            assert_eq!(ours, expected, "{listened} s of {duration} s");
        }
        assert_eq!(classify_listen(10, 300), ListenOutcome::Skipped);
        assert_eq!(classify_listen(200, 300), ListenOutcome::Partial);
        assert_eq!(classify_listen(300, 300), ListenOutcome::Completed);
        // a negative reading from the player is "nothing heard", not a panic
        assert_eq!(classify_listen(-5, 300), ListenOutcome::Skipped);
        assert_eq!(classify_listen(-5, -1), ListenOutcome::Skipped);
    }

    #[test]
    fn the_time_of_day_factor_is_the_engines_and_reads_hours_modulo_a_day() {
        assert_eq!(time_of_day_factor(8, 8), rt::time_of_day_factor(8, 8));
        assert_eq!(time_of_day_factor(8, 20), rt::time_of_day_factor(8, 20));
        assert_eq!(time_of_day_factor(23, 1), rt::time_of_day_factor(23, 1));
        assert_eq!(time_of_day_factor(32, 8), rt::time_of_day_factor(8, 8));
        assert_eq!(time_of_day_factor(-1, 23), rt::time_of_day_factor(23, 23));
    }

    #[test]
    fn the_current_hour_set_on_the_engine_weighs_plays_near_it_more() {
        let catalog = CatalogData {
            tracks: vec![track(0, 0, "Jazz"), track(1, 1, "Techno")],
            albums: vec![],
            artists: vec![artist(0), artist(1)],
        };
        let history = vec![event(0, false, Some(8)), event(1, false, Some(20))];
        let engine = Engine::new(catalog, tuning(), rating());
        let weight = |p: &Profile, g: &str| {
            p.genre
                .iter()
                .find(|w| w.key == g)
                .map(|w| w.value)
                .unwrap_or(0.0)
        };

        // no hour set: the clock plays no part, both genres weigh alike
        let p = engine.profile(history.clone());
        assert!((weight(&p, "Jazz") - weight(&p, "Techno")).abs() < 1e-6);

        engine.set_now_hour(Some(8));
        let p = engine.profile(history.clone());
        assert!(weight(&p, "Jazz") > weight(&p, "Techno") + 0.1, "{p:?}");

        engine.set_now_hour(Some(20));
        let p = engine.profile(history.clone());
        assert!(weight(&p, "Techno") > weight(&p, "Jazz") + 0.1, "{p:?}");

        // forgetting the hour, or an hour out of range, is "unknown" again
        engine.set_now_hour(Some(99));
        let p = engine.profile(history.clone());
        assert!((weight(&p, "Jazz") - weight(&p, "Techno")).abs() < 1e-6);
        engine.set_now_hour(Some(8));
        engine.set_now_hour(None);
        let p = engine.profile(history);
        assert!((weight(&p, "Jazz") - weight(&p, "Techno")).abs() < 1e-6);
    }

    #[test]
    fn a_skip_sent_by_the_phone_pushes_the_skipped_artist_down_the_batch() {
        // tracks 0..10 each by their own artist, and track 10 a second track
        // by artist 1. Artist 1 finished once lifts track 10; skipping track 1
        // three times on top must push it down again. If the FFI dropped
        // `skipped`, the three rows would read as partial plays and lift
        // artist 1 further instead.
        let mut tracks: Vec<Track> = (0..10).map(|i| track(i, i, "Jazz")).collect();
        tracks.push(track(10, 1, "Jazz"));
        let catalog = CatalogData {
            tracks,
            albums: vec![],
            artists: (0..10).map(artist).collect(),
        };
        let engine = Engine::new(catalog, tuning(), rating());
        let rank_of_10 = |history: Vec<PlayEvent>| {
            engine
                .suggest(history, 5, vec![0, 1], vec![])
                .iter()
                .position(|s| s.track_id == 10)
                .unwrap_or(usize::MAX)
        };
        let played = vec![event(0, false, None), event(1, false, None)];
        let before = rank_of_10(played.clone());
        let mut skipped = played;
        skipped.extend((0..3).map(|_| event(1, true, None)));
        let after = rank_of_10(skipped);
        assert!(after > before, "rank of track 10: {before} -> {after}");
    }

    #[test]
    fn the_constants_carry_the_taste_rework_numbers() {
        let c = constants();
        assert_eq!(c.library_share, rt::LIBRARY_SHARE);
        assert_eq!(c.flow_weight, rt::FLOW_WEIGHT);
        assert_eq!(c.flow_window, rt::FLOW_WINDOW as i32);
        assert_eq!(c.time_of_day_weight, rt::TIME_OF_DAY_WEIGHT);
        assert_eq!(c.skipped_track_penalty, rt::SKIPPED_TRACK_PENALTY);
        assert_eq!(c.skipped_artist_penalty, rt::SKIPPED_ARTIST_PENALTY);
        assert_eq!(c.skipped_genre_penalty, rt::SKIPPED_GENRE_PENALTY);
        assert_eq!(c.album_skipped_track_share, rt::ALBUM_SKIPPED_TRACK_SHARE);
        assert_eq!(c.source_weight_library, rt::SOURCE_WEIGHT_LIBRARY);
        assert_eq!(c.source_weight_search, rt::SOURCE_WEIGHT_SEARCH);
        assert_eq!(c.source_weight_suggestion, rt::SOURCE_WEIGHT_SUGGESTION);
        assert_eq!(c.partial_play_weight, rt::PARTIAL_PLAY_WEIGHT);
        assert_eq!(c.library_seed_weight, rt::LIBRARY_SEED_WEIGHT);
        assert_eq!(c.seed_fade_plays, rt::SEED_FADE_PLAYS);
        assert_eq!(c.skip_early_s, rt::SKIP_EARLY_S as i32);
        assert_eq!(c.skip_fraction, rt::SKIP_FRACTION);
        assert_eq!(c.completed_fraction, rt::COMPLETED_FRACTION);
        assert_eq!(c.completed_tail_s, rt::COMPLETED_TAIL_S as i32);
        assert_eq!(
            c.unknown_duration_completed_s,
            rt::UNKNOWN_DURATION_COMPLETED_S as i32
        );
        assert_eq!(c.known_artist_share, rt::KNOWN_ARTIST_SHARE);
    }

    #[test]
    fn engine_accepts_merges_and_retracts_pluggable_provider_signals() {
        let mut t0 = track(0, 0, "Rock");
        t0.in_library = true;
        let mut t1 = track(1, 1, "Rock");
        t1.in_library = false;
        let mut t2 = track(2, 2, "Rock");
        t2.in_library = false;
        let catalog = CatalogData {
            tracks: vec![t0, t1, t2],
            albums: vec![],
            artists: vec![artist(0), artist(1), artist(2)],
        };
        let mut tune = tuning();
        tune.exploration_share = 0.0;
        tune.flow = 0.0;
        tune.diversity_weight = 0.0;
        let engine = Engine::new(catalog, tune, rating());
        let history = vec![event(0, false, None)];

        engine.set_signals(
            "custom-graph".into(),
            SignalContribution {
                provider: "custom-graph".into(),
                labels: vec![],
                entity_tags: vec![
                    EntityTags {
                        target: EntityTarget::Artist { id: 0 },
                        tags: vec![WeightedTag {
                            name: "krautrock".into(),
                            weight: 1.0,
                        }],
                    },
                    EntityTags {
                        target: EntityTarget::Artist { id: 2 },
                        tags: vec![WeightedTag {
                            name: "krautrock".into(),
                            weight: 1.0,
                        }],
                    },
                ],
                credits: vec![],
                similarity_edges: vec![SimilarityEdge {
                    seed: EntityTarget::Artist { id: 0 },
                    candidate: EntityTarget::Artist { id: 2 },
                    weight: 0.9,
                    kind: SimilarityKind::CoListen,
                }],
                provenance: vec![],
            },
        );
        let with_sig = engine.suggest(history.clone(), 3, vec![0], vec![]);
        assert_eq!(with_sig[0].track_id, 2);

        // Prior-batch exclusion drops track 2 when another candidate exists.
        let excl = engine.suggest_excluding(history.clone(), 1, vec![0], vec![], vec![2]);
        assert_eq!(excl.len(), 1);
        assert_eq!(excl[0].track_id, 1);

        // Retracting signals restores baseline scoring.
        engine.remove_signals("custom-graph".into());
        let after = engine.suggest(history, 3, vec![0], vec![]);
        let s2_before = with_sig.iter().find(|s| s.track_id == 2).unwrap().score;
        let s2_after = after.iter().find(|s| s.track_id == 2).unwrap().score;
        assert!(s2_before > s2_after + 0.15);
        engine.clear_signals();
    }

    #[test]
    fn negative_entity_targets_are_ignored_and_duplicate_impressions_keep_youngest() {
        let mut t0 = track(0, 0, "Rock");
        t0.in_library = true;
        let mut t1 = track(1, 1, "Rock");
        t1.in_library = false;
        let mut t2 = track(2, 2, "Rock");
        t2.in_library = false;
        let catalog = CatalogData {
            tracks: vec![t0, t1, t2],
            albums: vec![],
            artists: vec![artist(0), artist(1), artist(2)],
        };
        let mut tune = tuning();
        tune.exploration_share = 0.0;
        tune.flow = 0.0;
        tune.diversity_weight = 0.0;
        let engine = Engine::new(catalog, tune, rating());
        let history = vec![event(0, false, None)];

        // Negative seed id (-1) must NOT alias onto Artist 0 and boost Artist 2!
        engine.set_signals(
            "noisy".into(),
            SignalContribution {
                provider: "noisy".into(),
                labels: vec![],
                entity_tags: vec![
                    EntityTags {
                        target: EntityTarget::Artist { id: -1 },
                        tags: vec![WeightedTag {
                            name: "shoegaze".into(),
                            weight: 1.0,
                        }],
                    },
                    EntityTags {
                        target: EntityTarget::Artist { id: 2 },
                        tags: vec![WeightedTag {
                            name: "shoegaze".into(),
                            weight: 1.0,
                        }],
                    },
                ],
                credits: vec![],
                similarity_edges: vec![SimilarityEdge {
                    seed: EntityTarget::Artist { id: -1 },
                    candidate: EntityTarget::Artist { id: 2 },
                    weight: 1.0,
                    kind: SimilarityKind::CoListen,
                }],
                provenance: vec![],
            },
        );
        let out = engine.suggest(history.clone(), 2, vec![0], vec![]);
        let s1 = out.iter().find(|s| s.track_id == 1).unwrap().score;
        let s2 = out.iter().find(|s| s.track_id == 2).unwrap().score;
        assert!(
            (s1 - s2).abs() < 1e-4,
            "negative entity id (-1) must not alias onto artist 0: s1={s1}, s2={s2}"
        );
        engine.clear_signals();

        // Duplicate impression entries for track 2: young (10s) followed by old (1_000_000s)
        // must keep the youngest (10s) so impression fatigue still applies.
        engine.set_impressions(Impressions {
            tracks: vec![
                ImpressionEntry { id: 2, age_s: 10 },
                ImpressionEntry {
                    id: 2,
                    age_s: 1_000_000,
                },
            ],
            albums: vec![],
            artists: vec![],
        });
        let with_imp = engine.suggest(history, 2, vec![0], vec![]);
        let i1 = with_imp.iter().find(|s| s.track_id == 1).unwrap().score;
        let i2 = with_imp.iter().find(|s| s.track_id == 2).unwrap().score;
        assert!(
            i1 > i2 + 0.30,
            "duplicate impressions must retain minimum age (10s): i1={i1}, i2={i2}"
        );
    }

    #[test]
    fn politeness_ffi_exposes_limiter_budget_and_cache_tiers() {
        let c = politeness_constants();
        assert_eq!(c.qobuz_max_concurrency, 3);
        assert_eq!(c.qobuz_min_interval_ms, 200);
        assert_eq!(c.qobuz_refresh_miss_budget, 20);
        assert_eq!(c.listenbrainz_min_interval_ms, 1_000);
        assert_eq!(c.musicbrainz_min_interval_ms, 1_150);

        let lim = HostLimiter::new(HostKind::QobuzDiscovery);
        assert_eq!(lim.try_acquire(0), AcquireOutcome::Granted);
        assert_eq!(lim.in_flight(), 1);
        lim.release_status(50, 429, None, None, None);
        assert_eq!(lim.circuit_state(50), CircuitState::Open);

        let budget = DiscoveryBudget::new(2);
        assert!(budget.try_consume());
        assert!(budget.try_consume());
        assert!(!budget.try_consume());
        assert!(budget.exhausted());

        let album_tier = cache_tier_policy("qobuz/album".into());
        assert_eq!(album_tier.positive_ttl_s, 30 * 86_400);
        assert_eq!(album_tier.negative_ttl_s, 7 * 86_400);
        assert_eq!(album_tier.max_entries, 3_000);
        assert_eq!(cache_filename_hex("ABC".into()).len(), 32);
    }
}
