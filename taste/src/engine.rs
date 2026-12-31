//! The scoring engine itself.

use std::collections::HashMap;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::model::Catalogue;
use crate::reasons::Reason;
use crate::signals::{
    norm_key, tag_jaccard, CompiledSignals, EntityTarget, Impressions, LibrarySignals,
    SignalStore, LIBRARY_EXPANDED_ALBUM_BOOST, LIBRARY_PLAYLIST_WEIGHT,
};

/// One row of the listening history — the rebuild's `played_track` table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaySource {
    Library,
    Suggestion,
    Search,
    /// Not a play: a record that came in with the account's Qobuz library, used
    /// to seed the taste profile before the person has played anything here.
    LibrarySeed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayEvent {
    pub track_id: usize,
    /// seconds before "now"; the original stores `played_at` as a timestamp
    pub age_s: u64,
    pub completed: bool,
    pub source: PlaySource,
    /// The person moved on early — `classify_listen` said
    /// [`ListenOutcome::Skipped`] for this play. A skipped row is always also
    /// `completed == false`. It teaches the engine what *not* to offer (the
    /// profile's `skipped_*` aversions) and adds nothing to the positive taste:
    /// the person's report of 2026-12-14 names "as few skips as possible" as the
    /// goal, so a skip may no longer count as a lighter liking (it used to weigh
    /// ×0.55, exactly like a half-heard track). `#[serde(default)]` so a play
    /// log, a fixture or a phone row written before the field existed still
    /// reads, as "not skipped".
    #[serde(default)]
    pub skipped: bool,
    /// The local hour of day (0..=23) the play started at, computed by the
    /// *caller* from its own clock and time zone — the crate stays pure and
    /// never reads a clock. `None` when unknown (an old row, a library seed).
    /// [`TasteProfile::build_for`] uses it to weigh plays made around the
    /// current hour more (see [`time_of_day_factor`]). `#[serde(default)]` for
    /// the same reason as `skipped`.
    #[serde(default)]
    pub local_hour: Option<u8>,
}

impl PlayEvent {
    /// A `library_seed` row is a record that arrived with the account's Qobuz
    /// library, not something the person played, so it is not counted as a play.
    pub fn is_library_seed(&self) -> bool {
        matches!(self.source, PlaySource::LibrarySeed)
    }
}

impl PlaySource {
    /// The word written into the saved play log.
    pub fn key(&self) -> &'static str {
        match self {
            PlaySource::Library => "library",
            PlaySource::Suggestion => "suggestion",
            PlaySource::Search => "search",
            PlaySource::LibrarySeed => "library_seed",
        }
    }

    /// The reverse, for rows read back from the log. An unknown word is treated
    /// as a plain library play, which is the harmless reading.
    pub fn from_key(key: &str) -> PlaySource {
        match key {
            "suggestion" => PlaySource::Suggestion,
            "search" => PlaySource::Search,
            "library_seed" => PlaySource::LibrarySeed,
            _ => PlaySource::Library,
        }
    }
}

// ── Listening outcomes, time of day, flow (this rebuild's own, 2026-12-14) ───
// The person's report of 2026-12-14 (Dutch, translated): *"the taste
// recommender still seems to suggest a lot from my saved albums/tracks. I want
// it to have a better 'flow' and adapt better to the time of day. All in all,
// the goal is to get as few skips etc. from the user as possible, and to have
// the taste playlists played as often as possible (that means we're doing
// well)."* None of the numbers below is read out of the original APK — its
// ranking is remote (`dynamic/suggest`) and it has no skip, flow or clock rule
// of its own that this rebuild could copy. Every one is **this rebuild's own
// choice, estimated**, and is listed as such in `mechanics.json`.

/// A play shorter than this many seconds is a **skip**, whatever the track's
/// length: thirty seconds is the point at which a listener has heard the intro
/// and chosen to leave. Also the usual music-industry threshold for "a play
/// counts". This rebuild's own choice, estimated.
pub const SKIP_EARLY_S: u32 = 30;
/// A play that ends before this share of the track is a **skip** too: the
/// person left in the first half. This rebuild's own choice, estimated.
pub const SKIP_FRACTION: f32 = 0.5;
/// A play that reaches this share of the track counts as **completed**: the
/// outro, the applause or a long fade is not something a person must sit
/// through for the play to count as finished. This rebuild's own choice,
/// estimated.
pub const COMPLETED_FRACTION: f32 = 0.85;
/// A play that ends within this many seconds of the track's end is
/// **completed** whatever its share — it is the rule that makes a short track
/// (a 40-second interlude) count as finished when the player moves on a beat
/// early. This rebuild's own choice, estimated.
pub const COMPLETED_TAIL_S: u32 = 10;
/// With no duration known (0), a play of at least this many seconds counts as
/// completed: four minutes is about a whole pop track. Below `SKIP_EARLY_S` it
/// is a skip; in between it is partial. This rebuild's own choice, estimated.
pub const UNKNOWN_DURATION_COMPLETED_S: u32 = 240;

/// What one play turned out to be, decided by [`classify_listen`] — the one
/// rule the desktop app and the phone share, so a skip on either copy teaches
/// the engine the same thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenOutcome {
    /// Listened to the end (or near enough: `COMPLETED_FRACTION`,
    /// `COMPLETED_TAIL_S`). Written as `completed = true`.
    Completed,
    /// Neither: heard a good part of it, but not the end. Written as
    /// `completed = false, skipped = false` — the lighter positive signal the
    /// engine has always given a half-heard track (`PARTIAL_PLAY_WEIGHT`).
    Partial,
    /// Moved on early (`SKIP_EARLY_S`, `SKIP_FRACTION`). Written as
    /// `completed = false, skipped = true`: no positive weight at all, and an
    /// aversion against the track, its artist and its genre.
    Skipped,
}

impl ListenOutcome {
    /// The word written into a saved play log.
    pub fn key(&self) -> &'static str {
        match self {
            ListenOutcome::Completed => "completed",
            ListenOutcome::Partial => "partial",
            ListenOutcome::Skipped => "skipped",
        }
    }

    /// The reverse; an unknown word is `None` (a row that says nothing about
    /// its outcome stays a plain start row).
    pub fn from_key(key: &str) -> Option<ListenOutcome> {
        match key {
            "completed" => Some(ListenOutcome::Completed),
            "partial" => Some(ListenOutcome::Partial),
            "skipped" => Some(ListenOutcome::Skipped),
            _ => None,
        }
    }

    /// `(completed, skipped)` as a `PlayEvent` carries them.
    pub fn flags(&self) -> (bool, bool) {
        match self {
            ListenOutcome::Completed => (true, false),
            ListenOutcome::Partial => (false, false),
            ListenOutcome::Skipped => (false, true),
        }
    }
}

/// Classify one play from how long it was listened to and how long the track
/// is, both in whole seconds. One rule for both copies (desktop `app.rs`, phone
/// `PlaybackService` through the FFI's `classifyListen`):
///
/// * **duration unknown (0)**: completed at `UNKNOWN_DURATION_COMPLETED_S` or
///   more, skipped under `SKIP_EARLY_S`, otherwise partial;
/// * **completed** when `listened ≥ duration · COMPLETED_FRACTION` or
///   `listened ≥ duration − COMPLETED_TAIL_S` — checked first, so a short track
///   heard to its end is never called a skip by the 30-second rule;
/// * **skipped** when `listened < SKIP_EARLY_S` or
///   `listened < duration · SKIP_FRACTION`;
/// * **partial** otherwise.
pub fn classify_listen(listened_s: u32, duration_s: u32) -> ListenOutcome {
    if duration_s == 0 {
        return if listened_s >= UNKNOWN_DURATION_COMPLETED_S {
            ListenOutcome::Completed
        } else if listened_s < SKIP_EARLY_S {
            ListenOutcome::Skipped
        } else {
            ListenOutcome::Partial
        };
    }
    // f32 throughout, so 255 s of a 300 s track is exactly the 0.85 line
    let listened = listened_s as f32;
    let duration = duration_s as f32;
    if listened >= duration * COMPLETED_FRACTION
        || listened_s >= duration_s.saturating_sub(COMPLETED_TAIL_S)
    {
        ListenOutcome::Completed
    } else if listened_s < SKIP_EARLY_S || listened < duration * SKIP_FRACTION {
        ListenOutcome::Skipped
    } else {
        ListenOutcome::Partial
    }
}

/// How much the time of day weighs: at `TIME_OF_DAY_WEIGHT = 0.6` a play made
/// twelve hours away from now counts 0.4 of one made at this very hour, and an
/// hour of unknown time counts fully. Strong enough that the morning playlist
/// leans to what the person plays in the morning, weak enough that a taste
/// formed in the evening still reaches the morning. This rebuild's own choice,
/// estimated — the person asked for the list to "adapt better to the time of
/// day" (report of 2026-12-14).
pub const TIME_OF_DAY_WEIGHT: f32 = 0.6;

/// The factor a play's weight is multiplied by for the time of day:
/// `(1 − TIME_OF_DAY_WEIGHT) + TIME_OF_DAY_WEIGHT · k(d)`, where `d` is the
/// circular distance in hours between the play's local hour and now (0..=12)
/// and `k(d) = cos(π·d/12)·0.5 + 0.5` — 1 at the same hour, 0.5 six hours away,
/// 0 twelve hours away. Smooth, so 23:00 and 01:00 are neighbours. An hour
/// above 23 is read modulo 24.
pub fn time_of_day_factor(event_hour: u8, now_hour: u8) -> f32 {
    let a = (event_hour % 24) as i32;
    let b = (now_hour % 24) as i32;
    let raw = (a - b).abs();
    let d = raw.min(24 - raw) as f32; // 0..=12
    let k = (std::f32::consts::PI * d / 12.0).cos() * 0.5 + 0.5;
    (1.0 - TIME_OF_DAY_WEIGHT) + TIME_OF_DAY_WEIGHT * k
}

/// The time-of-day factor of one history row at `now_hour`: 1 when either hour
/// is unknown.
fn event_time_factor(e: &PlayEvent, now_hour: Option<u8>) -> f64 {
    match (e.local_hour, now_hour) {
        (Some(h), Some(n)) => time_of_day_factor(h, n) as f64,
        _ => 1.0,
    }
}

/// A play started from the account's own library (or a playlist of it).
pub const SOURCE_WEIGHT_LIBRARY: f32 = 1.0;
/// A play started from a search result: the person went looking, but it was
/// not their own collection; slightly lighter. The 0.85 the engine has always
/// used, now named.
pub const SOURCE_WEIGHT_SEARCH: f32 = 0.85;
/// A play started from a **taste surface** (the For-you / taste playlist, the
/// suggestion shelf, Autoplay). Raised from the old inline 0.60 to 1.0 on
/// 2026-12-14: a taste-playlist track the person let play to the end is the
/// strongest evidence the engine has — it is exactly the outcome the person
/// named as the goal ("the taste playlists played as often as possible"). This
/// rebuild's own choice, estimated.
pub const SOURCE_WEIGHT_SUGGESTION: f32 = 1.0;
/// The weight of a play that was neither completed nor skipped — heard in part.
/// The inline 0.55 the engine has always used for "not completed", now named
/// and no longer applied to skips (a skip weighs zero). This rebuild's own
/// choice, estimated.
pub const PARTIAL_PLAY_WEIGHT: f32 = 0.55;
/// How fast library seeds fade as real listening accumulates: a seed weighs
/// `LIBRARY_SEED_WEIGHT · SEED_FADE_PLAYS / (SEED_FADE_PLAYS + real plays)` —
/// the full 0.70 with no plays, half of it after 40 real plays, a quarter after
/// 120. The report of 2026-12-14 was that the taste list "still suggests a lot
/// from my saved albums": the seeds (one per saved track, with fixed ages that
/// never advance) outweighed the person's actual listening for ever. This
/// rebuild's own choice, estimated.
pub const SEED_FADE_PLAYS: f32 = 40.0;

/// The weight of one library-seed row, given how many real plays the history
/// holds (rows that are neither seeds nor skips). See `SEED_FADE_PLAYS`.
pub fn library_seed_weight(real_plays: usize) -> f32 {
    LIBRARY_SEED_WEIGHT * SEED_FADE_PLAYS / (SEED_FADE_PLAYS + real_plays as f32)
}

/// The weight of a play by where it was started from (`SOURCE_WEIGHT_*`). A
/// library seed is not a play; it is weighed by [`library_seed_weight`], and
/// this returns the unfaded `LIBRARY_SEED_WEIGHT` for it.
pub fn source_weight(source: PlaySource) -> f32 {
    match source {
        PlaySource::Library => SOURCE_WEIGHT_LIBRARY,
        PlaySource::Search => SOURCE_WEIGHT_SEARCH,
        PlaySource::Suggestion => SOURCE_WEIGHT_SUGGESTION,
        PlaySource::LibrarySeed => LIBRARY_SEED_WEIGHT,
    }
}

/// How hard a track the person skipped is pushed down the track shelf,
/// multiplied by its saturated skip aversion (`TasteProfile::skipped_track`,
/// 0..1). At 1.0 a track skipped a few times just now falls below almost any
/// fresh candidate: the person said no to it. This rebuild's own choice,
/// estimated.
pub const SKIPPED_TRACK_PENALTY: f32 = 1.0;
/// How hard a track is pushed down when its **artist** is one the person keeps
/// skipping, × the artist's aversion (0..1). The same number as the album
/// wheel's `WAVED_AWAY_ARTIST_PENALTY`, so a skip and a wave teach alike. This
/// rebuild's own choice, estimated.
pub const SKIPPED_ARTIST_PENALTY: f32 = 0.45;
/// The softer half: a track drops when its **genre** is one the person keeps
/// skipping, × the genre's aversion. Mirrors `WAVED_AWAY_GENRE_PENALTY`. This
/// rebuild's own choice, estimated.
pub const SKIPPED_GENRE_PENALTY: f32 = 0.15;
/// On the album shelf a release carries the strongest skip aversion of its
/// tracks, times this share of `SKIPPED_TRACK_PENALTY`: one skipped song does
/// not condemn a whole record. This rebuild's own choice, estimated.
pub const ALBUM_SKIPPED_TRACK_SHARE: f32 = 0.5;

/// The most of a batch that may be tracks the account already holds
/// (`Track::in_library`). The report of 2026-12-14 — "still suggests a lot from
/// my saved albums/tracks" — is answered with a cap: a quarter of a taste batch
/// may come from the person's own library, the rest is music they do not hold.
/// When the catalogue has too little else, the cap is lifted for the remainder
/// rather than hand over a short batch. `Tuning::library_share` carries it.
/// This rebuild's own choice, estimated.
pub const LIBRARY_SHARE: f32 = 0.25;
/// Default maximum share of already-known artists on discovery shelves
/// (ensuring ≥75% brand-new artists when candidates exist). `Tuning::known_artist_share`
/// carries it. This rebuild's own choice, estimated.
pub const KNOWN_ARTIST_SHARE: f32 = 0.25;
/// Saturation half-point `x / (x + k)` mapping each positive taste dimension
/// cleanly into `[0, 1)` so weights directly govern influence. Estimated.
pub const SCORE_SATURATION_K: f32 = 0.25;
/// Smooth Gaussian kernel width (in years) for era similarity. Estimated.
pub const ERA_SIGMA_YEARS: f32 = 8.0;
/// Maximum positive score contribution from already-known artist familiarity,
/// preventing known artists from swamping brand-new discoveries. Estimated.
pub const ARTIST_FAMILIARITY_CAP: f32 = 0.12;
/// Novelty score for a brand-new artist never touched by the listener's profile.
pub const NOVELTY_UNHEARD_ARTIST: f32 = 1.0;
/// Novelty score for an unplayed upstream track or release by an already-known artist.
pub const NOVELTY_KNOWN_ARTIST_UNPLAYED: f32 = 0.40;
/// Novelty score for an unplayed track or release in the listener's own library
/// by an artist they play (gentler than upstream discovery, so unplayed library
/// cuts by liked artists still surface ahead of unplayed library artists).
pub const NOVELTY_LIBRARY_KNOWN_ARTIST_UNPLAYED: f32 = 0.85;
/// Bounded multi-axis scoring weights (each axis in `[0, 1]`). Estimated.
pub const WEIGHT_NICHE_LABEL: f32 = 0.26;
pub const WEIGHT_GENRE: f32 = 0.20;
pub const WEIGHT_PARENT_GENRE: f32 = 0.08;
pub const WEIGHT_ERA: f32 = 0.10;
pub const WEIGHT_TAGS: f32 = 0.20;
pub const WEIGHT_CO_LISTEN: f32 = 0.22;
pub const WEIGHT_CREDITS: f32 = 0.18;
/// Multi-seed triangulation boost per extra independent seed endorsing a candidate
/// (capped at 3 extra seeds). Estimated.
pub const MULTI_SEED_BONUS_PER_SEED: f32 = 0.35;
/// Multi-provider corroboration boost per extra independent provider endorsing
/// a candidate (capped at 2 extra providers). Estimated.
pub const MULTI_PROVIDER_BONUS_PER_PROVIDER: f32 = 0.30;
/// Gentle boost for candidates matching the spotlighted taste cluster when
/// `Recommender::seed != 0`. Estimated.
pub const CLUSTER_SPOTLIGHT_BONUS: f32 = 0.12;
/// Maximum number of taste clusters extracted from a listener's library. Estimated.
pub const MAX_TASTE_CLUSTERS: usize = 5;
/// Content-similarity MMR weights summing to 1.0. Estimated.
pub const MMR_SIM_ARTIST: f32 = 0.35;
pub const MMR_SIM_LABEL: f32 = 0.20;
pub const MMR_SIM_GENRE: f32 = 0.15;
pub const MMR_SIM_PARENT: f32 = 0.05;
pub const MMR_SIM_TAGS: f32 = 0.15;
pub const MMR_SIM_ERA: f32 = 0.05;
pub const MMR_SIM_SOURCE: f32 = 0.05;
/// Soft/hard per-label cap as a share of a batch during primary MMR & backfill
/// (lifted only if the candidate pool has too few distinct labels). Estimated.
pub const MAX_LABEL_SHARE: f32 = 0.25;

/// Smooth Gaussian similarity between two release years (`exp(-Δy^2 / (2·σ^2))`).
/// Returns `0.0` if either year is unknown (`0`).
pub fn era_kernel(year_a: u16, year_b: u16) -> f32 {
    if year_a == 0 || year_b == 0 {
        return 0.0;
    }
    let d = year_a as f32 - year_b as f32;
    (-(d * d) / (2.0 * ERA_SIGMA_YEARS * ERA_SIGMA_YEARS)).exp()
}

/// Saturate a non-negative raw affinity into `[0, 1)` via `x / (x + k)`.
fn saturate(x: f32, k: f32) -> f32 {
    if x <= 0.0 {
        0.0
    } else {
        x / (x + k)
    }
}

/// Pairwise content similarity between two tracks in `[0, 1]`, replacing the
/// broken `Vec5::cosine` over profile-fit magnitudes:
/// `0.35·same_artist + 0.20·same_label + 0.15·same_genre + 0.05·same_parent
///  + 0.15·tag_jaccard + 0.05·era_closeness + 0.05·same_source_kind`.
pub fn content_similarity_tracks(
    cat: &impl Catalogue,
    signals: &SignalStore,
    a: usize,
    b: usize,
) -> f32 {
    let compiled = signals.compile();
    let tracks = cat.tracks();
    let (Some(x), Some(y)) = (tracks.get(a), tracks.get(b)) else {
        return 0.0;
    };
    let ma = MmrMeta::for_track(a, x, &compiled);
    let mb = MmrMeta::for_track(b, y, &compiled);
    ma.similarity(&mb)
}
/// How much the order of a batch follows **flow** (smooth transitions from one
/// track to the next) against the raw score rank. 0 leaves the score order; 1
/// orders purely by transition within the look-ahead window. 0.6 favours
/// transitions while keeping the best picks near the front.
/// `Tuning::flow` carries it. This rebuild's own choice, estimated.
pub const FLOW_WEIGHT: f32 = 0.6;
/// How far ahead the flow pass looks: the next track is chosen among the first
/// eight remaining picks in rank order, and no pick lands more than
/// `FLOW_WINDOW − 1` places after its rank. This rebuild's own choice,
/// estimated.
pub const FLOW_WINDOW: usize = 8;

/// The five parts of a transition between two tracks, summing to 1. Content
/// only — the two records' own metadata, never the taste profile — so the
/// question is "does B follow A well", not "does the person like B".
pub const TRANSITION_SAME_GENRE: f32 = 0.35;
pub const TRANSITION_SAME_PARENT: f32 = 0.20;
pub const TRANSITION_ERA: f32 = 0.20;
pub const TRANSITION_SAME_LABEL: f32 = 0.10;
pub const TRANSITION_DURATION: f32 = 0.15;
/// Two records this many years apart (or more) share no era at all.
pub const TRANSITION_ERA_SPAN_YEARS: f32 = 20.0;

/// How well track `b` follows track `a`, 0..1: `0.35·[same genre] +
/// 0.20·[same parent genre] + 0.20·era closeness + 0.10·[same label] +
/// 0.15·duration closeness`, where era closeness is
/// `1 − min(|year_a − year_b|, 20)/20` (0 when a year is unknown) and duration
/// closeness `1 − min(|Δduration| / max(duration), 1)` (0 when both are
/// unknown). An empty genre or label never matches. An index outside the
/// catalogue scores 0.
pub fn transition_similarity(cat: &impl Catalogue, a: usize, b: usize) -> f32 {
    let tracks = cat.tracks();
    let (Some(x), Some(y)) = (tracks.get(a), tracks.get(b)) else {
        return 0.0;
    };
    let same = |p: &str, q: &str| !p.is_empty() && p != NO_GENRE && p == q;
    let mut sim = 0.0f32;
    if same(&x.genre, &y.genre) {
        sim += TRANSITION_SAME_GENRE;
    }
    if same(&x.parent_genre, &y.parent_genre) {
        sim += TRANSITION_SAME_PARENT;
    }
    if x.year > 0 && y.year > 0 {
        let gap = (x.year as f32 - y.year as f32).abs().min(TRANSITION_ERA_SPAN_YEARS);
        sim += TRANSITION_ERA * (1.0 - gap / TRANSITION_ERA_SPAN_YEARS);
    }
    if !x.label.is_empty() && x.label == y.label {
        sim += TRANSITION_SAME_LABEL;
    }
    let longest = x.duration_s.max(y.duration_s);
    if longest > 0 {
        let gap = (x.duration_s as f32 - y.duration_s as f32).abs() / longest as f32;
        sim += TRANSITION_DURATION * (1.0 - gap.min(1.0));
    }
    sim
}

