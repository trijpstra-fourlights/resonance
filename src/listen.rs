//! How long the current play has actually been listened to, and what that says
//! when it ends.
//!
//! The report of 2026-12-14 (translated from Dutch): "the goal is to get as few
//! skips etc. from the user as possible, and to have the taste playlists played
//! as often as possible". Up to 1.31 the desktop could not see a skip at all:
//! `play_track` wrote every play as `completed: false`, `advance` flipped the
//! in-memory row to `completed` only when the playhead reached the end, nothing
//! of that reached the saved log, and moving on early (Next, Previous, a click
//! on another queue row, another track started, the queue emptied) left no
//! trace. The engine therefore read a skipped track as a half-weight *liking*.
//!
//! This is the small, pure piece the window drives: it is opened when a track
//! starts, `tick`ed with the time that really played (paused time does not
//! count, and a seek does not add the skipped-over part — so dragging the bar
//! to the end is not "listened to the end"), and closed whenever the play ends,
//! however it ends. Closing classifies the play with the engine's own rule
//! (`resonance_taste::classify_listen`, shared with the phone through the FFI)
//! and marks the play's history row `completed` / `skipped`; the window then
//! appends the outcome line to the saved log (`plays::append_outcome`).
//! `ResonanceApp` itself cannot be built in a test (it needs an egui context
//! and a sound card), which is why this lives on its own.

use resonance_taste::{classify_listen, ListenOutcome, PlayEvent};

/// The play that is running now.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenListen {
    /// Catalogue index of the track (the history row's `track_id`).
    pub track_id: usize,
    /// The Qobuz track id, which is what the saved log keys on.
    pub qobuz_id: String,
    /// Unix seconds the play started: the start line's own `at`, so the
    /// outcome line names the same play.
    pub started_at: u64,
    /// Local hour of day the play started (`plays::local_hour`).
    pub hour: Option<u8>,
    /// The track's length, 0 when unknown.
    pub duration_s: u32,
    /// Seconds actually played so far.
    pub listened_s: f32,
}

/// How a play ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClosedListen {
    pub outcome: ListenOutcome,
    /// Whole seconds listened, as written to the outcome line.
    pub listened_s: u32,
}

impl OpenListen {
    pub fn new(
        track_id: usize,
        qobuz_id: String,
        started_at: u64,
        hour: Option<u8>,
        duration_s: u32,
    ) -> Self {
        OpenListen {
            track_id,
            qobuz_id,
            started_at,
            hour,
            duration_s,
            listened_s: 0.0,
        }
    }

    /// Add time that really played. A negative or non-finite step (a clock
    /// hiccup) adds nothing.
    pub fn tick(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 {
            self.listened_s += dt;
        }
    }

    /// End the play: classify it and mark its history row. Answers the
    /// outcome so the caller can save it.
    pub fn close(&self, history: &mut [PlayEvent]) -> ClosedListen {
        // Whole seconds, rounded down: a play is never credited with time it
        // did not get. A frame-stepped play to the end lands a hair under the
        // length, which `COMPLETED_TAIL_S` covers.
        let listened_s = self.listened_s.max(0.0).floor() as u32;
        let outcome = classify_listen(listened_s, self.duration_s);
        mark_outcome(history, self.track_id, outcome);
        ClosedListen { outcome, listened_s }
    }
}

/// Mark the newest real play of `track_id` in `history` with `outcome`.
///
/// "Newest" is the smallest `age_s`, and among equal ages the one furthest
/// down the list — the window appends a fresh play (age 0) at the end, while
/// the restored rows from earlier runs come first. Library-seed rows are never
/// touched (they are not plays). Answers whether a row was marked.
pub fn mark_outcome(history: &mut [PlayEvent], track_id: usize, outcome: ListenOutcome) -> bool {
    let newest = history
        .iter()
        .enumerate()
        .filter(|(_, e)| e.track_id == track_id && !e.is_library_seed())
        // smallest age; among equals the later index (max_by keeps the last
        // of equal keys, so compare on (Reverse(age), index))
        .max_by_key(|(i, e)| (std::cmp::Reverse(e.age_s), *i))
        .map(|(i, _)| i);
    match newest {
        Some(i) => {
            let (completed, skipped) = outcome.flags();
            history[i].completed = completed;
            history[i].skipped = skipped;
            true
        }
        None => false,
    }
}

