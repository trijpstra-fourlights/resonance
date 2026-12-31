//! Variety: why two batches built the same day need not be the same batch.
//!
//! Report of 2026-12-20: *"de suggestions zijn elke keer hetzelfde; er moet een
//! seed inzitten en misschien ook wel moment van de dag"*. The engine was a pure
//! function of the catalogue and the history, so the same library and the same
//! plays gave the same forty records on every rebuild, and the upstream pull
//! asked Qobuz about the same twenty albums and artists every time.
//!
//! Two pieces, both still free of any clock or global (the callers hand the
//! numbers in):
//!
//! * [`variety_seed`] turns a caller's salt (rolled at start-up and on every
//!   "new batch") plus the local day and the **part of the day** into one seed.
//!   The seed is the same for every re-rank inside one part of the day — so the
//!   page on screen does not churn after each play — and moves when the morning
//!   turns into the afternoon, or when the person asks for a new batch.
//! * [`variety_jitter`] is a small, seeded nudge to each candidate's score
//!   (at most [`VARIETY_JITTER`] either way). The taste ranking still decides;
//!   the nudge only reshuffles candidates that score about the same, which is
//!   most of a large catalogue. A seed of **0** means no nudge at all, so every
//!   existing test and the golden fixture see exactly the old ranking.
//!
//! [`upstream_seed_order`] does the same for the Qobuz pull: it orders the
//! records the pull is seeded from by a seeded draw weighted by how recently and
//! at what hour they were played, so each pull asks about a different slice of
//! the person's listening — leaning on what they play at this time of day.

use std::collections::HashSet;

use crate::engine::{time_of_day_factor, PlayEvent, LAUNCH_DECAY_DAYS};
use crate::model::Catalogue;
use crate::signals::LibrarySignals;

/// How far the variety seed may move a candidate's score, either way. Designed
/// for this rebuild (2026-12-20): the taste terms of a score sit between 0 and
/// about 1, the upstream bonus is 0.6; ±0.3 reorders candidates that score
/// alike without lifting a poor fit over a strong one.
pub const VARIETY_JITTER: f32 = 0.30;

/// How strongly a library-seed row (a saved record, not a play) counts when the
/// upstream pull picks what to ask Qobuz about, next to a real play. Designed
/// for this rebuild: real listening leads, the library fills in.
pub const UPSTREAM_SEED_LIBRARY_WEIGHT: f64 = 0.25;

/// The four parts of the day the seed follows: night (0–5), morning (6–11),
/// afternoon (12–17) and evening (18–23).
pub fn day_part(hour: u8) -> u8 {
    (hour % 24) / 6
}

/// splitmix64's finaliser: one well-mixed 64-bit value from another.
fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The seed of one batch: the caller's `salt` (rolled at start-up and on "new
/// batch"), the local day number (days since the epoch, in local time) and the
/// part of the day `hour` falls in. Never 0, so a real seed always varies.
pub fn variety_seed(salt: u64, local_day: u64, hour: u8) -> u64 {
    let s = mix64(salt ^ mix64(local_day.wrapping_mul(4).wrapping_add(day_part(hour) as u64)));
    if s == 0 {
        1
    } else {
        s
    }
}

/// A uniform draw in `[0, 1)` from `seed` and `key`.
fn unit(seed: u64, key: u64) -> f64 {
    (mix64(seed ^ mix64(key)) >> 11) as f64 / (1u64 << 53) as f64
}

/// The seeded nudge for one candidate (`key` is its catalogue index, or a
/// release index on the album shelf, kept apart by `salt`), in
/// `[-VARIETY_JITTER, VARIETY_JITTER]`. Exactly 0 when `seed` is 0.
pub fn variety_jitter(seed: u64, key: u64) -> f32 {
    if seed == 0 {
        return 0.0;
    }
    ((unit(seed, key) * 2.0 - 1.0) as f32) * VARIETY_JITTER
}