/// The track a batch's flow continues from (see [`sequence_for_flow`]): the
/// newest row of `history` that is a real play — not a library seed — that the
/// person did not skip, and whose track is in the catalogue.
///
/// Two rules beyond the spec's plain "newest non-seed row" (review of
/// 2026-12-14, this rebuild's own choice):
///
/// * A skipped row is not an anchor. A skip is the person moving *away* from
///   that record; opening the next batch with the pick most like it would steer
///   the first transition back toward what was just rejected, against the
///   "as few skips as possible" goal of the report.
/// * Rows of equal age go to the one appended last. The desktop pushes every
///   play of the running session with `age_s == 0` (it does not re-age them), so
///   `Iterator::min_by_key`, which keeps the *first* of equal minima, pinned the
///   anchor to the session's first play. This is the same tie rule as the
///   desktop's `listen::mark_outcome` (the later index wins).
pub(crate) fn flow_anchor(history: &[PlayEvent], n_tracks: usize) -> Option<usize> {
    history
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_library_seed() && !e.skipped && e.track_id < n_tracks)
        .max_by_key(|(i, e)| (std::cmp::Reverse(e.age_s), *i))
        .map(|(_, e)| e.track_id)
}

/// Put a batch in a listening order: a greedy, windowed chain that favours
/// smooth transitions while keeping the best picks near the front.
///
/// `rank_pos` is each pick's position in the incoming (score) order. Starting
/// from `anchor` (the track playing or played last, if any), each step looks at
/// the first `FLOW_WINDOW` remaining picks in rank order and takes the argmax of
/// `flow · transition_similarity(prev, c) − (1 − flow) · (rank_pos(c) −
/// rank_pos(first remaining)) / FLOW_WINDOW`. With nothing before it (no anchor,
/// first step) the first remaining pick is taken. Two tracks by the same artist
/// are never adjacent unless every pick in the window is by that artist. A pick
/// is never moved more than `FLOW_WINDOW − 1` places after its rank: when the
/// first remaining pick reaches that bound it is taken. `flow ≤ 0` returns the
/// batch unchanged; `flow` above 1 is read as 1.
pub fn sequence_for_flow(
    cat: &impl Catalogue,
    picks: Vec<Suggestion>,
    anchor: Option<usize>,
    flow: f32,
) -> Vec<Suggestion> {
    if flow.is_nan() || flow <= 0.0 || picks.len() < 2 {
        return picks;
    }
    let flow = flow.min(1.0);
    let tracks = cat.tracks();
    let artist_of = |t: usize| tracks.get(t).map(|x| x.artist_id);
    // (rank in the incoming order, pick), still in rank order
    let mut remaining: Vec<(usize, Suggestion)> = picks.into_iter().enumerate().collect();
    let mut out: Vec<Suggestion> = Vec::with_capacity(remaining.len());
    let mut prev: Option<usize> = anchor.filter(|t| *t < tracks.len());
    while !remaining.is_empty() {
        let first_rank = remaining[0].0;
        // the bound: no pick lands more than FLOW_WINDOW − 1 places after its rank
        let forced = out.len() + 1 >= first_rank + FLOW_WINDOW;
        let choice = match prev {
            _ if forced => 0,
            None => 0,
            Some(p) => {
                let window = remaining.len().min(FLOW_WINDOW);
                let prev_artist = artist_of(p);
                let other_artist: Vec<usize> = (0..window)
                    .filter(|&i| artist_of(remaining[i].1.track_id) != prev_artist)
                    .collect();
                let candidates: Vec<usize> =
                    if other_artist.is_empty() { (0..window).collect() } else { other_artist };
                // Look ahead: prefer a candidate after which the rest can still
                // be laid out with no artist twice in a row, so a greedy step
                // does not strand two tracks by one artist at the end.
                let arrangeable: Vec<usize> = candidates
                    .iter()
                    .copied()
                    .filter(|&i| {
                        let picked = artist_of(remaining[i].1.track_id);
                        let mut counts: HashMap<Option<usize>, usize> = HashMap::new();
                        for (j, (_, r)) in remaining.iter().enumerate() {
                            if j != i {
                                *counts.entry(artist_of(r.track_id)).or_insert(0) += 1;
                            }
                        }
                        let m = remaining.len() - 1;
                        counts.iter().all(|(a, c)| {
                            if *a == picked {
                                *c <= m / 2
                            } else {
                                *c <= m.div_ceil(2)
                            }
                        })
                    })
                    .collect();
                let candidates = if arrangeable.is_empty() { candidates } else { arrangeable };
                let mut best = candidates[0];
                let mut best_v = f32::MIN;
                for i in candidates {
                    let (rank, s) = &remaining[i];
                    let v = flow * transition_similarity(cat, p, s.track_id)
                        - (1.0 - flow) * (rank - first_rank) as f32 / FLOW_WINDOW as f32;
                    if v > best_v + 1e-6 {
                        best_v = v;
                        best = i;
                    }
                }
                best
            }
        };
        let (_, s) = remaining.remove(choice);
        prev = Some(s.track_id);
        out.push(s);
    }
    out
}

/// The 7-day window the original's ItemRatingSettings names (`rollingDayCount`).
pub const ROLLING_WINDOW_DAYS: u64 = 7;

// ── The original's ItemRatingSettings, read out of the APK ───────────────────
// class com.qobuz.android.domain.model.recommendation.ItemRatingSettings
// (classes3.dex). The seven field names come from the class's own toString();
// the default values from its <clinit> at offsets 000b–0013; the live values
// and the SharedPreferences keys from its only real call site
// Lsu0;->U(Landroid/content/Context;) (classes.dex, offsets 000a–0039). The
// arithmetic that consumes them is Lw27;->a(ItemRatingSettings, Continuation)
// (classes3.dex, offsets 00ec–015e) — see item_rating() below.
pub const LAUNCH_DECAY_DAYS: u64 = 7; // launchedAtDecayDayCount (b) = 7L
pub const MAX_LAUNCHES: u32 = 5; // maxLaunches (c) = 5
pub const MAX_PLAYS: u32 = 30; // maxPlays (d) = 0x1e
pub const LAST_LAUNCH_WEIGHT: u32 = 4; // lastLaunchWeight (e) = 4
pub const LAUNCH_COUNT_WEIGHT: u32 = 2; // launchCountWeight (f) = 2
pub const PLAY_COUNT_WEIGHT: u32 = 3; // playCountWeight (g) = 3
/// Ceiling of the original's rating: (4 + 2 + 3) × 100.
pub const RATING_CEILING: f32 = 900.0;
/// The SharedPreferences file the original keeps these in, and its six keys.
/// `Lsu0;->U(Landroid/content/Context;)` (classes.dex, offsets 0003 and
/// 000c–0030) names every one of them, and `ItemRatingSettings;->toString()`
/// names the seven fields they fill. The desktop app reads and writes the file
/// (see `src/rating_prefs.rs`); the crate only parses its text.
pub const RATING_PREFS_FILE: &str = "ITEM_RATING_SETTINGS_PREFS";
pub const RATING_PREF_KEYS: [&str; 6] = [
    "ITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_WEIGHT",
    "ITEM_RATING_SETTINGS_PREF_LAUNCH_COUNT_WEIGHT",
    "ITEM_RATING_SETTINGS_PREF_PLAY_COUNT_WEIGHT",
    "ITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_DECAY",
    "ITEM_RATING_SETTINGS_PREF_LAUNCH_MAX_COUNT",
    "ITEM_RATING_SETTINGS_PREF_PLAY_MAX_COUNT",
];

/// The original's seven `ItemRatingSettings` fields, in the order the class's
/// own `toString()` prints them. `Lsu0;->U` fills six of them out of
/// `ITEM_RATING_SETTINGS_PREFS` and hard-codes the seventh — `rollingDayCount`
/// is `const/4 v3, 7` at classes.dex offset 0038 and is never read from the
/// preferences at all, so nothing here reads it either.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatingSettings {
    /// (a) `rollingDayCount` — the rolling window the profile counts plays in.
    pub rolling_day_count: i32,
    /// (b) `launchedAtDecayDayCount` — the e-folding clock of the recency term.
    pub launched_at_decay_day_count: i64,
    /// (c) `maxLaunches` — the launch count at which the launch term saturates.
    pub max_launches: i32,
    /// (d) `maxPlays` — the play count at which the play term saturates.
    pub max_plays: i32,
    /// (e) `lastLaunchWeight` — the weight of the recency term.
    pub last_launch_weight: i32,
    /// (f) `launchCountWeight` — the weight of the launch-count term.
    pub launch_count_weight: i32,
    /// (g) `playCountWeight` — the weight of the play-count term.
    pub play_count_weight: i32,
}

/// The defaults `ItemRatingSettings;-><clinit>()V` fills its singleton with —
/// `(7, 7L, 5, 30, 4, 2, 3)`, `const/4 v3, 7` … `const/4 v10, 3` at classes3.dex
/// code-unit offsets 000b–0013 — which is also what `Lsu0;->U` passes for each
/// key when the preference is unset.
pub const DEFAULT_RATING_SETTINGS: RatingSettings = RatingSettings {
    rolling_day_count: ROLLING_WINDOW_DAYS as i32,
    launched_at_decay_day_count: LAUNCH_DECAY_DAYS as i64,
    max_launches: MAX_LAUNCHES as i32,
    max_plays: MAX_PLAYS as i32,
    last_launch_weight: LAST_LAUNCH_WEIGHT as i32,
    launch_count_weight: LAUNCH_COUNT_WEIGHT as i32,
    play_count_weight: PLAY_COUNT_WEIGHT as i32,
};

impl Default for RatingSettings {
    fn default() -> Self {
        DEFAULT_RATING_SETTINGS
    }
}

/// The first integer that follows `key`, inside the same tag or line. Android
/// writes these preferences as XML (`<int name="KEY" value="4"/>`,
/// `<long name="KEY" value="7"/>`, `<string name="KEY">4</string>`) and a plain
/// `KEY=4` line is easier to write by hand, so both forms put the value
/// immediately after the key and one scanner reads either. A key that is not in
/// the document, or whose value is not a number, is simply not found.
fn value_after_key(text: &str, key: &str) -> Option<i64> {
    let pos = text.find(key)?;
    let rest = &text[pos + key.len()..];
    // The value is inside the same tag, or on the same line, as the key.
    let stop = rest
        .find(|c: char| c == '<' || c == '\n' || c == '\r' || c == ';')
        .unwrap_or(rest.len())
        .min(64);
    let seg = &rest[..stop];
    let start = seg.find(|c: char| c.is_ascii_digit() || c == '-')?;
    let tail = &seg[start..];
    let end = tail
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(tail.len());
    tail[..end].parse::<i64>().ok()
}

impl RatingSettings {
    /// Read the six preferences out of a document, on top of the original's
    /// defaults. A key the document does not carry, or a value that is not a
    /// number, keeps the default: a damaged or half-written file must never
    /// change how the engine scores, silently or otherwise.
    pub fn parse(text: &str) -> RatingSettings {
        let mut s = RatingSettings::default();
        for key in RATING_PREF_KEYS {
            let Some(v) = value_after_key(text, key) else {
                continue;
            };
            match key {
                "ITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_WEIGHT" => s.last_launch_weight = v as i32,
                "ITEM_RATING_SETTINGS_PREF_LAUNCH_COUNT_WEIGHT" => s.launch_count_weight = v as i32,
                "ITEM_RATING_SETTINGS_PREF_PLAY_COUNT_WEIGHT" => s.play_count_weight = v as i32,
                "ITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_DECAY" => {
                    s.launched_at_decay_day_count = v
                }
                "ITEM_RATING_SETTINGS_PREF_LAUNCH_MAX_COUNT" => s.max_launches = v as i32,
                "ITEM_RATING_SETTINGS_PREF_PLAY_MAX_COUNT" => s.max_plays = v as i32,
                _ => {}
            }
        }
        s
    }
}

/// The original's own item rating, as `Lw27;->a` computes it: three terms each
/// scaled to 0..100 (an exponential recency, a launch-count ratio and a
/// play-count ratio, the two ratios capped at 1) multiplied by their weights
/// and summed. The original sorts a list by this, descending. Used here to
/// measure how *familiar* a track already is.
///
/// Each term is rounded to a whole number before it is weighted, by
/// `Lt09;->G(D)I` (`classes.dex` offsets 0000–0028), called from `Lw27;->a` at
/// `classes3.dex` offsets `0108`, `0120` and `0138`. `Lt09;->G` is Kotlin's
/// `roundToInt`: `Math.round(D)` (half **up**) then `long→int`, with the
/// saturating edges NaN→0 (logged) and out-of-`int`→`Int.MIN/MAX`. So a term is
/// rounded, not truncated — `100·e^{-age/7d}` at a one-week age is
/// `36.787…` → `37`, not `36` (see `the_rating_rounds_like_lt09_g`).
///
/// The seven numbers it runs on are passed in as `s` — the original's own
/// defaults unless an `ITEM_RATING_SETTINGS_PREFS` file put others in force,
/// which is exactly the seven `Lw27;->a` reads off the `ItemRatingSettings` it is
/// handed.
pub fn item_rating_terms(s: RatingSettings, age_s: u64, launches: u32, plays: u32) -> (u32, u32, u32) {
    let decay_ms = (s.launched_at_decay_day_count.max(1) as u64 * 86_400_000) as f64;
    let recency = 100.0 * (-((age_s as f64 * 1000.0) / decay_ms)).exp();
    let rec_term = recency.round() as u32 * s.last_launch_weight.max(0) as u32;
    let max_launches = s.max_launches.max(1) as f64;
    let max_plays = s.max_plays.max(1) as f64;
    let launch_term = (100.0 * (launches as f64 / max_launches).min(1.0)).round() as u32
        * s.launch_count_weight.max(0) as u32;
    let play_term = (100.0 * (plays as f64 / max_plays).min(1.0)).round() as u32
        * s.play_count_weight.max(0) as u32;
    (rec_term, launch_term, play_term)
}

pub fn item_rating(s: RatingSettings, age_s: u64, launches: u32, plays: u32) -> f32 {
    let (rec_term, launch_term, play_term) = item_rating_terms(s, age_s, launches, plays);
    (rec_term + launch_term + play_term) as f32
}

/// The original keeps the rating and its working together: `Lw27;->a` builds a
/// `Lu27;(int, java.lang.String)` at classes3.dex code-unit offset 015e whose
/// int is the rating and whose string is the three weighted terms joined with
/// `" + "` (the three appends at code-unit offsets 0149–0157). This is that
/// string — `"<recency> + <launches> + <plays>"` — so a screen can show how a
/// figure was arrived at, exactly as the original carries it.
pub fn item_rating_breakdown(s: RatingSettings, age_s: u64, launches: u32, plays: u32) -> String {
    let (rec_term, launch_term, play_term) = item_rating_terms(s, age_s, launches, plays);
    format!("{rec_term} + {launch_term} + {play_term}")
}

/// `Lcx8;->f`'s `listenedTracksIds` window over the play queue, as the bytecode
/// computes it (classes3.dex offsets 0020–0040): the end is the queue length
/// `TRACKS_TO_ANALYSE` entries before the end (clamped at 0), the start is a
/// `LISTENED_WINDOW`-deep stretch before that (clamped at 0), and a queue no
/// longer than the analysed tail yields an empty window. The original posts the
/// entries in this range as the ids it has listened to.
pub fn suggestion_window(queue_len: usize) -> std::ops::Range<usize> {
    let end = queue_len.saturating_sub(TRACKS_TO_ANALYSE);
    let start = end.saturating_sub(LISTENED_WINDOW);
    start..end
}

/// A tiny deterministic PRNG (splitmix64), so a mix is reproducible from its
/// seed. `Lllc;->b` shuffles with `Collections;->shuffle` and does not care which
/// order it lands in; a fixed seed keeps the rebuild's own tests honest.
fn next_rand(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn shuffle<T>(v: &mut [T], state: &mut u64) {
    for i in (1..v.len()).rev() {
        let j = (next_rand(state) % (i as u64 + 1)) as usize;
        v.swap(i, j);
    }
}

/// `Lllc;->b(int target, List excludedIds, List rows)` — the original's own
/// "build a list out of the play history" rule, re-read from classes3.dex:
///
/// * the rows are put in `played_at` order first (`Ljo2;->a1` with the class's
///   own comparator) and any whose track id (`Lf7b;->d`) is already in
///   `excludedIds` is dropped;
/// * the rest are grouped by artist (`Lf7b;->f`), keeping the order they were
///   seen in (a `LinkedHashMap`);
/// * each artist contributes **at most `MIX_TRACKS_PER_ARTIST`** tracks: its
///   **`MIX_ARTIST_POOL`** newest plays are taken (`const/16 v3, 0xa`), shuffled
///   (`Collections;->shuffle`), then cut to three (`const/4 v4, 3`);
/// * accumulation stops the moment `target` ids are held, and the result is
///   truncated to `target`; a group that runs out before `target` is reached
///   restarts once with nothing excluded.
///
/// `Lllc;->f` is the query that feeds it (`… FROM played_track … ORDER BY
/// pt.played_at DESC LIMIT ?`), and it cuts the rows to `PLAYED_TRACK_QUERY_CAP`
/// before calling this method — so the history is read newest-first and bounded
/// at 50 here too. In the original the query is per genre (`WHERE pt.genre_id IN
/// (…)`); the rebuild applies the same shape to the whole play history.
pub fn mix_from_history(
    cat: &impl Catalogue,
    history: &[PlayEvent],
    excluded: &[usize],
    target: usize,
    seed: u64,
) -> Vec<usize> {
    if target == 0 {
        return Vec::new();
    }
    let len = cat.tracks().len();
    // newest first; a library seed is not a played_track row, so it is not here,
    // and an out-of-range id (a row from a catalogue that has since shrunk) is
    // skipped rather than indexed.
    let mut rows: Vec<usize> = history
        .iter()
        .filter(|e| !e.is_library_seed())
        .map(|e| e.track_id)
        .filter(|t| *t < len)
        .collect();
    rows.truncate(PLAYED_TRACK_QUERY_CAP);
    rows.retain(|t| !excluded.contains(t));

    // group by artist, first-seen order
    let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut index: HashMap<usize, usize> = HashMap::new();
    for t in &rows {
        let artist = cat.tracks()[*t].artist_id;
        match index.get(&artist) {
            Some(&i) => groups[i].1.push(*t),
            None => {
                index.insert(artist, groups.len());
                groups.push((artist, vec![*t]));
            }
        }
    }

    let mut out: Vec<usize> = Vec::with_capacity(target);
    let mut rng = seed | 1;
    for (_, mut ids) in groups {
        ids.truncate(MIX_ARTIST_POOL);
        shuffle(&mut ids, &mut rng);
        ids.truncate(MIX_TRACKS_PER_ARTIST);
        out.extend(ids);
        if out.len() >= target {
            break;
        }
    }
    out.truncate(target);
    out
}

/// `Lw27;->a` news up a `Lno2` cursor and holds `const/16 v11, 250`
/// (classes3.dex code-unit 0052 / byte 00a8): the per-item launch history the
/// rating runs over is read **250 rows at a time**. Modelled here as the newest
/// `RATING_HISTORY_PAGE` rows of the listening history — a track's standing is
/// scored from at most this many of its own rows, not the whole log.
pub const RATING_HISTORY_PAGE: usize = 250;

/// The **second** flow `Lw27;->a` reads is paged differently from the first.
/// Where the launch rows go through `Lno2;-><init>(0xfa, gm7)` — 250 at a time —
/// the play rows go through `Lq9a;-><init>(0x18)` (`const/16 v11, 0x18` at
/// classes3.dex code-unit offset **006e**, the lambda called with `Le7b;->h`),
/// i.e. **24** at a time. Read out of the bytecode this pass: the element of
/// that second list is the one whose `Lr6f;->b:I` is divided by `maxPlays` and
/// weighted by `playCountWeight` (@0129–013b), so this page bounds the plays
/// that feed the rating, exactly as `RATING_HISTORY_PAGE` bounds the launches.
pub const PLAY_HISTORY_PAGE: usize = 24;

// ── The original's own radio-seed rule: Lthc;->k, off Lllc;->g ───────────────
// Read out of classes3.dex this pass, by following the `ItemRatingSettings`
// singleton to its consumers (android_class_users_find). `Lthc;->k(Li63;)`
// calls the recommendation use case (`Lllc;->g`, reached through the `Lrlc`
// interface) with the default rating settings, so it is handed the rated play
// history as `Ljic;` items — each a `Lhm7;` entry beside its `Lu27;` rating
// (`Ljic;->a:Lhm7;`, `Ljic;->b:Lu27;`). It takes each entry's `Lhm7;` (its `a`
// is the seed id, its `b` a `Lcm7;` kind) and builds the radio-seed list:
//
//   albums   = entries(of kind Lcm7;->b).take(20)   // ordinal 0 -> RadioType$Album
//   artists  = entries(of kind Lcm7;->d).take(20)   // ordinal 2 -> RadioType$Artist
//   seeds    = distinct(albums + artists)           // Ljo2;->m1
//   shuffled = Collections;->shuffle(seeds), then Ljo2;->a1 with Lsc6(22)
//   each seed becomes a RadioDomain(seedType, id, title, subtitle, ...)
//
// and `Lcm7;` (classes3.dex, an enum whose constants are `b,c,d,e,f,…`, so `b`
// is ordinal 0 and `d` ordinal 2 — exactly the two the map handles) means an
// entry of any other kind is dropped (`move-object v4, v2` then
// `if-nez v4, :0136`). So the original's seed list is **two kinds, twenty
// each**; it is the same shape as this rebuild's two upstream sources.

/// The most seeds of a single kind the original takes into its radio-seed list:
/// `const/16 v0, 0x14` — **20** — in `Lthc;->k` (classes3.dex), the argument of
/// the first take at offset `00a0` (the album kind, `Lcm7;->b`) and of the
/// second at offset `00e8` (the artist kind, `Lcm7;->d`).
pub const RADIO_SEEDS_PER_KIND: usize = 20;

/// `Lthc;->k`'s seed list, as the bytecode builds it: at most
/// `RADIO_SEEDS_PER_KIND` ids of **each** kind, empty ids dropped and duplicates
/// removed (`Ljo2;->m1`), keeping the newest first because the list it is
/// derived from is the rated history the use case returns.
///
/// The original concatenates the two kinds and shuffles them together
/// (`Collections;->shuffle`) before sorting the result; this returns the
/// album-kind list first and the artist-kind list second, because the rebuild's
/// two upstream sources are addressed separately (`album/suggest` takes an album
/// id, `radio/artist` an artist id) and a fetch whose seeds changed order
/// between runs would not be reproducible. An id that is blank after trimming is
/// dropped, and the retained id is the trimmed one.
pub fn radio_seed_plan(album_ids: &[String], artist_ids: &[String]) -> (Vec<String>, Vec<String>) {
    let take = |ids: &[String]| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for id in ids {
            let id = id.trim();
            if id.is_empty() || out.iter().any(|kept| kept == id) {
                continue;
            }
            out.push(id.to_string());
            if out.len() >= RADIO_SEEDS_PER_KIND {
                break;
            }
        }
        out
    };
    (take(album_ids), take(artist_ids))
}