/// Whether starting `track_id` now is a *restart* of the play that is still
/// open rather than the end of one play and the start of another.
///
/// Review of 2026-12-14: Previous at the head of the queue (or with a track
/// that is not in the queue) and a click on the queue row marked "Current" both
/// start the track that is already playing. Closing the open play there would
/// log it as a skip (a few seconds heard) of a record the person just asked to
/// hear again — a positive gesture read as a negative one, with the track
/// penalty and the artist aversion behind it. So the window keeps the open play
/// running instead (its listened time carries on from the top), writes no new
/// start line, and settles one outcome when that play really ends. A track
/// whose play already closed (it finished, then Previous) is a new play.
pub fn is_restart(open: Option<&OpenListen>, track_id: usize) -> bool {
    open.is_some_and(|l| l.track_id == track_id)
}

/// Keep the in-memory history at most `cap` rows: once it is longer, drop
/// `drop` rows (or as many as needed to get back under `cap`, whichever is
/// more), the oldest real plays first (largest `age_s`; among equal ages the
/// one earlier in the list), then — only if no real play is left to drop — the
/// oldest library seeds. The order of the rows that stay is kept.
///
/// Review of 2026-12-14: up to now `play_track` ran `history.drain(0..500)`
/// once the list passed 2000 rows. After the library is read the list is the
/// restored log *newest first* (`plays::load`, up to `PLAY_ROWS_KEPT` = 2000),
/// then one seed per library track, then this session's plays — so the drain
/// threw away the 500 *newest* restored plays, with exactly the skip and
/// complete outcomes this change exists to learn from. Seeds are kept over
/// real plays because they are the whole library's shape in the profile (and
/// the engine already fades them as real plays grow, `SEED_FADE_PLAYS`).
pub fn trim_history(history: &mut Vec<PlayEvent>, cap: usize, drop: usize) {
    if history.len() <= cap {
        return;
    }
    let drop = drop.max(history.len() - cap).min(history.len());
    // (is a seed, age, index): real plays (false) sort before seeds; then the
    // oldest first, and among equal ages the earlier row first.
    let mut order: Vec<(bool, u64, usize)> = history
        .iter()
        .enumerate()
        .map(|(i, e)| (e.is_library_seed(), e.age_s, i))
        .collect();
    order.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
    let mut gone = vec![false; history.len()];
    for &(_, _, i) in order.iter().take(drop) {
        gone[i] = true;
    }
    let mut i = 0;
    history.retain(|_| {
        let keep = !gone[i];
        i += 1;
        keep
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use resonance_taste::PlaySource;

    fn ev(track_id: usize, age_s: u64, source: PlaySource) -> PlayEvent {
        PlayEvent {
            track_id,
            age_s,
            completed: false,
            source,
            skipped: false,
            local_hour: None,
        }
    }

    fn open(track_id: usize, duration_s: u32) -> OpenListen {
        OpenListen::new(track_id, format!("q{track_id}"), 1_000, Some(20), duration_s)
    }

    #[test]
    fn ticking_adds_only_real_time() {
        let mut l = open(1, 200);
        l.tick(1.5);
        l.tick(-3.0);
        l.tick(f32::NAN);
        l.tick(0.5);
        assert!((l.listened_s - 2.0).abs() < 1e-6, "{}", l.listened_s);
    }

    /// Moving on after a few seconds is a skip, and the play's own row (the
    /// newest one for that track, not an older restored play of the same
    /// record, and never its library seed) says so.
    #[test]
    fn an_early_move_on_is_a_skip_on_the_newest_row() {
        let mut history = vec![
            ev(1, 9_000, PlaySource::Suggestion), // an earlier run's play
            ev(1, 20_000, PlaySource::LibrarySeed),
            ev(2, 0, PlaySource::Library),
            ev(1, 0, PlaySource::Suggestion), // this play
        ];
        let mut l = open(1, 200);
        l.tick(12.0);
        let c = l.close(&mut history);
        assert_eq!(c.outcome, ListenOutcome::Skipped);
        assert_eq!(c.listened_s, 12);
        assert!(history[3].skipped && !history[3].completed);
        assert!(!history[0].skipped, "the older play is left alone");
        assert!(!history[1].skipped, "a seed is not a play");
        assert!(!history[2].skipped);
    }

    #[test]
    fn a_play_to_the_end_is_completed_and_half_way_is_partial() {
        let mut history = vec![ev(5, 0, PlaySource::Suggestion)];
        let mut l = open(5, 200);
        for _ in 0..2000 {
            l.tick(0.1); // a whole track in frame steps
        }
        assert_eq!(l.close(&mut history).outcome, ListenOutcome::Completed);
        assert!(history[0].completed && !history[0].skipped);

        let mut history = vec![ev(5, 0, PlaySource::Suggestion)];
        let mut l = open(5, 200);
        l.tick(130.0);
        let c = l.close(&mut history);
        assert_eq!(c.outcome, ListenOutcome::Partial);
        assert!(!history[0].completed && !history[0].skipped);
    }

    /// A close after an earlier outcome (the same row closed twice) overwrites
    /// it rather than leaving both flags set.
    #[test]
    fn marking_again_replaces_the_flags() {
        let mut history = vec![ev(3, 0, PlaySource::Library)];
        assert!(mark_outcome(&mut history, 3, ListenOutcome::Skipped));
        assert!(mark_outcome(&mut history, 3, ListenOutcome::Completed));
        assert!(history[0].completed && !history[0].skipped);
        assert!(!mark_outcome(&mut history, 99, ListenOutcome::Completed));
        let mut seeds = vec![ev(3, 0, PlaySource::LibrarySeed)];
        assert!(!mark_outcome(&mut seeds, 3, ListenOutcome::Skipped));
    }

    /// Previous at the start of the queue, or a click on the row that is
    /// playing, starts the same track again while its play is still open. That
    /// is a restart, not a skip: the person wants to hear it again.
    #[test]
    fn starting_the_open_track_again_is_a_restart_not_a_new_play() {
        let l = open(7, 200);
        assert!(is_restart(Some(&l), 7));
        assert!(!is_restart(Some(&l), 8), "another track ends the play");
        assert!(!is_restart(None, 7), "a finished play is closed: a replay is a new play");
    }

    /// The in-memory history is capped, and the rows that go are the oldest
    /// real plays, never the newest ones (the restored log sits first in the
    /// list, newest first, so draining the front threw away exactly the latest
    /// skips and completes). Seeds go only when there are no real plays left to
    /// drop; the order of what stays is kept.
    #[test]
    fn trimming_the_history_drops_the_oldest_real_plays_first() {
        // restored newest first, then seeds, then this session (age 0)
        let mut history = vec![
            ev(1, 100, PlaySource::Suggestion),
            ev(2, 200, PlaySource::Library),
            ev(3, 300, PlaySource::Library),
            ev(4, 400, PlaySource::Library),
            ev(9, 50_000, PlaySource::LibrarySeed),
            ev(5, 0, PlaySource::Suggestion),
            ev(6, 0, PlaySource::Suggestion),
        ];
        history[0].skipped = true;
        trim_history(&mut history, 5, 2);
        let kept: Vec<usize> = history.iter().map(|e| e.track_id).collect();
        assert_eq!(kept, vec![1, 2, 9, 5, 6], "the two oldest plays (3, 4) go");
        assert!(history[0].skipped, "the newest restored skip is kept");

        trim_history(&mut history, 5, 2);
        assert_eq!(history.len(), 5, "under the cap nothing goes");

        let mut seeds_only = vec![
            ev(1, 0, PlaySource::Suggestion),
            ev(8, 9_000, PlaySource::LibrarySeed),
            ev(9, 5_000, PlaySource::LibrarySeed),
        ];
        trim_history(&mut seeds_only, 1, 2);
        let kept: Vec<usize> = seeds_only.iter().map(|e| e.track_id).collect();
        assert_eq!(kept, vec![9], "plays first, then the oldest seed");
    }
}
