//! The suggestion engine.
//!
//! The original posts `DynamicSuggestionsRequest(limit, listenedTracksIds,
//! tracksToAnalyse)` to `dynamic/suggest` and shows whatever comes back — the
//! formula lives on the server, and the "related" data it does keep locally is a
//! `similar_album` join table, i.e. the "top 50 similar artists" the person is
//! unhappy with. This module is the rebuild's own answer: a taste profile built
//! from the listening history, scored with inverse document frequency, an
//! exploration term and a diversity pass.

use crate::catalog::Catalog;
use std::collections::HashMap;
use std::collections::HashSet;

/// One row of the listening history — the rebuild's `played_track` table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaySource {
    Library,
    Suggestion,
    Search,
    /// Not a play: a record that came in with the account's Qobuz library, used
    /// to seed the taste profile before the person has played anything here.
    LibrarySeed,
}

#[derive(Clone, Debug)]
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
/// names the seven fields they fill. §62 put them to work: this rebuild reads
/// the same file — under `paths::config_dir()`, where a desktop program may
/// write it — with the same keys and the same defaults, so these seven values
/// are live settings here exactly as they are on the phone.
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Where these preferences live on this computer: `paths::config_dir()`,
    /// the same folder as the saved sign-in and the engine settings, under the
    /// original's own file name.
    pub fn path() -> std::path::PathBuf {
        crate::paths::config_dir().join(RATING_PREFS_FILE)
    }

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

    /// Read the preferences from one path, or the original's defaults when it
    /// is absent or unreadable.
    pub fn load_from(path: &std::path::Path) -> RatingSettings {
        match std::fs::read_to_string(path) {
            Ok(text) => RatingSettings::parse(&text),
            Err(_) => RatingSettings::default(),
        }
    }

    /// Read this computer's preferences file.
    pub fn load() -> RatingSettings {
        RatingSettings::load_from(&RatingSettings::path())
    }
}

/// The rating settings in force for this run. The original's defaults until
/// `set_rating_settings` puts a loaded set in their place — which the program
/// does once, at start-up, and the tests never do, so a test sees the defaults
/// whatever the person's own preferences file happens to say.
static IN_USE: std::sync::OnceLock<RatingSettings> = std::sync::OnceLock::new();

pub fn rating_settings() -> RatingSettings {
    IN_USE.get().copied().unwrap_or(DEFAULT_RATING_SETTINGS)
}

/// Put a loaded set in force (the first call wins; a later one is ignored).
pub fn set_rating_settings(s: RatingSettings) {
    let _ = IN_USE.set(s);
}

