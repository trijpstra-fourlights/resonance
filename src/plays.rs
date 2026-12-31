//! What this app played, kept between runs.
//!
//! The original Android app records every play in a `played_track` table and
//! builds its rating and Autoplay queries off those rows (see MECHANICS.md §25,
//! §31). The rebuild keeps the same idea in one append-only file per account:
//! one JSON object per line, written when a track starts. On the next start the
//! rows are matched back to the freshly-read Qobuz library by Qobuz track id,
//! so the taste profile begins where the last session left it instead of at
//! zero.
//!
//! Why a plain file rather than a database: the app has no SQLite dependency,
//! the rows are tiny, and an append cannot corrupt earlier plays. Rows whose
//! track is no longer in the library are simply skipped.
//!
//! **Outcome rows (the report of 2026-12-14).** The person asked for "as few
//! skips as possible, and the taste playlists played as often as possible". Up
//! to 1.31 this file could not say either: the start row was written with
//! `completed: false` and nothing was ever written when the play ended, so a
//! track heard to the end and one skipped after five seconds looked the same on
//! the next start, and the engine read every one of them as a (half-weight)
//! *positive* signal. The file therefore stays append-only — an earlier line is
//! never rewritten, so a crash mid-write still cannot corrupt earlier plays —
//! and gains a second kind of line, written when the play ends:
//!
//! ```text
//! {"track":"123","at":1765700000,"completed":false,"source":"suggestion","hour":21}
//! {"track":"123","at":1765700000,"outcome":"skipped","listened_s":12,"hour":21}
//! ```
//!
//! The outcome line names its play by the start line's own `(track, at)` pair.
//! [`parse_rows`] folds it back into the start row (`completed` / `skipped`,
//! one rule shared with the phone: `resonance_taste::classify_listen`). A file
//! written by an older copy has no outcome lines and reads exactly as before; an
//! outcome line whose start line is missing is ignored. `hour` is the local hour
//! of day the play started (see [`local_hour`]), the time-of-day signal the
//! engine's `TasteProfile::build_for` weighs plays by; a row without it gets it
//! recomputed from `at` on load.

use resonance_taste::{ListenOutcome, PlayEvent, PlaySource};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many rows are read back. The original's own query pages are far smaller
/// (250 for the rating history, 300 in the listened window); a few thousand
/// rows is plenty of history and keeps the file small. Counted in *plays*
/// (start rows) after the outcome rows have been folded in, so writing an
/// outcome line per play does not halve the history kept.
pub const PLAY_ROWS_KEPT: usize = 2000;

#[derive(Clone, Debug, PartialEq)]
pub struct PlayRow {
    /// The Qobuz track id, not an index into any catalogue.
    pub track: String,
    /// Unix seconds when the track started.
    pub at: u64,
    pub completed: bool,
    /// `library`, `suggestion`, `search` — see `taste::PlaySource`.
    pub source: String,
    /// Moved on early (`ListenOutcome::Skipped`). Always false for a row an
    /// older copy wrote: it never recorded how a play ended.
    pub skipped: bool,
    /// How the play ended, when an outcome line was written for it (or the
    /// start row itself already said `completed: true`, which the phone's copy
    /// of this log can). `None` = not known: an older row, or the play that was
    /// still running when the program stopped.
    pub outcome: Option<ListenOutcome>,
    /// Local hour of day (0..=23) the play started, if known.
    pub hour: Option<u8>,
}

