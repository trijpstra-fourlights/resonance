//! The brakes on the live search: one settled query at a time.
//!
//! The original app's search is a server call behind its own UI, and it has no
//! debounce of its own (the only debouncer in the APK is the crash reporter's).
//! The rebuild's arrangement is the person's own ask — "do not hammer the Qobuz
//! API, use debounce everywhere and cache results" — and it is a small state
//! machine so both copies can share it:
//!
//! * wait [`Throttle::debounce_ms`] after the last edit;
//! * Enter/IME Search sends at once ([`Throttle::submit`]);
//! * never ask about a query shorter than [`Throttle::min_query`];
//! * one request in flight; when it finishes, only the **latest** settled query
//!   is sent, never the ones typed in between;
//! * a cache hit sends nothing.
//!
//! The clock is passed in, so a test can run a whole typing session in
//! microseconds without a window or a network.

use crate::cache::cache_key;

/// The rebuild's own debounce. The package carries no value of its own for the
/// search box, so this is chosen: 300 ms is the pause between two words, and it
/// is short enough that results feel immediate. Marked `estimated` in
/// `mechanics.json`.
pub const DEFAULT_DEBOUNCE_MS: u64 = 300;

/// The shortest query worth a live call. One letter matches almost the whole
/// catalogue.
pub const DEFAULT_MIN_QUERY: usize = 2;

#[derive(Clone, Debug)]
pub struct Throttle {
    debounce_ms: u64,
    min_query: usize,
    edited_at_ms: Option<u64>,
    settled: Option<String>,
    in_flight: Option<String>,
    /// The last query actually sent, so a failure is not retried every frame
    /// while the box sits still.
    sent: Option<String>,
    /// Set by [`Throttle::submit`]: the next due query goes without waiting.
    immediate: bool,
}

impl Default for Throttle {
    fn default() -> Self {
        Throttle::new(DEFAULT_DEBOUNCE_MS, DEFAULT_MIN_QUERY)
    }
}

impl Throttle {
    pub fn new(debounce_ms: u64, min_query: usize) -> Throttle {
        Throttle {
            debounce_ms,
            min_query: min_query.max(1),
            edited_at_ms: None,
            settled: None,
            in_flight: None,
            sent: None,
            immediate: false,
        }
    }

    pub fn debounce_ms(&self) -> u64 {
        self.debounce_ms
    }

    pub fn min_query(&self) -> usize {
        self.min_query
    }

    /// The box changed. The latest edited query replaces whatever was waiting:
    /// the queries typed in between are never sent.
    pub fn edited(&mut self, now_ms: u64, query: &str) {
        let q = query.trim();
        if q.is_empty() {
            self.settled = None;
            self.edited_at_ms = None;
            self.immediate = false;
            return;
        }
        self.edited_at_ms = Some(now_ms);
        self.settled = Some(q.to_string());
        self.immediate = false;
    }

    /// Enter or IME Search: the wait does not apply. The one-request-in-flight
    /// rule still does, so pressing Enter during a request sends afterwards.
    pub fn submit(&mut self, now_ms: u64, query: &str) {
        let q = query.trim();
        if q.is_empty() {
            self.settled = None;
            self.edited_at_ms = None;
            return;
        }
        self.settled = Some(q.to_string());
        self.edited_at_ms = Some(now_ms.saturating_sub(self.debounce_ms));
        self.immediate = true;
    }

    /// Ask whether anything is due. `is_cached` is the cache the caller owns; a
    /// hit clears the waiting query and sends nothing.
    pub fn poll<F>(&mut self, now_ms: u64, is_cached: F) -> Option<String>
    where
        F: FnOnce(&str) -> bool,
    {
        if self.in_flight.is_some() {
            return None;
        }
        let q = self.settled.clone()?;
        let edited_at = self.edited_at_ms?;
        if !self.immediate && now_ms.saturating_sub(edited_at) < self.debounce_ms {
            return None;
        }
        if q.chars().count() < self.min_query {
            self.settled = None;
            self.edited_at_ms = None;
            self.immediate = false;
            return None;
        }
        let key = cache_key(&q);
        if self.sent.as_deref() == Some(key.as_str()) {
            self.settled = None;
            self.edited_at_ms = None;
            self.immediate = false;
            return None;
        }
        if is_cached(&q) {
            self.settled = None;
            self.edited_at_ms = None;
            self.immediate = false;
            return None;
        }
        self.settled = None;
        self.edited_at_ms = None;
        self.immediate = false;
        self.in_flight = Some(q.clone());
        self.sent = Some(key);
        Some(q)
    }