/// The text `--rating-settings` prints: the seven values in force under the
/// names the original's own `toString()` gives them, and where they came from.
pub fn rating_settings_report() -> String {
    let s = rating_settings();
    let path = RatingSettings::path();
    let mut out = String::new();
    out.push_str("Resonance — the original's item-rating settings\n");
    out.push_str(&format!("  file      {}\n", path.display()));
    out.push_str(&format!(
        "  source    {}\n",
        if path.exists() {
            "read from that file"
        } else {
            "absent — the original's own defaults are in use"
        }
    ));
    out.push_str(&format!("  rollingDayCount           {}\n", s.rolling_day_count));
    out.push_str(&format!(
        "  launchedAtDecayDayCount   {}\n",
        s.launched_at_decay_day_count
    ));
    out.push_str(&format!("  maxLaunches               {}\n", s.max_launches));
    out.push_str(&format!("  maxPlays                  {}\n", s.max_plays));
    out.push_str(&format!("  lastLaunchWeight          {}\n", s.last_launch_weight));
    out.push_str(&format!("  launchCountWeight         {}\n", s.launch_count_weight));
    out.push_str(&format!("  playCountWeight           {}\n", s.play_count_weight));
    out.push_str(&format!("  rating ceiling            {}\n", RATING_CEILING));
    out.push_str(&format!(
        "\n  {} of the seven are read from {RATING_PREFS_FILE} under the original's own\n  \
         six keys; rollingDayCount is hard-coded by the original (Lsu0;->U, classes.dex\n  \
         offset 0038) and is not read from the file.\n",
        RATING_PREF_KEYS.len()
    ));
    out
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
/// The seven numbers it runs on are `rating_settings()` — the original's own
/// defaults unless an `ITEM_RATING_SETTINGS_PREFS` file put others in force
/// (§62), which is exactly the seven `Lw27;->a` reads off the
/// `ItemRatingSettings` it is handed.
pub fn item_rating_terms(age_s: u64, launches: u32, plays: u32) -> (u32, u32, u32) {
    item_rating_terms_with(rating_settings(), age_s, launches, plays)
}

/// The same three terms, over a settings set handed in rather than the one in
/// force — so the arithmetic on a retuned `ITEM_RATING_SETTINGS_PREFS` can be
/// pinned directly (`a_retuned_preferences_file_changes_the_rating`).
pub fn item_rating_terms_with(s: RatingSettings, age_s: u64, launches: u32, plays: u32) -> (u32, u32, u32) {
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

pub fn item_rating(age_s: u64, launches: u32, plays: u32) -> f32 {
    let (rec_term, launch_term, play_term) = item_rating_terms(age_s, launches, plays);
    (rec_term + launch_term + play_term) as f32
}

/// The original keeps the rating and its working together: `Lw27;->a` builds a
/// `Lu27;(int, java.lang.String)` at classes3.dex code-unit offset 015e whose
/// int is the rating and whose string is the three weighted terms joined with
/// `" + "` (the three appends at code-unit offsets 0149–0157). This is that
/// string — `"<recency> + <launches> + <plays>"` — so a screen can show how a
/// figure was arrived at, exactly as the original carries it.
pub fn item_rating_breakdown(age_s: u64, launches: u32, plays: u32) -> String {
    let (rec_term, launch_term, play_term) = item_rating_terms(age_s, launches, plays);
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
    cat: &Catalog,
    history: &[PlayEvent],
    excluded: &[usize],
    target: usize,
    seed: u64,
) -> Vec<usize> {
    if target == 0 {
        return Vec::new();
    }
    // newest first; a library seed is not a played_track row, so it is not here
    let mut rows: Vec<usize> = history
        .iter()
        .filter(|e| !e.is_library_seed())
        .map(|e| (e.track_id, e.age_s))
        .collect::<Vec<(usize, u64)>>()
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    rows.truncate(PLAYED_TRACK_QUERY_CAP);
    rows.retain(|t| !excluded.contains(t));

    // group by artist, first-seen order
    let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut index: HashMap<usize, usize> = HashMap::new();
    for t in &rows {
        let artist = cat.tracks[*t].artist_id;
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
/// between runs would not be reproducible.
pub fn radio_seed_plan(album_ids: &[String], artist_ids: &[String]) -> (Vec<String>, Vec<String>) {
    let take = |ids: &[String]| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for id in ids {
            if id.is_empty() || out.contains(id) {
                continue;
            }
            out.push(id.clone());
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
fn rating_history(history: &[PlayEvent]) -> Vec<&PlayEvent> {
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
#[derive(Clone, Debug, PartialEq, Eq)]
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
pub fn top_rated_items(history: &[PlayEvent], n: usize) -> Vec<RatedItem> {
    let counts = launch_and_play_counts(history);
    // First-seen order over the rated page, so equal ratings keep a stable,
    // reproducible order (a HashMap's iteration order would not).
    let mut order: Vec<usize> = Vec::new();
    for e in rating_history(history).iter().filter(|e| !e.is_library_seed()) {
        if !order.contains(&e.track_id) {
            order.push(e.track_id);
        }
    }
    let mut items: Vec<RatedItem> = order
        .into_iter()
        .filter_map(|t| {
            counts.get(&t).map(|(age, launches, plays)| RatedItem {
                track_id: t,
                rating: item_rating(*age, *launches, *plays) as u32,
                breakdown: item_rating_breakdown(*age, *launches, *plays),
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
// releases* (`qobuz::Api::album_suggest` -> `RemoteAlbum`). The track suggester
// already pulls those releases in and then flattens them to their tracks; this
// shelf keeps them as releases and re-ranks them by the same taste profile. So
// the album suggester is the original's own album source, ordered by this
// rebuild's engine, which is exactly the "rather than a top-50 of similar
// artists" the person asked for.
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
/// cosine measure the track pass uses. Designed for this rebuild.
pub const ALBUM_DIVERSITY_WEIGHT: f32 = 0.60;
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
/// `settings` module). Each field's default is exactly the constant the engine
/// used before this existed, so a fresh `Tuning::default()` changes nothing
/// about the suggestions; a person moves the ones they care about.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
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
    /// either way (see `catalog::Album::offers_on_album_shelf`).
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

#[derive(Default, Clone)]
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
fn recency(age_s: u64) -> f32 {
    let decay = (LAUNCH_DECAY_DAYS * 86_400) as f32;
    (-(age_s as f32) / decay).exp()
}

fn l2_normalise(m: &mut HashMap<String, f32>) {
    let norm = m.values().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 0.0 {
        for v in m.values_mut() {
            *v /= norm;
        }
    }
}

fn l2_normalise_ids(m: &mut HashMap<usize, f32>) {
    let norm = m.values().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 0.0 {
        for v in m.values_mut() {
            *v /= norm;
        }
    }
}

impl TasteProfile {
    pub fn build(cat: &Catalog, history: &[PlayEvent]) -> TasteProfile {
        let mut p = TasteProfile::default();
        let window = ROLLING_WINDOW_DAYS * 86_400;

        // frequency, damped: 1 + ln(1 + plays) — over real plays only
        let mut freq: HashMap<usize, f32> = HashMap::new();
        for e in history.iter().filter(|e| !e.is_library_seed()) {
            *freq.entry(e.track_id).or_insert(0.0) += 1.0;
        }

        for e in history {
            let t = &cat.tracks[e.track_id];
            let w = if e.is_library_seed() {
                // a record that came with the account's library: no completion
                // and no frequency, just the recency clock and a lighter weight
                recency(e.age_s) * LIBRARY_SEED_WEIGHT
            } else {
                let source_weight = match e.source {
                    PlaySource::Library => 1.0,
                    PlaySource::Search => 0.85,
                    PlaySource::Suggestion => 0.60,
                    PlaySource::LibrarySeed => LIBRARY_SEED_WEIGHT,
                };
                let completed = if e.completed { 1.0 } else { 0.55 };
                let f = 1.0 + freq.get(&e.track_id).copied().unwrap_or(0.0).ln_1p();
                p.plays += 1;
                if e.age_s <= window {
                    p.window_plays += 1;
                }
                recency(e.age_s) * completed * source_weight * f
            };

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
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(n);
        v
    }
    pub fn top_artists(&self, cat: &Catalog, n: usize) -> Vec<(String, f32)> {
        let mut v: Vec<(usize, f32)> = self.artist.iter().map(|(k, v)| (*k, *v)).collect();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(n);
        v.into_iter().map(|(id, w)| (cat.artist_name(id).to_string(), w)).collect()
    }
    pub fn top_labels(&self, n: usize) -> Vec<(String, f32)> {
        let mut v: Vec<(String, f32)> = self.label.iter().map(|(k, v)| (k.clone(), *v)).collect();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(n);
        v
    }
    pub fn top_era(&self) -> Option<(u16, f32)> {
        self.era
            .iter()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(k, v)| (*k, *v))
    }
}

#[derive(Clone, Debug)]
pub struct Suggestion {
    pub track_id: usize,
    pub score: f32,
    pub reasons: Vec<String>,
    pub exploratory: bool,
}

/// One suggested *release*: a whole album rather than a single track. Built by
/// `Recommender::suggest_albums` from the same taste profile and the same
/// `album/suggest` releases the track pass flattens.
#[derive(Clone, Debug)]
pub struct AlbumSuggestion {
    pub album_id: usize,
    pub score: f32,
    pub reasons: Vec<String>,
    pub exploratory: bool,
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
    pub fn build(cat: &Catalog) -> Idf {
        let n = cat.tracks.len() as f32;
        let mut genre: HashMap<String, f32> = HashMap::new();
        let mut parent: HashMap<String, f32> = HashMap::new();
        let mut artist: HashMap<usize, f32> = HashMap::new();
        let mut label: HashMap<String, f32> = HashMap::new();
        for t in &cat.tracks {
            *genre.entry(t.genre.clone()).or_insert(0.0) += 1.0;
            *parent.entry(t.parent_genre.clone()).or_insert(0.0) += 1.0;
            *artist.entry(t.artist_id).or_insert(0.0) += 1.0;
            *label.entry(t.label.clone()).or_insert(0.0) += 1.0;
        }
        let idf = |df: f32| (n / (1.0 + df)).ln().max(0.05);
        Idf {
            genre: genre.into_iter().map(|(k, v)| (k, idf(v))).collect(),
            parent: parent.into_iter().map(|(k, v)| (k, idf(v))).collect(),
            artist: artist.into_iter().map(|(k, v)| (k, idf(v))).collect(),
            label: label.into_iter().map(|(k, v)| (k, idf(v))).collect(),
        }
    }

    fn artist_of(&self, cat: &Catalog, t: usize) -> f32 {
        *self.artist.get(&cat.tracks[t].artist_id).unwrap_or(&0.05)
    }
    fn genre_of(&self, cat: &Catalog, t: usize) -> f32 {
        *self.genre.get(&cat.tracks[t].genre).unwrap_or(&0.05)
    }
    fn parent_of(&self, cat: &Catalog, t: usize) -> f32 {
        *self.parent.get(&cat.tracks[t].parent_genre).unwrap_or(&0.05)
    }
    fn label_of(&self, cat: &Catalog, t: usize) -> f32 {
        *self.label.get(&cat.tracks[t].label).unwrap_or(&0.05)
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

fn track_vec(cat: &Catalog, idf: &Idf, profile: &TasteProfile, t: usize) -> Vec5 {
    let tr = &cat.tracks[t];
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
    /// The engine's tunable knobs (see `Tuning`). `Recommender::new` uses the
    /// defaults — unchanged from before the knobs existed — and the window
    /// builds its engine with the person's own settings via `with_tuning`.
    pub tuning: Tuning,
}

impl Recommender {
    /// The engine with the default tuning — used by the tests and by any caller
    /// that has no settings of its own. The window builds its engine through
    /// `with_tuning`, so this is the "no preferences saved" path.
    #[allow(dead_code)]
    pub fn new(cat: &Catalog) -> Recommender {
        Recommender { idf: Idf::build(cat), tuning: Tuning::default() }
    }

    /// The same engine, tuned to a person's own settings.
    pub fn with_tuning(cat: &Catalog, tuning: Tuning) -> Recommender {
        Recommender { idf: Idf::build(cat), tuning }
    }

    /// Cold start: no history yet, so lead with what the catalogue itself likes.
    pub fn cold_start(&self, cat: &Catalog, n: usize) -> Vec<Suggestion> {
        let mut ids: Vec<usize> = (0..cat.tracks.len()).collect();
        ids.sort_by(|a, b| cat.tracks[*b].plays.cmp(&cat.tracks[*a].plays));
        ids.truncate(n);
        ids.into_iter()
            .map(|t| Suggestion {
                track_id: t,
                score: 0.0,
                reasons: vec!["popular in the catalogue — play something and this list re-ranks".into()],
                exploratory: false,
            })
            .collect()
    }

    /// The suggestion engine, with the tracks the caller must not offer back.
    ///
    /// This is the original's own filter, `Lfr4;->a` (see
    /// [`EXCLUDE_QUEUED_TRACKS`]): a track that is already in the play queue, or
    /// playing, is dropped before anything is scored rather than ranked down, so
    /// the batch is filled with other records instead of with silence.
    pub fn suggest_skipping(
        &self,
        cat: &Catalog,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        exploration: f32,
        skip: &std::collections::HashSet<usize>,
    ) -> Vec<Suggestion> {
        if profile.is_empty() {
            return self.cold_start(cat, n);
        }
        let weights = taste_weights();
        // `Lw27;->a` reads two *different* counts through two *differently paged*
        // queries: the launch rows (`Lno2;-><init>(0xfa, gm7)`, 250 at a time,
        // classes3.dex @0054; the count is `Lq6f;->b:I` @00a5) and the play rows
        // (`Lq9a;-><init>(0x18)`, 24 at a time, @006e; the count is the matched
        // `Lr6f;->b:I` @00dd–00e8, defaulted by `Lewg;->S`). One row of the
        // history below is one launch, and a finished one is also a play. Both
        // pages are the original's own, applied by launch_and_play_counts().
        let seen: HashMap<usize, (u64, u32, u32)> = launch_and_play_counts(history);

        let mut scored: Vec<Suggestion> = Vec::new();
        for t in 0..cat.tracks.len() {
            // The original's own rule, before any scoring: a track it was told
            // the person has listened to (here: one that is already queued or
            // playing) never comes back (`Lfr4;->a`).
            if EXCLUDE_QUEUED_TRACKS && skip.contains(&t) {
                continue;
            }
            let v = track_vec(cat, &self.idf, profile, t);
            let mut score = weights[0].1 * v.genre
                + weights[1].1 * v.artist
                + weights[2].1 * v.label
                + weights[3].1 * v.parent
                + weights[4].1 * v.era;

            let mut reasons: Vec<String> = Vec::new();
            let tr = &cat.tracks[t];
            // A record pulled in from an upstream Qobuz source is not in the
            // account's library at all: it is music the person does not hold,
            // which is the whole point of the list. It gets a flat bonus and
            // the first explanation, so the "why" on the card names the most
            // interesting reason rather than repeating "you listen to rock".
            let upstream = !cat.tracks[t].in_library;
            if upstream {
                reasons.push("new to you — from Qobuz, not in your library".into());
            }
            if let Some(w) = profile.label.get(&tr.label) {
                reasons.push(format!("label {} you keep returning to", tr.label));
                let _ = w;
            }
            if let Some(w) = profile.artist.get(&tr.artist_id) {
                reasons.push(format!("artist you play ({})", cat.artist_name(tr.artist_id)));
                let _ = w;
            }
            if let Some(w) = profile.era.get(&((tr.year / 10) * 10)) {
                reasons.push(format!("{} record", (tr.year / 10) * 10));
                let _ = w;
            }
            if v.genre > 0.0 {
                if let Some(w) = profile.genre.get(&tr.genre) {
                    reasons.push(format!("you listen to {} (affinity {:.2})", tr.genre, w));
                }
            }

            // Fatigue uses the original's own item rating: a track launched 5
            // times and played 30 times just now scores 900/900 and takes the
            // full penalty; one played once a week ago scores 148/900.
            let familiarity = match seen.get(&t) {
                Some((age, launches, plays)) => {
                    (item_rating(*age, *launches, *plays) / RATING_CEILING).clamp(0.0, 1.0)
                }
                None => 0.0,
            };
            if familiarity > 0.0 {
                score -= self.tuning.already_played_penalty * familiarity;
            }
            let novelty = (1.0 - v.artist.max(v.genre)).clamp(0.0, 1.0);
            score += self.tuning.novelty_weight * novelty;

            // A record pulled in from an upstream Qobuz source is not in the
            // account's library at all: it is music the person does not hold,
            // which is the whole point of the list. It gets a flat bonus, so it
            // can outrank an equally-affine record they already own.
            if upstream {
                score += self.tuning.upstream_track_bonus;
            }

            scored.push(Suggestion {
                track_id: t,
                score,
                reasons: if reasons.is_empty() {
                    vec!["outside your usual listening".into()]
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

        scored.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));

        // Exploration: a slice of the batch is taken from the *far* end of the
        // ranking instead of the near end, so the list is not the same 40 records.
        let explore_n = ((n as f32) * exploration).round() as usize;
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
                    .filter(|c| {
                        cat.tracks[c.track_id].artist_id == cat.tracks[s.track_id].artist_id
                    })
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
        // distance from the profile (`1 - near`, where `near` is the
        // **rarity-weighted** affinity: it says how unusual a taste is, not how
        // familiar the record is to the person) and take the far end of that
        // ranking. Whenever that distance tied — which is most of the time, a
        // coarse dimension like the genre carries it — the order fell back to
        // the score order, whose head is the engine's own favourites: on a
        // library made of what somebody plays, the records that came out first
        // were the albums they play most, handed back with the words "outside
        // your usual listening" printed on them.
        if explore_n > 0 {
            let mut stretch: Vec<(f32, Suggestion)> = Vec::new();
            for s in scored.iter() {
                if chosen.iter().any(|c| c.track_id == s.track_id) {
                    continue;
                }
                if seen.contains_key(&s.track_id)
                    || !artist_outside_the_listening(profile, cat.tracks[s.track_id].artist_id)
                {
                    continue;
                }
                let v = track_vec(cat, &self.idf, profile, s.track_id);
                let near = v.artist.max(v.genre).max(v.label).max(v.parent);
                let outside = if cat.tracks[s.track_id].in_library { 0.0 } else { 1.0 };
                let key = (1.0 - near) + self.tuning.upstream_track_bonus * outside;
                stretch.push((key, s.clone()));
            }
            stretch.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            let mut stretch_artists: Vec<usize> = Vec::new();
            for (_, mut s) in stretch {
                if chosen.len() >= n {
                    break;
                }
                let artist = cat.tracks[s.track_id].artist_id;
                if stretch_artists.contains(&artist) {
                    continue;
                }
                stretch_artists.push(artist);
                s.exploratory = true;
                s.reasons = vec![if cat.tracks[s.track_id].in_library {
                    "outside your usual listening — a deliberate stretch".to_string()
                } else {
                    "new to you — picked from a Qobuz record like the ones you play".to_string()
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
                *per_artist.entry(cat.tracks[c.track_id].artist_id).or_insert(0) += 1;
            }
            for s in scored.iter() {
                if chosen.len() >= n {
                    break;
                }
                if chosen.iter().any(|c| c.track_id == s.track_id) {
                    continue;
                }
                let artist = cat.tracks[s.track_id].artist_id;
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
    pub fn suggest_albums(
        &self,
        cat: &Catalog,
        profile: &TasteProfile,
        history: &[PlayEvent],
        n: usize,
        exploration: f32,
        // Release ids whose sleeve has been waved off the wheel. The record
        // itself never comes back, and its artist and genre are nudged down —
        // the wheel learns from the gesture rather than only hiding one card.
        dismissed: &HashSet<usize>,
    ) -> Vec<AlbumSuggestion> {
        if cat.albums.is_empty() {
            return Vec::new();
        }
        // What was waved away, counted by the artist and the genre the gesture
        // was aimed at, so the learning reaches releases the sleeve did not name.
        let mut waved_artists: HashMap<usize, i32> = HashMap::new();
        let mut waved_genres: HashMap<String, i32> = HashMap::new();
        if !dismissed.is_empty() {
            for (a, al) in cat.albums.iter().enumerate() {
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
        // have loaded (see `catalog::Album::offers_on_album_shelf`). A genuinely
        // one-track album stays, because Qobuz says it is an album; a release
        // Qobuz has not described at all is held back rather than guessed at,
        // which is what used to put cards reading "1 track" here. **EPs** join
        // the shelf only when the person asks for them (`Tuning::
        // include_eps_in_albums`); singles never do.
        let include_eps = self.tuning.include_eps_in_albums;
        let releases: Vec<usize> = (0..cat.albums.len())
            .filter(|&a| !dismissed.contains(&a) && cat.albums[a].offers_on_album_shelf(include_eps))
            .collect();
        if releases.is_empty() {
            return Vec::new();
        }
        // Cold start: no history yet, so lead with the releases the catalogue
        // itself carries — its `popularity` column (the original's own album
        // ranking column, classes3.dex @0x7f965e) — and put releases the
        // account does not hold first, because that is what the shelf is for.
        if profile.is_empty() {
            let mut ids: Vec<usize> = releases;
            ids.sort_by(|a, b| {
                let ka = cat.albums[*a].popularity + if album_is_upstream(cat, *a) { 1.0e6 } else { 0.0 };
                let kb = cat.albums[*b].popularity + if album_is_upstream(cat, *b) { 1.0e6 } else { 0.0 };
                kb.partial_cmp(&ka).unwrap_or(std::cmp::Ordering::Equal)
            });
            ids.truncate(n);
            return ids
                .into_iter()
                .map(|a| AlbumSuggestion {
                    album_id: a,
                    score: 0.0,
                    reasons: vec!["a release in the catalogue — play something and this re-ranks".into()],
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
            let al = &cat.albums[a];
            let v = album_vec(cat, &self.idf, profile, a);
            let mut score = weights[0].1 * v.genre
                + weights[1].1 * v.artist
                + weights[2].1 * v.label
                + weights[3].1 * v.parent
                + weights[4].1 * v.era;

            let upstream = album_is_upstream(cat, a);
            let mut reasons: Vec<String> = Vec::new();
            if upstream {
                reasons.push("new to you — a whole release from Qobuz, not in your library".into());
            }
            if profile.label.contains_key(&al.label) {
                reasons.push(format!("label {} you keep returning to", al.label));
            }
            if profile.artist.contains_key(&al.artist_id) {
                reasons.push(format!("an artist you play ({})", cat.artist_name(al.artist_id)));
            }
            if profile.era.contains_key(&((al.year / 10) * 10)) {
                reasons.push(format!("a {} release", (al.year / 10) * 10));
            }
            if v.genre > 0.0 {
                if let Some(w) = profile.genre.get(&al.genre) {
                    reasons.push(format!("you listen to {} (affinity {:.2})", al.genre, w));
                }
            }
            if al.size() > 1 {
                reasons.push(format!("{} tracks to explore", al.size()));
            }

            // The familiarity of a release is the familiarity of its most
            // played-through track, on the original's own item rating.
            let familiarity = album_familiarity(cat, &seen, a);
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
                reasons.push("less like the release you waved away".to_string());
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
                    vec!["outside your usual listening".into()]
                } else {
                    reasons
                },
                // The same rule as the track shelf: "a deliberate stretch" is
                // said only of a release the person's history has not touched —
                // not of a release Qobuz happened to bring in from one of the
                // albums they play most.
                exploratory: album_familiarity(cat, &seen, a) <= 0.0
                    && artist_outside_the_listening(profile, al.artist_id),
            });
        }

        scored.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));

        let explore_n = ((n as f32) * exploration).round() as usize;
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
                    .filter(|c| cat.albums[c.album_id].artist_id == cat.albums[s.album_id].artist_id)
                    .count();
                if same_artist >= self.tuning.max_albums_per_artist {
                    continue;
                }
                let v = album_vec(cat, &self.idf, profile, s.album_id);
                let redundancy = chosen_vecs.iter().map(|c| c.cosine(&v)).fold(0.0f32, f32::max);
                let mmr = s.score
                    - ALBUM_DIVERSITY_WEIGHT * redundancy
                    - ARTIST_REPEAT_PENALTY * same_artist as f32;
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
        // played a track of, by an artist their history has never played (see
        // the track pass for why this is a filter and not a ranking; the report
        // of 2026-11-13 was about exactly this on both shelves).
        if explore_n > 0 {
            let mut stretch: Vec<(f32, AlbumSuggestion)> = Vec::new();
            for s in scored.iter() {
                if chosen.iter().any(|c| c.album_id == s.album_id) {
                    continue;
                }
                if album_familiarity(cat, &seen, s.album_id) > 0.0
                    || !artist_outside_the_listening(profile, cat.albums[s.album_id].artist_id)
                {
                    continue;
                }
                let v = album_vec(cat, &self.idf, profile, s.album_id);
                let near = v.artist.max(v.genre).max(v.label).max(v.parent);
                let outside = if album_is_upstream(cat, s.album_id) { 1.0 } else { 0.0 };
                let key = (1.0 - near) + self.tuning.album_upstream_bonus * outside;
                stretch.push((key, s.clone()));
            }
            stretch.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            let mut stretch_artists: Vec<usize> = Vec::new();
            for (_, mut s) in stretch {
                if chosen.len() >= n {
                    break;
                }
                let artist = cat.albums[s.album_id].artist_id;
                if stretch_artists.contains(&artist) {
                    continue;
                }
                stretch_artists.push(artist);
                s.exploratory = true;
                s.reasons = vec![if album_is_upstream(cat, s.album_id) {
                    "new to you — a whole release picked from a Qobuz record like the ones you play".to_string()
                } else {
                    "outside your usual listening — a deliberate stretch".to_string()
                }];
                chosen.push(s);
            }
        }

        // The rest of the shelf comes from the near list and is left unmarked,
        // exactly as on the track side.
        if chosen.len() < n {
            let mut per_artist: HashMap<usize, usize> = HashMap::new();
            for c in chosen.iter() {
                *per_artist.entry(cat.albums[c.album_id].artist_id).or_insert(0) += 1;
            }
            for s in scored.iter() {
                if chosen.len() >= n {
                    break;
                }
                if chosen.iter().any(|c| c.album_id == s.album_id) {
                    continue;
                }
                let artist = cat.albums[s.album_id].artist_id;
                if per_artist.get(&artist).copied().unwrap_or(0) >= self.tuning.max_albums_per_artist {
                    continue;
                }
                *per_artist.entry(artist).or_insert(0) += 1;
                chosen.push(s.clone());
            }
        }

        chosen.truncate(n);
        chosen
    }
}

/// The five taste dimensions of a whole release. When the release's tracks are
/// in the catalogue its fit is the **strongest** of them per dimension — a
/// record is worth offering when its best-fitting track fits, not when its
/// average filler does (`ALBUM_FIT_AGGREGATE`). With no tracks expanded the
/// album's own genre, artist, label and year are used instead, so a saved album
/// that was never opened still scores.
fn album_vec(cat: &Catalog, idf: &Idf, profile: &TasteProfile, album_id: usize) -> Vec5 {
    let al = &cat.albums[album_id];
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
    let mut best = Vec5::default();
    for &t in &al.track_ids {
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
    cat: &Catalog,
    seen: &HashMap<usize, (u64, u32, u32)>,
    album_id: usize,
) -> f32 {
    let mut f = 0.0f32;
    for &t in &cat.albums[album_id].track_ids {
        if let Some((age, launches, plays)) = seen.get(&t) {
            f = f.max((item_rating(*age, *launches, *plays) / RATING_CEILING).clamp(0.0, 1.0));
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
/// catalogue — they took the top of the stretch ranking and were handed over
/// with "outside your usual listening" printed on them. Familiarity is the
/// person's own, so it is asked of the person's own history and never of a
/// rarity count.
pub fn artist_outside_the_listening(profile: &TasteProfile, artist_id: usize) -> bool {
    !profile.artist.contains_key(&artist_id)
}

/// A release is "upstream" (not in the account's library at all) when it has
/// tracks and none of them came from the library. A release with no expanded
/// tracks is treated as the account's own — a saved album the app has not
/// opened — so it does not get the new-to-you bonus by accident.
fn album_is_upstream(cat: &Catalog, album_id: usize) -> bool {
    let al = &cat.albums[album_id];
    !al.track_ids.is_empty() && al.track_ids.iter().all(|&t| !cat.tracks[t].in_library)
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
pub fn track_offered_as_release(cat: &Catalog, tuning: &Tuning, track_id: usize) -> bool {
    let t = &cat.tracks[track_id];
    tuning.album_level_new_discoveries
        && !t.in_library
        && !cat.albums[t.album_id].track_ids.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The empty "do not offer back" set the tests that do not care use.
    fn empty_skip() -> std::collections::HashSet<usize> {
        std::collections::HashSet::new()
    }

    /// Pins the formula re-derived from `Lw27;->a` (classes3.dex offsets
    /// 00ec–0170): round(100·exp(−age/decay))·e + round(100·min(1,launches/c))·f
    /// + round(100·min(1,plays/d))·g, with the defaults (7d, 5, 30, 4, 2, 3).
    #[test]
    fn item_rating_matches_the_original() {
        // 5 launches and 30 plays right now: every capped term is at its ceiling.
        assert_eq!(item_rating(0, 5, 30), 900.0);
        // exactly one 7-day e-fold back, no launches and no plays:
        // round(100·e^−1)=37, ×4 = 148.
        assert_eq!(item_rating(7 * 86_400, 0, 0), 148.0);
        // one completed play, right now: 400 + round(20)·2 + round(3.33)·3.
        assert_eq!(item_rating(0, 1, 1), 449.0);
    }

    /// `Lw27;->a` reads its launch history a page of 250 rows at a time, newest
    /// first (the original's query pages `played_at` descending), so a track is
    /// scored from at most the newest RATING_HISTORY_PAGE rows — whatever order
    /// the history is held in.
    #[test]
    fn rating_history_is_read_a_page_of_250_rows_at_a_time() {
        let row = |track_id: usize, age_s: u64| PlayEvent {
            track_id,
            age_s,
            completed: true,
            source: PlaySource::Library,
        };
        // 300 rows, oldest first: 0..300 → age 300 down to 1.
        let history: Vec<PlayEvent> = (0..300).map(|i| row(i % 5, 300 - i as u64)).collect();
        let page = rating_history(&history);
        assert_eq!(page.len(), RATING_HISTORY_PAGE);
        assert_eq!(page[0].age_s, 1, "the newest row is kept");
        assert_eq!(page[249].age_s, 250, "the 50 oldest rows fall outside the page");
        // shorter than one page: the whole history is read
        let short = vec![row(0, 1)];
        assert_eq!(rating_history(&short).len(), 1);
    }

    /// The page is chosen **by age**, not by position. A history holding the
    /// saved plays newest-first and then a flood of library-seed rows (the shape
    /// `App::restore_saved_plays` builds) must still rate the plays: taking the
    /// tail of the slice picked the seeds instead, and the played-again penalty
    /// never applied. This is the regression §54.6 fixes.
    #[test]
    fn the_rating_page_is_the_newest_rows_whatever_order_the_history_is_in() {
        let play = |track_id: usize, age_s: u64| PlayEvent {
            track_id,
            age_s,
            completed: true,
            source: PlaySource::Library,
        };
        let seed = |track_id: usize, age_s: u64| PlayEvent {
            track_id,
            age_s,
            completed: false,
            source: PlaySource::LibrarySeed,
        };
        // the shape the app holds: two real plays newest-first, then 600 seeds
        // whose ages (3_600 + i·13_000) run far past the plays'
        let mut history = vec![play(7, 60), play(8, 120)];
        history.extend((0..600).map(|i| seed(i, 3_600 + i as u64 * 13_000)));

        let counts = launch_and_play_counts(&history);
        assert_eq!(counts[&7].1, 1, "the newest real play is a launch");
        assert_eq!(counts[&8].1, 1, "and so is the other");
        assert!(
            !counts.contains_key(&0),
            "no seed is rated — a seed is not a played_track row"
        );
        assert_eq!(top_rated_items(&history, 10).len(), 2);
    }

    /// `Lw27;->a` pages its **two** flows differently: the launch rows at 250
    /// (`Lno2;-><init>(0xfa, gm7)` @ classes3.dex 0054) but the play rows at 24
    /// (`Lq9a;-><init>(0x18)` @ 006e). So a track's play count is derived from
    /// only the newest PLAY_HISTORY_PAGE finished rows, while its launch count
    /// still sees the whole RATING_HISTORY_PAGE.
    #[test]
    fn the_play_page_holds_at_most_twenty_four_finished_rows() {
        let row = |track_id: usize, age_s: u64, completed: bool| PlayEvent {
            track_id,
            age_s,
            completed,
            source: PlaySource::Library,
        };
        // 30 finished rows of one track (newest last), then a newest unfinished
        // row: 31 launches, but the play page stops at 24.
        let mut history: Vec<PlayEvent> =
            (0..30).map(|i| row(0, 30 - i as u64, true)).collect();
        history.push(row(0, 1, false));

        let c = launch_and_play_counts(&history);
        let (newest, launches, plays) = c[&0];
        assert_eq!(launches, 31, "every row in the window is a launch");
        assert_eq!(plays, PLAY_HISTORY_PAGE as u32, "only the newest 24 finished rows are plays");
        assert_eq!(newest, 1, "and the stamp is the most recent row of all");
        // a library seed is neither a launch nor a play
        let mut with_seed = history.clone();
        with_seed.push(PlayEvent {
            track_id: 0,
            age_s: 0,
            completed: true,
            source: PlaySource::LibrarySeed,
        });
        let c = launch_and_play_counts(&with_seed);
        let (_, launches, plays) = c[&0];
        assert_eq!((launches, plays), (31, PLAY_HISTORY_PAGE as u32));
    }

    #[test]
    fn rating_ceiling_is_the_three_weights_times_one_hundred() {
        let sum = LAST_LAUNCH_WEIGHT + LAUNCH_COUNT_WEIGHT + PLAY_COUNT_WEIGHT;
        assert_eq!(RATING_CEILING, (sum as f32) * 100.0);
    }

    /// The seven fields begin at the values `ItemRatingSettings;-><clinit>()V`
    /// puts in its singleton, in its own order (classes3.dex offsets 000b–0013).
    #[test]
    fn the_rating_defaults_are_the_originals_seven() {
        let d = RatingSettings::default();
        assert_eq!(d.rolling_day_count, 7);
        assert_eq!(d.launched_at_decay_day_count, 7);
        assert_eq!(d.max_launches, 5);
        assert_eq!(d.max_plays, 30);
        assert_eq!(d.last_launch_weight, 4);
        assert_eq!(d.launch_count_weight, 2);
        assert_eq!(d.play_count_weight, 3);
        assert_eq!(d, DEFAULT_RATING_SETTINGS);
    }

    /// `Lsu0;->U` reads six of the seven out of `ITEM_RATING_SETTINGS_PREFS`
    /// under its own keys. Android writes SharedPreferences as XML, so that form
    /// is read; a plain `KEY=value` file is accepted too, because it is easier
    /// to write by hand on a desktop.
    #[test]
    fn a_preferences_file_can_retune_the_rating() {
        let xml = r#"<?xml version='1.0' encoding='utf-8' standalone='yes' ?>
<map>
    <int name="ITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_WEIGHT" value="6" />
    <int name="ITEM_RATING_SETTINGS_PREF_LAUNCH_COUNT_WEIGHT" value="1" />
    <int name="ITEM_RATING_SETTINGS_PREF_PLAY_COUNT_WEIGHT" value="9" />
    <long name="ITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_DECAY" value="14" />
    <int name="ITEM_RATING_SETTINGS_PREF_LAUNCH_MAX_COUNT" value="3" />
    <int name="ITEM_RATING_SETTINGS_PREF_PLAY_MAX_COUNT" value="12" />
</map>"#;
        let s = RatingSettings::parse(xml);
        assert_eq!(s.last_launch_weight, 6);
        assert_eq!(s.launch_count_weight, 1);
        assert_eq!(s.play_count_weight, 9);
        assert_eq!(s.launched_at_decay_day_count, 14);
        assert_eq!(s.max_launches, 3);
        assert_eq!(s.max_plays, 12);

        let plain = "ITEM_RATING_SETTINGS_PREF_PLAY_MAX_COUNT=7\nITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_DECAY=3\n";
        let p = RatingSettings::parse(plain);
        assert_eq!(p.max_plays, 7);
        assert_eq!(p.launched_at_decay_day_count, 3);
        // the keys the file does not carry keep the original's defaults
        assert_eq!(p.max_launches, DEFAULT_RATING_SETTINGS.max_launches);
        assert_eq!(p.last_launch_weight, DEFAULT_RATING_SETTINGS.last_launch_weight);
    }

    /// A file that is absent, empty, or not numbers at all leaves the engine on
    /// the original's own defaults rather than scoring on half a settings set.
    #[test]
    fn a_missing_or_damaged_preferences_file_keeps_the_defaults() {
        let missing = std::env::temp_dir().join("resonance-no-such-rating-prefs-file");
        let _ = std::fs::remove_file(&missing);
        assert_eq!(RatingSettings::load_from(&missing), RatingSettings::default());
        assert_eq!(RatingSettings::parse(""), RatingSettings::default());
        let junk = "<map><int name=\"ITEM_RATING_SETTINGS_PREF_PLAY_MAX_COUNT\" value=\"lots\" /></map>";
        assert_eq!(
            RatingSettings::parse(junk),
            RatingSettings::default(),
            "a value that is not a number must not become one"
        );
    }

    /// `rollingDayCount` is the one field the original never reads from the
    /// preferences — `const/4 v3, 7` is hard-coded in `Lsu0;->U` (classes.dex
    /// offset 0038) — so a file naming it cannot change the 7-day window.
    #[test]
    fn rolling_day_count_is_not_read_from_the_preferences() {
        let text = "<int name=\"rollingDayCount\" value=\"30\" />\
                    ITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_DECAY=1\n";
        let s = RatingSettings::parse(text);
        assert_eq!(s.rolling_day_count, DEFAULT_RATING_SETTINGS.rolling_day_count);
        assert_eq!(s.launched_at_decay_day_count, 1, "the key it does carry is read");
    }

    /// The retuned values really do reach `Lw27;->a`'s arithmetic, not just the
    /// report: each of the three terms follows the settings it was given.
    #[test]
    fn a_retuned_preferences_file_changes_the_rating() {
        let s = RatingSettings::parse(
            "ITEM_RATING_SETTINGS_PREF_PLAY_MAX_COUNT=12\n\
             ITEM_RATING_SETTINGS_PREF_PLAY_COUNT_WEIGHT=9\n\
             ITEM_RATING_SETTINGS_PREF_LAUNCH_MAX_COUNT=3\n\
             ITEM_RATING_SETTINGS_PREF_LAUNCH_COUNT_WEIGHT=1\n\
             ITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_WEIGHT=6\n\
             ITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_DECAY=14\n",
        );
        // 12 plays now saturate the play term (max 12, not 30) → 100 × 9 = 900
        assert_eq!(item_rating_terms_with(s, 0, 0, 12).2, 900);
        // 3 launches saturate the launch term → 100 × 1
        assert_eq!(item_rating_terms_with(s, 0, 3, 0).1, 100);
        // one 14-day e-fold: 100·e^-1 = 36.79 → 37, × the 6 the file gives
        assert_eq!(item_rating_terms_with(s, 14 * 86_400, 0, 0).0, 37 * 6);
        // and the defaults are untouched by any of it
        assert_eq!(item_rating_terms_with(DEFAULT_RATING_SETTINGS, 0, 5, 30), (400, 200, 300));
    }

    /// `Lw27;->a` builds `Lu27;(int rating, String text)` where the string is
    /// the three weighted terms joined with `" + "` (classes3.dex offsets
    /// 0149–015e). The breakdown must name exactly the terms the total sums.
    #[test]
    fn the_rating_breakdown_is_the_three_terms_joined_with_a_plus() {
        assert_eq!(item_rating_breakdown(0, 5, 30), "400 + 200 + 300");
        assert_eq!(item_rating_breakdown(7 * 86_400, 0, 0), "148 + 0 + 0");
        // the string's three numbers always add up to item_rating()'s int
        for (age, launches, plays) in [(0u64, 0u32, 0u32), (3_600, 2, 7), (10 * 86_400, 9, 40)] {
            let (r, l, p) = item_rating_terms(age, launches, plays);
            assert_eq!(r + l + p, item_rating(age, launches, plays) as u32);
            assert_eq!(
                item_rating_breakdown(age, launches, plays),
                format!("{r} + {l} + {p}")
            );
        }
    }

    /// `Lw27;->a` returns its rated history ordered by the rating, and this
    /// pass read the *direction* off the comparator itself: `Lsc6;->compare`'s
    /// selector-2 arm (reached from `Ljo2;->a1` @ `0170` with a `Lsc6;` built at
    /// `016b` and `const/4 v5, 2` @ `0021`) hands `ng5.v` its two ratings in
    /// reverse, which is `compareByDescending` — highest rating first.
    #[test]
    fn top_rated_items_are_ordered_descending_by_the_rating() {
        let row = |track_id: usize, age_s: u64, completed: bool| PlayEvent {
            track_id,
            age_s,
            completed,
            source: PlaySource::Library,
        };
        // track 0: thirty finished plays and five launches now -> 840. Not the
        //   full 900: `Lw27;->a`'s play rows are paged at PLAY_HISTORY_PAGE (24),
        //   so one track cannot gather more than 24 plays through this path —
        //   the same ceiling the original's own two paged flows impose.
        // track 2: one launch just now                            -> 440
        // track 1: one launch a week ago                          -> 188
        let mut history: Vec<PlayEvent> = (0..30).map(|_| row(0, 1, true)).collect();
        history.extend((0..5).map(|_| row(0, 1, false)));
        history.push(row(2, 1, false));
        history.push(row(1, 7 * 86_400, false));

        let top = top_rated_items(&history, 10);
        assert_eq!(top.len(), 3);
        assert_eq!(top[0].track_id, 0);
        assert_eq!(top[0].rating, 840, "thirty plays, capped by the 24-row play page");
        assert_eq!(top[0].breakdown, "400 + 200 + 240");
        assert_eq!(top[2].track_id, 1, "the week-old single launch is rated lowest");
        assert!(
            top.windows(2).all(|w| w[0].rating > w[1].rating),
            "descending by the rating: {top:?}"
        );

        // a library seed is neither a launch nor a play, so nothing is rated for it
        let mut with_seed = history.clone();
        with_seed.push(PlayEvent {
            track_id: 3,
            age_s: 0,
            completed: true,
            source: PlaySource::LibrarySeed,
        });
        assert!(top_rated_items(&with_seed, 10).iter().all(|i| i.track_id != 3));

        // the cap belongs to the caller, never to the original
        assert_eq!(top_rated_items(&history, 2).len(), 2);
        assert!(top_rated_items(&history, 0).is_empty());
    }

    /// `Lw27;->a` rounds each term with `Lt09;->G(D)I` (Kotlin `roundToInt`,
    /// `Math.round` half-up), called at `classes3.dex` offsets 0108/0120/0138 —
    /// it does **not** truncate. A one-week-old launch is the clean witness:
    /// `100·e^{-1} = 36.787…` rounds to `37`, so the recency term is `37×4 = 148`,
    /// where truncation would give `36×4 = 144`.
    #[test]
    fn the_rating_rounds_like_lt09_g() {
        assert_eq!(item_rating_terms(7 * 86_400, 0, 0).0, 37 * LAST_LAUNCH_WEIGHT);
        assert_ne!(item_rating_terms(7 * 86_400, 0, 0).0, 36 * LAST_LAUNCH_WEIGHT);
        // the two ratio terms round to whole numbers too, never truncate
        let (_, launch_term, play_term) = item_rating_terms(0, 1, 1);
        // 100·(1/5) = 20.0 → 20×2 = 40 and 100·(1/30) = 3.333… → 3×3 = 9
        assert_eq!(launch_term, 20 * LAUNCH_COUNT_WEIGHT);
        assert_eq!(play_term, 3 * PLAY_COUNT_WEIGHT);
    }

    /// `Lcx8;->f` window: the queue entries from `start` to `end` where `end` is
    /// the length `TRACKS_TO_ANALYSE` before the tail and `start` is a
    /// `LISTENED_WINDOW`-deep window before that, both clamped at 0.
    #[test]
    fn the_analysed_window_matches_lcx8() {
        // a queue no longer than the analysed tail: nothing is posted
        assert_eq!(suggestion_window(0), 0..0);
        assert_eq!(suggestion_window(3), 0..0);
        assert_eq!(suggestion_window(5), 0..0);
        // inside a 300-deep window: everything up to the five-entry tail
        assert_eq!(suggestion_window(50), 0..45);
        // full: exactly LISTENED_WINDOW entries, ending five before the end
        let w = suggestion_window(1000);
        assert_eq!(w, 695..995);
        assert_eq!(w.len(), LISTENED_WINDOW);
        assert_eq!(1000 - w.end, TRACKS_TO_ANALYSE);
    }

    /// A record that arrived with the account's Qobuz library shapes the
    /// profile (so For You is not cold) but is never counted as a play.
    #[test]
    fn library_seeds_shape_the_profile_without_counting_as_plays() {
        use crate::catalog::Catalog;
        use crate::qobuz::{QobuzLibrary, RemoteTrack};

        let mut lib = QobuzLibrary::default();
        lib.tracks.push(RemoteTrack {
            id: "1".into(),
            title: "Orange Sky".into(),
            artist: "Ada Larkin".into(),
            artist_id: "9".into(),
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
        });
        let cat = Catalog::from_qobuz(&lib);
        let history = vec![PlayEvent {
            track_id: 0,
            age_s: 3_600,
            completed: false,
            source: PlaySource::LibrarySeed,
        }];
        let profile = TasteProfile::build(&cat, &history);
        assert_eq!(profile.plays, 0, "a library seed is not a play");
        assert!(!profile.is_empty(), "but it still gives the profile a shape");
        assert_eq!(profile.top_genres(1)[0].0, "Neo-Soul");
    }

    fn rt(id: &str, title: &str, artist_id: &str, artist: &str) -> crate::qobuz::RemoteTrack {
        crate::qobuz::RemoteTrack {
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

    /// The same, with the release's own description filled in — what a
    /// `radio/artist` track looks like *after* `upstream_tracks` has looked its
    /// album up: Qobuz's own kind and size.
    fn rt_album_of(
        id: &str,
        title: &str,
        artist_id: &str,
        artist: &str,
        album: &str,
        album_id: &str,
        release_type: &str,
        product_type: &str,
        tracks_count: u32,
    ) -> crate::qobuz::RemoteTrack {
        let mut t = rt(id, title, artist_id, artist);
        t.album = album.into();
        t.album_id = album_id.into();
        t.album_release_type = release_type.into();
        t.album_product_type = product_type.into();
        t.album_tracks_count = tracks_count;
        t
    }

    fn plays(n: usize) -> Vec<PlayEvent> {
        // newest first: index 0 is the freshest play
        (0..n)
            .map(|t| PlayEvent {
                track_id: t,
                age_s: t as u64 * 60,
                completed: true,
                source: PlaySource::Library,
            })
            .collect()
    }

    /// `Lllc;->b` lets one artist contribute at most `MIX_TRACKS_PER_ARTIST`
    /// tracks (`const/4 v4, 3`, classes3.dex) no matter how many of its rows it
    /// holds, and stops as soon as the requested size is reached.
    #[test]
    fn a_mix_gives_each_artist_at_most_three_tracks() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;
        let mut lib = QobuzLibrary::default();
        for i in 0..6 {
            lib.tracks.push(rt(&format!("a{i}"), &format!("A{i}"), "1", "Ada"));
        }
        lib.tracks.push(rt("b0", "B0", "2", "Bo"));
        let cat = Catalog::from_qobuz(&lib);
        let mix = mix_from_history(&cat, &plays(cat.tracks.len()), &[], 12, 7);
        let ada = cat.tracks[0].artist_id;
        let bo = cat.tracks[6].artist_id;
        assert_ne!(ada, bo);
        assert_eq!(
            mix.iter().filter(|t| cat.tracks[**t].artist_id == ada).count(),
            MIX_TRACKS_PER_ARTIST,
            "six of one artist's rows still yield three tracks"
        );
        assert_eq!(mix.iter().filter(|t| cat.tracks[**t].artist_id == bo).count(), 1);
        assert_eq!(mix.len(), MIX_TRACKS_PER_ARTIST + 1);
    }

    /// The artist's `MIX_ARTIST_POOL` newest plays are the pool the three are
    /// drawn from (`const/16 v3, 0xa` in `Lllc;->b`); older rows are untouched.
    #[test]
    fn a_mix_draws_from_the_artists_ten_newest_plays() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;
        let mut lib = QobuzLibrary::default();
        for i in 0..15 {
            lib.tracks.push(rt(&format!("a{i}"), &format!("A{i}"), "1", "Ada"));
        }
        let cat = Catalog::from_qobuz(&lib);
        // index 0 is the newest; the pool is the first MIX_ARTIST_POOL of them
        let mix = mix_from_history(&cat, &plays(15), &[], 3, 99);
        assert_eq!(mix.len(), 3);
        assert!(
            mix.iter().all(|t| *t < MIX_ARTIST_POOL),
            "only the newest {MIX_ARTIST_POOL} plays are in the pool, got {mix:?}"
        );
    }

    /// `Lllc;->f` reads its played rows newest-first and cuts them to
    /// `PLAYED_TRACK_QUERY_CAP` (the `const/16 v9, 0x32` before it calls
    /// `Lllc;->b`), so rows past the fiftieth never reach the builder.
    #[test]
    fn a_mix_reads_at_most_fifty_played_rows() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;
        let mut lib = QobuzLibrary::default();
        for i in 0..60 {
            lib.tracks
                .push(rt(&format!("a{i}"), &format!("A{i}"), &format!("{}", i + 1), &format!("Artist {i}")));
        }
        let cat = Catalog::from_qobuz(&lib);
        let mix = mix_from_history(&cat, &plays(60), &[], 60, 5);
        assert_eq!(mix.len(), PLAYED_TRACK_QUERY_CAP);
        assert!(mix.iter().all(|t| *t < PLAYED_TRACK_QUERY_CAP));
    }

    /// Two records by the same artist in the same genre — one the account holds,
    /// one Qobuz suggested upstream — start equal on every taste dimension, so
    /// only the upstream bonus can separate them. It must: a record the person
    /// does not own is the point of the list.
    #[test]
    fn an_upstream_record_outranks_an_equally_affine_library_one() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;

        let mut lib = QobuzLibrary::default();
        lib.tracks.push(rt("lib1", "Held", "1", "Ada"));
        let mut cat = Catalog::from_qobuz(&lib);
        cat.add_upstream_tracks(&[rt("up1", "Suggested", "1", "Ada")]);
        assert_eq!(cat.tracks[0].genre, cat.tracks[1].genre);
        assert_eq!(cat.tracks[0].artist_id, cat.tracks[1].artist_id);
        assert!(cat.tracks[0].in_library && !cat.tracks[1].in_library);

        let rec = Recommender::new(&cat);
        let history = vec![PlayEvent {
            track_id: 0,
            age_s: 3_600,
            completed: false,
            source: PlaySource::LibrarySeed,
        }];
        let profile = TasteProfile::build(&cat, &history);
        let out = rec.suggest_skipping(&cat, &profile, &history, 2, 0.0, &empty_skip());
        assert_eq!(out[0].track_id, 1, "the upstream record leads: it is new music");
        // …and it is *not* called a stretch: "stretch" is about the person's own
        // listening, and this record is by the artist they already play (their
        // own report of 2026-11-13, pinned by the test below).
        assert!(!out[0].exploratory);
    }

    /// Raising the stretch takes more of the batch from the upstream records,
    /// and at the slider's ceiling the whole list can be records the person does
    /// not already hold — the person's actual complaint.
    #[test]
    fn a_wider_stretch_yields_more_new_records() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;

        let mut lib = QobuzLibrary::default();
        for i in 0..10 {
            lib.tracks
                .push(rt(&format!("lib{i}"), &format!("Held {i}"), &format!("{}", i + 1), &format!("Artist {i}")));
        }
        let mut cat = Catalog::from_qobuz(&lib);
        let upstream: Vec<_> = (0..10)
            .map(|i| {
                rt(
                    &format!("up{i}"),
                    &format!("New {i}"),
                    &format!("{}", i + 100),
                    &format!("Newcomer {i}"),
                )
            })
            .collect();
        cat.add_upstream_tracks(&upstream);

        let rec = Recommender::new(&cat);
        let history = plays(10); // ten real plays, all of library rows
        let profile = TasteProfile::build(&cat, &history);
        let fresh = |v: &[Suggestion]| v.iter().filter(|s| !cat.tracks[s.track_id].in_library).count();

        let low = rec.suggest_skipping(&cat, &profile, &history, 10, 0.0, &empty_skip());
        let high = rec.suggest_skipping(&cat, &profile, &history, 10, MAX_EXPLORATION, &empty_skip());
        assert!(fresh(&high) >= fresh(&low), "a wider stretch never yields fewer new records");
        assert!(fresh(&high) > 0, "a full stretch reaches the upstream records");
        assert_eq!(high.len(), 10);
    }

    /// The person's own report, 2026-11-13: *"I'm getting suggestions as 'stretch'
    /// that are from albums that I played the most of almost all so not sure what
    /// is happening there"*.
    ///
    /// What was happening: "how far outside your listening is this" was measured
    /// with the **rarity** weight the search index uses (`1 - near`, where `near`
    /// is the profile's affinity multiplied by `Idf`'s `ln(n / (1 + df))`). Rarity
    /// is counted over the catalogue — and an artist whose records all sit in it
    /// has the biggest `df`, hence the smallest possible weight (`max(0.05)`), so
    /// the records of the artist the person plays most came out looking like the
    /// *most unusual* thing there is. They therefore took the top of the stretch
    /// ranking, and the words "outside your usual listening — a deliberate
    /// stretch" were printed on the albums they had played most.
    ///
    /// This pins the fix: on both shelves, a record is only ever called a stretch
    /// when the person's own history has not touched it — never launched, by an
    /// artist it has never played — and the near list is left unmarked.
    #[test]
    fn a_record_from_an_artist_you_play_most_is_never_a_stretch() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;

        let mut lib = QobuzLibrary::default();
        // Twelve recordings by the artist this account plays most — they fill the
        // catalogue, which is the case the rarity weight turned upside down — and
        // three records Qobuz brought in from artists it has never played.
        for i in 0..12 {
            lib.tracks.push(rt_album(
                &format!("fav{i}"),
                &format!("Loved {i}"),
                "1",
                "Ada",
                "The One They Play",
                "100",
            ));
        }
        for i in 0..8 {
            lib.tracks.push(rt_album(
                &format!("new{i}"),
                &format!("New {i}"),
                &format!("{}", 50 + i),
                &format!("Newcomer {i}"),
                &format!("New Release {i}"),
                &format!("{}", 200 + i),
            ));
        }
        let mut cat = Catalog::from_qobuz(&lib);
        // and one more by that same artist, pulled in by Qobuz
        cat.add_upstream_tracks(&[rt_album("up1", "Suggested", "1", "Ada", "The One They Play", "100")]);

        // every one of the twelve has been played, and finished
        let history: Vec<PlayEvent> = (0..12)
            .map(|i| PlayEvent {
                track_id: i,
                age_s: 3_600,
                completed: true,
                source: PlaySource::Library,
            })
            .collect();
        let rec = Recommender::new(&cat);
        let profile = TasteProfile::build(&cat, &history);

        let batch = rec.suggest_skipping(&cat, &profile, &history, 10, EXPLORATION_SHARE, &empty_skip());
        assert_eq!(batch.len(), 10, "the batch fills from the eight records never played here");
        for s in &batch {
            let tr = &cat.tracks[s.track_id];
            if tr.artist_id == 0 {
                assert!(
                    !s.exploratory,
                    "a stretch was claimed for '{}', by the artist this account plays most",
                    tr.title
                );
                assert!(
                    !s.reasons.iter().any(|r| r.contains("stretch")),
                    "the words 'stretch' were printed on '{}': {:?}",
                    tr.title,
                    s.reasons
                );
            }
            if s.exploratory {
                assert!(
                    !profile.artist.contains_key(&tr.artist_id),
                    "'{}' is called a stretch although its artist is played",
                    tr.title
                );
                assert!(
                    !history.iter().any(|e| e.track_id == s.track_id),
                    "'{}' is called a stretch although it has been played",
                    tr.title
                );
            }
        }

        let shelf = rec.suggest_albums(&cat, &profile, &history, 5, EXPLORATION_SHARE, &HashSet::new());
        assert_eq!(shelf.len(), 5, "the shelf is never handed over short");
        for s in &shelf {
            let al = &cat.albums[s.album_id];
            if al.artist_id == 0 {
                assert!(
                    !s.exploratory,
                    "a stretch was claimed for the release '{}', by the artist this account plays most",
                    al.title
                );
            }
        }
    }

    /// The original's own filter on what a suggestion may be: `Lfr4;->a`
    /// (classes3.dex code-units `00a1`–`00e3`) drops every returned track whose
    /// id is in the request's listened list, and `Lcx8;->f` fills that list from
    /// the play queue. A queued track therefore never comes back, and the batch
    /// is filled from the others rather than shortened.
    #[test]
    fn a_queued_track_is_never_offered_back_and_the_batch_still_fills() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;

        let mut lib = QobuzLibrary::default();
        for i in 0..8 {
            lib.tracks.push(rt(
                &format!("lib{i}"),
                &format!("Held {i}"),
                &format!("{}", i + 1),
                &format!("Artist {i}"),
            ));
        }
        let cat = Catalog::from_qobuz(&lib);
        let rec = Recommender::new(&cat);
        let history = plays(8);
        let profile = TasteProfile::build(&cat, &history);

        let all = rec.suggest_skipping(&cat, &profile, &history, 6, 0.0, &empty_skip());
        assert_eq!(all.len(), 6);
        let queued = all[0].track_id;
        assert!(all.iter().any(|s| s.track_id == queued));

        let mut skip = std::collections::HashSet::new();
        skip.insert(queued);
        let without = rec.suggest_skipping(&cat, &profile, &history, 6, 0.0, &skip);
        assert!(
            without.iter().all(|s| s.track_id != queued),
            "a track that is already queued is not offered again"
        );
        assert_eq!(without.len(), 6, "the page is filled from the rest of the catalogue");
    }

    /// The second half of `Lfr4;->a`: the tracks a request was *seeded with* are
    /// dropped from its reply too (code-units `0094`–`00ca` filter the reply
    /// against `ir4->c`, the request's own `tracksToAnalyse`). The seeds this
    /// rebuild uses are the `TRACKS_TO_ANALYSE` most recent distinct tracks of
    /// the history — the same five the original takes off the queue's tail.
    #[test]
    fn the_tracks_a_batch_was_seeded_with_are_never_offered_back() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;

        assert!(EXCLUDE_SEED_TRACKS, "the original's second filter is on");

        // Eight records, eight plays: the five youngest are the seeds.
        let mut lib = QobuzLibrary::default();
        for i in 0..8 {
            lib.tracks.push(rt(
                &format!("lib{i}"),
                &format!("Held {i}"),
                &format!("{}", i + 1),
                &format!("Artist {i}"),
            ));
        }
        let cat = Catalog::from_qobuz(&lib);
        let rec = Recommender::new(&cat);
        let history: Vec<PlayEvent> = (0..8)
            .map(|i| PlayEvent {
                track_id: i,
                age_s: (i as u64) * 600, // i = 0 is the youngest
                completed: true,
                source: PlaySource::Library,
            })
            .collect();
        let seeds = seed_track_ids(&history);
        assert_eq!(seeds.len(), TRACKS_TO_ANALYSE);
        assert_eq!(seeds.iter().copied().collect::<Vec<_>>().len(), 5);
        for young in 0..5 {
            assert!(seeds.contains(&young), "the {young}th youngest play is a seed");
        }
        assert!(!seeds.contains(&7), "the oldest play is not a seed");

        let profile = TasteProfile::build(&cat, &history);
        let without = rec.suggest_skipping(&cat, &profile, &history, 8, 0.0, &seeds);
        assert!(
            without.iter().all(|s| !seeds.contains(&s.track_id)),
            "a track the batch was seeded with never comes back as a suggestion"
        );
    }

    /// The two `dynamic/suggest` sizes the original itself carries, and which
    /// use each one. The request `Lcx8;->f` builds — the one whose tracking name
    /// is "Autoplay" — asks for 50 (`const/16 v6, 0x32` at code-unit `00a9`);
    /// the Mix request `Ls6g;->c` builds asks for 100 (`const/16 v6, 0x64` at
    /// code-unit `00a3`), and `Ls6g` is the repository behind the account's own
    /// mix. The For-you page is the mix; Autoplay is the smaller request.
    #[test]
    fn the_two_suggestion_sizes_are_the_originals_own() {
        assert_eq!(SUGGESTION_LIMIT_HISTORY, 50); // Lcx8;->f @00a9
        assert_eq!(SUGGESTION_LIMIT_MIX, 100); // Ls6g;->c @00a3
        assert_eq!(SUGGESTION_BATCH, SUGGESTION_LIMIT_MIX);
        assert_eq!(AUTOPLAY_LIMIT, SUGGESTION_LIMIT_HISTORY);
        assert!(SUGGESTION_BATCH > AUTOPLAY_LIMIT, "the page is bigger than the autoplay fill");
        assert!(EXCLUDE_QUEUED_TRACKS, "the original's filter is on");
        assert_ne!(SUGGESTION_LIMIT_HISTORY, SUGGESTION_LIMIT_MIX);
    }

    /// `Lthc;->k` (classes3.dex) caps its radio-seed list at twenty ids of each
    /// kind (`const/16 v0, 0x14` at offsets `00a0` and `00e8`) and drops
    /// duplicates and empty ids (`Ljo2;->m1`). This is that rule over the
    /// rebuild's two seed lists.
    #[test]
    fn a_radio_seed_plan_takes_twenty_of_each_kind_and_drops_repeats() {
        let albums: Vec<String> = (0..30).map(|i| format!("alb{i}")).collect();
        let artists: Vec<String> = (0..25).map(|i| format!("art{i}")).collect();
        let (a, r) = radio_seed_plan(&albums, &artists);
        assert_eq!(a.len(), RADIO_SEEDS_PER_KIND);
        assert_eq!(r.len(), RADIO_SEEDS_PER_KIND);
        assert_eq!(a[0], "alb0");
        assert_eq!(r[0], "art0");
    }

    /// The original keeps the newest first (the list is the rated history the
    /// recommendation use case returns), skips an entry with no id, and never
    /// lets the same id in twice.
    #[test]
    fn a_radio_seed_plan_keeps_the_newest_and_skips_blanks_and_repeats() {
        let albums = vec![
            "".to_string(),
            "a".to_string(),
            "a".to_string(),
            "b".to_string(),
        ];
        let (a, r) = radio_seed_plan(&albums, &[]);
        assert_eq!(a, vec!["a".to_string(), "b".to_string()]);
        assert!(r.is_empty());
    }

    fn rt_album(
        id: &str,
        title: &str,
        artist_id: &str,
        artist: &str,
        album: &str,
        album_id: &str,
    ) -> crate::qobuz::RemoteTrack {
        let mut t = rt(id, title, artist_id, artist);
        t.album = album.into();
        t.album_id = album_id.into();
        // A release the tests only need for its ordering: Qobuz has described
        // it, so the album shelf will offer it.
        t.album_release_type = "album".into();
        t.album_product_type = "album".into();
        t.album_tracks_count = 2;
        t
    }

    /// A release Qobuz has described **nothing** about — which is what every
    /// `radio/artist` track carried before `upstream_tracks` learned to look the
    /// release up (no kind, no size). The album shelf must hold it back rather
    /// than guess.
    fn rt_album_undescribed(
        id: &str,
        title: &str,
        artist_id: &str,
        artist: &str,
        album: &str,
        album_id: &str,
    ) -> crate::qobuz::RemoteTrack {
        let mut t = rt_album(id, title, artist_id, artist, album, album_id);
        t.album_release_type.clear();
        t.album_product_type.clear();
        t.album_tracks_count = 0;
        t
    }

    /// The album suggester hands out **one release per artist** a batch
    /// (`MAX_ALBUMS_PER_ARTIST`): a single prolific artist cannot fill the shelf,
    /// which is the whole difference between an album shelf and a track list.
    #[test]
    fn the_album_suggester_offers_one_release_per_artist() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;

        let mut lib = QobuzLibrary::default();
        // Ada has three releases, Bo two, Cyd one.
        for alb in ["10", "11", "12"] {
            for j in 0..2 {
                lib.tracks.push(rt_album(
                    &format!("a{alb}_{j}"),
                    &format!("Ada {alb} {j}"),
                    "1",
                    "Ada",
                    &format!("Rel {alb}"),
                    alb,
                ));
            }
        }
        for alb in ["20", "21"] {
            lib.tracks.push(rt_album(&format!("b{alb}"), &format!("Bo {alb}"), "2", "Bo", &format!("Rel {alb}"), alb));
        }
        lib.tracks.push(rt_album("c30", "Cyd 30", "3", "Cyd", "Rel 30", "30"));

        let cat = Catalog::from_qobuz(&lib);
        let rec = Recommender::new(&cat);
        let history = plays(cat.tracks.len());
        let profile = TasteProfile::build(&cat, &history);
        let shelf = rec.suggest_albums(&cat, &profile, &history, 5, 0.0, &HashSet::new());

        let mut artists: Vec<usize> = shelf.iter().map(|s| cat.albums[s.album_id].artist_id).collect();
        assert!(!artists.is_empty());
        let before = artists.len();
        artists.sort_unstable();
        artists.dedup();
        assert_eq!(artists.len(), before, "no artist appears twice in the shelf");
        assert_eq!(shelf.len(), 3, "three artists hold releases, so three are offered");
    }

    /// A release Qobuz suggested that the account does not hold outranks an
    /// equally-affine release it does — the album shelf is for new music.
    #[test]
    fn an_upstream_release_leads_the_album_shelf() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;

        let mut lib = QobuzLibrary::default();
        lib.tracks.push(rt_album("lib1", "Held", "1", "Ada", "Held Release", "7"));
        let mut cat = Catalog::from_qobuz(&lib);
        cat.add_upstream_tracks(&[rt_album("up1", "New", "1", "Ada", "New Release", "8")]);

        let rec = Recommender::new(&cat);
        let history = vec![PlayEvent {
            track_id: 0,
            age_s: 3_600,
            completed: false,
            source: PlaySource::LibrarySeed,
        }];
        let profile = TasteProfile::build(&cat, &history);
        let shelf = rec.suggest_albums(&cat, &profile, &history, 2, 0.0, &HashSet::new());
        assert_eq!(
            cat.albums[shelf[0].album_id].qobuz_id, "8",
            "the release the person does not hold leads the shelf"
        );
        // a release by the artist they play is new music, not a stretch
        assert!(!shelf[0].exploratory);
    }

    /// The person's report, twice: "a lot of albums with only 1 track", and then
    /// "I still see some albums suggested that have only a single track … it's
    /// about having actual released albums suggested only, not singles".
    ///
    /// Qobuz calls a single a release too, so the album shelf must leave them
    /// out — and leave them out by Qobuz's own description of the release, never
    /// by how many tracks this app happens to have loaded. A release Qobuz has
    /// not described at all (which is what every `radio/artist` track brought in:
    /// no kind, no size) is held back rather than guessed at.
    #[test]
    fn the_album_shelf_leaves_singles_out() {
        use crate::catalog::Catalog;
        use crate::qobuz::{QobuzLibrary, RemoteAlbum};

        let mut lib = QobuzLibrary::default();
        // a real album with one of its four tracks saved here
        lib.albums.push(RemoteAlbum {
            id: "alb1".into(),
            title: "Slow Light".into(),
            artist: "Ada".into(),
            artist_id: "1".into(),
            genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 1998,
            tracks_count: 4,
            hires: false,
            release_date: "1998-04-11".into(),
            cover: None,
            release_type: "album".into(),
            product_type: "album".into(),
        });
        lib.tracks.push(rt_album("t1", "Orange Sky", "1", "Ada", "Slow Light", "alb1"));
        // and a genuine single: one track, Qobuz's own type says so
        lib.albums.push(RemoteAlbum {
            id: "alb2".into(),
            title: "Blue Hour".into(),
            artist: "Bo".into(),
            artist_id: "2".into(),
            genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 2024,
            tracks_count: 1,
            hires: false,
            release_date: "2024-02-02".into(),
            cover: None,
            release_type: "single".into(),
            product_type: "single".into(),
        });
        lib.tracks.push(rt_album("t2", "Blue Hour", "2", "Bo", "Blue Hour", "alb2"));
        // a release the radio brought before its album was looked up: one track,
        // and Qobuz has described it with nothing at all
        lib.tracks
            .push(rt_album_undescribed("t3", "Kept Out", "3", "Cyd", "Unknown Kind", "alb3"));
        lib.albums.push(RemoteAlbum {
            id: "alb3".into(),
            title: "Unknown Kind".into(),
            artist: "Cyd".into(),
            artist_id: "3".into(),
            genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 2025,
            tracks_count: 0,
            hires: false,
            release_date: String::new(),
            cover: None,
            release_type: String::new(),
            product_type: String::new(),
        });
        // a release Qobuz *does* call an album, holding a single track: the
        // person asked for exactly these to stay
        lib.tracks.push(rt_album_of("t4", "One Long Piece", "4", "Dee", "One Long Piece", "alb4", "album", "album", 1));

        let cat = Catalog::from_qobuz(&lib);
        let rec = Recommender::new(&cat);
        let history = plays(cat.tracks.len());
        let profile = TasteProfile::build(&cat, &history);
        let shelf = rec.suggest_albums(&cat, &profile, &history, 10, 0.0, &HashSet::new());

        let titles: Vec<&str> =
            shelf.iter().map(|s| cat.albums[s.album_id].title.as_str()).collect();
        assert!(titles.contains(&"Slow Light"), "the album is offered");
        assert!(!titles.contains(&"Blue Hour"), "the single is not: {titles:?}");
        assert!(!titles.contains(&"Unknown Kind"), "an undescribed release is held back: {titles:?}");
        assert!(titles.contains(&"One Long Piece"), "because Qobuz calls it an album: {titles:?}");
        // …and the album it does offer reports the release's own four tracks,
        // not the one track loaded here.
        let slow = cat.albums.iter().find(|a| a.title == "Slow Light").expect("the album row");
        assert_eq!(slow.size(), 4, "the release's four tracks, not the one loaded");
    }

    /// The EP setting, on the album shelf: with EPs asked for, an EP Qobuz
    /// describes joins the albums; without it, it is left out. A single is never
    /// offered either way — Qobuz's own release kind decides, and `epmini` is an
    /// EP however few tracks this app happens to hold.
    #[test]
    fn the_ep_setting_puts_eps_on_the_album_shelf() {
        use crate::catalog::Catalog;
        use crate::qobuz::{QobuzLibrary, RemoteAlbum};

        let album = |id: &str, title: &str, rt: &str, pt: &str, count: u32, artist: &str, aid: &str| RemoteAlbum {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            artist_id: aid.into(),
            genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 2020,
            tracks_count: count,
            hires: false,
            release_date: String::new(),
            cover: None,
            release_type: rt.into(),
            product_type: pt.into(),
        };
        let mut lib = QobuzLibrary::default();
        lib.albums.push(album("a1", "A Real Album", "album", "album", 10, "Ada", "1"));
        lib.tracks.push(rt_album("a1t", "Album Track", "1", "Ada", "A Real Album", "a1"));
        lib.albums.push(album("e1", "Short Player", "epmini", "album", 5, "Bo", "2"));
        lib.tracks.push(rt_album("e1t", "EP Track", "2", "Bo", "Short Player", "e1"));
        lib.albums.push(album("s1", "One Song", "single", "single", 1, "Cyd", "3"));
        lib.tracks.push(rt_album("s1t", "One Song", "3", "Cyd", "One Song", "s1"));

        let cat = Catalog::from_qobuz(&lib);
        let history = plays(cat.tracks.len());
        let profile = TasteProfile::build(&cat, &history);
        let titles = |shelf: &[AlbumSuggestion]| -> Vec<String> {
            shelf.iter().map(|s| cat.albums[s.album_id].title.clone()).collect()
        };

        // Off (the default): the shelf is albums only.
        let mut rec = Recommender::new(&cat);
        let off = titles(&rec.suggest_albums(&cat, &profile, &history, 10, 0.0, &HashSet::new()));
        assert!(off.iter().any(|t| t == "A Real Album"), "{off:?}");
        assert!(!off.iter().any(|t| t == "Short Player"), "an EP is left out by default: {off:?}");
        assert!(!off.iter().any(|t| t == "One Song"), "a single is never offered: {off:?}");

        // On: the EP joins the albums; the single still does not.
        rec.tuning.include_eps_in_albums = true;
        let on = titles(&rec.suggest_albums(&cat, &profile, &history, 10, 0.0, &HashSet::new()));
        assert!(on.iter().any(|t| t == "Short Player"), "an EP is offered when asked for: {on:?}");
        assert!(!on.iter().any(|t| t == "One Song"), "a single is still never offered: {on:?}");
    }

    /// The wheel learns from what is waved away: a release pushed off the wheel
    /// never comes back, and its artist and genre fall with it — while a release
    /// by another artist is untouched. The same rule, and the same reason line,
    /// as the phone's own
    /// `waving_a_sleeve_away_teaches_the_shelf_rather_than_hiding_one_card`.
    #[test]
    fn waving_a_sleeve_away_teaches_the_shelf_rather_than_hiding_one_card() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;

        let mut lib = QobuzLibrary::default();
        lib.tracks.push(rt_album("a1", "Ada One", "1", "Ada", "Ada One", "101"));
        lib.tracks.push(rt_album("a2", "Ada Two", "1", "Ada", "Ada Two", "102"));
        lib.tracks.push(rt_album("b1", "Bo One", "2", "Bo", "Bo One", "201"));
        lib.tracks.push(rt_album("c1", "Cass One", "3", "Cass", "Cass One", "301"));

        let cat = Catalog::from_qobuz(&lib);
        let history = plays(cat.tracks.len());
        let profile = TasteProfile::build(&cat, &history);
        let mut rec = Recommender::new(&cat);
        // two releases by one artist on the shelf, so the learning is visible
        rec.tuning.max_albums_per_artist = 2;
        let title = |s: &AlbumSuggestion| cat.albums[s.album_id].title.clone();
        let waved = "less like the release you waved away";

        let before = rec.suggest_albums(&cat, &profile, &history, 10, 0.0, &HashSet::new());
        assert!(before.iter().any(|s| title(s) == "Ada Two"), "both Ada releases ride the shelf");
        assert!(before.iter().all(|s| !s.reasons.iter().any(|r| r == waved)));

        let ada_one = cat.albums.iter().position(|a| a.title == "Ada One").expect("Ada One");
        let mut dismissed = HashSet::new();
        dismissed.insert(ada_one);
        let after = rec.suggest_albums(&cat, &profile, &history, 10, 0.0, &dismissed);

        assert!(
            !after.iter().any(|s| title(s) == "Ada One"),
            "the waved-away release itself never comes back"
        );
        assert!(
            after.iter().any(|s| title(s) == "Ada Two" && s.reasons.iter().any(|r| r == waved)),
            "her other release is pushed down — the artist was learned, not just the record"
        );
        assert!(
            after
                .iter()
                .filter(|s| title(s) == "Cass One")
                .all(|s| !s.reasons.iter().any(|r| r == waved)),
            "a release by another artist is untouched by the swipe"
        );
    }

    /// The album-level treatment on the track shelf: a **new discovery** — a
    /// record Qobuz brought in that the library does not hold — is offered as its
    /// whole release when the setting is on, so one suggestion is an hour of
    /// listening rather than one song; a track the person already holds stays a
    /// single track, and turning the setting off restores that everywhere.
    #[test]
    fn a_new_discovery_is_offered_as_a_whole_release_when_asked_for() {
        use crate::catalog::Catalog;
        use crate::qobuz::QobuzLibrary;

        let mut lib = QobuzLibrary::default();
        lib.tracks.push(rt_album("held", "Held", "1", "Ada", "Held Release", "7"));
        let mut cat = Catalog::from_qobuz(&lib);
        cat.add_upstream_tracks(&[rt_album("new", "New", "1", "Ada", "New Release", "8")]);
        assert!(cat.tracks[0].in_library && !cat.tracks[1].in_library);

        let on = Tuning::default();
        assert!(on.album_level_new_discoveries, "the album-level treatment is on by default");
        assert!(track_offered_as_release(&cat, &on, 1), "a new discovery is offered as its release");
        assert!(!track_offered_as_release(&cat, &on, 0), "a track the person holds stays a track");

        let mut off = on;
        off.album_level_new_discoveries = false;
        assert!(!track_offered_as_release(&cat, &off, 1), "off, it stays a single track");
    }
}