/// The rows of the history the rating pass scores: the **newest**
/// `RATING_HISTORY_PAGE` of them (`Lw27;->a`'s 250-row page, `Lno2;-><init>(0xfa)`
/// @ classes3.dex 0054 — the original's query pages `played_at` newest first),
/// or the whole history when it is shorter than one page.
///
/// Selected **by age**, not by position. The history is not in date order: it
/// holds the saved `played_track` rows (newest first) followed by the
/// library-seed rows §13.3 puts in, and a later play is appended as it happens.
/// Taking the tail of the slice — what this did until §54.6 — therefore selected
/// the *seeds*, which are not plays at all, so the rating pass saw no real play
/// and the played-again penalty never applied. Sorting by age picks the rows the
/// original's own paged query would.
pub(crate) fn rating_history(history: &[PlayEvent]) -> Vec<&PlayEvent> {
    let mut rows: Vec<&PlayEvent> = history.iter().filter(|e| !e.is_library_seed()).collect();
    rows.sort_by_key(|e| e.age_s); // newest first
    rows.truncate(RATING_HISTORY_PAGE);
    rows
}

/// `Lw27;->a`'s two counts per item, as its two paged queries produce them:
/// **launches** over the newest `RATING_HISTORY_PAGE` (250) rows, **plays** over
/// the newest `PLAY_HISTORY_PAGE` (24) *finished* rows of the same window, plus
/// the most recent stamp of them (the `Ljm7;->d:J` the exponential term decays
/// from). A `library_seed` row is not a `played_track` row, so it counts as
/// neither. Both pages are the original's own (`Lno2;-><init>(0xfa)` @0054 and
/// `Lq9a;-><init>(0x18)` @006e, classes3.dex).
pub fn launch_and_play_counts(history: &[PlayEvent]) -> HashMap<usize, (u64, u32, u32)> {
    let page = rating_history(history);
    let finished: Vec<usize> = page
        .iter()
        .filter(|e| e.completed && !e.is_library_seed())
        .map(|e| e.track_id)
        .collect();
    // `page` is newest first, so the **newest** PLAY_HISTORY_PAGE finished rows
    // are its first few, not its last (the original's play query is paged the
    // same way, newest first — `Lq9a;-><init>(0x18)` @ classes3.dex 006e).
    let play_page = &finished[..finished.len().min(PLAY_HISTORY_PAGE)];

    let mut seen: HashMap<usize, (u64, u32, u32)> = HashMap::new();
    for e in page.iter().filter(|e| !e.is_library_seed()) {
        let ent = seen.entry(e.track_id).or_insert((e.age_s, 0, 0));
        ent.0 = ent.0.min(e.age_s);
        ent.1 += 1; // a launch row
    }
    for t in play_page {
        if let Some(ent) = seen.get_mut(t) {
            ent.2 += 1; // a play row, inside the 24-row play page
        }
    }
    seen
}

/// One entry of the original's own rated list: the item's id beside the rating
/// `Lw27;->a` gave it and that rating's own working (the `Lu27;(int, String)`
/// the method builds at classes3.dex code-unit `015e`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatedItem {
    pub track_id: usize,
    pub rating: u32,
    pub breakdown: String,
}

/// The list `Lw27;->a` returns — the original's own **ranked user items**, the
/// list its Lab screen labels *"Top rated items"* (`settings_lab_top_rated_items_title`,
/// res/values strings, with `…_description` = *"Display ranked user items"*) —
/// rebuilt here: every distinct track of the rated history beside its rating and
/// the rating's working, in exactly the order the original puts them.
///
/// The order is read out of the comparator, not assumed. `Lw27;->a` sorts the
/// list with `Ljo2;->a1(List, Comparator)` at classes3.dex code-unit `0170`,
/// where the comparator is a `Lsc6;` made at `016b` and built at `016d` with
/// selector id **2** (`const/4 v5, 2` at `0021`). Selector 2's arm of
/// `Lsc6;->compare` (classes3.dex code units `0218`–`0234`) reads each element's
/// `Lu27;->a` — the rating int — and calls `Lng5;->v` (Kotlin's `compareValues`,
/// i.e. `a.compareTo(b)`) as `compareValues(rating(second), rating(first))`: the
/// two ratings are handed over in reverse, which is what a `compareByDescending`
/// selector compiles to. So the list is **descending by the rating** — the
/// highest-rated item first — and, `Ljo2;->a1` being a stable sort, items of
/// equal rating keep the order the rated page produced them in.
///
/// A `library_seed` row is not a `played_track` row (§13.3), so it is not rated
/// and is never in the list. `n` caps how many entries come back (0 returns an
/// empty list); the original returns the whole list, so the cap is this
/// rebuild's own choice wherever it is used, never a number of the original's.
/// A row whose track id is not in the catalogue is skipped rather than indexed.
pub fn top_rated_items(
    cat: &impl Catalogue,
    history: &[PlayEvent],
    n: usize,
    settings: RatingSettings,
) -> Vec<RatedItem> {
    let counts = launch_and_play_counts(history);
    let len = cat.tracks().len();
    // First-seen order over the rated page, so equal ratings keep a stable,
    // reproducible order (a HashMap's iteration order would not).
    let mut order: Vec<usize> = Vec::new();
    for e in rating_history(history).iter().filter(|e| !e.is_library_seed()) {
        if e.track_id < len && !order.contains(&e.track_id) {
            order.push(e.track_id);
        }
    }
    let mut items: Vec<RatedItem> = order
        .into_iter()
        .filter_map(|t| {
            counts.get(&t).map(|(age, launches, plays)| RatedItem {
                track_id: t,
                rating: item_rating(settings, *age, *launches, *plays) as u32,
                breakdown: item_rating_breakdown(settings, *age, *launches, *plays),
            })
        })
        .collect();
    // the original's own order: Lsc6;->compare's selector-2 arm — descending by rating
    items.sort_by(|a, b| b.rating.cmp(&a.rating));
    items.truncate(n);
    items
}

/// Weights over the five taste dimensions. Designed for this rebuild; the
/// original has no per-dimension weights of its own (its ranking is remote).
pub fn taste_weights() -> [(&'static str, f32); 5] {
    [
        ("genre", 0.34),
        ("artist", 0.30),
        ("label", 0.14),
        ("parent genre", 0.12),
        ("era", 0.10),
    ]
}

/// How hard a track the person has already played is pushed down the list: the
/// original's own item rating, divided by its ceiling, times this. Raised this
/// revision, because the person's report was that the list was almost entirely
/// records already in their history.
pub const ALREADY_PLAYED_PENALTY: f32 = 0.50;
/// Bonus for a candidate whose artist or genre the person is not familiar with.
pub const NOVELTY_WEIGHT: f32 = 0.35;
pub const DIVERSITY_WEIGHT: f32 = 0.60;
/// The share of a suggestion batch that comes from outside the taste profile.
/// Doubled this revision; the slider may now take the whole batch.
pub const EXPLORATION_SHARE: f32 = 0.50;
/// The most of a batch the stretch slider may draw from outside the profile: the
/// whole list, so "as novel as possible" is actually reachable.
pub const MAX_EXPLORATION: f32 = 1.0;
/// Bonus for a candidate that came from an *upstream* Qobuz source
/// (`album/suggest`) rather than the account's library — it is music the person
/// does not hold, which is what makes the list worth reading. Designed for this
/// rebuild, not read out of the original.
pub const UPSTREAM_NOVELTY_WEIGHT: f32 = 0.60;
/// Weight of one record that arrived with the account's Qobuz library rather
/// than being played: real enough to shape the profile, lighter than a play.
pub const LIBRARY_SEED_WEIGHT: f32 = 0.70;
/// Penalty per earlier pick by the same artist, so one name cannot fill the list.
pub const ARTIST_REPEAT_PENALTY: f32 = 1.0;
/// Hard ceiling on how many tracks by one artist a batch may contain.
pub const MAX_PER_ARTIST: usize = 2;
/// How many times the per-artist ceiling music from Qobuz (not in the
/// account's library) may fill before a batch falls back on the library.
/// Designed for this rebuild, 2026-12-20: an artist radio brings many tracks of
/// few artists, and the plain ceiling left most of a pull unused.
pub const UPSTREAM_OVERFLOW_PER_ARTIST: usize = 3;
/// `dynamic/suggest`'s `limit` on the **history-seeded** request — the one the
/// original's own **Autoplay** builds. `Lcx8;->f(Ljava/lang/Object;)` in
/// classes3.dex: `const/16 v6, 0x32` at code-unit `00a9`, i.e. **50**, handed
/// to `Lir4;-><init>(int, ArrayList, List)`; the same method fills that
/// request's listened list from the play queue and its `tracksToAnalyse` from
/// the queue's tail (`TRACKS_TO_ANALYSE`), and names its tracking path
/// "Autoplay".
pub const SUGGESTION_LIMIT_HISTORY: usize = 50;
/// `dynamic/suggest`'s `limit` on the **mix** request — the one that builds the
/// account's For-you playlist. `Ls6g;->c(ArrayList, i63)` in classes3.dex:
/// `const/16 v6, 0x64` at code-unit `00a3`, i.e. **100**, handed to the same
/// `Lir4`. `Ls6g` is the Mix repository — `Ls6g;->d` steps over
/// `MixType$Welcome` and calls `Lfx9;->a(MixType)`, and `Ley9;->a(MixType)` is
/// its own caller — so the "For you playlist" the person asked to page back
/// and forth through is the original's own hundred.
pub const SUGGESTION_LIMIT_MIX: usize = 100;
/// The same request sends at most 5 queue entries as `tracksToAnalyse`
/// (constant 5 at offsets 0024 and 0069 of `Lcx8;->f`), each carrying the
/// track, artist, genre and label ids — `TrackToAnalyse(long,long,long,long)`,
/// built the same way at `Ls6g;->c` code-units `0053`–`009a`: the track's own
/// id, its artist (or its record's), its record's genre and its record's label
/// (`Leke;->e(String)`, 0 when the string is absent).
pub const TRACKS_TO_ANALYSE: usize = 5;
/// `listenedTracksIds` is a window of the play queue: 300 entries ending five
/// before the end (the `-300` and `5` literals in the same method).
pub const LISTENED_WINDOW: usize = 300;
/// How many tracks a suggestion batch holds: the original's own mix size, since
/// the batch *is* the For-you playlist.
pub const SUGGESTION_BATCH: usize = SUGGESTION_LIMIT_MIX;
/// How many tracks **Autoplay** queues behind what is playing: the original's
/// history-seeded request limit, which is the request whose tracking name is
/// "Autoplay".
pub const AUTOPLAY_LIMIT: usize = SUGGESTION_LIMIT_HISTORY;
/// The original's own filter on what a suggestion may be. `Lfr4;->a(Lir4, i63)`
/// in classes3.dex (code-units `00a1`–`00e3`) keeps a returned track only while
/// its id is **not** among the request's listened ids and **not** among the
/// `tracksToAnalyse` it was seeded with. In the Autoplay flow those listened ids
/// are the play queue itself — `Lcx8;->f` reads them off the queue's last
/// `LISTENED_WINDOW` entries — so this rebuild never offers a track that is
/// already queued or playing. The engine's own `ALREADY_PLAYED_PENALTY` still
/// ranks down what the person has heard; this is the hard rule it was missing.
pub const EXCLUDE_QUEUED_TRACKS: bool = true;
/// The second half of the same filter: a returned track is also dropped while it
/// is one of the request's own `tracksToAnalyse` seeds.
///
/// `Lfr4;->a(Lir4, i63)` filters the reply twice — once against
/// `ir4->b` (`listenedTracksIds`, code-units `0067`–`007d`) and once against
/// `ir4->c` (`tracksToAnalyse`, code-units `0094`–`00ca`, where each seed's
/// `Lpbf;->a:J` track id is collected and `contains` rejects the match). So the
/// tracks the batch was *seeded with* are never offered back, whichever flow
/// built the request. This rebuild seeds a batch from the last
/// `TRACKS_TO_ANALYSE` distinct tracks it read the taste from, which is what
/// [`seed_track_ids`] returns.
pub const EXCLUDE_SEED_TRACKS: bool = true;

/// The ids of the tracks a suggestion request is seeded with: the
/// `TRACKS_TO_ANALYSE` most recent distinct tracks in the listening history.
///
/// In the original this is the list it puts in `tracksToAnalyse`
/// (`Lcx8;->f` takes the queue's last five, `Loj2;->d1(5, list)`; `Ls6g;->c`
/// converts every `TrackDomain` it is given). Those ids are then removed from
/// the reply by `Lfr4;->a`.
pub fn seed_track_ids(history: &[PlayEvent]) -> std::collections::HashSet<usize> {
    let mut rows: Vec<&PlayEvent> = history.iter().filter(|e| !e.is_library_seed()).collect();
    rows.sort_by_key(|e| e.age_s); // youngest first: `age_s` counts seconds back
    let mut ids: Vec<usize> = Vec::new();
    for e in rows {
        if !ids.contains(&e.track_id) {
            ids.push(e.track_id);
            if ids.len() == TRACKS_TO_ANALYSE {
                break;
            }
        }
    }
    ids.into_iter().collect()
}
/// `artist_selection_discover_title` in the original's string resources reads
/// "Follow 3+ artists to unlock your For You section", so 3 is the gate.
pub const ARTISTS_TO_UNLOCK: usize = 3;

// ── The album suggester (this rebuild's own) ────────────────────────────────
// The original has no album shelf of its own: its dynamic list is tracks. But
// it *does* carry the two endpoints this shelf is built on — read out of the
// original's own endpoint table this pass, `Lq7d;-><clinit>` (classes3.dex),
// which pairs every endpoint with a two-letter analytics code:
//
//   album/suggest   @ code-unit 002e  ->  "au"
//   dynamic/suggest @ code-unit 0162  ->  "ys"
//
//   (ev_cf8ed674f36a68f0f6cb25ff6c9adaf3ccf90f0fe4076f2264e26ee5a3f7bbc0,
//    the table; ev_96edd1ae6b04c2ca9ee4bb9affbf1327d43a4e16771257da7283af69a09e676d,
//    the class it is read from)
//
// `album/suggest` is the endpoint the original's own library uses to answer
// "more like this release"; it is called with an album id and returns *whole
// releases*. The track suggester already pulls those releases in and then
// flattens them to their tracks; this shelf keeps them as releases and re-ranks
// them by the same taste profile. So the album suggester is the original's own
// album source, ordered by this rebuild's engine, which is exactly the "rather
// than a top-50 of similar artists" the person asked for.
/// How many releases one album batch holds. Designed for this rebuild: the
/// track batch is the original's `dynamic/suggest` limit, 50
/// (`Lcx8;->f`, `const/16 v6, 0x32`); a release is ~10× the commitment of a
/// track, so a smaller shelf of 30 is offered.
pub const ALBUM_SUGGESTION_LIMIT: usize = 30;
/// The album suggester's batch size.
pub const ALBUM_SUGGESTION_BATCH: usize = ALBUM_SUGGESTION_LIMIT;
/// The most releases by one artist a batch may hold. Designed for this rebuild:
/// an album shelf hands you one release per name at a time, so a single
/// prolific artist cannot fill it — press rebuild for a different one.
pub const MAX_ALBUMS_PER_ARTIST: usize = 1;
/// How hard a release whose tracks the person has already played through is
/// pushed down, multiplied by the original's own item rating / 900 (taken over
/// the album's most-played track). Designed for this rebuild.
pub const ALBUM_ALREADY_PLAYED_PENALTY: f32 = 0.55;
/// Redundancy subtracted between two releases already picked, on the same
/// cosine measure the track pass uses. Kept for callers that still name it; the
/// engine itself now reads `Tuning::diversity_weight` (whose default is this
/// value) so the slider reaches both shelves.
pub const ALBUM_DIVERSITY_WEIGHT: f32 = 0.60;
/// How many releases the phone's Quick-pick wheel shows at once. Missing from
/// the desktop copy before the shared crate; the number is the phone's own.
pub const ALBUM_DIAL_SIZE: usize = 5;
/// How many suggestion batches are kept behind the one on screen, so "go back
/// and forth" cannot pile up for ever. The desktop app's `SUGGESTION_PAGES_KEPT`
/// and the phone's were the same number; it lives here so one value is shared.
pub const SUGGESTION_PAGES_KEPT: usize = 8;
/// Bonus for a release that is not in the account's library at all — the whole
/// point of a discovery shelf. Matched to `UPSTREAM_NOVELTY_WEIGHT`.
pub const ALBUM_UPSTREAM_BONUS: f32 = 0.60;
/// How hard a release whose tracks are not in the catalogue is pushed down: a
/// saved album the app has not expanded cannot be played from here, so it
/// should not lead a shelf built to be listened to. Designed for this rebuild.
pub const ALBUM_UNPLAYABLE_PENALTY: f32 = 0.25;
/// How hard a release is pushed down once its artist has had a sleeve waved off
/// the wheel, multiplied by how many of that artist's releases were waved away.
/// The gesture is negative feedback rather than a setting: the record itself
/// never comes back, and its artist falls with it. Mirrors the phone's
/// `WAVED_AWAY_ARTIST_PENALTY` so the two copies learn the same way.
pub const WAVED_AWAY_ARTIST_PENALTY: f32 = 0.45;
/// The softer half of the same learning: a release drops when its genre is the
/// genre of a release waved off the wheel. Mirrors the phone's
/// `WAVED_AWAY_GENRE_PENALTY`.
pub const WAVED_AWAY_GENRE_PENALTY: f32 = 0.15;
/// A release is scored on the *strongest* of its tracks in each taste
/// dimension rather than on their average, so a record with one track that fits
/// is offered even when its filler does not. Designed for this rebuild.
pub const ALBUM_FIT_AGGREGATE: &str = "strongest track per taste dimension, else the release's own metadata";

// ── The original's own list builder: Lllc;->b, off Lllc;->f's query ─────────
// Re-read from the bytecode this pass (classes3.dex). `Lllc;->b(int target,
// List excludedIds, List rows)` orders the played rows, drops the ones whose
// track id is already excluded, groups the rest by artist and lets each artist
// contribute a bounded number of tracks; `Lllc;->f` is the query that feeds it.
/// The artist's newest plays the builder draws from before it picks:
/// `const/16 v3, 0xa` in `Lllc;->b` (classes3.dex), the argument of the first
/// `Ljo2;->c1`/take over the artist's group.
pub const MIX_ARTIST_POOL: usize = 10;
/// How many tracks one artist may contribute, drawn at random from the pool:
/// `const/4 v4, 3` in `Lllc;->b`, the argument of the second take, after
/// `Collections;->shuffle`.
pub const MIX_TRACKS_PER_ARTIST: usize = 3;
/// The played rows `Lllc;->f` reads before it hands them to `Lllc;->b`: its
/// `SELECT pt.*, COUNT(*) … FROM played_track … ORDER BY pt.played_at DESC
/// LIMIT ?` is cut to `const/16 v9, 0x32` — **50** rows — right before the call.
pub const PLAYED_TRACK_QUERY_CAP: usize = 50;

// ── The engine's own tunable knobs ──────────────────────────────────────────
/// Every knob of the suggestion engine in one place, so a whole way of listening
/// can be saved, named, shared with someone else and switched between (see the
/// app's `settings` module). Each field's default is exactly the constant the
/// engine used before this existed, so a fresh `Tuning::default()` changes
/// nothing about the suggestions; a person moves the ones they care about.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tuning {
    /// The share of a batch drawn from outside the taste profile — the stretch
    /// share the slider has always set.
    pub exploration_share: f32,
    /// How hard a track already played is pushed down, × its item rating / ceiling.
    pub already_played_penalty: f32,
    /// Bonus for a candidate whose artist or genre is unfamiliar.
    pub novelty_weight: f32,
    /// Redundancy subtracted between two picks already made (the diversity pass).
    pub diversity_weight: f32,
    /// Bonus for a track from the upstream (`album/suggest` / radio) source.
    pub upstream_track_bonus: f32,
    /// Hard ceiling on how many tracks by one artist a batch may hold.
    pub max_per_artist: usize,
    /// How hard a release whose tracks are worn out is pushed down the album shelf.
    pub album_already_played_penalty: f32,
    /// Bonus for a release the account does not hold — the point of a discovery shelf.
    pub album_upstream_bonus: f32,
    /// The most releases by one artist an album batch may hold.
    pub max_albums_per_artist: usize,
    /// Offer **EPs** on the album shelf beside the albums. Qobuz's own
    /// `release_type` still decides what an EP is; singles are never offered
    /// either way (see `Album::offers_on_album_shelf`).
    pub include_eps_in_albums: bool,
    /// On the *track* shelf, present a new-discovery suggestion as the whole
    /// release it came from — so one suggestion is something to listen to for an
    /// hour rather than a single song.
    pub album_level_new_discoveries: bool,
    /// The most of a batch (tracks on the track shelf, releases on the album
    /// shelf) that may be music the account already holds — `LIBRARY_SHARE` by
    /// default. 0 asks for nothing from the library while anything else is
    /// left; 1 lifts the cap. A batch is never handed over short for it: when
    /// the catalogue holds too little else, the remainder comes from the library.
    pub library_share: f32,
    /// How much a batch's order follows smooth transitions rather than the raw
    /// score rank (`sequence_for_flow`) — `FLOW_WEIGHT` by default; 0 keeps the
    /// score order.
    pub flow: f32,
    /// Maximum share of a discovery batch that may come from already-known
    /// artists (`KNOWN_ARTIST_SHARE` = 0.25 by default, ensuring ≥75% brand-new
    /// artists when candidates exist). Lifted only when the pool has too few
    /// new artists, so a batch is never handed over short.
    pub known_artist_share: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            exploration_share: EXPLORATION_SHARE,
            already_played_penalty: ALREADY_PLAYED_PENALTY,
            novelty_weight: NOVELTY_WEIGHT,
            diversity_weight: DIVERSITY_WEIGHT,
            upstream_track_bonus: UPSTREAM_NOVELTY_WEIGHT,
            max_per_artist: MAX_PER_ARTIST,
            album_already_played_penalty: ALBUM_ALREADY_PLAYED_PENALTY,
            album_upstream_bonus: ALBUM_UPSTREAM_BONUS,
            max_albums_per_artist: MAX_ALBUMS_PER_ARTIST,
            include_eps_in_albums: false,
            album_level_new_discoveries: true,
            library_share: LIBRARY_SHARE,
            flow: FLOW_WEIGHT,
            known_artist_share: KNOWN_ARTIST_SHARE,
        }
    }
}