/// The catalogue indices the upstream pull should be seeded from, best first.
///
/// Every row that is not a skip counts: a real play with weight
/// `recency · time_of_day`, a library seed with the same times
/// [`UPSTREAM_SEED_LIBRARY_WEIGHT`]. A track's weights add up over its rows.
/// With `seed == 0` the order is by weight (heaviest first, ties by index);
/// otherwise it is a weighted draw without replacement (Efraimidis–Spirakis:
/// key `u^(1/w)`), so every pull asks about a different slice, and plays made
/// around `now_hour` come up more often.
pub fn upstream_seed_order(history: &[PlayEvent], now_hour: Option<u8>, seed: u64) -> Vec<usize> {
    let decay = (LAUNCH_DECAY_DAYS * 86_400) as f64;
    let mut weight: std::collections::HashMap<usize, f64> = std::collections::HashMap::new();
    for e in history.iter().filter(|e| !e.skipped) {
        let tod = match (e.local_hour, now_hour) {
            (Some(h), Some(n)) => time_of_day_factor(h, n) as f64,
            _ => 1.0,
        };
        let w = if e.is_library_seed() {
            // Library seeds represent saved ownership, not a decaying play.
            UPSTREAM_SEED_LIBRARY_WEIGHT * tod
        } else {
            let recency = (-(e.age_s as f64) / decay).exp().max(1e-6);
            recency * tod
        };
        *weight.entry(e.track_id).or_insert(0.0) += w;
    }
    let mut keyed: Vec<(f64, usize)> = weight
        .into_iter()
        .map(|(t, w)| {
            let k = if seed == 0 {
                w
            } else {
                // u^(1/w), compared in log space: ln(u)/w
                unit(seed, t as u64).max(f64::MIN_POSITIVE).ln() / w.max(1e-12)
            };
            (k, t)
        })
        .collect();
    keyed.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, t)| t).collect()
}

/// Multiplier applied to tracks in `recently_seeded` by [`stratified_seed_order`]
/// so consecutive upstream pulls rotate through untapped seeds.
pub const RECENTLY_SEEDED_DAMPING: f64 = 0.10;