pub fn now_unix() -> u64 {
    // A `--fixture` run tells every age against the sample's frozen clock.
    if let Some(now) = crate::fixture::now_unix() {
        return now;
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The local hour of day (0..=23) at a unix time, for the engine's
/// time-of-day signal (`resonance_taste::time_of_day_factor`; the report of
/// 2026-12-14 asked the taste playlist to "adapt better to the time of day").
///
/// The engine stays clock-free and zone-free on purpose; the zone is the
/// computer's, so it is read here. On Unix that is libc's `localtime_r` (the
/// `libc` crate is already a Unix-only dependency, for the audio thread's
/// priority), which honours `TZ` and `/etc/localtime` including summer time.
/// Elsewhere (Windows) there is no zone reader without a new dependency, so
/// the hour is `None` and the engine simply weighs every play the same — the
/// behaviour before the time-of-day signal existed, never a wrong hour.
#[cfg(unix)]
pub fn local_hour(unix_s: u64) -> Option<u8> {
    if let Some(hour) = crate::fixture::local_hour(unix_s) {
        return hour;
    }
    let t: libc::time_t = libc::time_t::try_from(unix_s).ok()?;
    // SAFETY: `tm` is plain old data; `localtime_r` writes into it and returns
    // null on failure, and is the re-entrant form (no shared static buffer).
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
    if !ok || !(0..=23).contains(&tm.tm_hour) {
        return None;
    }
    Some(tm.tm_hour as u8)
}

#[cfg(not(unix))]
pub fn local_hour(unix_s: u64) -> Option<u8> {
    if let Some(hour) = crate::fixture::local_hour(unix_s) {
        return hour;
    }
    None
}

/// The local day number (days since the Unix epoch, in local time) at `unix_s`,
/// matching Android's `localDayOf` so `variety_seed` stays aligned with
/// `local_hour` instead of mixing UTC day with local hour. In a `--fixture`
/// run returns the UTC day so screenshots stay timezone-independent.
#[cfg(unix)]
pub fn local_day(unix_s: u64) -> u64 {
    if crate::fixture::now_unix().is_some() {
        return unix_s / 86_400;
    }
    let Ok(t) = libc::time_t::try_from(unix_s) else {
        return unix_s / 86_400;
    };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
    if !ok {
        return unix_s / 86_400;
    }
    let shifted = (unix_s as i128) + (tm.tm_gmtoff as i128);
    shifted.div_euclid(86_400).max(0) as u64
}

#[cfg(not(unix))]
pub fn local_day(unix_s: u64) -> u64 {
    unix_s / 86_400
}

/// `<data>/resonance/plays-<user>.jsonl` — the play-history folder for this
/// platform (see `paths`).
pub fn path(user_id: &str) -> PathBuf {
    let safe: String = user_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    crate::paths::data_dir().join(format!("plays-{safe}.jsonl"))
}

/// The line written when a track starts. `completed` is always false here (the
/// play has not ended); [`outcome_line`] says how it ended.
pub fn start_line(track: &str, at: u64, source: &str, hour: Option<u8>) -> String {
    let mut line = format!(
        "{{\"track\":{},\"at\":{},\"completed\":false,\"source\":{}",
        json_string(track),
        at,
        json_string(source)
    );
    if let Some(h) = hour {
        line.push_str(&format!(",\"hour\":{h}"));
    }
    line.push_str("}\n");
    line
}

/// The line written when a play ends, naming its start line by `(track, at)`.
pub fn outcome_line(
    track: &str,
    at: u64,
    outcome: ListenOutcome,
    listened_s: u32,
    hour: Option<u8>,
) -> String {
    let mut line = format!(
        "{{\"track\":{},\"at\":{},\"outcome\":{},\"listened_s\":{}",
        json_string(track),
        at,
        json_string(outcome.key()),
        listened_s
    );
    if let Some(h) = hour {
        line.push_str(&format!(",\"hour\":{h}"));
    }
    line.push_str("}\n");
    line
}

fn append_line(user_id: &str, line: &str) {
    let file_path = path(user_id);
    if let Some(parent) = file_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file_path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Record one play as it starts. Failure is silent: a music app must keep
/// playing even if the disk is full or the folder is read-only. `at` is handed
/// in (rather than read here) so the caller can name the same play again in
/// its outcome line.
pub fn append(user_id: &str, track: &str, at: u64, source: &str, hour: Option<u8>) {
    if track.is_empty() {
        return;
    }
    append_line(user_id, &start_line(track, at, source, hour));
}

/// Record how a play ended (see the module note). Silent on failure, like
/// [`append`].
pub fn append_outcome(
    user_id: &str,
    track: &str,
    at: u64,
    outcome: ListenOutcome,
    listened_s: u32,
    hour: Option<u8>,
) {
    if track.is_empty() {
        return;
    }
    append_line(user_id, &outcome_line(track, at, outcome, listened_s, hour));
}

/// Read a play log's text: start rows, with every outcome line folded into the
/// start row it names (the last outcome line for a play wins), newest first,
/// capped at [`PLAY_ROWS_KEPT`]. Pure, so the merge is tested without a file.
pub fn parse_rows(text: &str) -> Vec<PlayRow> {
    let mut rows: Vec<PlayRow> = Vec::new();
    // (track, at) → the last outcome written for that play
    let mut outcomes: std::collections::HashMap<(String, u64), ListenOutcome> =
        std::collections::HashMap::new();
    for line in text.lines() {
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let track = match v.get("track").and_then(|t| t.as_str()) {
            Some(t) => t.to_string(),
            None => continue,
        };
        let at = v.get("at").and_then(|a| a.as_u64()).unwrap_or(0);
        let hour = v
            .get("hour")
            .and_then(|h| h.as_u64())
            .filter(|h| *h <= 23)
            .map(|h| h as u8);
        if let Some(word) = v.get("outcome").and_then(|o| o.as_str()) {
            if let Some(o) = ListenOutcome::from_key(word) {
                outcomes.insert((track, at), o);
            }
            continue;
        }
        let completed = v.get("completed").and_then(|c| c.as_bool()).unwrap_or(false);
        rows.push(PlayRow {
            track,
            at,
            completed,
            source: v
                .get("source")
                .and_then(|s| s.as_str())
                .unwrap_or("library")
                .to_string(),
            skipped: v.get("skipped").and_then(|c| c.as_bool()).unwrap_or(false),
            // An older row that already says `completed: true` is a known
            // outcome; one that says false says nothing (the desktop wrote
            // false at the start of every play).
            outcome: if completed { Some(ListenOutcome::Completed) } else { None },
            hour,
        });
    }
    for r in &mut rows {
        if let Some(o) = outcomes.get(&(r.track.clone(), r.at)) {
            let (completed, skipped) = o.flags();
            r.completed = completed;
            r.skipped = skipped;
            r.outcome = Some(*o);
        }
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.at));
    rows.truncate(PLAY_ROWS_KEPT);
    rows
}

/// The saved rows, newest first, capped at [`PLAY_ROWS_KEPT`]. A row without a
/// stored hour gets it from its own start time.
pub fn load(user_id: &str) -> Vec<PlayRow> {
    let text = match std::fs::read_to_string(path(user_id)) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    let mut rows = parse_rows(&text);
    for r in &mut rows {
        if r.hour.is_none() {
            r.hour = local_hour(r.at);
        }
    }
    rows
}

/// One saved row as the engine's `PlayEvent`, for the catalogue index
/// `track_id` it was matched to: its age from `now`, its outcome flags and its
/// hour of day. One mapping for the window's restore and `--suggest-check`.
pub fn to_event(row: &PlayRow, track_id: usize, now: u64) -> PlayEvent {
    PlayEvent {
        track_id,
        age_s: now.saturating_sub(row.at),
        completed: row.completed,
        source: PlaySource::from_key(&row.source),
        skipped: row.skipped,
        local_hour: row.hour.filter(|h| *h <= 23),
    }
}

/// Match saved rows back to a catalogue, given each catalogue index's Qobuz
/// track id in order, and turn them into the engine's `PlayEvent`s (newest
/// first, as the rows come). A Qobuz id held twice maps to its first index.
///
/// Only rows whose track lands at index `from_index` or later are kept: 0 for
/// the restore after the library is read, and the catalogue's old length after
/// an upstream pull, so plays of the records that pull just brought back are
/// restored too — up to 1.31 those plays were dropped on every start, because
/// the restore ran before any upstream record was in the catalogue (the report
/// of 2026-12-14: a taste-playlist play is mostly of such a record).
pub fn restore_events<'a>(
    rows: &[PlayRow],
    qobuz_ids: impl IntoIterator<Item = &'a str>,
    from_index: usize,
    now: u64,
) -> Vec<PlayEvent> {
    let mut index: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (i, q) in qobuz_ids.into_iter().enumerate() {
        index.entry(q).or_insert(i);
    }
    rows.iter()
        .filter_map(|r| {
            let id = *index.get(r.track.as_str())?;
            (id >= from_index).then(|| to_event(r, id, now))
        })
        .collect()
}

fn json_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

// ── --taste-stats ───────────────────────────────────────────────────────────

/// How a set of plays ended. `plays` counts every start row; `judged` only the
/// ones whose outcome is known, which is what the rates are taken over — an
/// older row (written before outcomes were kept) says nothing about a skip, and
/// counting it as "not skipped" would flatter the numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutcomeCounts {
    pub plays: usize,
    pub judged: usize,
    pub completed: usize,
    pub partial: usize,
    pub skipped: usize,
}