/// The share of a batch that comes from outside the profile, clamped to the
/// settings' own range. A slider cannot ask for more than the whole batch.
impl Tuning {
    pub fn exploration(&self) -> f32 {
        self.exploration_share.clamp(0.0, MAX_EXPLORATION)
    }

    /// The library share, clamped to 0..1 (a NaN reads as the default).
    pub fn library_share(&self) -> f32 {
        if self.library_share.is_nan() {
            LIBRARY_SHARE
        } else {
            self.library_share.clamp(0.0, 1.0)
        }
    }

    /// The known-artist cap, clamped to 0..1 (a NaN reads as the default).
    pub fn known_artist_share(&self) -> f32 {
        if self.known_artist_share.is_nan() {
            KNOWN_ARTIST_SHARE
        } else {
            self.known_artist_share.clamp(0.0, 1.0)
        }
    }

    /// The most already-known-artist picks a batch of `n` may hold while new
    /// artists are available: `floor(n · known_artist_share)`.
    pub fn max_known_artists(&self, n: usize) -> usize {
        ((n as f32) * self.known_artist_share()).floor() as usize
    }

    /// The flow weight, clamped to 0..1 (a NaN reads as no flow).
    pub fn flow(&self) -> f32 {
        if self.flow.is_nan() {
            0.0
        } else {
            self.flow.clamp(0.0, 1.0)
        }
    }

    /// The most library records a batch of `n` may hold:
    /// `ceil(n · library_share)`.
    pub fn max_library(&self, n: usize) -> usize {
        ((n as f32) * self.library_share()).ceil() as usize
    }
}

/// One coarse taste cluster extracted from the listener's profile (genre ×
/// dominant label/era) so consecutive refreshes gently spotlight different
/// facets of an eclectic library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TasteCluster {
    pub genre: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub mean_year: u16,
    pub weight: f32,
}

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TasteProfile {
    pub genre: HashMap<String, f32>,
    pub parent: HashMap<String, f32>,
    pub artist: HashMap<usize, f32>,
    pub label: HashMap<String, f32>,
    pub era: HashMap<u16, f32>,
    pub plays: usize,
    pub window_plays: usize,
    /// How much the person avoids each artist, 0..1, learned from skips (see
    /// `TasteProfile::build_for`): `(1 − e^{−s}) · s / (s + c)`, where `s` is
    /// the recency- and time-of-day-weighted sum of the artist's **skipped**
    /// plays and `c` the same sum over its **completed** plays. Saturating, not
    /// L2-normalised, so it reads as a share: an artist skipped three times and
    /// never finished is near 0.95; one finished five times and skipped once is
    /// near 0.1. A key is present for every artist with at least one skip.
    #[serde(default)]
    pub skipped_artist: HashMap<usize, f32>,
    /// The same aversion per genre.
    #[serde(default)]
    pub skipped_genre: HashMap<String, f32>,
    /// The same aversion per track (catalogue index).
    #[serde(default)]
    pub skipped_track: HashMap<usize, f32>,
    /// L2-normalised fine-grained tag affinities (normalized tag -> weight),
    /// learned from provider `EntityTags` attached to played/library entities.
    #[serde(default)]
    pub tags: HashMap<String, f32>,
    /// Display name for each normalized tag key.
    #[serde(default)]
    pub tag_display: HashMap<String, String>,
    /// L2-normalised collaborator/producer/band-member affinities (normalized
    /// person name -> weight).
    #[serde(default)]
    pub credits: HashMap<String, f32>,
    /// `(display_name, via_artist_name)` for each normalized credit person key.
    #[serde(default)]
    pub credit_info: HashMap<String, (String, String)>,
    /// L1-normalised release-year weights for smooth Gaussian era scoring
    /// (`era_kernel`, σ = 8 years).
    #[serde(default)]
    pub year_weights: HashMap<u16, f32>,
    /// Saved album catalogue indices from `LibrarySignals` (used to distinguish
    /// unexpanded saved albums from unexpanded upstream candidates).
    #[serde(default)]
    pub saved_album_ids: HashSet<usize>,
    /// Up to `MAX_TASTE_CLUSTERS` (5) taste clusters for seeded rotation.
    #[serde(default)]
    pub clusters: Vec<TasteCluster>,
}

/// Recency on the original's own clock: `Lw27;->a` uses
/// `exp(−(now − lastLaunch) / launchedAtDecayDayCount days)`, so this uses an
/// e-folding decay of 7 days rather than an invented half-life.
fn recency(age_s: u64) -> f64 {
    let decay = (LAUNCH_DECAY_DAYS * 86_400) as f64;
    (-(age_s as f64) / decay).exp()
}

/// `(1 − e^{−s}) · s / (s + c)` for every key with skip evidence (`s > 0`);
/// see [`TasteProfile::build_for`].
fn aversions<K: std::hash::Hash + Eq>(evidence: HashMap<K, (f64, f64)>) -> HashMap<K, f32> {
    evidence
        .into_iter()
        .filter(|(_, (s, _))| *s > 0.0)
        .map(|(k, (s, c))| (k, ((1.0 - (-s).exp()) * s / (s + c)) as f32))
        .collect()
}

fn l2_normalise(m: &mut HashMap<String, f32>) {
    let norm = m.values().map(|v| (*v as f64) * (*v as f64)).sum::<f64>().sqrt();
    if norm > 0.0 {
        for v in m.values_mut() {
            *v = (*v as f64 / norm) as f32;
        }
    }
}

fn l2_normalise_ids(m: &mut HashMap<usize, f32>) {
    let norm = m.values().map(|v| (*v as f64) * (*v as f64)).sum::<f64>().sqrt();
    if norm > 0.0 {
        for v in m.values_mut() {
            *v = (*v as f64 / norm) as f32;
        }
    }
}

fn l1_normalise_years(m: &mut HashMap<u16, f32>) {
    let sum: f64 = m.values().map(|v| *v as f64).sum();
    if sum > 0.0 {
        for v in m.values_mut() {
            *v = (*v as f64 / sum) as f32;
        }
    }
}

fn valid_text(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t != NO_GENRE
}

