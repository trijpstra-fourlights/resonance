//! The scoring engine itself.

use std::collections::HashMap;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::model::Catalogue;
use crate::reasons::Reason;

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
    let mut rows: Vec<&PlayEvent> = history.iter().collect();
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
    let mut rows: Vec<&PlayEvent> = history.iter().collect();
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
        }
    }
}

/// The share of a batch that comes from outside the profile, clamped to the
/// settings' own range. A slider cannot ask for more than the whole batch.
impl Tuning {
    pub fn exploration(&self) -> f32 {
        self.exploration_share.clamp(0.0, MAX_EXPLORATION)
    }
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
}

/// Recency on the original's own clock: `Lw27;->a` uses
/// `exp(−(now − lastLaunch) / launchedAtDecayDayCount days)`, so this uses an
/// e-folding decay of 7 days rather than an invented half-life.
fn recency(age_s: u64) -> f64 {
    let decay = (LAUNCH_DECAY_DAYS * 86_400) as f64;
    (-(age_s as f64) / decay).exp()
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

impl TasteProfile {
    /// Build the profile from the listening history. A row whose track id is not
    /// in the catalogue is skipped rather than indexed — the phone's `getOrNull`
    /// rule, adopted by the core.
    pub fn build(cat: &impl Catalogue, history: &[PlayEvent]) -> TasteProfile {
        let mut p = TasteProfile::default();
        let window = ROLLING_WINDOW_DAYS * 86_400;
        let tracks = cat.tracks();

        // frequency, damped: 1 + ln(1 + plays) — over real plays only
        let mut freq: HashMap<usize, f64> = HashMap::new();
        for e in history.iter().filter(|e| !e.is_library_seed()) {
            *freq.entry(e.track_id).or_insert(0.0) += 1.0;
        }

        for e in history {
            let Some(t) = tracks.get(e.track_id) else {
                continue;
            };
            let w: f64 = if e.is_library_seed() {
                // a record that came with the account's library: no completion
                // and no frequency, just the recency clock and a lighter weight
                recency(e.age_s) * LIBRARY_SEED_WEIGHT as f64
            } else {
                let source_weight = match e.source {
                    PlaySource::Library => 1.0,
                    PlaySource::Search => 0.85,
                    PlaySource::Suggestion => 0.60,
                    PlaySource::LibrarySeed => LIBRARY_SEED_WEIGHT as f64,
                };
                let completed = if e.completed { 1.0 } else { 0.55 };
                let f = 1.0 + freq.get(&e.track_id).copied().unwrap_or(0.0).ln_1p();
                p.plays += 1;
                if e.age_s <= window {
                    p.window_plays += 1;
                }
                recency(e.age_s) * completed * source_weight * f
            };
            let w = w as f32;

            *p.genre.entry(t.genre.clone()).or_insert(0.0) += w;
            *p.parent.entry(t.parent_genre.clone()).or_insert(0.0) += w;
            *p.artist.entry(t.artist_id).or_insert(0.0) += w;
            *p.label.entry(t.label.clone()).or_insert(0.0) += w;
            // era: the decade the record belongs to
            *p.era.entry((t.year / 10) * 10).or_insert(0.0) += w;
        }

        l2_normalise(&mut p.genre);
        l2_normalise(&mut p.parent);
        l2_normalise(&mut p.label);
        l2_normalise_ids(&mut p.artist);
        let mut eras: HashMap<String, f32> =
            p.era.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        l2_normalise(&mut eras);
        p.era = eras.into_iter().map(|(k, v)| (k.parse::<u16>().unwrap_or(0), v)).collect();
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
/// so a rare taste counts far more than a common one.
pub struct Idf {
    genre: HashMap<String, f32>,
    parent: HashMap<String, f32>,
    artist: HashMap<usize, f32>,
    label: HashMap<String, f32>,
}

impl Idf {
    pub fn build(cat: &impl Catalogue) -> Idf {
        let tracks = cat.tracks();
        let n = (tracks.len() as f64).max(1.0);
        let mut genre: HashMap<String, f64> = HashMap::new();
        let mut parent: HashMap<String, f64> = HashMap::new();
        let mut artist: HashMap<usize, f64> = HashMap::new();
        let mut label: HashMap<String, f64> = HashMap::new();
        for t in tracks {
            *genre.entry(t.genre.clone()).or_insert(0.0) += 1.0;
            *parent.entry(t.parent_genre.clone()).or_insert(0.0) += 1.0;
            *artist.entry(t.artist_id).or_insert(0.0) += 1.0;
            *label.entry(t.label.clone()).or_insert(0.0) += 1.0;
        }
        let idf = |df: f64| ((n / (1.0 + df)).ln().max(0.05)) as f32;
        Idf {
            genre: genre.into_iter().map(|(k, v)| (k, idf(v))).collect(),
            parent: parent.into_iter().map(|(k, v)| (k, idf(v))).collect(),
            artist: artist.into_iter().map(|(k, v)| (k, idf(v))).collect(),
            label: label.into_iter().map(|(k, v)| (k, idf(v))).collect(),
        }
    }

    fn artist_of(&self, cat: &impl Catalogue, t: usize) -> f32 {
        *self.artist.get(&cat.tracks()[t].artist_id).unwrap_or(&0.05)
    }
    fn genre_of(&self, cat: &impl Catalogue, t: usize) -> f32 {
        *self.genre.get(&cat.tracks()[t].genre).unwrap_or(&0.05)
    }
    fn parent_of(&self, cat: &impl Catalogue, t: usize) -> f32 {
        *self.parent.get(&cat.tracks()[t].parent_genre).unwrap_or(&0.05)
    }
    fn label_of(&self, cat: &impl Catalogue, t: usize) -> f32 {
        *self.label.get(&cat.tracks()[t].label).unwrap_or(&0.05)
    }
    /// The same rarity weights, looked up by the value itself, so a whole
    /// release can be scored from its own metadata when its tracks are not in
    /// the catalogue (a saved album that was never opened).
    fn artist_key(&self, id: usize) -> f32 {
        *self.artist.get(&id).unwrap_or(&0.05)
    }
    fn genre_key(&self, g: &str) -> f32 {
        *self.genre.get(g).unwrap_or(&0.05)
    }
    fn parent_key(&self, g: &str) -> f32 {
        *self.parent.get(g).unwrap_or(&0.05)
    }
    fn label_key(&self, l: &str) -> f32 {
        *self.label.get(l).unwrap_or(&0.05)
    }
}

#[derive(Default, Clone, Copy)]
pub struct Vec5 {
    genre: f32,
    artist: f32,
    label: f32,
    parent: f32,
    era: f32,
}

impl Vec5 {
    fn cosine(&self, o: &Vec5) -> f32 {
        let dot = self.genre * o.genre
            + self.artist * o.artist
            + self.label * o.label
            + self.parent * o.parent
            + self.era * o.era;
        let na = (self.genre * self.genre
            + self.artist * self.artist
            + self.label * self.label
            + self.parent * self.parent
            + self.era * self.era)
            .sqrt();
        let nb = (o.genre * o.genre
            + o.artist * o.artist
            + o.label * o.label
            + o.parent * o.parent
            + o.era * o.era)
            .sqrt();
        if na == 0.0 || nb == 0.0 {
            0.0
        } else {
            dot / (na * nb)
        }
    }
}

fn track_vec(cat: &impl Catalogue, idf: &Idf, profile: &TasteProfile, t: usize) -> Vec5 {
    let tr = &cat.tracks()[t];
    let g = profile.genre.get(&tr.genre).copied().unwrap_or(0.0) * idf.genre_of(cat, t);
    let a = profile.artist.get(&tr.artist_id).copied().unwrap_or(0.0) * idf.artist_of(cat, t);
    let l = profile.label.get(&tr.label).copied().unwrap_or(0.0) * idf.label_of(cat, t);
    let p = profile.parent.get(&tr.parent_genre).copied().unwrap_or(0.0) * idf.parent_of(cat, t);
    let era_key = (tr.year / 10) * 10;
    let e = profile.era.get(&era_key).copied().unwrap_or(0.0);
    Vec5 { genre: g, artist: a, label: l, parent: p, era: e }
}

pub struct Recommender {
    pub idf: Idf,
    /// The engine's tunable knobs (see `Tuning`).
    pub tuning: Tuning,
    /// The original's live item-rating settings. Passed in (there is no global
    /// in this crate); the desktop app loads them at start-up and the phone
    /// sends its own.
    pub rating: RatingSettings,
}

impl Recommender {
    /// The engine with the default tuning and rating settings — used by the
    /// tests and by any caller that has no settings of its own.
    pub fn new(cat: &impl Catalogue) -> Recommender {
        Recommender {
            idf: Idf::build(cat),
            tuning: Tuning::default(),
            rating: RatingSettings::default(),
        }
    }

    /// The same engine, tuned to a person's own settings.
    pub fn with_tuning(cat: &impl Catalogue, tuning: Tuning) -> Recommender {
        Recommender { idf: Idf::build(cat), tuning, rating: RatingSettings::default() }
    }

    /// The engine with both the tuning and the live item-rating settings.
    pub fn with_settings(
        cat: &impl Catalogue,
        tuning: Tuning,
        rating: RatingSettings,
    ) -> Recommender {
        Recommender { idf: Idf::build(cat), tuning, rating }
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
        let tracks = cat.tracks();
        let mut ids: Vec<usize> = (0..tracks.len())
            .filter(|&t| {
                !(EXCLUDE_QUEUED_TRACKS && skip.contains(&t))
                    && !dismissed.contains(&tracks[t].album_id)
            })
            .collect();
        ids.sort_by(|a, b| tracks[*b].plays.cmp(&tracks[*a].plays));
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

    /// The suggestion engine, with the tracks the caller must not offer back and
    /// the releases the person waved away.
    ///
    /// This is the original's own filter, `Lfr4;->a` (see
    /// [`EXCLUDE_QUEUED_TRACKS`]): a track that is already in the play queue, or
    /// playing, is dropped before anything is scored rather than ranked down, so
    /// the batch is filled with other records instead of with silence. A track
    /// of a dismissed release is dropped for the same reason — the gesture is the
    /// person saying no to that record.
    ///
    /// The exploration share is read from `self.tuning` (clamped to 0..1), so
    /// there is no separate argument for it.
    pub fn suggest_skipping(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        skip: &HashSet<usize>,
        dismissed: &HashSet<usize>,
    ) -> Vec<Suggestion> {
        if profile.is_empty() {
            return self.cold_start(cat, n, skip, dismissed);
        }
        let tracks = cat.tracks();
        if !dismissed.is_empty() && tracks.iter().all(|t| dismissed.contains(&t.album_id)) {
            return Vec::new();
        }
        let weights = taste_weights();
        // `Lw27;->a` reads two *different* counts through two *differently paged*
        // queries: the launch rows (250 at a time) and the play rows (24 at a
        // time). One row of the history below is one launch, and a finished one
        // is also a play. Both pages are the original's own, applied by
        // launch_and_play_counts().
        let seen: HashMap<usize, (u64, u32, u32)> = launch_and_play_counts(history);

        let mut scored: Vec<Suggestion> = Vec::new();
        for t in 0..tracks.len() {
            // The original's own rule, before any scoring: a track it was told
            // the person has listened to (here: one that is already queued or
            // playing) never comes back (`Lfr4;->a`). A dismissed release hides
            // its tracks as well.
            if EXCLUDE_QUEUED_TRACKS && skip.contains(&t) {
                continue;
            }
            if dismissed.contains(&tracks[t].album_id) {
                continue;
            }
            let v = track_vec(cat, &self.idf, profile, t);
            let mut score = weights[0].1 * v.genre
                + weights[1].1 * v.artist
                + weights[2].1 * v.label
                + weights[3].1 * v.parent
                + weights[4].1 * v.era;

            let mut reasons: Vec<Reason> = Vec::new();
            let tr = &tracks[t];
            // A record pulled in from an upstream Qobuz source is not in the
            // account's library at all: it is music the person does not hold,
            // which is the whole point of the list. It gets a flat bonus and
            // the first explanation, so the "why" on the card names the most
            // interesting reason rather than repeating "you listen to rock".
            let upstream = !tr.in_library;
            if upstream {
                reasons.push(Reason::UpstreamTrack);
            }
            if profile.label.contains_key(&tr.label) {
                reasons.push(Reason::LabelReturning { label: tr.label.clone() });
            }
            if profile.artist.contains_key(&tr.artist_id) {
                reasons.push(Reason::ArtistPlayed {
                    artist: cat.artist_name(tr.artist_id).to_string(),
                });
            }
            if profile.era.contains_key(&((tr.year / 10) * 10)) {
                reasons.push(Reason::Era { decade: (tr.year / 10) * 10 });
            }
            if v.genre > 0.0 {
                if let Some(w) = profile.genre.get(&tr.genre) {
                    reasons.push(Reason::GenreAffinity { genre: tr.genre.clone(), affinity: *w });
                }
            }

            // Fatigue uses the original's own item rating: a track launched 5
            // times and played 30 times just now scores 900/900 and takes the
            // full penalty; one played once a week ago scores 148/900.
            let familiarity = match seen.get(&t) {
                Some((age, launches, plays)) => {
                    (item_rating(self.rating, *age, *launches, *plays) / RATING_CEILING)
                        .clamp(0.0, 1.0)
                }
                None => 0.0,
            };
            if familiarity > 0.0 {
                score -= self.tuning.already_played_penalty * familiarity;
            }
            let novelty = (1.0 - v.artist.max(v.genre)).clamp(0.0, 1.0);
            score += self.tuning.novelty_weight * novelty;

            if upstream {
                score += self.tuning.upstream_track_bonus;
            }

            scored.push(Suggestion {
                track_id: t,
                score,
                reasons: if reasons.is_empty() {
                    vec![Reason::OutsideUsual]
                } else {
                    reasons
                },
                // "A deliberate stretch" is a claim about the person's own
                // listening, never about the score: it is made only for music
                // their history has not touched at all (the same rule the
                // stretch pass below applies when it picks the slice).
                exploratory: !seen.contains_key(&t)
                    && artist_outside_the_listening(profile, tr.artist_id),
            });
        }

        scored.sort_by(|a, b| b.score.total_cmp(&a.score));

        // Exploration: a slice of the batch is taken from the *far* end of the
        // ranking instead of the near end, so the list is not the same 40 records.
        let explore_n = ((n as f32) * self.tuning.exploration()).round() as usize;
        let keep_n = n.saturating_sub(explore_n);

        let mut chosen: Vec<Suggestion> = Vec::new();
        let mut chosen_vecs: Vec<Vec5> = Vec::new();

        // greedy maximal-marginal-relevance pass over the head of the ranking
        let head: Vec<Suggestion> = scored.iter().take(600).cloned().collect();
        let mut pool: Vec<Suggestion> = head;
        while chosen.len() < keep_n && !pool.is_empty() {
            let mut best_i = 0usize;
            let mut best = f32::MIN;
            let mut picked = None;
            for (i, s) in pool.iter().enumerate() {
                let same_artist = chosen
                    .iter()
                    .filter(|c| tracks[c.track_id].artist_id == tracks[s.track_id].artist_id)
                    .count();
                if same_artist >= self.tuning.max_per_artist {
                    continue;
                }
                let v = track_vec(cat, &self.idf, profile, s.track_id);
                let redundancy = chosen_vecs
                    .iter()
                    .map(|c| c.cosine(&v))
                    .fold(0.0f32, f32::max);
                let mmr = s.score
                    - self.tuning.diversity_weight * redundancy
                    - ARTIST_REPEAT_PENALTY * same_artist.min(2) as f32;
                if mmr > best {
                    best = mmr;
                    best_i = i;
                    picked = Some(());
                }
            }
            if picked.is_none() {
                break;
            }
            let mut s = pool.remove(best_i);
            let v = track_vec(cat, &self.idf, profile, s.track_id);
            s.score = best;
            chosen.push(s);
            chosen_vecs.push(v);
        }

        // The stretch slice: the share of the batch (up to the whole list at the
        // slider's ceiling) drawn from *outside* the profile.
        //
        // "Outside" is a claim about the person's own listening, not about the
        // score: a stretch is a track they have **never launched**, by an artist
        // their history has **never played**. This is the fix for the report of
        // 2026-11-13 — *"I'm getting suggestions as 'stretch' that are from
        // albums that I played the most of almost all so not sure what is
        // happening there"*. The pass used to rank the whole catalogue by
        // distance from the profile and take the far end; whenever that distance
        // tied, the order fell back to the score order, whose head is the
        // engine's own favourites.
        if explore_n > 0 {
            let mut stretch: Vec<(f32, Suggestion)> = Vec::new();
            for s in scored.iter() {
                if chosen.iter().any(|c| c.track_id == s.track_id) {
                    continue;
                }
                if seen.contains_key(&s.track_id)
                    || !artist_outside_the_listening(profile, tracks[s.track_id].artist_id)
                {
                    continue;
                }
                let v = track_vec(cat, &self.idf, profile, s.track_id);
                let near = v.artist.max(v.genre).max(v.label).max(v.parent);
                let outside = if tracks[s.track_id].in_library { 0.0 } else { 1.0 };
                let key = (1.0 - near) + self.tuning.upstream_track_bonus * outside;
                stretch.push((key, s.clone()));
            }
            stretch.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut stretch_artists: Vec<usize> = Vec::new();
            for (_, mut s) in stretch {
                if chosen.len() >= n {
                    break;
                }
                let artist = tracks[s.track_id].artist_id;
                if stretch_artists.contains(&artist) {
                    continue;
                }
                stretch_artists.push(artist);
                s.exploratory = true;
                s.reasons = vec![if tracks[s.track_id].in_library {
                    Reason::StretchOutside
                } else {
                    Reason::StretchFromQobuzTrack
                }];
                chosen.push(s);
            }
        }

        // Whatever the stretch pool could not fill is filled from the near list,
        // in the near order, and is left unmarked: the batch is never handed over
        // short (the rule `Lfr4;->a` follows for a filtered reply — the ones that
        // may not be offered are replaced rather than dropped), and a record the
        // person plays is never dressed up with the word "stretch".
        if chosen.len() < n {
            let mut per_artist: HashMap<usize, usize> = HashMap::new();
            for c in chosen.iter() {
                *per_artist.entry(tracks[c.track_id].artist_id).or_insert(0) += 1;
            }
            for s in scored.iter() {
                if chosen.len() >= n {
                    break;
                }
                if chosen.iter().any(|c| c.track_id == s.track_id) {
                    continue;
                }
                let artist = tracks[s.track_id].artist_id;
                if per_artist.get(&artist).copied().unwrap_or(0) >= self.tuning.max_per_artist {
                    continue;
                }
                *per_artist.entry(artist).or_insert(0) += 1;
                chosen.push(s.clone());
            }
        }

        chosen.truncate(n);
        chosen
    }

    /// The album suggester: the same profile, the same rarity weighting and the
    /// same exploration/diversity passes as `suggest`, but scored over *whole
    /// releases* instead of single tracks. Every album the catalogue holds is
    /// scored — the account's own saved albums and the releases `album/suggest`
    /// pulled in — and the shelf is ordered so a release the person does not
    /// hold can outrank one they do.
    ///
    /// The exploration share comes from `self.tuning`; `dismissed` is by album
    /// id.
    pub fn suggest_albums(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        dismissed: &HashSet<usize>,
    ) -> Vec<AlbumSuggestion> {
        let albums = cat.albums();
        if albums.is_empty() {
            return Vec::new();
        }
        // What was waved away, counted by the artist and the genre the gesture
        // was aimed at, so the learning reaches releases the sleeve did not name.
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
        // Qobuz calls a one-track release a "release" too, so an album shelf
        // built over every release fills up with singles. This shelf is the
        // *album* shelf: what may be offered is decided by Qobuz's own
        // description of the release — its `release_type` and its
        // `product_type` — and never by counting the tracks this app happens to
        // have loaded (see `model::Album::offers_on_album_shelf`). **EPs** join
        // the shelf only when the person asks for them.
        let include_eps = self.tuning.include_eps_in_albums;
        let releases: Vec<usize> = (0..albums.len())
            .filter(|&a| !dismissed.contains(&a) && albums[a].offers_on_album_shelf(include_eps))
            .collect();
        if releases.is_empty() {
            return Vec::new();
        }
        // Cold start: no history yet, so lead with the releases the catalogue
        // itself carries — its `popularity` column (the original's own album
        // ranking column, classes3.dex @0x7f965e) — and put releases the
        // account does not hold first, because that is what the shelf is for.
        // The release's own size breaks a tie: a bigger record is the better
        // first thing to listen to.
        if profile.is_empty() {
            let mut ids: Vec<usize> = releases;
            ids.sort_by(|a, b| {
                let ua = album_is_upstream(cat, *a);
                let ub = album_is_upstream(cat, *b);
                ub.cmp(&ua)
                    .then_with(|| albums[*b].popularity.total_cmp(&albums[*a].popularity))
                    .then_with(|| albums[*b].size().cmp(&albums[*a].size()))
                    .then_with(|| a.cmp(b))
            });
            ids.truncate(n);
            return ids
                .into_iter()
                .map(|a| AlbumSuggestion {
                    album_id: a,
                    score: 0.0,
                    reasons: vec![Reason::CatalogueRelease],
                    exploratory: false,
                })
                .collect();
        }

        let weights = taste_weights();
        // What the person has listened to, ever, for this shelf: one row per
        // launched track. The stretch pass below reads it so a release they have
        // played is never offered back to them as a stretch.
        let seen = launch_and_play_counts(history);

        let mut scored: Vec<AlbumSuggestion> = Vec::with_capacity(releases.len());
        for &a in &releases {
            let al = &albums[a];
            let v = album_vec(cat, &self.idf, profile, a);
            let mut score = weights[0].1 * v.genre
                + weights[1].1 * v.artist
                + weights[2].1 * v.label
                + weights[3].1 * v.parent
                + weights[4].1 * v.era;

            let upstream = album_is_upstream(cat, a);
            let mut reasons: Vec<Reason> = Vec::new();
            if upstream {
                reasons.push(Reason::UpstreamRelease);
            }
            if profile.label.contains_key(&al.label) {
                reasons.push(Reason::ReleaseLabelReturning { label: al.label.clone() });
            }
            if profile.artist.contains_key(&al.artist_id) {
                reasons.push(Reason::ReleaseArtistPlayed {
                    artist: cat.artist_name(al.artist_id).to_string(),
                });
            }
            if profile.era.contains_key(&((al.year / 10) * 10)) {
                reasons.push(Reason::ReleaseEra { decade: (al.year / 10) * 10 });
            }
            if v.genre > 0.0 {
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

            // The familiarity of a release is the familiarity of its most
            // played-through track, on the original's own item rating.
            let familiarity = album_familiarity(cat, &seen, a, self.rating);
            if familiarity > 0.0 {
                score -= self.tuning.album_already_played_penalty * familiarity;
            }
            let novelty = (1.0 - v.artist.max(v.genre)).clamp(0.0, 1.0);
            score += self.tuning.novelty_weight * novelty;
            if upstream {
                score += self.tuning.album_upstream_bonus;
            }
            // What the person waved away: a sleeve pushed off the wheel is the
            // person saying no. The record itself is never offered again, and
            // its artist and genre drop with it — the gesture teaches the shelf.
            let waved_artist = waved_artists.get(&al.artist_id).copied().unwrap_or(0);
            let waved_genre = waved_genres.get(&al.genre).copied().unwrap_or(0);
            if waved_artist > 0 {
                score -= WAVED_AWAY_ARTIST_PENALTY * waved_artist as f32;
                reasons.push(Reason::LessLikeWavedAway);
            }
            if waved_genre > 0 {
                score -= WAVED_AWAY_GENRE_PENALTY * waved_genre as f32;
            }
            // A release whose tracks are not in the catalogue cannot be played
            // from here, so it is pushed down: the shelf is for listening to.
            if al.track_ids.is_empty() {
                score -= ALBUM_UNPLAYABLE_PENALTY;
            }

            scored.push(AlbumSuggestion {
                album_id: a,
                score,
                reasons: if reasons.is_empty() {
                    vec![Reason::OutsideUsual]
                } else {
                    reasons
                },
                // The same rule as the track shelf: "a deliberate stretch" is
                // said only of a release the person's history has not touched —
                // not of a release Qobuz happened to bring in from one of the
                // albums they play most.
                exploratory: album_familiarity(cat, &seen, a, self.rating) <= 0.0
                    && artist_outside_the_listening(profile, al.artist_id),
            });
        }

        scored.sort_by(|a, b| b.score.total_cmp(&a.score));

        let explore_n = ((n as f32) * self.tuning.exploration()).round() as usize;
        let keep_n = n.saturating_sub(explore_n);

        let mut chosen: Vec<AlbumSuggestion> = Vec::new();
        let mut chosen_vecs: Vec<Vec5> = Vec::new();
        let head: Vec<AlbumSuggestion> = scored.iter().take(400).cloned().collect();
        let mut pool: Vec<AlbumSuggestion> = head;
        while chosen.len() < keep_n && !pool.is_empty() {
            let mut best_i = 0usize;
            let mut best = f32::MIN;
            let mut picked = false;
            for (i, s) in pool.iter().enumerate() {
                let same_artist = chosen
                    .iter()
                    .filter(|c| albums[c.album_id].artist_id == albums[s.album_id].artist_id)
                    .count();
                if same_artist >= self.tuning.max_albums_per_artist {
                    continue;
                }
                let v = album_vec(cat, &self.idf, profile, s.album_id);
                let redundancy = chosen_vecs.iter().map(|c| c.cosine(&v)).fold(0.0f32, f32::max);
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
            let v = album_vec(cat, &self.idf, profile, s.album_id);
            s.score = best;
            chosen.push(s);
            chosen_vecs.push(v);
        }

        // The stretch slice, as on the track side: the share of the batch drawn
        // from *outside* the person's own listening — a release they have never
        // played a track of, by an artist their history has never played.
        if explore_n > 0 {
            let mut stretch: Vec<(f32, AlbumSuggestion)> = Vec::new();
            for s in scored.iter() {
                if chosen.iter().any(|c| c.album_id == s.album_id) {
                    continue;
                }
                if album_familiarity(cat, &seen, s.album_id, self.rating) > 0.0
                    || !artist_outside_the_listening(profile, albums[s.album_id].artist_id)
                {
                    continue;
                }
                let v = album_vec(cat, &self.idf, profile, s.album_id);
                let near = v.artist.max(v.genre).max(v.label).max(v.parent);
                let outside = if album_is_upstream(cat, s.album_id) { 1.0 } else { 0.0 };
                let key = (1.0 - near) + self.tuning.album_upstream_bonus * outside;
                stretch.push((key, s.clone()));
            }
            stretch.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut stretch_artists: Vec<usize> = Vec::new();
            for (_, mut s) in stretch {
                if chosen.len() >= n {
                    break;
                }
                let artist = albums[s.album_id].artist_id;
                if stretch_artists.contains(&artist) {
                    continue;
                }
                stretch_artists.push(artist);
                s.exploratory = true;
                s.reasons = vec![if album_is_upstream(cat, s.album_id) {
                    Reason::StretchFromQobuzRelease
                } else {
                    Reason::StretchOutside
                }];
                chosen.push(s);
            }
        }

        // The rest of the shelf comes from the near list and is left unmarked,
        // exactly as on the track side.
        if chosen.len() < n {
            let mut per_artist: HashMap<usize, usize> = HashMap::new();
            for c in chosen.iter() {
                *per_artist.entry(albums[c.album_id].artist_id).or_insert(0) += 1;
            }
            for s in scored.iter() {
                if chosen.len() >= n {
                    break;
                }
                if chosen.iter().any(|c| c.album_id == s.album_id) {
                    continue;
                }
                let artist = albums[s.album_id].artist_id;
                if per_artist.get(&artist).copied().unwrap_or(0)
                    >= self.tuning.max_albums_per_artist
                {
                    continue;
                }
                *per_artist.entry(artist).or_insert(0) += 1;
                chosen.push(s.clone());
            }
        }

        chosen.truncate(n);
        chosen
    }

    /// The *track* shelf as the phone shows it: each pick of a batch, with a
    /// new-discovery pick (a record the account does not hold) offered as the
    /// whole release it came from when `tuning.album_level_new_discoveries` is
    /// on — so one suggestion is something to listen to for an hour rather than
    /// one song. A track the account **does** hold stays a track.
    ///
    /// Two picks from the same release collapse into one entry (the first, i.e.
    /// the higher-ranked of the two), so the shelf never offers the same record
    /// twice. This is the Kotlin build's rule, carried into the shared core.
    pub fn shelf_entries(
        &self,
        cat: &impl Catalogue,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        skip: &HashSet<usize>,
        dismissed: &HashSet<usize>,
    ) -> Vec<ShelfEntry> {
        let picks = self.suggest_skipping(cat, profile, history, n, skip, dismissed);
        let tracks = cat.tracks();
        let albums = cat.albums();
        if !self.tuning.album_level_new_discoveries {
            return picks
                .into_iter()
                .filter(|s| s.track_id < tracks.len())
                .map(|s| ShelfEntry::Track { track_id: s.track_id, suggestion: s })
                .collect();
        }
        let mut out = Vec::with_capacity(picks.len());
        let mut seen_releases: HashSet<usize> = HashSet::new();
        for s in picks {
            let Some(song) = tracks.get(s.track_id) else {
                continue;
            };
            if song.in_library || !track_offered_as_release(cat, &self.tuning, s.track_id) {
                out.push(ShelfEntry::Track { track_id: s.track_id, suggestion: s });
                continue;
            }
            let album_id = song.album_id;
            let Some(group) = albums.get(album_id) else {
                out.push(ShelfEntry::Track { track_id: s.track_id, suggestion: s });
                continue;
            };
            if !seen_releases.insert(group.id) {
                continue;
            }
            out.push(ShelfEntry::Release {
                album_id,
                track_ids: group.track_ids.clone(),
                first_track_id: s.track_id,
                reason: Reason::WholeReleaseOfTrack,
                exploratory: true,
            });
        }
        out
    }
}

/// The five taste dimensions of a whole release. When the release's tracks are
/// in the catalogue its fit is the **strongest** of them per dimension — a
/// record is worth offering when its best-fitting track fits, not when its
/// average filler does (`ALBUM_FIT_AGGREGATE`). With no tracks expanded the
/// album's own genre, artist, label and year are used instead, so a saved album
/// that was never opened still scores.
fn album_vec(cat: &impl Catalogue, idf: &Idf, profile: &TasteProfile, album_id: usize) -> Vec5 {
    let al = &cat.albums()[album_id];
    let meta = Vec5 {
        genre: profile.genre.get(&al.genre).copied().unwrap_or(0.0) * idf.genre_key(&al.genre),
        artist: profile.artist.get(&al.artist_id).copied().unwrap_or(0.0) * idf.artist_key(al.artist_id),
        label: profile.label.get(&al.label).copied().unwrap_or(0.0) * idf.label_key(&al.label),
        parent: profile.parent.get(&al.parent_genre).copied().unwrap_or(0.0)
            * idf.parent_key(&al.parent_genre),
        era: profile.era.get(&((al.year / 10) * 10)).copied().unwrap_or(0.0),
    };
    if al.track_ids.is_empty() {
        return meta;
    }
    let tracks = cat.tracks();
    let mut best = Vec5::default();
    for &t in &al.track_ids {
        if t >= tracks.len() {
            continue;
        }
        let v = track_vec(cat, idf, profile, t);
        best.genre = best.genre.max(v.genre);
        best.artist = best.artist.max(v.artist);
        best.label = best.label.max(v.label);
        best.parent = best.parent.max(v.parent);
        best.era = best.era.max(v.era);
    }
    Vec5 {
        genre: best.genre.max(meta.genre),
        artist: best.artist.max(meta.artist),
        label: best.label.max(meta.label),
        parent: best.parent.max(meta.parent),
        era: best.era.max(meta.era),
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

/// Has the person's own listening ever touched this artist? The one rule the
/// word **stretch** rests on: neither shelf calls a record a stretch, and neither
/// stretch slice offers one, by an artist their history has already played.
///
/// This is the fix for the report of 2026-11-13 — *"I'm getting suggestions as
/// 'stretch' that are from albums that I played the most of almost all"*. The
/// distance from the profile used to be measured with the search index's
/// **rarity** weight (`Idf`'s `ln(n / (1 + df))`), and rarity is counted over
/// the catalogue: an artist whose records all sit in it has the largest `df` and
/// therefore the smallest possible weight (`max(0.05)`), so the records of the
/// artist somebody plays most scored as the *most unusual* music in the
/// catalogue. Familiarity is the person's own, so it is asked of the person's own
/// history and never of a rarity count.
pub fn artist_outside_the_listening(profile: &TasteProfile, artist_id: usize) -> bool {
    !profile.artist.contains_key(&artist_id)
}

/// A release is "upstream" (not in the account's library at all) when it has
/// tracks and none of them came from the library. A release with no expanded
/// tracks is treated as the account's own — a saved album the app has not
/// opened — so it does not get the new-to-you bonus by accident.
fn album_is_upstream(cat: &impl Catalogue, album_id: usize) -> bool {
    let tracks = cat.tracks();
    let al = &cat.albums()[album_id];
    !al.track_ids.is_empty()
        && al.track_ids.iter().all(|&t| tracks.get(t).map(|tr| !tr.in_library).unwrap_or(true))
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