    /// The worker finished (successfully or not). The next `poll` may now send
    /// the latest settled query.
    pub fn finished(&mut self) {
        self.in_flight = None;
    }

    pub fn in_flight(&self) -> Option<&str> {
        self.in_flight.as_deref()
    }

    pub fn is_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    /// The query waiting for its debounce, if any.
    pub fn waiting(&self) -> Option<&str> {
        self.settled.as_deref()
    }

    pub fn has_pending(&self) -> bool {
        self.settled.is_some()
    }

    /// How long until the waiting query is due, for `request_repaint_after`.
    pub fn wait_ms(&self, now_ms: u64) -> Option<u64> {
        let edited_at = self.edited_at_ms?;
        let elapsed = now_ms.saturating_sub(edited_at);
        Some(self.debounce_ms.saturating_sub(elapsed))
    }

    /// Forget the session's "already asked" list — "Clear every cache" does this,
    /// so the same query can be asked again afterwards.
    pub fn forget(&mut self) {
        self.sent = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn never_cached(_: &str) -> bool {
        false
    }

    /// Typing "o", "o/", "o/i" at 100 ms gaps asks once, for the finished word.
    #[test]
    fn typing_a_word_is_one_request() {
        let mut t = Throttle::new(300, 2);
        t.edited(0, "o");
        t.edited(100, "o/");
        t.edited(200, "o/i");
        assert_eq!(t.poll(250, never_cached), None, "not yet");
        assert_eq!(t.poll(500, never_cached).as_deref(), Some("o/i"));
        // While that request is in flight nothing else goes out.
        t.edited(550, "o\\i");
        assert_eq!(t.poll(900, never_cached), None);
        t.finished();
        assert_eq!(t.poll(900, never_cached).as_deref(), Some("o\\i"));
    }

    /// Typing during a request sends only the latest query afterwards, never the
    /// ones typed in between.
    #[test]
    fn only_the_latest_query_goes_after_an_in_flight_request() {
        let mut t = Throttle::new(300, 2);
        t.edited(0, "ne");
        assert_eq!(t.poll(300, never_cached).as_deref(), Some("ne"));
        t.edited(350, "neo");
        t.edited(400, "neon");
        t.edited(450, "neon ");
        assert_eq!(
            t.poll(800, never_cached),
            None,
            "the request is still in flight"
        );
        t.finished();
        assert_eq!(t.poll(800, never_cached).as_deref(), Some("neon"));
        t.finished();
        assert_eq!(t.poll(900, never_cached), None, "nothing else was typed");
    }

    /// Enter sends at once, and a query under two characters never goes out.
    #[test]
    fn enter_is_immediate_and_short_queries_are_local_only() {
        let mut t = Throttle::new(300, 2);
        t.submit(0, "peter gabriel");
        assert_eq!(t.poll(0, never_cached).as_deref(), Some("peter gabriel"));
        t.finished();
        t.edited(10, "p");
        assert_eq!(
            t.poll(10_000, never_cached),
            None,
            "one letter is not a call"
        );
        assert!(!t.has_pending(), "and it is not kept waiting either");
    }

    /// A cache hit sends nothing.
    #[test]
    fn a_cache_hit_asks_nothing() {
        let mut t = Throttle::new(300, 2);
        t.edited(0, "o/i");
        assert_eq!(t.poll(300, |_| true), None);
        assert!(!t.is_in_flight());
    }

    /// The same query is not asked twice in one session.
    #[test]
    fn the_same_query_is_not_sent_twice() {
        let mut t = Throttle::new(300, 2);
        t.edited(0, "neon");
        assert_eq!(t.poll(300, never_cached).as_deref(), Some("neon"));
        t.finished();
        t.edited(400, "neon");
        assert_eq!(t.poll(800, never_cached), None);
        t.forget();
        t.edited(900, "neon");
        assert_eq!(t.poll(1200, never_cached).as_deref(), Some("neon"));
    }

    /// The wait reported for `request_repaint_after` is the rest of the debounce.
    #[test]
    fn the_pending_wait_is_the_rest_of_the_debounce() {
        let mut t = Throttle::new(300, 2);
        assert_eq!(t.wait_ms(0), None);
        t.edited(100, "neon");
        assert_eq!(t.wait_ms(100), Some(300));
        assert_eq!(t.wait_ms(250), Some(150));
        assert_eq!(t.wait_ms(500), Some(0));
    }
}