/// Stratified upstream seed selection across taste clusters, incorporating
/// [`LibrarySignals`] (saved albums and playlist membership) and demoting
/// `recently_seeded` tracks so consecutive upstream pulls explore untapped
/// facets of an eclectic library.
pub fn stratified_seed_order(
    cat: &impl Catalogue,
    history: &[PlayEvent],
    library_signals: &LibrarySignals,
    recently_seeded: &HashSet<usize>,
    now_hour: Option<u8>,
    seed: u64,
) -> Vec<usize> {
    let tracks = cat.tracks();
    let albums = cat.albums();
    let decay = (LAUNCH_DECAY_DAYS * 86_400) as f64;
    let mut weight: std::collections::HashMap<usize, f64> = std::collections::HashMap::new();

    for e in history.iter().filter(|e| !e.skipped && e.track_id < tracks.len()) {
        let tod = match (e.local_hour, now_hour) {
            (Some(h), Some(n)) => time_of_day_factor(h, n) as f64,
            _ => 1.0,
        };
        let w = if e.is_library_seed() {
            UPSTREAM_SEED_LIBRARY_WEIGHT * tod
        } else {
            let recency = (-(e.age_s as f64) / decay).exp().max(1e-6);
            recency * tod
        };
        *weight.entry(e.track_id).or_insert(0.0) += w;
    }

    // Saved albums that carry loaded tracks also seed upstream pulls.
    for &aid in &library_signals.saved_album_ids {
        let Some(al) = albums.get(aid) else {
            continue;
        };
        for &tid in &al.track_ids {
            if tid < tracks.len() {
                *weight.entry(tid).or_insert(0.0) += UPSTREAM_SEED_LIBRARY_WEIGHT * 0.5;
            }
        }
    }

    // Playlist membership gently boosts seed weight.
    for &(tid, count) in &library_signals.playlist_track_counts {
        if count > 0 && tid < tracks.len() {
            *weight.entry(tid).or_insert(0.0) +=
                UPSTREAM_SEED_LIBRARY_WEIGHT * 0.35 * (1.0 + (count as f64).ln());
        }
    }

    // Demote tracks used in recent upstream pulls so pulls rotate across the library.
    for (&tid, w) in weight.iter_mut() {
        if recently_seeded.contains(&tid) {
            *w *= RECENTLY_SEEDED_DAMPING;
        }
    }

    // Partition candidate seeds into genre/parent-genre clusters.
    let mut clusters: std::collections::BTreeMap<String, Vec<(f64, usize)>> =
        std::collections::BTreeMap::new();
    let mut cluster_mass: std::collections::BTreeMap<String, f64> =
        std::collections::BTreeMap::new();

    for (tid, w) in weight {
        let tr = &tracks[tid];
        let ckey = if !tr.parent_genre.is_empty() && tr.parent_genre != crate::engine::NO_GENRE {
            tr.parent_genre.to_ascii_lowercase()
        } else if !tr.genre.is_empty() && tr.genre != crate::engine::NO_GENRE {
            tr.genre.to_ascii_lowercase()
        } else {
            String::from("_other")
        };
        *cluster_mass.entry(ckey.clone()).or_insert(0.0) += w;
        let k = if seed == 0 {
            w
        } else {
            unit(seed, tid as u64).max(f64::MIN_POSITIVE).ln() / w.max(1e-12)
        };
        clusters.entry(ckey).or_default().push((k, tid));
    }

    for list in clusters.values_mut() {
        list.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    }

    // Order clusters by total weight (or seeded weighted order when seed != 0).
    let mut cluster_order: Vec<(f64, String)> = cluster_mass
        .into_iter()
        .enumerate()
        .map(|(idx, (k, mass))| {
            let order_key = if seed == 0 {
                mass
            } else {
                unit(seed ^ 0x517C_C1B7_2722_0A95, idx as u64)
                    .max(f64::MIN_POSITIVE)
                    .ln()
                    / mass.max(1e-12)
            };
            (order_key, k)
        })
        .collect();
    cluster_order.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    // Round-robin across clusters so top seeds represent every taste facet.
    let mut queues: Vec<std::collections::VecDeque<usize>> = cluster_order
        .into_iter()
        .filter_map(|(_, k)| {
            clusters
                .remove(&k)
                .map(|v| v.into_iter().map(|(_, t)| t).collect())
        })
        .collect();
    let mut out = Vec::new();
    loop {
        let mut progressed = false;
        for q in &mut queues {
            if let Some(tid) = q.pop_front() {
                out.push(tid);
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::PlaySource;

    fn ev(track_id: usize, age_s: u64, hour: Option<u8>, source: PlaySource) -> PlayEvent {
        PlayEvent {
            track_id,
            age_s,
            completed: true,
            skipped: false,
            source,
            local_hour: hour,
        }
    }

    #[test]
    fn a_zero_seed_never_moves_a_score() {
        for k in 0..1000 {
            assert_eq!(variety_jitter(0, k), 0.0);
        }
    }

    #[test]
    fn the_jitter_stays_inside_its_bound_and_spreads() {
        let seed = variety_seed(42, 20_000, 9);
        let draws: Vec<f32> = (0..2000).map(|k| variety_jitter(seed, k)).collect();
        assert!(draws.iter().all(|d| d.abs() <= VARIETY_JITTER));
        assert!(draws.iter().any(|d| *d > VARIETY_JITTER * 0.8));
        assert!(draws.iter().any(|d| *d < -VARIETY_JITTER * 0.8));
    }

    #[test]
    fn the_seed_holds_within_a_part_of_the_day_and_moves_between_them() {
        assert_eq!(variety_seed(7, 100, 6), variety_seed(7, 100, 11));
        assert_ne!(variety_seed(7, 100, 11), variety_seed(7, 100, 12));
        assert_ne!(variety_seed(7, 100, 9), variety_seed(7, 101, 9), "a new day, a new seed");
        assert_ne!(variety_seed(7, 100, 9), variety_seed(8, 100, 9), "a new batch, a new seed");
        assert_ne!(variety_seed(0, 0, 0), 0);
    }

    #[test]
    fn day_parts_are_four_blocks_of_six_hours() {
        assert_eq!((0..24).map(day_part).collect::<Vec<_>>(), {
            let mut v = vec![0u8; 6];
            v.extend([1u8; 6]);
            v.extend([2u8; 6]);
            v.extend([3u8; 6]);
            v
        });
    }

    #[test]
    fn upstream_seeds_rotate_with_the_seed_and_skip_skips() {
        let mut history: Vec<PlayEvent> =
            (0..40).map(|t| ev(t, 3_600 * t as u64, Some(9), PlaySource::Search)).collect();
        history.push(PlayEvent { skipped: true, ..ev(99, 10, Some(9), PlaySource::Search) });
        let a = upstream_seed_order(&history, Some(9), variety_seed(1, 1, 9));
        let b = upstream_seed_order(&history, Some(9), variety_seed(2, 1, 9));
        assert_eq!(a.len(), 40, "every played track, once; the skip is left out");
        assert!(!a.contains(&99));
        assert_ne!(a[..10], b[..10], "two pulls ask about different records");
        let fixed = upstream_seed_order(&history, Some(9), 0);
        assert_eq!(fixed[..3], [0, 1, 2], "without a seed: the heaviest (newest) first");
    }

    #[test]
    fn upstream_seeds_lean_on_plays_made_at_this_hour() {
        // twenty morning plays and twenty evening plays, all equally old
        let mut history = Vec::new();
        for t in 0..20 {
            history.push(ev(t, 3_600, Some(8), PlaySource::Search));
            history.push(ev(100 + t, 3_600, Some(20), PlaySource::Search));
        }
        let mut morning_first = 0;
        for salt in 0..200u64 {
            let order = upstream_seed_order(&history, Some(8), variety_seed(salt, 5, 8));
            morning_first += order[..10].iter().filter(|t| **t < 100).count();
        }
        // 2000 picks in all; an even draw would put ~1000 morning plays up front
        assert!(morning_first > 1300, "morning plays lead in the morning: {morning_first}");
    }
}