fn mix64_engine(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl TasteProfile {
    /// Build the profile from the listening history. A row whose track id is not
    /// in the catalogue is skipped rather than indexed — the phone's `getOrNull`
    /// rule, adopted by the core.
    pub fn build(cat: &impl Catalogue, history: &[PlayEvent]) -> TasteProfile {
        Self::build_for(cat, history, None)
    }

    /// The profile as it stands at `now_hour` — the caller's local hour of day,
    /// 0..=23, or `None` for no time-of-day context (then this is exactly
    /// [`TasteProfile::build`]).
    pub fn build_for(cat: &impl Catalogue, history: &[PlayEvent], now_hour: Option<u8>) -> TasteProfile {
        Self::build_with_signals(
            cat,
            history,
            now_hour,
            &LibrarySignals::default(),
            &SignalStore::default(),
        )
    }

    /// Build the profile incorporating [`LibrarySignals`] (saved albums
    /// including unexpanded ones, followed artists, playlist membership counts)
    /// and provider-agnostic [`SignalStore`] metadata (tags, credits).
    ///
    /// * A **library seed** (`PlaySource::LibrarySeed`) gets flat
    ///   `library_seed_weight(real_plays) · time_of_day` with **no** exponential
    ///   `recency(age_s)` decay — saved ownership does not rot after a month,
    ///   while still fading smoothly via `SEED_FADE_PLAYS` as real plays grow.
    /// * A **skipped** play adds zero positive weight and feeds `skipped_*`
    ///   aversions (`(1 − e^{−s}) · s / (s + c)`).
    /// * Any other play gets `recency · completion · source_weight · frequency · time_of_day`.
    pub fn build_with_signals(
        cat: &impl Catalogue,
        history: &[PlayEvent],
        now_hour: Option<u8>,
        library_signals: &LibrarySignals,
        signals: &SignalStore,
    ) -> TasteProfile {
        let mut p = TasteProfile::default();
        let window = ROLLING_WINDOW_DAYS * 86_400;
        let tracks = cat.tracks();
        let albums = cat.albums();
        let artists = cat.artists();
        let compiled = signals.compile();

        // frequency, damped: 1 + ln(1 + plays) — over real, unskipped plays only
        let mut freq: HashMap<usize, f64> = HashMap::new();
        for e in history.iter().filter(|e| !e.is_library_seed() && !e.skipped) {
            *freq.entry(e.track_id).or_insert(0.0) += 1.0;
        }
        let real_plays = history.iter().filter(|e| !e.is_library_seed() && !e.skipped).count();
        let seed_weight = library_seed_weight(real_plays) as f64;

        // skip (s) and completion (c) evidence per artist, genre and track
        let mut skip_artist: HashMap<usize, (f64, f64)> = HashMap::new();
        let mut skip_genre: HashMap<String, (f64, f64)> = HashMap::new();
        let mut skip_track: HashMap<usize, (f64, f64)> = HashMap::new();

        // Per-credit best (weight, display_name, via_artist_name) so reasons name the strongest bridge.
        let mut credit_best: HashMap<String, (f32, String, String)> = HashMap::new();
        // Track which albums were already covered by LibrarySeed tracks.
        let mut seeded_albums: HashSet<usize> = HashSet::new();
        // Cluster accumulators keyed by primary genre.
        struct ClusterAcc {
            weight: f64,
            labels: HashMap<String, f64>,
            year_sum: f64,
            year_w: f64,
        }
        let mut cluster_acc: HashMap<String, ClusterAcc> = HashMap::new();

        let mut add_cluster = |genre: &str, label: &str, year: u16, w: f64| {
            if !valid_text(genre) || w <= 0.0 {
                return;
            }
            let acc = cluster_acc.entry(genre.to_string()).or_insert_with(|| ClusterAcc {
                weight: 0.0,
                labels: HashMap::new(),
                year_sum: 0.0,
                year_w: 0.0,
            });
            acc.weight += w;
            if !label.trim().is_empty() {
                *acc.labels.entry(label.to_string()).or_insert(0.0) += w;
            }
            if year > 0 {
                acc.year_sum += (year as f64) * w;
                acc.year_w += w;
            }
        };

        let absorb_tags = |tags: HashMap<String, (String, f32)>, w: f32, p: &mut TasteProfile| {
            for (k, (display, tw)) in tags {
                *p.tags.entry(k.clone()).or_insert(0.0) += w * tw;
                p.tag_display.entry(k).or_insert(display);
            }
        };

        let mut absorb_credits =
            |credits: Vec<&crate::signals::CompiledCredit>,
             default_via: &str,
             w: f32,
             p: &mut TasteProfile| {
                for cr in credits {
                    let cw = w * cr.role.weight();
                    *p.credits.entry(cr.person_key.clone()).or_insert(0.0) += cw;
                    let via = cr
                        .via_artist_name
                        .as_deref()
                        .unwrap_or(default_via)
                        .to_string();
                    let entry = credit_best
                        .entry(cr.person_key.clone())
                        .or_insert_with(|| (0.0, cr.person_name.clone(), via.clone()));
                    if cw > entry.0 {
                        *entry = (cw, cr.person_name.clone(), via);
                    }
                }
            };

        for e in history {
            let Some(t) = tracks.get(e.track_id) else {
                continue;
            };
            let tod = event_time_factor(e, now_hour);
            let w: f64 = if e.is_library_seed() {
                // Flat seed weight (no recency(age_s) rot): saved library items
                // stay evenly weighted until real listening fades them out.
                seeded_albums.insert(t.album_id);
                seed_weight * tod
            } else if e.skipped {
                let s = recency(e.age_s) * tod;
                skip_artist.entry(t.artist_id).or_insert((0.0, 0.0)).0 += s;
                skip_genre.entry(t.genre.clone()).or_insert((0.0, 0.0)).0 += s;
                skip_track.entry(e.track_id).or_insert((0.0, 0.0)).0 += s;
                continue;
            } else {
                let completed = if e.completed { 1.0 } else { PARTIAL_PLAY_WEIGHT as f64 };
                if e.completed {
                    let c = recency(e.age_s) * tod;
                    skip_artist.entry(t.artist_id).or_insert((0.0, 0.0)).1 += c;
                    skip_genre.entry(t.genre.clone()).or_insert((0.0, 0.0)).1 += c;
                    skip_track.entry(e.track_id).or_insert((0.0, 0.0)).1 += c;
                }
                let f = 1.0 + freq.get(&e.track_id).copied().unwrap_or(0.0).ln_1p();
                p.plays += 1;
                if e.age_s <= window {
                    p.window_plays += 1;
                }
                recency(e.age_s) * completed * source_weight(e.source) as f64 * f * tod
            };
            let wf = w as f32;

            *p.genre.entry(t.genre.clone()).or_insert(0.0) += wf;
            *p.parent.entry(t.parent_genre.clone()).or_insert(0.0) += wf;
            *p.artist.entry(t.artist_id).or_insert(0.0) += wf;
            *p.label.entry(t.label.clone()).or_insert(0.0) += wf;
            *p.era.entry((t.year / 10) * 10).or_insert(0.0) += wf;
            if t.year > 0 {
                *p.year_weights.entry(t.year).or_insert(0.0) += wf;
            }
            add_cluster(&t.genre, &t.label, t.year, w);

            if !compiled.entity_tags.is_empty() {
                let tags = compiled.merged_tags_for_track(e.track_id, t.album_id, t.artist_id);
                absorb_tags(tags, wf, &mut p);
            }
            if !compiled.credits.is_empty() {
                let creds = compiled.credits_for_track(e.track_id, t.album_id, t.artist_id);
                absorb_credits(creds, cat.artist_name(t.artist_id), wf, &mut p);
            }
        }

        // Ingest LibrarySignals: saved albums (including unexpanded 0-track albums),
        // followed artists (including 0-track artists), and playlist membership counts.
        let mut seen_saved_albums: HashSet<usize> = HashSet::new();
        for &aid in &library_signals.saved_album_ids {
            if !seen_saved_albums.insert(aid) {
                continue;
            }
            let Some(al) = albums.get(aid) else {
                continue;
            };
            p.saved_album_ids.insert(aid);
            let scale = if al.track_ids.is_empty() || !seeded_albums.contains(&aid) {
                1.0
            } else {
                LIBRARY_EXPANDED_ALBUM_BOOST
            };
            let w = seed_weight * scale;
            let wf = w as f32;
            if valid_text(&al.genre) {
                *p.genre.entry(al.genre.clone()).or_insert(0.0) += wf;
            }
            if valid_text(&al.parent_genre) {
                *p.parent.entry(al.parent_genre.clone()).or_insert(0.0) += wf;
            }
            *p.artist.entry(al.artist_id).or_insert(0.0) += wf;
            if !al.label.trim().is_empty() {
                *p.label.entry(al.label.clone()).or_insert(0.0) += wf;
            }
            if al.year > 0 {
                *p.era.entry((al.year / 10) * 10).or_insert(0.0) += wf;
                *p.year_weights.entry(al.year).or_insert(0.0) += wf;
            }
            add_cluster(&al.genre, &al.label, al.year, w);

            if !compiled.entity_tags.is_empty() {
                let tags = compiled.merged_tags_for_album(aid, al.artist_id);
                absorb_tags(tags, wf, &mut p);
            }
            if !compiled.credits.is_empty() {
                let creds = compiled.credits_for_album(aid, al.artist_id);
                absorb_credits(creds, cat.artist_name(al.artist_id), wf, &mut p);
            }
        }

        let mut seen_followed: HashSet<usize> = HashSet::new();
        for &artist_id in &library_signals.followed_artist_ids {
            if !seen_followed.insert(artist_id) {
                continue;
            }
            let Some(ar) = artists.get(artist_id) else {
                continue;
            };
            let w = seed_weight;
            let wf = w as f32;
            *p.artist.entry(artist_id).or_insert(0.0) += wf;
            if valid_text(&ar.main_genre) {
                *p.genre.entry(ar.main_genre.clone()).or_insert(0.0) += wf;
                add_cluster(&ar.main_genre, "", 0, w);
            }
            if let Some(tags) = compiled.entity_tags.get(&EntityTarget::Artist { id: artist_id }) {
                absorb_tags(tags.clone(), wf, &mut p);
            }
            if let Some(creds) = compiled.credits.get(&EntityTarget::Artist { id: artist_id }) {
                let refs: Vec<&_> = creds.iter().collect();
                absorb_credits(refs, &ar.name, wf, &mut p);
            }
        }

        for &(track_id, count) in &library_signals.playlist_track_counts {
            if count == 0 {
                continue;
            }
            let Some(t) = tracks.get(track_id) else {
                continue;
            };
            let w = seed_weight * LIBRARY_PLAYLIST_WEIGHT * (1.0 + (count as f64).ln());
            let wf = w as f32;
            *p.genre.entry(t.genre.clone()).or_insert(0.0) += wf;
            *p.parent.entry(t.parent_genre.clone()).or_insert(0.0) += wf;
            *p.artist.entry(t.artist_id).or_insert(0.0) += wf;
            *p.label.entry(t.label.clone()).or_insert(0.0) += wf;
            if t.year > 0 {
                *p.era.entry((t.year / 10) * 10).or_insert(0.0) += wf;
                *p.year_weights.entry(t.year).or_insert(0.0) += wf;
            }
            add_cluster(&t.genre, &t.label, t.year, w);
            if !compiled.entity_tags.is_empty() {
                let tags = compiled.merged_tags_for_track(track_id, t.album_id, t.artist_id);
                absorb_tags(tags, wf, &mut p);
            }
            if !compiled.credits.is_empty() {
                let creds = compiled.credits_for_track(track_id, t.album_id, t.artist_id);
                absorb_credits(creds, cat.artist_name(t.artist_id), wf, &mut p);
            }
        }

        p.skipped_artist = aversions(skip_artist);
        p.skipped_genre = aversions(skip_genre);
        p.skipped_track = aversions(skip_track);

        l2_normalise(&mut p.genre);
        l2_normalise(&mut p.parent);
        l2_normalise(&mut p.label);
        l2_normalise_ids(&mut p.artist);
        l2_normalise(&mut p.tags);
        l2_normalise(&mut p.credits);
        l1_normalise_years(&mut p.year_weights);

        let mut eras: HashMap<String, f32> =
            p.era.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        l2_normalise(&mut eras);
        p.era = eras
            .into_iter()
            .map(|(k, v)| (k.parse::<u16>().unwrap_or(0), v))
            .collect();

        p.credit_info = credit_best
            .into_iter()
            .map(|(k, (_, display, via))| (k, (display, via)))
            .collect();

        // Build deterministic top taste clusters (up to MAX_TASTE_CLUSTERS).
        let total_cluster_w: f64 = cluster_acc.values().map(|c| c.weight).sum();
        if total_cluster_w > 0.0 {
            let mut clusters: Vec<TasteCluster> = cluster_acc
                .into_iter()
                .map(|(genre, acc)| {
                    let top_label = acc
                        .labels
                        .into_iter()
                        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                        .map(|(l, _)| l);
                    let mean_year = if acc.year_w > 0.0 {
                        (acc.year_sum / acc.year_w).round().clamp(0.0, u16::MAX as f64) as u16
                    } else {
                        0
                    };
                    TasteCluster {
                        genre,
                        label: top_label,
                        mean_year,
                        weight: (acc.weight / total_cluster_w) as f32,
                    }
                })
                .collect();
            clusters.sort_by(|a, b| b.weight.total_cmp(&a.weight).then_with(|| a.genre.cmp(&b.genre)));
            clusters.truncate(MAX_TASTE_CLUSTERS);
            p.clusters = clusters;
        }

        p
    }

    pub fn is_empty(&self) -> bool {
        // No plays *and* nothing from the library: there is no profile at all.
        self.plays == 0 && self.genre.is_empty() && self.artist.is_empty()
    }

    pub fn top_genres(&self, n: usize) -> Vec<(String, f32)> {
        let mut v: Vec<(String, f32)> = self.genre.iter().map(|(k, v)| (k.clone(), *v)).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }
    pub fn top_artists(&self, cat: &impl Catalogue, n: usize) -> Vec<(String, f32)> {
        let mut v: Vec<(usize, f32)> = self.artist.iter().map(|(k, v)| (*k, *v)).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.truncate(n);
        v.into_iter()
            .map(|(id, w)| (cat.artist_name(id).to_string(), w))
            .collect()
    }
    pub fn top_labels(&self, n: usize) -> Vec<(String, f32)> {
        let mut v: Vec<(String, f32)> = self.label.iter().map(|(k, v)| (k.clone(), *v)).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }
    pub fn top_era(&self) -> Option<(u16, f32)> {
        self.era
            .iter()
            .min_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)))
            .map(|(k, v)| (*k, *v))
    }

    /// Smooth Gaussian era affinity for `year` against the listener's year
    /// distribution (`era_kernel`, σ = 8 years), in `[0, 1]`.
    fn smooth_era_fit(&self, year: u16) -> f32 {
        if year == 0 {
            return 0.0;
        }
        if !self.year_weights.is_empty() {
            let sum: f32 = self
                .year_weights
                .iter()
                .map(|(&y, &w)| w * era_kernel(year, y))
                .sum();
            return sum.clamp(0.0, 1.0);
        }
        // Fallback when deserialized from an older profile that only carries decade `era`:
        if self.era.is_empty() {
            return 0.0;
        }
        let mut num = 0.0f32;
        let mut den = 0.0f32;
        for (&decade, &w) in &self.era {
            if decade > 0 {
                num += w * era_kernel(year, decade.saturating_add(5));
                den += w;
            }
        }
        if den > 0.0 {
            (num / den).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// True when `artist_id` is already known to the listener (played, library
    /// seeded, saved album, followed, or skipped).
    fn is_known_artist(&self, artist_id: usize) -> bool {
        self.artist.contains_key(&artist_id) || self.skipped_artist.contains_key(&artist_id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub track_id: usize,
    pub score: f32,
    pub reasons: Vec<Reason>,
    pub exploratory: bool,
}

/// One suggested *release*: a whole album rather than a single track. Built by
/// `Recommender::suggest_albums` from the same taste profile and the same
/// `album/suggest` releases the track pass flattens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlbumSuggestion {
    pub album_id: usize,
    pub score: f32,
    pub reasons: Vec<Reason>,
    pub exploratory: bool,
}

/// One row of the collapsing track shelf: either a single track, or — for a
/// new-discovery pick — the whole release it came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ShelfEntry {
    Track {
        track_id: usize,
        suggestion: Suggestion,
    },
    Release {
        album_id: usize,
        track_ids: Vec<usize>,
        /// The track the pick actually landed on, so playing the release can
        /// start there.
        first_track_id: usize,
        reason: Reason,
        exploratory: bool,
    },
}

/// Inverse document frequency of each genre / label / artist in the catalogue,
/// indexing both tracks and unexpanded albums, with unseen keys defaulting to
/// maximum rarity `ln(N + 1)` rather than `0.05`.
pub struct Idf {
    genre: HashMap<String, f32>,
    parent: HashMap<String, f32>,
    label: HashMap<String, f32>,
    max_idf: f32,
}

impl Idf {
    pub fn build(cat: &impl Catalogue) -> Idf {
        let tracks = cat.tracks();
        let albums = cat.albums();
        let unexpanded: Vec<&crate::model::Album> =
            albums.iter().filter(|a| a.track_ids.is_empty()).collect();
        let n = ((tracks.len() + unexpanded.len()) as f64).max(1.0);
        let mut genre: HashMap<String, f64> = HashMap::new();
        let mut parent: HashMap<String, f64> = HashMap::new();
        let mut label: HashMap<String, f64> = HashMap::new();
        for t in tracks {
            *genre.entry(t.genre.clone()).or_insert(0.0) += 1.0;
            *parent.entry(t.parent_genre.clone()).or_insert(0.0) += 1.0;
            *label.entry(t.label.clone()).or_insert(0.0) += 1.0;
        }
        for a in unexpanded {
            *genre.entry(a.genre.clone()).or_insert(0.0) += 1.0;
            *parent.entry(a.parent_genre.clone()).or_insert(0.0) += 1.0;
            *label.entry(a.label.clone()).or_insert(0.0) += 1.0;
        }
        let max_idf = (n + 1.0).ln().max(0.05) as f32;
        let idf = |df: f64| (((n + 1.0) / (1.0 + df)).ln().max(0.05)) as f32;
        Idf {
            genre: genre.into_iter().map(|(k, v)| (k, idf(v))).collect(),
            parent: parent.into_iter().map(|(k, v)| (k, idf(v))).collect(),
            label: label.into_iter().map(|(k, v)| (k, idf(v))).collect(),
            max_idf,
        }
    }

    fn norm(&self, raw: f32) -> f32 {
        if self.max_idf <= 0.0 {
            1.0
        } else {
            (raw / self.max_idf).clamp(0.15, 1.0)
        }
    }

    fn genre_norm(&self, g: &str) -> f32 {
        self.norm(*self.genre.get(g).unwrap_or(&self.max_idf))
    }
    fn parent_norm(&self, g: &str) -> f32 {
        self.norm(*self.parent.get(g).unwrap_or(&self.max_idf))
    }
    fn label_norm(&self, l: &str) -> f32 {
        self.norm(*self.label.get(l).unwrap_or(&self.max_idf))
    }
}

/// Pre-extracted content metadata for entity-aware content-similarity MMR.
#[derive(Clone, Debug)]
struct MmrMeta {
    artist_id: usize,
    label_norm: String,
    genre_norm: String,
    parent_norm: String,
    year: u16,
    tags: HashMap<String, (String, f32)>,
    channels: HashSet<(String, String)>,
}

impl MmrMeta {
    fn for_track(track_id: usize, tr: &crate::model::Track, compiled: &CompiledSignals) -> Self {
        let channels = compiled
            .channels_for_track(track_id, tr.album_id, tr.artist_id)
            .into_iter()
            .map(|(p, c)| (p.to_string(), c.to_string()))
            .collect();
        MmrMeta {
            artist_id: tr.artist_id,
            label_norm: norm_key(&tr.label),
            genre_norm: if valid_text(&tr.genre) {
                norm_key(&tr.genre)
            } else {
                String::new()
            },
            parent_norm: if valid_text(&tr.parent_genre) {
                norm_key(&tr.parent_genre)
            } else {
                String::new()
            },
            year: tr.year,
            tags: compiled.merged_tags_for_track(track_id, tr.album_id, tr.artist_id),
            channels,
        }
    }

    fn for_album(album_id: usize, al: &crate::model::Album, compiled: &CompiledSignals) -> Self {
        let channels = compiled
            .channels_for_album(album_id, al.artist_id)
            .into_iter()
            .map(|(p, c)| (p.to_string(), c.to_string()))
            .collect();
        MmrMeta {
            artist_id: al.artist_id,
            label_norm: norm_key(&al.label),
            genre_norm: if valid_text(&al.genre) {
                norm_key(&al.genre)
            } else {
                String::new()
            },
            parent_norm: if valid_text(&al.parent_genre) {
                norm_key(&al.parent_genre)
            } else {
                String::new()
            },
            year: al.year,
            tags: compiled.merged_tags_for_album(album_id, al.artist_id),
            channels,
        }
    }

    fn similarity(&self, o: &MmrMeta) -> f32 {
        let mut sim = 0.0f32;
        if self.artist_id == o.artist_id {
            sim += MMR_SIM_ARTIST;
        }
        if !self.label_norm.is_empty() && self.label_norm == o.label_norm {
            sim += MMR_SIM_LABEL;
        }
        if !self.genre_norm.is_empty() && self.genre_norm == o.genre_norm {
            sim += MMR_SIM_GENRE;
        }
        if !self.parent_norm.is_empty() && self.parent_norm == o.parent_norm {
            sim += MMR_SIM_PARENT;
        }
        if !self.tags.is_empty() && !o.tags.is_empty() {
            sim += MMR_SIM_TAGS * tag_jaccard(&self.tags, &o.tags);
        }
        if self.year > 0 && o.year > 0 {
            sim += MMR_SIM_ERA * era_kernel(self.year, o.year);
        }
        if !self.channels.is_empty()
            && !o.channels.is_empty()
            && self.channels.iter().any(|c| o.channels.contains(c))
        {
            sim += MMR_SIM_SOURCE;
        }
        sim.clamp(0.0, 1.0)
    }
}

/// Breakdown of bounded `[0, 1]` fit axes for one candidate (used for scoring
/// and adjacent-bridge stretch selection).
#[derive(Clone, Debug, Default)]
struct AxisBreakdown {
    genre_fit: f32,
    parent_fit: f32,
    niche_label_fit: f32,
    label_specificity: f32,
    tag_fit: f32,
    co_listen_fit: f32,
    credit_fit: f32,
    era_fit: f32,
    artist_familiarity: f32,
    bridge_reasons: Vec<Reason>,
}

impl AxisBreakdown {
    /// Strength of adjacent-bridge connections (niche label, band/collaborator
    /// credits, co-listening graph, fine-grained tags, parent genre) for the
    /// stretch pass.
    fn bridge_strength(&self) -> f32 {
        (self.niche_label_fit
            + self.credit_fit
            + self.co_listen_fit
            + self.tag_fit
            + 0.4 * self.parent_fit)
            .clamp(0.0, 1.5)
    }
}

/// Compute IDF-weighted tag cosine similarity between candidate tags and
/// `profile.tags`, returning `(score, top_matching_tag_names)`.
fn score_tags(
    cand_tags: &HashMap<String, (String, f32)>,
    profile: &TasteProfile,
    compiled: &CompiledSignals,
) -> (f32, Vec<String>) {
    if cand_tags.is_empty() || profile.tags.is_empty() {
        return (0.0, Vec::new());
    }
    let mut dot = 0.0f32;
    let mut nc = 0.0f32;
    let mut matched: Vec<(f32, String)> = Vec::new();
    for (k, (display, wc)) in cand_tags {
        let idf = compiled.tag_idf(k);
        let c_val = *wc * idf;
        nc += c_val * c_val;
        if let Some(&wp) = profile.tags.get(k) {
            let p_val = wp * idf;
            let contrib = c_val * p_val;
            dot += contrib;
            matched.push((contrib, display.clone()));
        }
    }
    if dot <= 0.0 || nc <= 0.0 {
        return (0.0, Vec::new());
    }
    let np: f32 = profile
        .tags
        .iter()
        .map(|(k, &wp)| {
            let v = wp * compiled.tag_idf(k);
            v * v
        })
        .sum();
    if np <= 0.0 {
        return (0.0, Vec::new());
    }
    let cos = (dot / (nc.sqrt() * np.sqrt())).clamp(0.0, 1.0);
    matched.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let top: Vec<String> = matched.into_iter().take(3).map(|(_, name)| name).collect();
    (cos, top)
}

/// Score incoming similarity edges with multi-seed triangulation and
/// multi-provider corroboration.
fn score_similarity_edges(
    cat: &impl Catalogue,
    edges: &[&crate::signals::CompiledEdge],
    profile: &TasteProfile,
    seen: &HashMap<usize, (u64, u32, u32)>,
) -> (f32, Vec<String>, String) {
    if edges.is_empty() {
        return (0.0, Vec::new(), String::new());
    }
    let mut raw = 0.0f32;
    let mut distinct_seeds: HashSet<EntityTarget> = HashSet::new();
    let mut distinct_providers: HashSet<&str> = HashSet::new();
    let mut provider_weight: HashMap<&str, f32> = HashMap::new();
    let mut via_artist_weight: HashMap<String, f32> = HashMap::new();

    for edge in edges {
        let seed_aff = match edge.seed {
            EntityTarget::Artist { id } => {
                if profile.skipped_artist.get(&id).copied().unwrap_or(0.0) >= 0.5 {
                    0.0
                } else {
                    profile.artist.get(&id).copied().unwrap_or(0.0)
                }
            }
            EntityTarget::Album { id } => {
                if let Some(al) = cat.albums().get(id) {
                    if profile.skipped_artist.get(&al.artist_id).copied().unwrap_or(0.0) >= 0.5 {
                        0.0
                    } else {
                        let a = profile.artist.get(&al.artist_id).copied().unwrap_or(0.0);
                        if profile.saved_album_ids.contains(&id) {
                            a.max(0.5)
                        } else {
                            a
                        }
                    }
                } else {
                    0.0
                }
            }
            EntityTarget::Track { id } => {
                if let Some(tr) = cat.tracks().get(id) {
                    if profile.skipped_track.get(&id).copied().unwrap_or(0.0) >= 0.3
                        || profile.skipped_artist.get(&tr.artist_id).copied().unwrap_or(0.0) >= 0.5
                    {
                        0.0
                    } else {
                        let a = profile.artist.get(&tr.artist_id).copied().unwrap_or(0.0);
                        if seen.contains_key(&id) || tr.in_library {
                            a.max(0.5)
                        } else {
                            a
                        }
                    }
                } else {
                    0.0
                }
            }
        };
        if seed_aff <= 0.0 {
            continue;
        }
        let eff_aff = seed_aff.clamp(0.30, 1.0);
        let contrib = edge.weight * eff_aff;
        raw += contrib;
        distinct_seeds.insert(edge.seed);
        distinct_providers.insert(edge.provider.as_str());
        *provider_weight.entry(edge.provider.as_str()).or_insert(0.0) += contrib;
        if let Some(name) = CompiledSignals::seed_artist_name(cat, edge.seed) {
            *via_artist_weight.entry(name).or_insert(0.0) += contrib;
        }
    }
    if raw <= 0.0 {
        return (0.0, Vec::new(), String::new());
    }
    let extra_seeds = (distinct_seeds.len().saturating_sub(1)).min(3) as f32;
    let extra_providers = (distinct_providers.len().saturating_sub(1)).min(2) as f32;
    let seed_mult = 1.0 + MULTI_SEED_BONUS_PER_SEED * extra_seeds;
    let provider_mult = 1.0 + MULTI_PROVIDER_BONUS_PER_PROVIDER * extra_providers;
    let fit = saturate(raw * seed_mult * provider_mult, 0.50);

    let mut via: Vec<(String, f32)> = via_artist_weight.into_iter().collect();
    via.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let via_artists: Vec<String> = via.into_iter().take(3).map(|(n, _)| n).collect();

    let mut provs: Vec<(&str, f32)> = provider_weight.into_iter().collect();
    provs.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let provider = if distinct_providers.len() >= 2 {
        provs
            .iter()
            .take(2)
            .map(|(p, _)| *p)
            .collect::<Vec<_>>()
            .join(" + ")
    } else {
        provs.first().map(|(p, _)| (*p).to_string()).unwrap_or_default()
    };

    (fit, via_artists, provider)
}

/// Score shared credits (producers, engineers, composers, band members).
fn score_credits(
    credits: &[&crate::signals::CompiledCredit],
    cand_artist_name: &str,
    profile: &TasteProfile,
) -> (f32, Option<Reason>) {
    if credits.is_empty() || profile.credits.is_empty() {
        return (0.0, None);
    }
    let mut raw = 0.0f32;
    let mut best_contrib = 0.0f32;
    let mut best_reason: Option<Reason> = None;
    let mut seen_people: HashSet<&str> = HashSet::new();

    for cr in credits {
        if !seen_people.insert(cr.person_key.as_str()) {
            continue;
        }
        let Some(&pw) = profile.credits.get(&cr.person_key) else {
            continue;
        };
        let (display, via_artist) = profile
            .credit_info
            .get(&cr.person_key)
            .cloned()
            .unwrap_or_else(|| (cr.person_name.clone(), String::new()));
        // Skip trivial self-credit when the candidate IS the exact same artist.
        if !via_artist.is_empty() && via_artist.eq_ignore_ascii_case(cand_artist_name) {
            continue;
        }
        let contrib = pw * cr.role.weight();
        raw += contrib;
        if contrib > best_contrib {
            best_contrib = contrib;
            let via = if via_artist.is_empty() {
                cr.via_artist_name.clone().unwrap_or_default()
            } else {
                via_artist
            };
            best_reason = Some(if cr.role.is_band_relation() {
                Reason::BandConnection {
                    member: display,
                    via_artist: via,
                }
            } else {
                Reason::SharedCollaborator {
                    name: display,
                    role: cr.role.label().to_string(),
                    via_artist: via,
                }
            });
        }
    }
    (saturate(raw, 0.40), best_reason)
}

pub struct Recommender {
    pub idf: Idf,
    /// The engine's tunable knobs (see `Tuning`).
    pub tuning: Tuning,
    /// The original's live item-rating settings. Passed in (there is no global
    /// in this crate); the desktop app loads them at start-up and the phone
    /// sends its own.
    pub rating: RatingSettings,
    /// The variety seed of this batch (see `crate::variety`): each candidate's
    /// score is nudged by `variety_jitter(seed, …)` and gently spotlights a
    /// taste cluster when non-zero. **0** (the default of every constructor)
    /// disables variety nudges.
    pub seed: u64,
    /// Provider-agnostic external/enrichment signals (labels, tags, credits,
    /// similarity edges, provenance).
    pub signals: SignalStore,
    compiled: CompiledSignals,
    /// Recently-shown impression history for impression fatigue.
    pub impressions: Impressions,
}

impl Recommender {
    /// The engine with the default tuning and rating settings — used by the
    /// tests and by any caller that has no settings of its own.
    pub fn new(cat: &impl Catalogue) -> Recommender {
        Recommender {
            idf: Idf::build(cat),
            tuning: Tuning::default(),
            rating: RatingSettings::default(),
            seed: 0,
            signals: SignalStore::default(),
            compiled: CompiledSignals::default(),
            impressions: Impressions::default(),
        }
    }

    /// The same engine, tuned to a person's own settings.
    pub fn with_tuning(cat: &impl Catalogue, tuning: Tuning) -> Recommender {
        Recommender {
            idf: Idf::build(cat),
            tuning,
            rating: RatingSettings::default(),
            seed: 0,
            signals: SignalStore::default(),
            compiled: CompiledSignals::default(),
            impressions: Impressions::default(),
        }
    }

    /// The engine with both the tuning and the live item-rating settings.
    pub fn with_settings(
        cat: &impl Catalogue,
        tuning: Tuning,
        rating: RatingSettings,
    ) -> Recommender {
        Recommender {
            idf: Idf::build(cat),
            tuning,
            rating,
            seed: 0,
            signals: SignalStore::default(),
            compiled: CompiledSignals::default(),
            impressions: Impressions::default(),
        }
    }

    /// The same engine with a variety seed (see `Recommender::seed`).
    pub fn with_seed(mut self, seed: u64) -> Recommender {
        self.seed = seed;
        self
    }

    /// Attach provider-agnostic signals (labels, tags, credits, similarity edges, provenance).
    pub fn with_signals(mut self, signals: SignalStore) -> Recommender {
        self.compiled = signals.compile();
        self.signals = signals;
        self
    }

    /// Attach recently-shown impression history for impression fatigue.
    pub fn with_impressions(mut self, impressions: Impressions) -> Recommender {
        self.impressions = impressions.pruned();
        self
    }

    /// Spotlighted taste cluster for the current `seed`, or `None` when `seed == 0`
    /// or the profile has fewer than 2 clusters.
    fn spotlight_cluster<'a>(&self, profile: &'a TasteProfile) -> Option<&'a TasteCluster> {
        if self.seed == 0 || profile.clusters.len() < 2 {
            return None;
        }
        let idx = (mix64_engine(self.seed ^ 0xC105_7E4B_A5E1_1234) as usize) % profile.clusters.len();
        profile.clusters.get(idx)
    }

    fn matches_cluster(cluster: &TasteCluster, genre: &str, label: &str) -> bool {
        if !genre.is_empty() && cluster.genre.eq_ignore_ascii_case(genre) {
            return true;
        }
        if let Some(cl) = &cluster.label {
            if !label.is_empty() && cl.eq_ignore_ascii_case(label) {
                return true;
            }
        }
        false
    }

    /// Cold start: no history yet, so lead with what the catalogue itself likes.
    /// The same two exclusions apply as in the warm pass: a track already queued
    /// or seeded (`skip`) is not offered, and a track of a release waved off the
    /// wheel (`dismissed`, by album id) is not offered either.
    pub fn cold_start(
        &self,
        cat: &impl Catalogue,
        n: usize,
        skip: &HashSet<usize>,
        dismissed: &HashSet<usize>,
    ) -> Vec<Suggestion> {
        self.cold_start_avoiding(cat, &TasteProfile::default(), n, skip, dismissed)
    }

    /// [`Recommender::cold_start`], hearing the skips of a profile that is
    /// otherwise empty.
    pub fn cold_start_avoiding(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        n: usize,
        skip: &HashSet<usize>,
        dismissed: &HashSet<usize>,
    ) -> Vec<Suggestion> {
        let tracks = cat.tracks();
        let skipped_track = |t: usize| profile.skipped_track.get(&t).is_some_and(|v| *v > 0.0);
        let skipped_artist = |t: usize| {
            profile.skipped_artist.get(&tracks[t].artist_id).is_some_and(|v| *v > 0.0)
        };
        let mut ids: Vec<usize> = (0..tracks.len())
            .filter(|&t| {
                !(EXCLUDE_QUEUED_TRACKS && skip.contains(&t))
                    && !dismissed.contains(&tracks[t].album_id)
            })
            .collect();
        ids.sort_by(|a, b| {
            skipped_track(*a)
                .cmp(&skipped_track(*b))
                .then_with(|| skipped_artist(*a).cmp(&skipped_artist(*b)))
                .then_with(|| tracks[*a].in_library.cmp(&tracks[*b].in_library))
                .then_with(|| tracks[*b].plays.cmp(&tracks[*a].plays))
        });
        ids.truncate(n);
        ids.into_iter()
            .map(|t| Suggestion {
                track_id: t,
                score: 0.0,
                reasons: vec![Reason::PopularInCatalogue],
                exploratory: false,
            })
            .collect()
    }

    /// Score one track across all bounded `[0, 1]` taste axes and collect
    /// structured reasons (most informative first).
    fn score_track_candidate(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        seen: &HashMap<usize, (u64, u32, u32)>,
        spotlight: Option<&TasteCluster>,
        t: usize,
    ) -> (Suggestion, AxisBreakdown) {
        let tr = &cat.tracks()[t];
        let mut axes = AxisBreakdown::default();

        // 1. Genre & true parent genre (never double-counting when parent == genre).
        if valid_text(&tr.genre) {
            let raw_g = profile.genre.get(&tr.genre).copied().unwrap_or(0.0)
                * self.idf.genre_norm(&tr.genre);
            axes.genre_fit = saturate(raw_g, SCORE_SATURATION_K);
        }
        if valid_text(&tr.parent_genre) && !tr.parent_genre.eq_ignore_ascii_case(&tr.genre) {
            let raw_p = profile.parent.get(&tr.parent_genre).copied().unwrap_or(0.0)
                * self.idf.parent_norm(&tr.parent_genre);
            axes.parent_fit = saturate(raw_p, SCORE_SATURATION_K);
        }

        // 2. Niche label fit with conglomerate dampening.
        let label_aff = if !tr.label.trim().is_empty() {
            let raw_l = profile.label.get(&tr.label).copied().unwrap_or(0.0)
                * self.idf.label_norm(&tr.label);
            saturate(raw_l, SCORE_SATURATION_K)
        } else {
            0.0
        };
        axes.label_specificity = self.compiled.label_specificity(&tr.label);
        axes.niche_label_fit = (label_aff * (axes.label_specificity / 0.65).min(1.0)).clamp(0.0, 1.0);

        // 3. Capped artist familiarity (≤ 0.12 so known artists never swamp discoveries).
        let artist_raw = profile.artist.get(&tr.artist_id).copied().unwrap_or(0.0);
        axes.artist_familiarity =
            (saturate(artist_raw, SCORE_SATURATION_K) * ARTIST_FAMILIARITY_CAP)
                .min(ARTIST_FAMILIARITY_CAP);

        // 4. Smooth Gaussian era fit (σ = 8 years).
        axes.era_fit = profile.smooth_era_fit(tr.year);

        // 5. Fine-grained tags (IDF-weighted cosine).
        let cand_tags = self
            .compiled
            .merged_tags_for_track(t, tr.album_id, tr.artist_id);
        let (tag_fit, matched_tags) = score_tags(&cand_tags, profile, &self.compiled);
        axes.tag_fit = tag_fit;

        // 6. Similarity edges (co-listen / similar artist with triangulation & corroboration).
        let edges = self.compiled.edges_for_track(t, tr.album_id, tr.artist_id);
        let (co_fit, via_artists, co_provider) =
            score_similarity_edges(cat, &edges, profile, seen);
        axes.co_listen_fit = co_fit;

        // 7. Collaborator / producer / band-member credits.
        let credits = self.compiled.credits_for_track(t, tr.album_id, tr.artist_id);
        let (credit_fit, credit_reason) =
            score_credits(&credits, cat.artist_name(tr.artist_id), profile);
        axes.credit_fit = credit_fit;

        let mut score = WEIGHT_GENRE * axes.genre_fit
            + WEIGHT_PARENT_GENRE * axes.parent_fit
            + WEIGHT_NICHE_LABEL * axes.niche_label_fit
            + WEIGHT_ERA * axes.era_fit
            + WEIGHT_TAGS * axes.tag_fit
            + WEIGHT_CO_LISTEN * axes.co_listen_fit
            + WEIGHT_CREDITS * axes.credit_fit
            + axes.artist_familiarity;

        // Gentle taste-cluster spotlight when seeded.
        if let Some(cluster) = spotlight {
            if Self::matches_cluster(cluster, &tr.genre, &tr.label) {
                score += CLUSTER_SPOTLIGHT_BONUS;
            }
        }

        // Structured reasons (most interesting / concrete discovery bridges first).
        let mut reasons: Vec<Reason> = Vec::new();
        let is_cong = self.compiled.label_is_conglomerate(&tr.label);
        let rel_count = self.compiled.label_releases_count(&tr.label);
        let is_niche_label = label_aff > 0.0
            && !is_cong
            && (rel_count.is_some_and(|c| c <= 200) || axes.label_specificity >= 0.45);
        if is_niche_label {
            let r = Reason::NicheLabel {
                label: tr.label.clone(),
                releases_count: rel_count,
            };
            axes.bridge_reasons.push(r.clone());
            reasons.push(r);
        }
        if let Some(cr_reason) = credit_reason {
            axes.bridge_reasons.push(cr_reason.clone());
            reasons.push(cr_reason);
        }
        if axes.co_listen_fit > 0.0 && !via_artists.is_empty() {
            let r = Reason::CoListenedWith {
                via_artists,
                provider: co_provider,
            };
            axes.bridge_reasons.push(r.clone());
            reasons.push(r);
        }
        if axes.tag_fit > 0.0 && !matched_tags.is_empty() {
            let r = Reason::TagMatch { tags: matched_tags };
            axes.bridge_reasons.push(r.clone());
            reasons.push(r);
        }
        if let Some((shelf, prov)) = self
            .compiled
            .editorial_for_track(t, tr.album_id, tr.artist_id)
        {
            reasons.push(Reason::EditorialPick {
                shelf: shelf.to_string(),
                genre: tr.genre.clone(),
                provider: prov.to_string(),
            });
        }

        let upstream = !tr.in_library;
        if upstream {
            reasons.push(Reason::UpstreamTrack);
        }
        if !is_niche_label && profile.label.contains_key(&tr.label) {
            reasons.push(Reason::LabelReturning {
                label: tr.label.clone(),
            });
        }
        if profile.artist.contains_key(&tr.artist_id) {
            reasons.push(Reason::ArtistPlayed {
                artist: cat.artist_name(tr.artist_id).to_string(),
            });
        }
        if profile.era.contains_key(&((tr.year / 10) * 10)) {
            reasons.push(Reason::Era {
                decade: (tr.year / 10) * 10,
            });
        }
        if axes.genre_fit > 0.0 {
            if let Some(w) = profile.genre.get(&tr.genre) {
                reasons.push(Reason::GenreAffinity {
                    genre: tr.genre.clone(),
                    affinity: *w,
                });
            }
        }

        // Play fatigue via the original's item rating.
        let familiarity = match seen.get(&t) {
            Some((age, launches, plays)) => {
                (item_rating(self.rating, *age, *launches, *plays) / RATING_CEILING).clamp(0.0, 1.0)
            }
            None => 0.0,
        };
        if familiarity > 0.0 {
            score -= self.tuning.already_played_penalty * familiarity;
        }

        // Skip aversions (unchanged exact linear subtraction).
        score -= SKIPPED_TRACK_PENALTY * profile.skipped_track.get(&t).copied().unwrap_or(0.0)
            + SKIPPED_ARTIST_PENALTY
                * profile.skipped_artist.get(&tr.artist_id).copied().unwrap_or(0.0)
            + SKIPPED_GENRE_PENALTY * profile.skipped_genre.get(&tr.genre).copied().unwrap_or(0.0);

        // Decoupled novelty: depends strictly on artist/track unfamiliarity, never
        // collapsed by dominant genre fit.
        let novelty = if !profile.artist.contains_key(&tr.artist_id) {
            NOVELTY_UNHEARD_ARTIST
        } else if familiarity <= 0.0 {
            if upstream {
                NOVELTY_KNOWN_ARTIST_UNPLAYED
            } else {
                NOVELTY_LIBRARY_KNOWN_ARTIST_UNPLAYED
            }
        } else {
            0.0
        };
        score += self.tuning.novelty_weight * novelty;

        if upstream {
            score += self.tuning.upstream_track_bonus;
        }

        // Impression fatigue (5-day decay).
        if !self.impressions.is_empty() {
            score -= self.impressions.track_penalty(t, tr.album_id, tr.artist_id);
        }

        // Variety jitter (0 when seed == 0).
        score += crate::variety::variety_jitter(self.seed, t as u64);

        let suggestion = Suggestion {
            track_id: t,
            score,
            reasons: if reasons.is_empty() {
                vec![Reason::OutsideUsual]
            } else {
                reasons
            },
            exploratory: !tr.in_library
                && !seen.contains_key(&t)
                && artist_outside_the_listening(profile, tr.artist_id),
        };
        (suggestion, axes)
    }

    /// The suggestion engine, with the tracks the caller must not offer back and
    /// the releases the person waved away.
    pub fn suggest_skipping(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        skip: &HashSet<usize>,
        dismissed: &HashSet<usize>,
    ) -> Vec<Suggestion> {
        self.suggest_excluding(cat, profile, history, n, skip, dismissed, &HashSet::new())
    }

    /// Track suggestions with prior-batch exclusions (`exclude_tracks`).
    ///
    /// Tracks in `skip` (`Lfr4;->a`) and `dismissed` are strictly forbidden.
    /// Tracks in `exclude_tracks` (e.g. from the previous "Refresh all" batch)
    /// are excluded for 0% overlap while the remaining pool can fill `n`, and
    /// gracefully backfilled (least-recently-shown first) only if the pool is
    /// exhausted.
    #[allow(clippy::too_many_arguments)]
    pub fn suggest_excluding(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        skip: &HashSet<usize>,
        dismissed: &HashSet<usize>,
        exclude_tracks: &HashSet<usize>,
    ) -> Vec<Suggestion> {
        self.suggest_excluding_inner(
            cat,
            profile,
            history,
            n,
            skip,
            dismissed,
            exclude_tracks,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn suggest_excluding_inner(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        skip: &HashSet<usize>,
        dismissed: &HashSet<usize>,
        exclude_tracks: &HashSet<usize>,
        collapse_upstream_albums: bool,
    ) -> Vec<Suggestion> {
        if n == 0 {
            return Vec::new();
        }
        if profile.is_empty() {
            let dedup_cold = |mut list: Vec<Suggestion>| -> Vec<Suggestion> {
                if !collapse_upstream_albums {
                    list.truncate(n);
                    return list;
                }
                let tracks = cat.tracks();
                let mut seen_albums: HashSet<usize> = HashSet::new();
                let mut out = Vec::with_capacity(n);
                for s in list {
                    if out.len() >= n {
                        break;
                    }
                    if let Some(tr) = tracks.get(s.track_id) {
                        if !tr.in_library
                            && track_offered_as_release(cat, &self.tuning, s.track_id)
                            && !seen_albums.insert(tr.album_id)
                        {
                            continue;
                        }
                    }
                    out.push(s);
                }
                out
            };
            let fetch_n = if collapse_upstream_albums {
                cat.tracks().len()
            } else {
                n
            };
            // Honour prior-batch exclusion in cold start too when possible.
            if exclude_tracks.is_empty() {
                return dedup_cold(self.cold_start_avoiding(cat, profile, fetch_n, skip, dismissed));
            }
            let mut combined_skip = skip.clone();
            combined_skip.extend(exclude_tracks.iter().copied());
            let mut out = dedup_cold(self.cold_start_avoiding(
                cat,
                profile,
                fetch_n,
                &combined_skip,
                dismissed,
            ));
            if out.len() < n {
                let have: HashSet<usize> = out.iter().map(|s| s.track_id).collect();
                let mut rest =
                    self.cold_start_avoiding(cat, profile, cat.tracks().len(), skip, dismissed);
                rest.retain(|s| !have.contains(&s.track_id));
                out.extend(rest);
                out = dedup_cold(out);
            }
            return out;
        }
        let tracks = cat.tracks();
        if !dismissed.is_empty() && tracks.iter().all(|t| dismissed.contains(&t.album_id)) {
            return Vec::new();
        }
        let seen: HashMap<usize, (u64, u32, u32)> = launch_and_play_counts(history);
        let spotlight = self.spotlight_cluster(profile);

        let mut primary_scored: Vec<(Suggestion, AxisBreakdown)> = Vec::new();
        let mut excluded_scored: Vec<(Suggestion, AxisBreakdown)> = Vec::new();
        for (t, tr) in tracks.iter().enumerate() {
            if EXCLUDE_QUEUED_TRACKS && skip.contains(&t) {
                continue;
            }
            if dismissed.contains(&tr.album_id) {
                continue;
            }
            let entry = self.score_track_candidate(cat, profile, &seen, spotlight, t);
            if exclude_tracks.contains(&t) {
                excluded_scored.push(entry);
            } else {
                primary_scored.push(entry);
            }
        }

        primary_scored.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
        // Graceful degradation order for prior-batch excluded tracks: least-recently-shown first, then score.
        excluded_scored.sort_by(|a, b| {
            self.impressions
                .track_age_or_max(b.0.track_id)
                .cmp(&self.impressions.track_age_or_max(a.0.track_id))
                .then_with(|| b.0.score.total_cmp(&a.0.score))
        });

        let primary_sugg: Vec<Suggestion> = primary_scored.iter().map(|(s, _)| s.clone()).collect();
        let excluded_sugg: Vec<Suggestion> =
            excluded_scored.iter().map(|(s, _)| s.clone()).collect();

        // Precompute MmrMeta once per track id for fast content-similarity MMR.
        let mut meta_by_track: HashMap<usize, MmrMeta> = HashMap::new();
        for (s, _) in primary_scored.iter().chain(excluded_scored.iter()) {
            meta_by_track.insert(
                s.track_id,
                MmrMeta::for_track(s.track_id, &tracks[s.track_id], &self.compiled),
            );
        }

        let explore_n = ((n as f32) * self.tuning.exploration()).round() as usize;
        let keep_n = n.saturating_sub(explore_n);
        let max_library = self.tuning.max_library(n);
        let max_known = self.tuning.max_known_artists(n);
        let max_per_label = ((n as f32) * MAX_LABEL_SHARE).ceil().max(3.0) as usize;

        let mut chosen: Vec<Suggestion> = Vec::new();
        let mut chosen_metas: Vec<MmrMeta> = Vec::new();

        // Pass 1: Primary content-MMR over head of ranking (all caps enforced).
        self.mmr_select_tracks(
            cat,
            profile,
            &primary_sugg,
            &meta_by_track,
            &mut chosen,
            &mut chosen_metas,
            keep_n,
            self.tuning.max_per_artist,
            Some(max_per_label),
            Some(max_library),
            Some(max_known),
            false,
            collapse_upstream_albums,
        );

        // Pass 2: Adjacent-bridge stretch slice (unheard upstream artists connected
        // via niche label, band/collaborator credits, co-listen, tags, or parent genre).
        let mut stretch_ids: HashSet<usize> = HashSet::new();
        if explore_n > 0 && chosen.len() < n && self.tuning.max_per_artist > 0 {
            let chosen_set: HashSet<usize> = chosen.iter().map(|c| c.track_id).collect();
            let mut chosen_per_artist: HashMap<usize, usize> = HashMap::new();
            let mut chosen_upstream_albums: HashSet<usize> = HashSet::new();
            for c in &chosen {
                let tr = &tracks[c.track_id];
                *chosen_per_artist.entry(tr.artist_id).or_insert(0) += 1;
                if collapse_upstream_albums
                    && !tr.in_library
                    && track_offered_as_release(cat, &self.tuning, c.track_id)
                {
                    chosen_upstream_albums.insert(tr.album_id);
                }
            }
            let mut stretch_pool: Vec<(f32, Suggestion, AxisBreakdown)> = Vec::new();
            let mut any_bridge = false;
            for (s, ax) in &primary_scored {
                if chosen_set.contains(&s.track_id) {
                    continue;
                }
                let tr = &tracks[s.track_id];
                if tr.in_library
                    || seen.contains_key(&s.track_id)
                    || !artist_outside_the_listening(profile, tr.artist_id)
                {
                    continue;
                }
                if chosen_per_artist.get(&tr.artist_id).copied().unwrap_or(0)
                    >= self.tuning.max_per_artist
                {
                    continue;
                }
                if collapse_upstream_albums
                    && track_offered_as_release(cat, &self.tuning, s.track_id)
                    && chosen_upstream_albums.contains(&tr.album_id)
                {
                    continue;
                }
                let bridge = ax.bridge_strength();
                if bridge > 0.05 {
                    any_bridge = true;
                }
                stretch_pool.push((bridge, s.clone(), ax.clone()));
            }
            let mut ranked_stretch: Vec<(f32, Suggestion, AxisBreakdown)> = stretch_pool
                .into_iter()
                .map(|(bridge, s, ax)| {
                    let meta = &meta_by_track[&s.track_id];
                    let redundancy = chosen_metas
                        .iter()
                        .map(|cm| cm.similarity(meta))
                        .fold(0.0f32, f32::max);
                    let imp_pen = if self.impressions.is_empty() {
                        0.0
                    } else {
                        let tr = &tracks[s.track_id];
                        self.impressions.track_penalty(s.track_id, tr.album_id, tr.artist_id)
                    };
                    let key = if any_bridge {
                        // Reward adjacent bridges over totally disconnected tracks.
                        0.55 * bridge
                            + 0.20 * (1.0 - ax.genre_fit)
                            + 0.15 * ax.label_specificity
                            + self.tuning.upstream_track_bonus
                            - 0.35 * self.tuning.diversity_weight * redundancy
                            - imp_pen
                            + crate::variety::variety_jitter(self.seed, s.track_id as u64)
                    } else {
                        let near = ax.genre_fit.max(ax.niche_label_fit).max(ax.parent_fit);
                        (1.0 - near)
                            + self.tuning.upstream_track_bonus
                            - 0.35 * self.tuning.diversity_weight * redundancy
                            - imp_pen
                            + crate::variety::variety_jitter(self.seed, s.track_id as u64)
                    };
                    (key, s, ax)
                })
                .collect();
            ranked_stretch.sort_by(|a, b| b.0.total_cmp(&a.0));

            let mut stretch_artists: HashSet<usize> = HashSet::new();
            let mut per_label: HashMap<String, usize> = HashMap::new();
            for c in &chosen {
                let lk = norm_key(&tracks[c.track_id].label);
                if !lk.is_empty() {
                    *per_label.entry(lk).or_insert(0) += 1;
                }
            }
            let stretch_target = chosen.len().saturating_add(explore_n).min(n);
            let mut deferred: Vec<(Suggestion, AxisBreakdown)> = Vec::new();
            for (_, mut s, ax) in ranked_stretch {
                if chosen.len() >= stretch_target {
                    break;
                }
                let tr = &tracks[s.track_id];
                if stretch_artists.contains(&tr.artist_id)
                    || chosen_per_artist.get(&tr.artist_id).copied().unwrap_or(0)
                        >= self.tuning.max_per_artist
                {
                    continue;
                }
                if collapse_upstream_albums
                    && track_offered_as_release(cat, &self.tuning, s.track_id)
                    && chosen_upstream_albums.contains(&tr.album_id)
                {
                    continue;
                }
                let lk = norm_key(&tr.label);
                if !lk.is_empty() && per_label.get(&lk).copied().unwrap_or(0) >= max_per_label {
                    deferred.push((s, ax));
                    continue;
                }
                stretch_artists.insert(tr.artist_id);
                *chosen_per_artist.entry(tr.artist_id).or_insert(0) += 1;
                if collapse_upstream_albums
                    && track_offered_as_release(cat, &self.tuning, s.track_id)
                {
                    chosen_upstream_albums.insert(tr.album_id);
                }
                if !lk.is_empty() {
                    *per_label.entry(lk).or_insert(0) += 1;
                }
                s.exploratory = true;
                let mut r = Vec::new();
                if let Some(br) = ax.bridge_reasons.first() {
                    r.push(br.clone());
                }
                r.push(if tr.in_library {
                    Reason::StretchOutside
                } else {
                    Reason::StretchFromQobuzTrack
                });
                s.reasons = r;
                stretch_ids.insert(s.track_id);
                chosen_metas.push(meta_by_track[&s.track_id].clone());
                chosen.push(s);
            }
            // If label cap left the stretch slice short (e.g. a small-label pool),
            // relax the label cap for the remaining stretch slots.
            for (mut s, ax) in deferred {
                if chosen.len() >= stretch_target {
                    break;
                }
                let tr = &tracks[s.track_id];
                if chosen_per_artist.get(&tr.artist_id).copied().unwrap_or(0)
                    >= self.tuning.max_per_artist
                {
                    continue;
                }
                if collapse_upstream_albums
                    && track_offered_as_release(cat, &self.tuning, s.track_id)
                    && chosen_upstream_albums.contains(&tr.album_id)
                {
                    continue;
                }
                if !stretch_artists.insert(tr.artist_id) {
                    continue;
                }
                *chosen_per_artist.entry(tr.artist_id).or_insert(0) += 1;
                if collapse_upstream_albums
                    && track_offered_as_release(cat, &self.tuning, s.track_id)
                {
                    chosen_upstream_albums.insert(tr.album_id);
                }
                s.exploratory = true;
                let mut r = Vec::new();
                if let Some(br) = ax.bridge_reasons.first() {
                    r.push(br.clone());
                }
                r.push(if tr.in_library {
                    Reason::StretchOutside
                } else {
                    Reason::StretchFromQobuzTrack
                });
                s.reasons = r;
                stretch_ids.insert(s.track_id);
                chosen_metas.push(meta_by_track[&s.track_id].clone());
                chosen.push(s);
            }
        }

        // Pass 3: Strict MMR backfill (all caps enforced — NO raw-order bypass).
        if chosen.len() < n {
            self.mmr_select_tracks(
                cat,
                profile,
                &primary_sugg,
                &meta_by_track,
                &mut chosen,
                &mut chosen_metas,
                n,
                self.tuning.max_per_artist,
                Some(max_per_label),
                Some(max_library),
                Some(max_known),
                false,
                collapse_upstream_albums,
            );
        }

        // Pass 4a: Relax label cap first while KEEPING known_artist_cap & library_cap
        // (e.g. a small-label discovery pool with plenty of brand-new artists).
        if chosen.len() < n {
            self.mmr_select_tracks(
                cat,
                profile,
                &primary_sugg,
                &meta_by_track,
                &mut chosen,
                &mut chosen_metas,
                n,
                self.tuning.max_per_artist,
                None,
                Some(max_library),
                Some(max_known),
                false,
                collapse_upstream_albums,
            );
        }

        // Pass 4b: Relax known-artist cap (keep max_per_artist & max_library) only
        // when the pool has too few brand-new artists left.
        if chosen.len() < n {
            self.mmr_select_tracks(
                cat,
                profile,
                &primary_sugg,
                &meta_by_track,
                &mut chosen,
                &mut chosen_metas,
                n,
                self.tuning.max_per_artist,
                None,
                Some(max_library),
                None,
                false,
                collapse_upstream_albums,
            );
        }

        // Pass 5: Upstream overflow (only when unique upstream artists under max_per_artist ran out),
        // STILL routed through content-MMR with artist repeat penalty!
        if chosen.len() < n {
            let overflow_cap = self.tuning.max_per_artist * UPSTREAM_OVERFLOW_PER_ARTIST;
            self.mmr_select_tracks(
                cat,
                profile,
                &primary_sugg,
                &meta_by_track,
                &mut chosen,
                &mut chosen_metas,
                n,
                overflow_cap,
                None,
                Some(max_library),
                None,
                true,
                collapse_upstream_albums,
            );
        }

        // Pass 6: Lift library share (keeping max_per_artist) via content-MMR so a
        // library-only catalogue still gets a full, varied batch.
        if chosen.len() < n {
            self.mmr_select_tracks(
                cat,
                profile,
                &primary_sugg,
                &meta_by_track,
                &mut chosen,
                &mut chosen_metas,
                n,
                self.tuning.max_per_artist,
                None,
                None,
                None,
                false,
                collapse_upstream_albums,
            );
        }

        // Pass 7: Graceful degradation ONLY if non-excluded pool could not fill `n`.
        if chosen.len() < n && !excluded_sugg.is_empty() {
            self.mmr_select_tracks(
                cat,
                profile,
                &excluded_sugg,
                &meta_by_track,
                &mut chosen,
                &mut chosen_metas,
                n,
                self.tuning.max_per_artist,
                None,
                None,
                None,
                false,
                collapse_upstream_albums,
            );
            if chosen.len() < n {
                let overflow_cap = self.tuning.max_per_artist.max(1) * UPSTREAM_OVERFLOW_PER_ARTIST;
                self.mmr_select_tracks(
                    cat,
                    profile,
                    &excluded_sugg,
                    &meta_by_track,
                    &mut chosen,
                    &mut chosen_metas,
                    n,
                    overflow_cap,
                    None,
                    None,
                    None,
                    false,
                    collapse_upstream_albums,
                );
            }
        }

        chosen.truncate(n);

        // Flow: spread stretch picks evenly through the batch, then sequence for smooth transitions.
        let chosen = spread_stretch(chosen, &stretch_ids);
        let anchor = flow_anchor(history, tracks.len());
        sequence_for_flow(cat, chosen, anchor, self.tuning.flow())
    }

    /// Unified content-similarity MMR pass for tracks.
    ///
    /// Pre-caps the candidate pool per artist and per capped category (library,
    /// known artists, labels) so prolific or capped candidates cannot starve
    /// diverse brand-new-artist candidates out of the 600-item MMR window.
    #[allow(clippy::too_many_arguments)]
    fn mmr_select_tracks(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        candidates: &[Suggestion],
        meta_by_track: &HashMap<usize, MmrMeta>,
        chosen: &mut Vec<Suggestion>,
        chosen_metas: &mut Vec<MmrMeta>,
        target: usize,
        artist_cap: usize,
        label_cap: Option<usize>,
        library_cap: Option<usize>,
        known_artist_cap: Option<usize>,
        upstream_only: bool,
        collapse_upstream_albums: bool,
    ) {
        if chosen.len() >= target || artist_cap == 0 {
            return;
        }
        let tracks = cat.tracks();
        let mut chosen_ids: HashSet<usize> = chosen.iter().map(|c| c.track_id).collect();
        let mut chosen_per_artist: HashMap<usize, usize> = HashMap::new();
        let mut chosen_per_label: HashMap<String, usize> = HashMap::new();
        let mut chosen_upstream_albums: HashSet<usize> = HashSet::new();
        let mut library = 0usize;
        let mut known_artists = 0usize;
        for c in chosen.iter() {
            let tr = &tracks[c.track_id];
            *chosen_per_artist.entry(tr.artist_id).or_insert(0) += 1;
            let lk = norm_key(&tr.label);
            if !lk.is_empty() {
                *chosen_per_label.entry(lk).or_insert(0) += 1;
            }
            if tr.in_library {
                library += 1;
            } else if collapse_upstream_albums
                && track_offered_as_release(cat, &self.tuning, c.track_id)
            {
                chosen_upstream_albums.insert(tr.album_id);
            }
            if profile.is_known_artist(tr.artist_id) {
                known_artists += 1;
            }
        }

        // Pre-cap pool per artist and per capped category (up to 600 candidates total)
        // so high-scoring library / known-artist / single-label items never starve
        // brand-new-artist candidates beyond index 600.
        let lib_pool_limit = library_cap.map(|cap| {
            let rem = cap.saturating_sub(library);
            if rem == 0 { 0 } else { (rem * 8).max(16) }
        });
        let known_pool_limit = known_artist_cap.map(|cap| {
            let rem = cap.saturating_sub(known_artists);
            if rem == 0 { 0 } else { (rem * 8).max(16) }
        });

        let mut pool: Vec<Suggestion> = Vec::new();
        let mut pool_per_artist: HashMap<usize, usize> = HashMap::new();
        let mut pool_per_label: HashMap<String, usize> = HashMap::new();
        let mut pool_upstream_albums: HashSet<usize> = HashSet::new();
        let mut pool_library = 0usize;
        let mut pool_known = 0usize;
        for s in candidates {
            if chosen_ids.contains(&s.track_id) {
                continue;
            }
            let tr = &tracks[s.track_id];
            if upstream_only && tr.in_library {
                continue;
            }
            if let Some(lim) = lib_pool_limit {
                if tr.in_library && pool_library >= lim {
                    continue;
                }
            }
            let is_known = profile.is_known_artist(tr.artist_id);
            if let Some(lim) = known_pool_limit {
                if is_known && pool_known >= lim {
                    continue;
                }
            }
            let already = chosen_per_artist.get(&tr.artist_id).copied().unwrap_or(0);
            if already >= artist_cap {
                continue;
            }
            let is_release = collapse_upstream_albums
                && !tr.in_library
                && track_offered_as_release(cat, &self.tuning, s.track_id);
            if is_release
                && (chosen_upstream_albums.contains(&tr.album_id)
                    || pool_upstream_albums.contains(&tr.album_id))
            {
                continue;
            }
            let lk = norm_key(&tr.label);
            if let Some(cap) = label_cap {
                if !lk.is_empty() {
                    let already_l = chosen_per_label.get(&lk).copied().unwrap_or(0);
                    let rem_l = cap.saturating_sub(already_l);
                    let lim_l = if rem_l == 0 { 0 } else { (rem_l * 6).max(12) };
                    if pool_per_label.get(&lk).copied().unwrap_or(0) >= lim_l {
                        continue;
                    }
                }
            }
            let room = artist_cap - already;
            let count = pool_per_artist.entry(tr.artist_id).or_insert(0);
            if *count >= room {
                continue;
            }
            *count += 1;
            if tr.in_library {
                pool_library += 1;
            }
            if is_known {
                pool_known += 1;
            }
            if !lk.is_empty() {
                *pool_per_label.entry(lk).or_insert(0) += 1;
            }
            if is_release {
                pool_upstream_albums.insert(tr.album_id);
            }
            pool.push(s.clone());
            if pool.len() >= 600 {
                break;
            }
        }

        while chosen.len() < target && !pool.is_empty() {
            let mut best_i = 0usize;
            let mut best = f32::MIN;
            let mut picked = false;
            for (i, s) in pool.iter().enumerate() {
                let tr = &tracks[s.track_id];
                if let Some(cap) = library_cap {
                    if tr.in_library && library >= cap {
                        continue;
                    }
                }
                if let Some(cap) = known_artist_cap {
                    if profile.is_known_artist(tr.artist_id) && known_artists >= cap {
                        continue;
                    }
                }
                let same_artist = chosen_per_artist.get(&tr.artist_id).copied().unwrap_or(0);
                if same_artist >= artist_cap {
                    continue;
                }
                if collapse_upstream_albums
                    && !tr.in_library
                    && track_offered_as_release(cat, &self.tuning, s.track_id)
                    && chosen_upstream_albums.contains(&tr.album_id)
                {
                    continue;
                }
                if let Some(cap) = label_cap {
                    let lk = norm_key(&tr.label);
                    if !lk.is_empty() && chosen_per_label.get(&lk).copied().unwrap_or(0) >= cap {
                        continue;
                    }
                }
                let meta = &meta_by_track[&s.track_id];
                let redundancy = chosen_metas
                    .iter()
                    .map(|cm| cm.similarity(meta))
                    .fold(0.0f32, f32::max);
                let mmr = s.score
                    - self.tuning.diversity_weight * redundancy
                    - ARTIST_REPEAT_PENALTY * same_artist.min(2) as f32;
                if mmr > best {
                    best = mmr;
                    best_i = i;
                    picked = true;
                }
            }
            if !picked {
                break;
            }
            let mut s = pool.remove(best_i);
            let tr = &tracks[s.track_id];
            chosen_ids.insert(s.track_id);
            *chosen_per_artist.entry(tr.artist_id).or_insert(0) += 1;
            let lk = norm_key(&tr.label);
            if !lk.is_empty() {
                *chosen_per_label.entry(lk).or_insert(0) += 1;
            }
            if tr.in_library {
                library += 1;
            } else if collapse_upstream_albums
                && track_offered_as_release(cat, &self.tuning, s.track_id)
            {
                chosen_upstream_albums.insert(tr.album_id);
            }
            if profile.is_known_artist(tr.artist_id) {
                known_artists += 1;
            }
            s.score = best;
            chosen_metas.push(meta_by_track[&s.track_id].clone());
            chosen.push(s);
        }
    }

    /// Score one whole release across all bounded `[0, 1]` axes.
    #[allow(clippy::too_many_arguments)]
    fn score_album_candidate(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        seen: &HashMap<usize, (u64, u32, u32)>,
        waved_artists: &HashMap<usize, i32>,
        waved_genres: &HashMap<String, i32>,
        spotlight: Option<&TasteCluster>,
        a: usize,
    ) -> (AlbumSuggestion, AxisBreakdown) {
        let al = &cat.albums()[a];
        let tracks = cat.tracks();
        let mut axes = AxisBreakdown::default();

        // Strongest track per dimension, else the release's own metadata (`ALBUM_FIT_AGGREGATE`).
        let eval_genre = |g: &str| {
            if valid_text(g) {
                saturate(
                    profile.genre.get(g).copied().unwrap_or(0.0) * self.idf.genre_norm(g),
                    SCORE_SATURATION_K,
                )
            } else {
                0.0
            }
        };
        let eval_parent = |p: &str, g: &str| {
            if valid_text(p) && !p.eq_ignore_ascii_case(g) {
                saturate(
                    profile.parent.get(p).copied().unwrap_or(0.0) * self.idf.parent_norm(p),
                    SCORE_SATURATION_K,
                )
            } else {
                0.0
            }
        };
        let eval_label_aff = |l: &str| {
            if !l.trim().is_empty() {
                saturate(
                    profile.label.get(l).copied().unwrap_or(0.0) * self.idf.label_norm(l),
                    SCORE_SATURATION_K,
                )
            } else {
                0.0
            }
        };

        axes.genre_fit = eval_genre(&al.genre);
        axes.parent_fit = eval_parent(&al.parent_genre, &al.genre);
        let mut best_label_aff = eval_label_aff(&al.label);
        let mut best_label: &str = &al.label;
        axes.era_fit = profile.smooth_era_fit(al.year);
        let mut best_artist_raw = profile.artist.get(&al.artist_id).copied().unwrap_or(0.0);

        for &t in &al.track_ids {
            if let Some(tr) = tracks.get(t) {
                axes.genre_fit = axes.genre_fit.max(eval_genre(&tr.genre));
                axes.parent_fit = axes.parent_fit.max(eval_parent(&tr.parent_genre, &tr.genre));
                let la = eval_label_aff(&tr.label);
                if la > best_label_aff || (best_label.trim().is_empty() && !tr.label.trim().is_empty()) {
                    best_label_aff = la;
                    best_label = &tr.label;
                }
                axes.era_fit = axes.era_fit.max(profile.smooth_era_fit(tr.year));
                best_artist_raw = best_artist_raw
                    .max(profile.artist.get(&tr.artist_id).copied().unwrap_or(0.0));
            }
        }

        axes.label_specificity = self.compiled.label_specificity(best_label);
        axes.niche_label_fit =
            (best_label_aff * (axes.label_specificity / 0.65).min(1.0)).clamp(0.0, 1.0);
        axes.artist_familiarity =
            (saturate(best_artist_raw, SCORE_SATURATION_K) * ARTIST_FAMILIARITY_CAP)
                .min(ARTIST_FAMILIARITY_CAP);

        let cand_tags = self.compiled.merged_tags_for_album(a, al.artist_id);
        let (tag_fit, matched_tags) = score_tags(&cand_tags, profile, &self.compiled);
        axes.tag_fit = tag_fit;

        let edges = self.compiled.edges_for_album(a, al.artist_id);
        let (co_fit, via_artists, co_provider) =
            score_similarity_edges(cat, &edges, profile, seen);
        axes.co_listen_fit = co_fit;

        let credits = self.compiled.credits_for_album(a, al.artist_id);
        let (credit_fit, credit_reason) =
            score_credits(&credits, cat.artist_name(al.artist_id), profile);
        axes.credit_fit = credit_fit;

        let mut score = WEIGHT_GENRE * axes.genre_fit
            + WEIGHT_PARENT_GENRE * axes.parent_fit
            + WEIGHT_NICHE_LABEL * axes.niche_label_fit
            + WEIGHT_ERA * axes.era_fit
            + WEIGHT_TAGS * axes.tag_fit
            + WEIGHT_CO_LISTEN * axes.co_listen_fit
            + WEIGHT_CREDITS * axes.credit_fit
            + axes.artist_familiarity;

        if let Some(cluster) = spotlight {
            if Self::matches_cluster(cluster, &al.genre, best_label) {
                score += CLUSTER_SPOTLIGHT_BONUS;
            }
        }

        let upstream = self.album_is_upstream(cat, profile, a);
        let mut reasons: Vec<Reason> = Vec::new();
        let is_cong = self.compiled.label_is_conglomerate(best_label);
        let rel_count = self.compiled.label_releases_count(best_label);
        let is_niche_label = best_label_aff > 0.0
            && !is_cong
            && (rel_count.is_some_and(|c| c <= 200) || axes.label_specificity >= 0.45);
        if is_niche_label {
            let r = Reason::NicheLabel {
                label: best_label.to_string(),
                releases_count: rel_count,
            };
            axes.bridge_reasons.push(r.clone());
            reasons.push(r);
        }
        if let Some(cr_reason) = credit_reason {
            axes.bridge_reasons.push(cr_reason.clone());
            reasons.push(cr_reason);
        }
        if axes.co_listen_fit > 0.0 && !via_artists.is_empty() {
            let r = Reason::CoListenedWith {
                via_artists,
                provider: co_provider,
            };
            axes.bridge_reasons.push(r.clone());
            reasons.push(r);
        }
        if axes.tag_fit > 0.0 && !matched_tags.is_empty() {
            let r = Reason::TagMatch { tags: matched_tags };
            axes.bridge_reasons.push(r.clone());
            reasons.push(r);
        }
        if let Some((shelf, prov)) = self.compiled.editorial_for_album(a, al.artist_id) {
            reasons.push(Reason::EditorialPick {
                shelf: shelf.to_string(),
                genre: al.genre.clone(),
                provider: prov.to_string(),
            });
        }
        if upstream {
            reasons.push(Reason::UpstreamRelease);
        }
        if !is_niche_label && profile.label.contains_key(best_label) {
            reasons.push(Reason::ReleaseLabelReturning {
                label: best_label.to_string(),
            });
        }
        if profile.artist.contains_key(&al.artist_id) {
            reasons.push(Reason::ReleaseArtistPlayed {
                artist: cat.artist_name(al.artist_id).to_string(),
            });
        }
        if profile.era.contains_key(&((al.year / 10) * 10)) {
            reasons.push(Reason::ReleaseEra {
                decade: (al.year / 10) * 10,
            });
        }
        if axes.genre_fit > 0.0 {
            if let Some(w) = profile.genre.get(&al.genre) {
                reasons.push(Reason::ReleaseGenreAffinity {
                    genre: al.genre.clone(),
                    affinity: *w,
                });
            }
        }
        if al.size() > 1 {
            reasons.push(Reason::ReleaseTracksToExplore { count: al.size() });
        }

        let familiarity = album_familiarity(cat, seen, a, self.rating);
        if familiarity > 0.0 {
            score -= self.tuning.album_already_played_penalty * familiarity;
        }
        let novelty = if !profile.artist.contains_key(&al.artist_id) {
            NOVELTY_UNHEARD_ARTIST
        } else if familiarity <= 0.0 {
            if upstream {
                NOVELTY_KNOWN_ARTIST_UNPLAYED
            } else {
                NOVELTY_LIBRARY_KNOWN_ARTIST_UNPLAYED
            }
        } else {
            0.0
        };
        score += self.tuning.novelty_weight * novelty;
        if upstream {
            score += self.tuning.album_upstream_bonus;
        }

        let waved_artist = waved_artists.get(&al.artist_id).copied().unwrap_or(0);
        let waved_genre = waved_genres.get(&al.genre).copied().unwrap_or(0);
        if waved_artist > 0 {
            score -= WAVED_AWAY_ARTIST_PENALTY * waved_artist as f32;
            reasons.push(Reason::LessLikeWavedAway);
        }
        if waved_genre > 0 {
            score -= WAVED_AWAY_GENRE_PENALTY * waved_genre as f32;
        }
        if al.track_ids.is_empty() {
            score -= ALBUM_UNPLAYABLE_PENALTY;
        }

        let worst_track = al
            .track_ids
            .iter()
            .filter_map(|t| profile.skipped_track.get(t).copied())
            .fold(0.0f32, f32::max);
        score -= ALBUM_SKIPPED_TRACK_SHARE * SKIPPED_TRACK_PENALTY * worst_track
            + SKIPPED_ARTIST_PENALTY
                * profile.skipped_artist.get(&al.artist_id).copied().unwrap_or(0.0)
            + SKIPPED_GENRE_PENALTY * profile.skipped_genre.get(&al.genre).copied().unwrap_or(0.0);

        if !self.impressions.is_empty() {
            score -= self.impressions.album_penalty(a, al.artist_id);
        }
        score += crate::variety::variety_jitter(self.seed, (a as u64) | (1 << 62));

        let suggestion = AlbumSuggestion {
            album_id: a,
            score,
            reasons: if reasons.is_empty() {
                vec![Reason::OutsideUsual]
            } else {
                reasons
            },
            exploratory: upstream
                && familiarity <= 0.0
                && artist_outside_the_listening(profile, al.artist_id),
        };
        (suggestion, axes)
    }

    fn album_is_upstream(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        album_id: usize,
    ) -> bool {
        let al = &cat.albums()[album_id];
        if !al.track_ids.is_empty() {
            let tracks = cat.tracks();
            return al
                .track_ids
                .iter()
                .all(|&t| tracks.get(t).map(|tr| !tr.in_library).unwrap_or(true));
        }
        // Unexpanded release: upstream only when tagged with provider provenance
        // and not listed as a saved library album.
        !profile.saved_album_ids.contains(&album_id)
            && self
                .compiled
                .provenance
                .contains_key(&EntityTarget::Album { id: album_id })
    }

    /// The album suggester: scored over whole releases.
    pub fn suggest_albums(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        dismissed: &HashSet<usize>,
    ) -> Vec<AlbumSuggestion> {
        self.suggest_albums_excluding(cat, profile, history, n, dismissed, &HashSet::new())
    }

    /// Album suggestions with prior-batch exclusions (`exclude_albums`).
    pub fn suggest_albums_excluding(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        dismissed: &HashSet<usize>,
        exclude_albums: &HashSet<usize>,
    ) -> Vec<AlbumSuggestion> {
        let albums = cat.albums();
        if albums.is_empty() || n == 0 {
            return Vec::new();
        }
        let mut waved_artists: HashMap<usize, i32> = HashMap::new();
        let mut waved_genres: HashMap<String, i32> = HashMap::new();
        if !dismissed.is_empty() {
            for (a, al) in albums.iter().enumerate() {
                if !dismissed.contains(&a) {
                    continue;
                }
                *waved_artists.entry(al.artist_id).or_insert(0) += 1;
                if !al.genre.is_empty() {
                    *waved_genres.entry(al.genre.clone()).or_insert(0) += 1;
                }
            }
        }
        let include_eps = self.tuning.include_eps_in_albums;
        let releases: Vec<usize> = (0..albums.len())
            .filter(|&a| !dismissed.contains(&a) && albums[a].offers_on_album_shelf(include_eps))
            .collect();
        if releases.is_empty() {
            return Vec::new();
        }
        if profile.is_empty() {
            let mut primary: Vec<usize> = releases
                .iter()
                .copied()
                .filter(|a| !exclude_albums.contains(a))
                .collect();
            let mut fallback: Vec<usize> = releases
                .into_iter()
                .filter(|a| exclude_albums.contains(a))
                .collect();
            let cmp = |a: &usize, b: &usize| {
                let ua = self.album_is_upstream(cat, profile, *a);
                let ub = self.album_is_upstream(cat, profile, *b);
                ub.cmp(&ua)
                    .then_with(|| albums[*b].popularity.total_cmp(&albums[*a].popularity))
                    .then_with(|| albums[*b].size().cmp(&albums[*a].size()))
                    .then_with(|| a.cmp(b))
            };
            primary.sort_by(cmp);
            fallback.sort_by(cmp);
            primary.extend(fallback);
            primary.truncate(n);
            return primary
                .into_iter()
                .map(|a| AlbumSuggestion {
                    album_id: a,
                    score: 0.0,
                    reasons: vec![Reason::CatalogueRelease],
                    exploratory: false,
                })
                .collect();
        }

        let seen = launch_and_play_counts(history);
        let spotlight = self.spotlight_cluster(profile);
        let mut primary_scored: Vec<(AlbumSuggestion, AxisBreakdown)> = Vec::new();
        let mut excluded_scored: Vec<(AlbumSuggestion, AxisBreakdown)> = Vec::new();
        for &a in &releases {
            let entry = self.score_album_candidate(
                cat,
                profile,
                &seen,
                &waved_artists,
                &waved_genres,
                spotlight,
                a,
            );
            if exclude_albums.contains(&a) {
                excluded_scored.push(entry);
            } else {
                primary_scored.push(entry);
            }
        }
        primary_scored.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
        excluded_scored.sort_by(|a, b| {
            self.impressions
                .album_age_or_max(b.0.album_id)
                .cmp(&self.impressions.album_age_or_max(a.0.album_id))
                .then_with(|| b.0.score.total_cmp(&a.0.score))
        });

        let primary_sugg: Vec<AlbumSuggestion> =
            primary_scored.iter().map(|(s, _)| s.clone()).collect();
        let excluded_sugg: Vec<AlbumSuggestion> =
            excluded_scored.iter().map(|(s, _)| s.clone()).collect();

        let mut meta_by_album: HashMap<usize, MmrMeta> = HashMap::new();
        for (s, _) in primary_scored.iter().chain(excluded_scored.iter()) {
            meta_by_album.insert(
                s.album_id,
                MmrMeta::for_album(s.album_id, &albums[s.album_id], &self.compiled),
            );
        }

        let explore_n = ((n as f32) * self.tuning.exploration()).round() as usize;
        let keep_n = n.saturating_sub(explore_n);
        let max_library = self.tuning.max_library(n);
        let max_known = self.tuning.max_known_artists(n);
        let max_per_label = ((n as f32) * MAX_LABEL_SHARE).ceil().max(2.0) as usize;

        let mut chosen: Vec<AlbumSuggestion> = Vec::new();
        let mut chosen_metas: Vec<MmrMeta> = Vec::new();

        // Pass 1: Primary content-MMR.
        self.mmr_select_albums(
            cat,
            profile,
            &primary_sugg,
            &meta_by_album,
            &mut chosen,
            &mut chosen_metas,
            keep_n,
            self.tuning.max_albums_per_artist,
            Some(max_per_label),
            Some(max_library),
            Some(max_known),
            false,
        );

        // Pass 2: Adjacent-bridge stretch slice.
        if explore_n > 0 && chosen.len() < n && self.tuning.max_albums_per_artist > 0 {
            let chosen_set: HashSet<usize> = chosen.iter().map(|c| c.album_id).collect();
            let mut chosen_per_artist: HashMap<usize, usize> = HashMap::new();
            for c in &chosen {
                *chosen_per_artist.entry(albums[c.album_id].artist_id).or_insert(0) += 1;
            }
            let mut stretch_pool: Vec<(f32, AlbumSuggestion, AxisBreakdown)> = Vec::new();
            let mut any_bridge = false;
            for (s, ax) in &primary_scored {
                if chosen_set.contains(&s.album_id) {
                    continue;
                }
                let artist_id = albums[s.album_id].artist_id;
                if !self.album_is_upstream(cat, profile, s.album_id)
                    || album_familiarity(cat, &seen, s.album_id, self.rating) > 0.0
                    || !artist_outside_the_listening(profile, artist_id)
                {
                    continue;
                }
                if chosen_per_artist.get(&artist_id).copied().unwrap_or(0)
                    >= self.tuning.max_albums_per_artist
                {
                    continue;
                }
                let bridge = ax.bridge_strength();
                if bridge > 0.05 {
                    any_bridge = true;
                }
                stretch_pool.push((bridge, s.clone(), ax.clone()));
            }
            let mut ranked_stretch: Vec<(f32, AlbumSuggestion, AxisBreakdown)> = stretch_pool
                .into_iter()
                .map(|(bridge, s, ax)| {
                    let meta = &meta_by_album[&s.album_id];
                    let redundancy = chosen_metas
                        .iter()
                        .map(|cm| cm.similarity(meta))
                        .fold(0.0f32, f32::max);
                    let imp_pen = if self.impressions.is_empty() {
                        0.0
                    } else {
                        self.impressions
                            .album_penalty(s.album_id, albums[s.album_id].artist_id)
                    };
                    let key = if any_bridge {
                        0.55 * bridge
                            + 0.20 * (1.0 - ax.genre_fit)
                            + 0.15 * ax.label_specificity
                            + self.tuning.album_upstream_bonus
                            - 0.35 * self.tuning.diversity_weight * redundancy
                            - imp_pen
                            + crate::variety::variety_jitter(
                                self.seed,
                                (s.album_id as u64) | (1 << 62),
                            )
                    } else {
                        let near = ax.genre_fit.max(ax.niche_label_fit).max(ax.parent_fit);
                        (1.0 - near)
                            + self.tuning.album_upstream_bonus
                            - 0.35 * self.tuning.diversity_weight * redundancy
                            - imp_pen
                            + crate::variety::variety_jitter(
                                self.seed,
                                (s.album_id as u64) | (1 << 62),
                            )
                    };
                    (key, s, ax)
                })
                .collect();
            ranked_stretch.sort_by(|a, b| b.0.total_cmp(&a.0));

            let mut stretch_artists: HashSet<usize> = HashSet::new();
            let mut per_label: HashMap<String, usize> = HashMap::new();
            for c in &chosen {
                let lk = norm_key(&albums[c.album_id].label);
                if !lk.is_empty() {
                    *per_label.entry(lk).or_insert(0) += 1;
                }
            }
            let stretch_target = chosen.len().saturating_add(explore_n).min(n);
            let mut deferred: Vec<(AlbumSuggestion, AxisBreakdown)> = Vec::new();
            for (_, mut s, ax) in ranked_stretch {
                if chosen.len() >= stretch_target {
                    break;
                }
                let al = &albums[s.album_id];
                if stretch_artists.contains(&al.artist_id)
                    || chosen_per_artist.get(&al.artist_id).copied().unwrap_or(0)
                        >= self.tuning.max_albums_per_artist
                {
                    continue;
                }
                let lk = norm_key(&al.label);
                if !lk.is_empty() && per_label.get(&lk).copied().unwrap_or(0) >= max_per_label {
                    deferred.push((s, ax));
                    continue;
                }
                stretch_artists.insert(al.artist_id);
                *chosen_per_artist.entry(al.artist_id).or_insert(0) += 1;
                if !lk.is_empty() {
                    *per_label.entry(lk).or_insert(0) += 1;
                }
                s.exploratory = true;
                let mut r = Vec::new();
                if let Some(br) = ax.bridge_reasons.first() {
                    r.push(br.clone());
                }
                r.push(if self.album_is_upstream(cat, profile, s.album_id) {
                    Reason::StretchFromQobuzRelease
                } else {
                    Reason::StretchOutside
                });
                s.reasons = r;
                chosen_metas.push(meta_by_album[&s.album_id].clone());
                chosen.push(s);
            }
            for (mut s, ax) in deferred {
                if chosen.len() >= stretch_target {
                    break;
                }
                let al = &albums[s.album_id];
                if chosen_per_artist.get(&al.artist_id).copied().unwrap_or(0)
                    >= self.tuning.max_albums_per_artist
                {
                    continue;
                }
                if !stretch_artists.insert(al.artist_id) {
                    continue;
                }
                *chosen_per_artist.entry(al.artist_id).or_insert(0) += 1;
                s.exploratory = true;
                let mut r = Vec::new();
                if let Some(br) = ax.bridge_reasons.first() {
                    r.push(br.clone());
                }
                r.push(if self.album_is_upstream(cat, profile, s.album_id) {
                    Reason::StretchFromQobuzRelease
                } else {
                    Reason::StretchOutside
                });
                s.reasons = r;
                chosen_metas.push(meta_by_album[&s.album_id].clone());
                chosen.push(s);
            }
        }

        // Pass 3: Strict MMR backfill.
        if chosen.len() < n {
            self.mmr_select_albums(
                cat,
                profile,
                &primary_sugg,
                &meta_by_album,
                &mut chosen,
                &mut chosen_metas,
                n,
                self.tuning.max_albums_per_artist,
                Some(max_per_label),
                Some(max_library),
                Some(max_known),
                false,
            );
        }

        // Pass 4a: Relax label cap first while KEEPING known_artist_cap & library_cap.
        if chosen.len() < n {
            self.mmr_select_albums(
                cat,
                profile,
                &primary_sugg,
                &meta_by_album,
                &mut chosen,
                &mut chosen_metas,
                n,
                self.tuning.max_albums_per_artist,
                None,
                Some(max_library),
                Some(max_known),
                false,
            );
        }

        // Pass 4b: Relax known-artist cap (keep max_albums_per_artist & max_library)
        // only when the pool has too few brand-new artists left.
        if chosen.len() < n {
            self.mmr_select_albums(
                cat,
                profile,
                &primary_sugg,
                &meta_by_album,
                &mut chosen,
                &mut chosen_metas,
                n,
                self.tuning.max_albums_per_artist,
                None,
                Some(max_library),
                None,
                false,
            );
        }

        // Pass 5: Upstream overflow through content-MMR.
        if chosen.len() < n {
            let overflow_cap = self.tuning.max_albums_per_artist * UPSTREAM_OVERFLOW_PER_ARTIST;
            self.mmr_select_albums(
                cat,
                profile,
                &primary_sugg,
                &meta_by_album,
                &mut chosen,
                &mut chosen_metas,
                n,
                overflow_cap,
                None,
                Some(max_library),
                None,
                true,
            );
        }

        // Pass 6: Lift library share (keeping max_albums_per_artist) through content-MMR.
        if chosen.len() < n {
            self.mmr_select_albums(
                cat,
                profile,
                &primary_sugg,
                &meta_by_album,
                &mut chosen,
                &mut chosen_metas,
                n,
                self.tuning.max_albums_per_artist,
                None,
                None,
                None,
                false,
            );
        }

        // Pass 7: Graceful degradation ONLY if non-excluded pool could not fill `n`.
        if chosen.len() < n && !excluded_sugg.is_empty() {
            self.mmr_select_albums(
                cat,
                profile,
                &excluded_sugg,
                &meta_by_album,
                &mut chosen,
                &mut chosen_metas,
                n,
                self.tuning.max_albums_per_artist,
                None,
                None,
                None,
                false,
            );
            if chosen.len() < n {
                let overflow_cap =
                    self.tuning.max_albums_per_artist.max(1) * UPSTREAM_OVERFLOW_PER_ARTIST;
                self.mmr_select_albums(
                    cat,
                    profile,
                    &excluded_sugg,
                    &meta_by_album,
                    &mut chosen,
                    &mut chosen_metas,
                    n,
                    overflow_cap,
                    None,
                    None,
                    None,
                    false,
                );
            }
        }

        chosen.truncate(n);
        chosen
    }

    /// Unified content-similarity MMR pass for whole releases.
    #[allow(clippy::too_many_arguments)]
    fn mmr_select_albums(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        candidates: &[AlbumSuggestion],
        meta_by_album: &HashMap<usize, MmrMeta>,
        chosen: &mut Vec<AlbumSuggestion>,
        chosen_metas: &mut Vec<MmrMeta>,
        target: usize,
        artist_cap: usize,
        label_cap: Option<usize>,
        library_cap: Option<usize>,
        known_artist_cap: Option<usize>,
        upstream_only: bool,
    ) {
        if chosen.len() >= target || artist_cap == 0 {
            return;
        }
        let albums = cat.albums();
        let mut chosen_ids: HashSet<usize> = chosen.iter().map(|c| c.album_id).collect();
        let mut chosen_per_artist: HashMap<usize, usize> = HashMap::new();
        let mut chosen_per_label: HashMap<String, usize> = HashMap::new();
        let mut library = 0usize;
        let mut known_artists = 0usize;
        for c in chosen.iter() {
            let al = &albums[c.album_id];
            *chosen_per_artist.entry(al.artist_id).or_insert(0) += 1;
            let lk = norm_key(&al.label);
            if !lk.is_empty() {
                *chosen_per_label.entry(lk).or_insert(0) += 1;
            }
            if !self.album_is_upstream(cat, profile, c.album_id) {
                library += 1;
            }
            if profile.is_known_artist(al.artist_id) {
                known_artists += 1;
            }
        }

        // Pre-cap pool per artist and per capped category (up to 400 releases)
        // so high-scoring library / known-artist / single-label releases never
        // starve brand-new-artist candidates beyond index 400.
        let lib_pool_limit = library_cap.map(|cap| {
            let rem = cap.saturating_sub(library);
            if rem == 0 { 0 } else { (rem * 8).max(16) }
        });
        let known_pool_limit = known_artist_cap.map(|cap| {
            let rem = cap.saturating_sub(known_artists);
            if rem == 0 { 0 } else { (rem * 8).max(16) }
        });

        let mut pool: Vec<AlbumSuggestion> = Vec::new();
        let mut pool_per_artist: HashMap<usize, usize> = HashMap::new();
        let mut pool_per_label: HashMap<String, usize> = HashMap::new();
        let mut pool_library = 0usize;
        let mut pool_known = 0usize;
        for s in candidates {
            if chosen_ids.contains(&s.album_id) {
                continue;
            }
            let al = &albums[s.album_id];
            let upstream = self.album_is_upstream(cat, profile, s.album_id);
            if upstream_only && !upstream {
                continue;
            }
            if let Some(lim) = lib_pool_limit {
                if !upstream && pool_library >= lim {
                    continue;
                }
            }
            let is_known = profile.is_known_artist(al.artist_id);
            if let Some(lim) = known_pool_limit {
                if is_known && pool_known >= lim {
                    continue;
                }
            }
            let already = chosen_per_artist.get(&al.artist_id).copied().unwrap_or(0);
            if already >= artist_cap {
                continue;
            }
            let lk = norm_key(&al.label);
            if let Some(cap) = label_cap {
                if !lk.is_empty() {
                    let already_l = chosen_per_label.get(&lk).copied().unwrap_or(0);
                    let rem_l = cap.saturating_sub(already_l);
                    let lim_l = if rem_l == 0 { 0 } else { (rem_l * 6).max(12) };
                    if pool_per_label.get(&lk).copied().unwrap_or(0) >= lim_l {
                        continue;
                    }
                }
            }
            let room = artist_cap - already;
            let count = pool_per_artist.entry(al.artist_id).or_insert(0);
            if *count >= room {
                continue;
            }
            *count += 1;
            if !upstream {
                pool_library += 1;
            }
            if is_known {
                pool_known += 1;
            }
            if !lk.is_empty() {
                *pool_per_label.entry(lk).or_insert(0) += 1;
            }
            pool.push(s.clone());
            if pool.len() >= 400 {
                break;
            }
        }

        while chosen.len() < target && !pool.is_empty() {
            let mut best_i = 0usize;
            let mut best = f32::MIN;
            let mut picked = false;
            for (i, s) in pool.iter().enumerate() {
                let al = &albums[s.album_id];
                let upstream = self.album_is_upstream(cat, profile, s.album_id);
                if let Some(cap) = library_cap {
                    if !upstream && library >= cap {
                        continue;
                    }
                }
                if let Some(cap) = known_artist_cap {
                    if profile.is_known_artist(al.artist_id) && known_artists >= cap {
                        continue;
                    }
                }
                let same_artist = chosen_per_artist.get(&al.artist_id).copied().unwrap_or(0);
                if same_artist >= artist_cap {
                    continue;
                }
                if let Some(cap) = label_cap {
                    let lk = norm_key(&al.label);
                    if !lk.is_empty() && chosen_per_label.get(&lk).copied().unwrap_or(0) >= cap {
                        continue;
                    }
                }
                let meta = &meta_by_album[&s.album_id];
                let redundancy = chosen_metas
                    .iter()
                    .map(|cm| cm.similarity(meta))
                    .fold(0.0f32, f32::max);
                let mmr = s.score
                    - self.tuning.diversity_weight * redundancy
                    - ARTIST_REPEAT_PENALTY * same_artist.min(2) as f32;
                if mmr > best {
                    best = mmr;
                    best_i = i;
                    picked = true;
                }
            }
            if !picked {
                break;
            }
            let mut s = pool.remove(best_i);
            let al = &albums[s.album_id];
            chosen_ids.insert(s.album_id);
            *chosen_per_artist.entry(al.artist_id).or_insert(0) += 1;
            let lk = norm_key(&al.label);
            if !lk.is_empty() {
                *chosen_per_label.entry(lk).or_insert(0) += 1;
            }
            if !self.album_is_upstream(cat, profile, s.album_id) {
                library += 1;
            }
            if profile.is_known_artist(al.artist_id) {
                known_artists += 1;
            }
            s.score = best;
            chosen_metas.push(meta_by_album[&s.album_id].clone());
            chosen.push(s);
        }
    }

    /// The *track* shelf as the phone shows it: each pick of a batch, with a
    /// new-discovery pick (a record the account does not hold) offered as the
    /// whole release it came from when `tuning.album_level_new_discoveries` is
    /// on. Preserves the underlying pick's primary [`Reason`] and `exploratory`
    /// flag, collapses duplicate picks from the same release, and backfills
    /// collapsed slots so the shelf stays full.
    pub fn shelf_entries(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        skip: &HashSet<usize>,
        dismissed: &HashSet<usize>,
    ) -> Vec<ShelfEntry> {
        self.shelf_entries_excluding(
            cat,
            profile,
            history,
            n,
            skip,
            dismissed,
            &HashSet::new(),
            &HashSet::new(),
        )
    }

    /// Collapsing shelf entries with prior-batch track & album exclusions.
    #[allow(clippy::too_many_arguments)]
    pub fn shelf_entries_excluding(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        skip: &HashSet<usize>,
        dismissed: &HashSet<usize>,
        exclude_tracks: &HashSet<usize>,
        exclude_albums: &HashSet<usize>,
    ) -> Vec<ShelfEntry> {
        if n == 0 {
            return Vec::new();
        }
        let tracks = cat.tracks();
        let albums = cat.albums();
        if !self.tuning.album_level_new_discoveries {
            return self
                .suggest_excluding(cat, profile, history, n, skip, dismissed, exclude_tracks)
                .into_iter()
                .filter(|s| s.track_id < tracks.len())
                .map(|s| ShelfEntry::Track {
                    track_id: s.track_id,
                    suggestion: s,
                })
                .collect();
        }

        // Deduplicate upstream releases directly inside track selection for exact
        // `n` so library_share, known_artist_share, max_per_label, stretch, flow,
        // and prior-batch exclusions are never distorted by an inflated headroom.
        let mut combined_exclude_tracks = exclude_tracks.clone();
        if !exclude_albums.is_empty() {
            for (tid, tr) in tracks.iter().enumerate() {
                if !tr.in_library && exclude_albums.contains(&tr.album_id) {
                    combined_exclude_tracks.insert(tid);
                }
            }
        }
        let picks = self.suggest_excluding_inner(
            cat,
            profile,
            history,
            n,
            skip,
            dismissed,
            &combined_exclude_tracks,
            true,
        );

        let mut out = Vec::with_capacity(n);
        let mut seen_releases: HashSet<usize> = HashSet::new();
        for s in picks {
            if out.len() >= n {
                break;
            }
            let Some(song) = tracks.get(s.track_id) else {
                continue;
            };
            if song.in_library || !track_offered_as_release(cat, &self.tuning, s.track_id) {
                out.push(ShelfEntry::Track {
                    track_id: s.track_id,
                    suggestion: s,
                });
                continue;
            }
            let album_id = song.album_id;
            let Some(group) = albums.get(album_id) else {
                out.push(ShelfEntry::Track {
                    track_id: s.track_id,
                    suggestion: s,
                });
                continue;
            };
            if !seen_releases.insert(group.id) {
                continue;
            }
            let reason = s
                .reasons
                .first()
                .cloned()
                .unwrap_or(Reason::WholeReleaseOfTrack);
            out.push(ShelfEntry::Release {
                album_id,
                track_ids: group.track_ids.clone(),
                first_track_id: s.track_id,
                reason,
                exploratory: s.exploratory,
            });
        }
        out
    }
}

/// The familiarity of a release: the original's own item rating, divided by its
/// ceiling, taken over the release's most played-through track. Zero for a
/// release none of whose tracks the person has played.
fn album_familiarity(
    cat: &impl Catalogue,
    seen: &HashMap<usize, (u64, u32, u32)>,
    album_id: usize,
    settings: RatingSettings,
) -> f32 {
    let tracks = cat.tracks();
    let mut f = 0.0f32;
    for &t in &cat.albums()[album_id].track_ids {
        if t >= tracks.len() {
            continue;
        }
        if let Some((age, launches, plays)) = seen.get(&t) {
            f = f.max(
                (item_rating(settings, *age, *launches, *plays) / RATING_CEILING).clamp(0.0, 1.0),
            );
        }
    }
    f
}

/// Spread the stretch picks evenly through a batch instead of leaving them as
/// a block at its end (2026-12-14, "flow"): with `k` stretch picks in a batch
/// of `m`, the `j`-th lands at position `⌊(2j + 1)·m / 2k⌋`, and the other picks
/// keep their order around them. Both groups keep their own rank order, so the
/// flow pass that follows still reads "position = rank".
fn spread_stretch(chosen: Vec<Suggestion>, stretch: &HashSet<usize>) -> Vec<Suggestion> {
    let m = chosen.len();
    let (mut out_stretch, mut main): (Vec<Suggestion>, Vec<Suggestion>) =
        chosen.into_iter().partition(|s| stretch.contains(&s.track_id));
    let k = out_stretch.len();
    if k == 0 || main.is_empty() {
        main.append(&mut out_stretch);
        return main;
    }
    let targets: Vec<usize> = (0..k).map(|j| (2 * j + 1) * m / (2 * k)).collect();
    let mut st = out_stretch.into_iter();
    let mut mn = main.into_iter();
    let mut next_target = 0usize;
    let mut out = Vec::with_capacity(m);
    for pos in 0..m {
        if next_target < k && targets[next_target] <= pos {
            next_target += 1;
            if let Some(s) = st.next() {
                out.push(s);
                continue;
            }
        }
        match mn.next() {
            Some(s) => out.push(s),
            None => out.extend(st.next()),
        }
    }
    out.extend(st);
    out.extend(mn);
    out
}

/// Has the person's own listening ever touched this artist? The one rule the
/// word **stretch** rests on: neither shelf calls a record a stretch, and neither
/// stretch slice offers one, by an artist their history has already played.
pub fn artist_outside_the_listening(profile: &TasteProfile, artist_id: usize) -> bool {
    !profile.artist.contains_key(&artist_id) && !profile.skipped_artist.contains_key(&artist_id)
}

/// On the *track* shelf, should this suggestion be offered as the whole release
/// it came from? That is the album-level treatment applied to the track shelf
/// (`Tuning::album_level_new_discoveries`): one suggestion then stands for an
/// hour of listening rather than a single song. It is true only when
///
/// * the setting is on,
/// * the suggestion is a **new discovery** — a record Qobuz brought in that the
///   account's library does not hold (the shelf is for discovery, so a track the
///   person already holds stays their own track), and
/// * the release actually holds tracks that can be played from here.
///
/// The window reads this for each card; it lives here so the rule can be tested
/// without a window.
pub fn track_offered_as_release(cat: &impl Catalogue, tuning: &Tuning, track_id: usize) -> bool {
    let Some(t) = cat.tracks().get(track_id) else {
        return false;
    };
    tuning.album_level_new_discoveries
        && !t.in_library
        && cat.albums().get(t.album_id).map(|a| !a.track_ids.is_empty()).unwrap_or(false)
}

/// The genre a track with no genre reported is filed under, so nothing is blank
/// on screen and the taste dimensions always have a value. Kept beside the model
/// because the Qobuz conversion in the apps uses it.
pub const NO_GENRE: &str = "—";