impl OutcomeCounts {
    fn add(&mut self, row: &PlayRow) {
        self.plays += 1;
        if let Some(o) = row.outcome {
            self.judged += 1;
            match o {
                ListenOutcome::Completed => self.completed += 1,
                ListenOutcome::Partial => self.partial += 1,
                ListenOutcome::Skipped => self.skipped += 1,
            }
        }
    }

    fn rate(&self, n: usize) -> Option<f32> {
        if self.judged == 0 {
            None
        } else {
            Some(n as f32 / self.judged as f32)
        }
    }

    /// Skipped plays over judged plays; `None` with nothing judged.
    pub fn skip_rate(&self) -> Option<f32> {
        self.rate(self.skipped)
    }

    /// Completed plays over judged plays; `None` with nothing judged.
    pub fn completion_rate(&self) -> Option<f32> {
        self.rate(self.completed)
    }
}

/// The four blocks of the day `--taste-stats` splits by, `[start, end)` local
/// hours. Wide enough that a few weeks of listening fills each one.
pub const DAY_BLOCKS: [(&str, u8, u8); 4] = [
    ("night", 0, 6),
    ("morning", 6, 12),
    ("afternoon", 12, 18),
    ("evening", 18, 24),
];

/// One split: every play, the ones started from a taste surface (source
/// `suggestion`: For you, the wheel, a taste playlist) and the ones started
/// from the library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceSplit {
    pub all: OutcomeCounts,
    pub suggestion: OutcomeCounts,
    pub library: OutcomeCounts,
}

impl SourceSplit {
    fn add(&mut self, row: &PlayRow) {
        self.all.add(row);
        match PlaySource::from_key(&row.source) {
            PlaySource::Suggestion => self.suggestion.add(row),
            PlaySource::Library => self.library.add(row),
            _ => {}
        }
    }

    /// The share of plays started from a taste surface; `None` with no plays.
    pub fn suggestion_share(&self) -> Option<f32> {
        if self.all.plays == 0 {
            None
        } else {
            Some(self.suggestion.plays as f32 / self.all.plays as f32)
        }
    }
}

/// What `--taste-stats` reports: the whole log, and the same split per block of
/// the day ([`DAY_BLOCKS`]). Rows without an hour count in `total` only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TasteStats {
    pub total: SourceSplit,
    pub blocks: [SourceSplit; 4],
}

/// Aggregate the saved rows into [`TasteStats`]. Pure.
pub fn taste_stats(rows: &[PlayRow]) -> TasteStats {
    let mut stats = TasteStats::default();
    for r in rows {
        stats.total.add(r);
        if let Some(h) = r.hour {
            if let Some(i) = DAY_BLOCKS.iter().position(|(_, from, to)| h >= *from && h < *to) {
                stats.blocks[i].add(r);
            }
        }
    }
    stats
}

fn pct(v: Option<f32>) -> String {
    match v {
        Some(x) => format!("{:.0}%", x * 100.0),
        None => "—".to_string(),
    }
}

fn split_lines(out: &mut String, label: &str, s: &SourceSplit) {
    out.push_str(&format!(
        "  {label:<16} {:>5} plays · {} from taste surfaces · completed {} · skip rate: taste {} ({} judged) vs library {} ({} judged)\n",
        s.all.plays,
        pct(s.suggestion_share()),
        pct(s.all.completion_rate()),
        pct(s.suggestion.skip_rate()),
        s.suggestion.judged,
        pct(s.library.skip_rate()),
        s.library.judged,
    ));
}

/// The text `--taste-stats` prints. Pure.
pub fn stats_report(stats: &TasteStats) -> String {
    let mut out = String::new();
    out.push_str("Resonance — how the taste playlists are doing\n");
    out.push_str(
        "  the goal (the report of 2026-12-14): as few skips as possible, and the taste playlists played as often as possible\n",
    );
    out.push_str(&format!(
        "  {} plays in the log, {} with a recorded outcome (completed {}, partial {}, skipped {})\n\n",
        stats.total.all.plays,
        stats.total.all.judged,
        stats.total.all.completed,
        stats.total.all.partial,
        stats.total.all.skipped,
    ));
    split_lines(&mut out, "all day", &stats.total);
    for (i, (name, from, to)) in DAY_BLOCKS.iter().enumerate() {
        split_lines(&mut out, &format!("{name} {from:02}–{to:02}"), &stats.blocks[i]);
    }
    out.push_str(
        "\n  a skip is a play left before 30 s or before half the track; completed is 85% or the last 10 s (resonance_taste::classify_listen)\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(track: &str, at: u64, source: &str, outcome: Option<ListenOutcome>, hour: Option<u8>) -> PlayRow {
        let (completed, skipped) = outcome.map(|o| o.flags()).unwrap_or((false, false));
        PlayRow {
            track: track.to_string(),
            at,
            completed,
            source: source.to_string(),
            skipped,
            outcome,
            hour,
        }
    }

    #[test]
    fn rows_parse_and_sort_newest_first() {
        let text = "{\"track\":\"1\",\"at\":10,\"completed\":false,\"source\":\"library\"}\n\
                    {\"track\":\"2\",\"at\":20,\"completed\":true,\"source\":\"suggestion\"}\n";
        let rows = parse_rows(text);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].track, "2");
        assert!(rows[0].completed);
        assert_eq!(rows[0].outcome, Some(ListenOutcome::Completed), "an older completed row is a known outcome");
        assert_eq!(rows[1].outcome, None, "an older row without an outcome says nothing");
        assert!(!rows[1].skipped);
        assert_eq!(rows[1].hour, None);
    }

    /// The outcome line is folded into the start row it names, so a skip and a
    /// finished play are told apart on the next start (the report of
    /// 2026-12-14), and the file stays append-only.
    #[test]
    fn outcome_rows_merge_into_their_start_rows() {
        let mut text = String::new();
        text.push_str(&start_line("a", 100, "suggestion", Some(21)));
        text.push_str(&start_line("b", 200, "library", Some(22)));
        text.push_str(&start_line("a", 300, "suggestion", None));
        text.push_str(&outcome_line("a", 100, ListenOutcome::Skipped, 12, Some(21)));
        text.push_str(&outcome_line("b", 200, ListenOutcome::Completed, 240, Some(22)));
        // a second outcome line for the same play: the last one wins
        text.push_str(&outcome_line("a", 300, ListenOutcome::Skipped, 3, None));
        text.push_str(&outcome_line("a", 300, ListenOutcome::Partial, 120, None));
        // an outcome whose start line is missing is ignored
        text.push_str(&outcome_line("zzz", 999, ListenOutcome::Completed, 200, None));
        let rows = parse_rows(&text);
        assert_eq!(rows.len(), 3, "outcome lines are not plays: {rows:?}");
        assert_eq!(rows[0].track, "a");
        assert_eq!(rows[0].at, 300);
        assert_eq!(rows[0].outcome, Some(ListenOutcome::Partial));
        assert!(!rows[0].completed && !rows[0].skipped);
        assert_eq!(rows[1].track, "b");
        assert!(rows[1].completed && !rows[1].skipped);
        assert_eq!(rows[1].hour, Some(22));
        assert_eq!(rows[2].track, "a");
        assert!(rows[2].skipped && !rows[2].completed);
        assert_eq!(rows[2].source, "suggestion");
        assert_eq!(rows[2].hour, Some(21));
    }

    #[test]
    fn a_broken_line_is_skipped_and_the_rest_still_reads() {
        let mut text = String::from("not json\n{\"at\":5}\n");
        text.push_str(&start_line("x", 50, "search", None));
        let rows = parse_rows(&text);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source, "search");
    }

    #[test]
    fn the_cap_counts_plays_not_outcome_lines() {
        let mut text = String::new();
        for i in 0..(PLAY_ROWS_KEPT as u64 + 10) {
            text.push_str(&start_line("t", i, "library", None));
            text.push_str(&outcome_line("t", i, ListenOutcome::Completed, 200, None));
        }
        let rows = parse_rows(&text);
        assert_eq!(rows.len(), PLAY_ROWS_KEPT);
        assert!(rows.iter().all(|r| r.completed), "every kept play keeps its outcome");
        assert_eq!(rows[0].at, PLAY_ROWS_KEPT as u64 + 9, "the newest are kept");
    }

    #[test]
    fn a_saved_row_becomes_the_engines_play_event() {
        let r = row("1", 1_000, "suggestion", Some(ListenOutcome::Skipped), Some(7));
        let e = to_event(&r, 42, 1_600);
        assert_eq!(e.track_id, 42);
        assert_eq!(e.age_s, 600);
        assert!(e.skipped);
        assert!(!e.completed);
        assert_eq!(e.source, PlaySource::Suggestion);
        assert_eq!(e.local_hour, Some(7));
        // a row from the future (a clock moved back) is age 0, not a wrap
        assert_eq!(to_event(&r, 1, 10).age_s, 0);
        let done = row("1", 1_000, "library", Some(ListenOutcome::Completed), None);
        let e = to_event(&done, 1, 1_000);
        assert!(e.completed && !e.skipped);
        assert_eq!(e.local_hour, None);
    }

    #[test]
    fn saved_plays_are_restored_from_a_catalogue_index_on() {
        let rows = vec![
            row("up", 900, "suggestion", Some(ListenOutcome::Completed), Some(9)),
            row("lib", 800, "library", None, None),
            row("gone", 700, "library", None, None),
            row("lib", 600, "library", Some(ListenOutcome::Skipped), None),
        ];
        // the library alone: "up" is not in the catalogue yet
        let first = restore_events(&rows, ["lib", "other", "lib"], 0, 1_000);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].track_id, 0, "a Qobuz id held twice maps to its first index");
        assert_eq!(first[0].age_s, 200);
        assert!(first[1].skipped);
        // an upstream pull appended "up" at index 3: only it is new
        let later = restore_events(&rows, ["lib", "other", "lib", "up"], 3, 1_000);
        assert_eq!(later.len(), 1);
        assert_eq!(later[0].track_id, 3);
        assert!(later[0].completed);
        assert_eq!(later[0].source, PlaySource::Suggestion);
        assert_eq!(later[0].local_hour, Some(9));
    }

    #[test]
    fn the_local_hour_is_an_hour_of_the_day() {
        let now = now_unix();
        for t in [0u64, 1_705_320_000, now, now + 86_400 * 180] {
            if let Some(h) = local_hour(t) {
                assert!(h <= 23, "{h} is not an hour");
            }
        }
        #[cfg(unix)]
        {
            // On Unix the zone is read, so there is an answer, and an hour
            // later (away from a summer-time change) is the next hour.
            let h = local_hour(1_705_320_000).expect("unix reads the local zone");
            let h2 = local_hour(1_705_320_000 + 3_600).unwrap();
            assert_eq!(h2, (h + 1) % 24);
            // a whole day later is the same hour (mid-January, no change)
            assert_eq!(local_hour(1_705_320_000 + 86_400), Some(h));
        }
    }

    /// `--taste-stats`: rates over judged plays only, split by source and by
    /// block of the day.
    #[test]
    fn taste_stats_split_by_source_and_block_of_the_day() {
        use ListenOutcome::*;
        let rows = vec![
            row("1", 1, "suggestion", Some(Completed), Some(21)),
            row("2", 2, "suggestion", Some(Skipped), Some(22)),
            row("3", 3, "suggestion", Some(Completed), Some(8)),
            row("4", 4, "suggestion", None, Some(8)),
            row("5", 5, "library", Some(Skipped), Some(8)),
            row("6", 6, "library", Some(Partial), Some(3)),
            row("7", 7, "search", Some(Completed), None),
        ];
        let s = taste_stats(&rows);
        assert_eq!(s.total.all.plays, 7);
        assert_eq!(s.total.all.judged, 6);
        assert_eq!(s.total.all.completed, 3);
        assert_eq!(s.total.all.partial, 1);
        assert_eq!(s.total.all.skipped, 2);
        assert_eq!(s.total.suggestion.plays, 4);
        assert_eq!(s.total.suggestion.judged, 3);
        assert!((s.total.suggestion.skip_rate().unwrap() - 1.0 / 3.0).abs() < 1e-6);
        assert!((s.total.library.skip_rate().unwrap() - 0.5).abs() < 1e-6);
        assert!((s.total.all.completion_rate().unwrap() - 0.5).abs() < 1e-6);
        assert!((s.total.suggestion_share().unwrap() - 4.0 / 7.0).abs() < 1e-6);
        // blocks: night 0-6, morning 6-12, afternoon 12-18, evening 18-24
        assert_eq!(s.blocks[0].all.plays, 1);
        assert_eq!(s.blocks[0].library.partial, 1);
        assert_eq!(s.blocks[1].all.plays, 3);
        assert_eq!(s.blocks[1].suggestion.plays, 2);
        assert_eq!(s.blocks[1].library.skipped, 1);
        assert_eq!(s.blocks[2], SourceSplit::default());
        assert_eq!(s.blocks[3].suggestion.plays, 2);
        assert!((s.blocks[3].suggestion.skip_rate().unwrap() - 0.5).abs() < 1e-6);
        // the row with no hour counts in the total only
        let in_blocks: usize = s.blocks.iter().map(|b| b.all.plays).sum();
        assert_eq!(in_blocks, 6);
        // nothing judged → no rate rather than 0 %
        assert_eq!(OutcomeCounts::default().skip_rate(), None);
        assert_eq!(SourceSplit::default().suggestion_share(), None);
        let text = stats_report(&s);
        assert!(text.contains("7 plays in the log, 6 with a recorded outcome"), "{text}");
        assert!(text.contains("evening 18–24"), "{text}");
        assert!(text.contains("taste 33%"), "{text}");
    }
}
