//! Shared polite transport state machines and tiered cache policies.
//!
//! Pure, IO-free, clock-injected (`now_ms` / `now_s`) state machines shared
//! identically by the desktop app and the Android app (via `taste-ffi`):
//!
//! * [`HostRateLimiter`] — per-host max concurrency, minimum request interval,
//!   `Retry-After` / `X-RateLimit-Remaining` / `X-RateLimit-Reset-In` handling,
//!   exponential backoff, and an integrated [`CircuitBreaker`].
//! * [`CircuitBreaker`] — trips on `429`/`503` or 3 consecutive `5xx`/network
//!   errors, holding live calls off for 5–10 minutes while callers fall back to
//!   cached data, then probing in half-open state.
//! * [`PullBudget`] — hard per-refresh cap on live cache misses (default 20 for
//!   Qobuz discovery). Cache hits never consume budget.
//! * [`CacheTiers`] — single source of truth for per-namespace positive TTLs,
//!   negative-cache TTLs, and max-entry caps.
//! * [`cache_filename_hex`] — pure FIPS 180-4 SHA-256 truncated to 128 bits
//!   (32 lowercase hex chars), used identically on desktop and Android so cache
//!   filenames never collide (replacing Android's 32-bit `String.hashCode()`).
//!
//! All numeric choices here are this rebuild's own (`estimated` in
//! `mechanics.json`).

use serde::{Deserialize, Serialize};

use crate::cache::cache_key;

// ── Host politeness constants (estimated; see mechanics.json) ────────────────

/// Maximum simultaneous discovery requests against Qobuz.
pub const QOBUZ_DISCOVERY_MAX_CONCURRENCY: u32 = 3;
/// Minimum spacing between Qobuz discovery requests (ms).
pub const QOBUZ_DISCOVERY_MIN_INTERVAL_MS: u64 = 200;
/// Maximum live cache misses allowed during a single Qobuz discovery refresh.
pub const QOBUZ_REFRESH_MISS_BUDGET: u32 = 20;

/// Maximum simultaneous requests against ListenBrainz.
pub const LISTENBRAINZ_MAX_CONCURRENCY: u32 = 1;
/// Minimum spacing between ListenBrainz requests (1 req/s).
pub const LISTENBRAINZ_MIN_INTERVAL_MS: u64 = 1_000;

/// Maximum simultaneous requests against MusicBrainz.
pub const MUSICBRAINZ_MAX_CONCURRENCY: u32 = 1;
/// Minimum spacing between MusicBrainz requests (1 req / 1.15s — safely inside
/// the documented 1 req/s limit).
pub const MUSICBRAINZ_MIN_INTERVAL_MS: u64 = 1_150;

/// Consecutive `5xx` or transport errors required to trip the circuit breaker.
pub const CIRCUIT_BREAKER_FAILURE_THRESHOLD: u32 = 3;
/// Cooldown duration (ms) after 3 consecutive `5xx` errors or a `503` (5 min).
pub const CIRCUIT_BREAKER_OPEN_MS: u64 = 5 * 60 * 1_000;
/// Cooldown duration (ms) after HTTP `429 Too Many Requests` (10 min).
pub const CIRCUIT_BREAKER_RATE_LIMIT_OPEN_MS: u64 = 10 * 60 * 1_000;
/// Upper clamp on a server-supplied `Retry-After` / `X-RateLimit-Reset-In` (1 hour).
pub const MAX_RETRY_AFTER_MS: u64 = 60 * 60 * 1_000;

// ── Cache tier durations (seconds) ───────────────────────────────────────────

const HOUR_S: u64 = 3_600;
const DAY_S: u64 = 86_400;

pub const TTL_90_DAYS_S: u64 = 90 * DAY_S;
pub const TTL_30_DAYS_S: u64 = 30 * DAY_S;
pub const TTL_14_DAYS_S: u64 = 14 * DAY_S;
pub const TTL_7_DAYS_S: u64 = 7 * DAY_S;
pub const TTL_24_HOURS_S: u64 = DAY_S;
pub const TTL_6_HOURS_S: u64 = 6 * HOUR_S;

// ── Host policy & rate limiter ───────────────────────────────────────────────

/// Upstream host classes with distinct politeness rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HostKind {
    QobuzDiscovery,
    ListenBrainz,
    MusicBrainz,
}

/// Static rate-limiting and backoff parameters for one upstream host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostRatePolicy {
    pub max_concurrency: u32,
    pub min_interval_ms: u64,
    pub base_backoff_ms: u64,
    pub max_backoff_ms: u64,
    pub default_miss_budget: u32,
}

impl HostKind {
    pub const fn policy(self) -> HostRatePolicy {
        match self {
            HostKind::QobuzDiscovery => HostRatePolicy {
                max_concurrency: QOBUZ_DISCOVERY_MAX_CONCURRENCY,
                min_interval_ms: QOBUZ_DISCOVERY_MIN_INTERVAL_MS,
                base_backoff_ms: 500,
                max_backoff_ms: 30_000,
                default_miss_budget: QOBUZ_REFRESH_MISS_BUDGET,
            },
            HostKind::ListenBrainz => HostRatePolicy {
                max_concurrency: LISTENBRAINZ_MAX_CONCURRENCY,
                min_interval_ms: LISTENBRAINZ_MIN_INTERVAL_MS,
                base_backoff_ms: 1_000,
                max_backoff_ms: 60_000,
                default_miss_budget: 20,
            },
            HostKind::MusicBrainz => HostRatePolicy {
                max_concurrency: MUSICBRAINZ_MAX_CONCURRENCY,
                min_interval_ms: MUSICBRAINZ_MIN_INTERVAL_MS,
                base_backoff_ms: 1_500,
                max_backoff_ms: 60_000,
                default_miss_budget: 10,
            },
        }
    }
}

/// Current state of a [`CircuitBreaker`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CircuitState {
    Closed,
    Open,
    HalfOpen,
}

/// Result of asking [`HostRateLimiter::try_acquire`] for a request slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AcquireOutcome {
    /// Slot granted; caller must call `release_*` when the request completes.
    Granted,
    /// Caller should sleep `wait_ms` and call `try_acquire` again.
    Wait { wait_ms: u64 },
    /// Circuit breaker is open; caller should skip live calls and use cache.
    CircuitOpen { retry_after_ms: u64 },
}

/// Parse a numeric `Retry-After` or `X-RateLimit-Reset-In` header (integer or
/// fractional seconds) into milliseconds, clamped to `[0, MAX_RETRY_AFTER_MS]`.
pub fn parse_seconds_header_ms(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(secs.saturating_mul(1_000).min(MAX_RETRY_AFTER_MS));
    }
    if let Ok(secs) = trimmed.parse::<f64>() {
        if secs.is_finite() && secs >= 0.0 {
            let ms = (secs * 1_000.0).ceil() as u64;
            return Some(ms.min(MAX_RETRY_AFTER_MS));
        }
    }
    None
}

/// Parse `X-RateLimit-Remaining` into an integer count.
pub fn parse_remaining_header(raw: &str) -> Option<u32> {
    raw.trim().parse::<u32>().ok()
}

/// Pure per-host circuit breaker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CircuitBreaker {
    consecutive_failures: u32,
    open_until_ms: Option<u64>,
    half_open_probe_in_flight: bool,
    failure_threshold: u32,
    open_ms: u64,
    rate_limit_open_ms: u64,
}

impl Default for CircuitBreaker {
    fn default() -> Self {
        Self::new()
    }
}

impl CircuitBreaker {
    pub const fn new() -> Self {
        Self {
            consecutive_failures: 0,
            open_until_ms: None,
            half_open_probe_in_flight: false,
            failure_threshold: CIRCUIT_BREAKER_FAILURE_THRESHOLD,
            open_ms: CIRCUIT_BREAKER_OPEN_MS,
            rate_limit_open_ms: CIRCUIT_BREAKER_RATE_LIMIT_OPEN_MS,
        }
    }

    pub const fn with_thresholds(
        failure_threshold: u32,
        open_ms: u64,
        rate_limit_open_ms: u64,
    ) -> Self {
        Self {
            consecutive_failures: 0,
            open_until_ms: None,
            half_open_probe_in_flight: false,
            failure_threshold: if failure_threshold == 0 {
                1
            } else {
                failure_threshold
            },
            open_ms,
            rate_limit_open_ms,
        }
    }

    pub fn state(&self, now_ms: u64) -> CircuitState {
        match self.open_until_ms {
            None => CircuitState::Closed,
            Some(until) if now_ms < until => CircuitState::Open,
            Some(_) => CircuitState::HalfOpen,
        }
    }

    pub fn retry_after_ms(&self, now_ms: u64) -> u64 {
        self.open_until_ms
            .map(|until| until.saturating_sub(now_ms))
            .unwrap_or(0)
    }

    /// Ask whether a request may proceed right now. In `HalfOpen`, only one
    /// probe request is allowed at a time.
    pub fn try_enter(&mut self, now_ms: u64) -> Result<(), u64> {
        match self.state(now_ms) {
            CircuitState::Closed => Ok(()),
            CircuitState::Open => Err(self.retry_after_ms(now_ms).max(1)),
            CircuitState::HalfOpen => {
                if self.half_open_probe_in_flight {
                    // Another probe is already running; wait briefly.
                    Err(250)
                } else {
                    self.half_open_probe_in_flight = true;
                    Ok(())
                }
            }
        }
    }

    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.open_until_ms = None;
        self.half_open_probe_in_flight = false;
    }

    /// Record an HTTP status code and optional server-provided `Retry-After` (ms).
    pub fn record_status(&mut self, status: u16, now_ms: u64, retry_after_ms: Option<u64>) {
        self.half_open_probe_in_flight = false;
        match status {
            200..=399 => self.record_success(),
            429 => {
                let dur = self
                    .rate_limit_open_ms
                    .max(retry_after_ms.unwrap_or(0));
                self.open_until_ms = Some(now_ms.saturating_add(dur));
                self.consecutive_failures = self.failure_threshold;
            }
            503 => {
                let dur = self.open_ms.max(retry_after_ms.unwrap_or(0));
                self.open_until_ms = Some(now_ms.saturating_add(dur));
                self.consecutive_failures = self.failure_threshold;
            }
            500..=599 => {
                self.record_transient_failure(now_ms, retry_after_ms);
            }
            _ => {
                // Ordinary 4xx (e.g. 404 Not Found) means the server is healthy.
                self.consecutive_failures = 0;
                self.open_until_ms = None;
            }
        }
    }

    /// Record a transport/timeout failure.
    pub fn record_network_error(&mut self, now_ms: u64) {
        self.half_open_probe_in_flight = false;
        self.record_transient_failure(now_ms, None);
    }

    fn record_transient_failure(&mut self, now_ms: u64, retry_after_ms: Option<u64>) {
        let was_half_open = self.open_until_ms.is_some();
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if was_half_open || self.consecutive_failures >= self.failure_threshold {
            let dur = self.open_ms.max(retry_after_ms.unwrap_or(0));
            self.open_until_ms = Some(now_ms.saturating_add(dur));
        }
    }

    pub fn reset(&mut self) {
        self.consecutive_failures = 0;
        self.open_until_ms = None;
        self.half_open_probe_in_flight = false;
    }

    /// Release an in-flight half-open probe when the caller aborts/panics before
    /// receiving a response, without altering failure streaks.
    pub fn cancel_half_open_probe(&mut self) {
        self.half_open_probe_in_flight = false;
    }
}

/// Per-host rate limiter combining concurrency cap, minimum spacing,
/// rate-limit headers, exponential backoff, and a [`CircuitBreaker`].
#[derive(Clone, Debug)]
pub struct HostRateLimiter {
    policy: HostRatePolicy,
    in_flight: u32,
    next_allowed_ms: u64,
    backoff_step: u32,
    circuit: CircuitBreaker,
}

impl HostRateLimiter {
    pub const fn for_host(host: HostKind) -> Self {
        Self::new(host.policy())
    }

    pub const fn new(policy: HostRatePolicy) -> Self {
        Self {
            policy,
            in_flight: 0,
            next_allowed_ms: 0,
            backoff_step: 0,
            circuit: CircuitBreaker::new(),
        }
    }

    pub fn policy(&self) -> HostRatePolicy {
        self.policy
    }

    pub fn in_flight(&self) -> u32 {
        self.in_flight
    }

    pub fn circuit_state(&self, now_ms: u64) -> CircuitState {
        self.circuit.state(now_ms)
    }

    /// Attempt to acquire permission for one live request at `now_ms`.
    pub fn try_acquire(&mut self, now_ms: u64) -> AcquireOutcome {
        if self.circuit.state(now_ms) == CircuitState::Open {
            return AcquireOutcome::CircuitOpen {
                retry_after_ms: self.circuit.retry_after_ms(now_ms).max(1),
            };
        }
        if self.in_flight >= self.policy.max_concurrency {
            return AcquireOutcome::Wait {
                wait_ms: self.policy.min_interval_ms.max(50),
            };
        }
        if now_ms < self.next_allowed_ms {
            return AcquireOutcome::Wait {
                wait_ms: self.next_allowed_ms - now_ms,
            };
        }
        if let Err(wait_ms) = self.circuit.try_enter(now_ms) {
            return AcquireOutcome::Wait { wait_ms };
        }
        self.in_flight = self.in_flight.saturating_add(1);
        self.next_allowed_ms = now_ms.saturating_add(self.policy.min_interval_ms);
        AcquireOutcome::Granted
    }

    /// Release a slot after a successful (`2xx`) reply, applying any
    /// `X-RateLimit-Remaining` / `X-RateLimit-Reset-In` headers.
    pub fn release_success(
        &mut self,
        now_ms: u64,
        remaining_header: Option<&str>,
        reset_in_header: Option<&str>,
    ) {
        self.release_status(now_ms, 200, None, remaining_header, reset_in_header);
    }

    /// Release a slot after an HTTP response with status code and optional
    /// rate-limit headers (`Retry-After`, `X-RateLimit-Remaining`,
    /// `X-RateLimit-Reset-In`).
    pub fn release_status(
        &mut self,
        now_ms: u64,
        status: u16,
        retry_after_header: Option<&str>,
        remaining_header: Option<&str>,
        reset_in_header: Option<&str>,
    ) {
        self.in_flight = self.in_flight.saturating_sub(1);
        let retry_after_ms = retry_after_header.and_then(parse_seconds_header_ms);
        let remaining = remaining_header.and_then(parse_remaining_header);
        let reset_in_ms = reset_in_header.and_then(parse_seconds_header_ms);
        let server_wait_ms = match (retry_after_ms, reset_in_ms) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        };
        let circuit_wait = if status == 429 {
            server_wait_ms
        } else {
            retry_after_ms
        };

        self.circuit.record_status(status, now_ms, circuit_wait);

        if (200..=399).contains(&status) {
            self.backoff_step = 0;
            if remaining == Some(0) {
                let pause = reset_in_ms
                    .unwrap_or(self.policy.min_interval_ms.saturating_mul(2))
                    .max(self.policy.min_interval_ms);
                self.advance_next_allowed(now_ms.saturating_add(pause));
            }
        } else if status == 429 || status >= 500 {
            let exp = self.next_backoff_ms();
            let wait = circuit_wait.unwrap_or(exp).max(exp);
            self.advance_next_allowed(now_ms.saturating_add(wait));
        } else {
            // Ordinary 4xx (e.g. 404) does not incur backoff.
            self.backoff_step = 0;
        }
    }

    /// Release a slot after a network/transport error (timeout, DNS, reset).
    pub fn release_network_error(&mut self, now_ms: u64) {
        self.in_flight = self.in_flight.saturating_sub(1);
        self.circuit.record_network_error(now_ms);
        let wait = self.next_backoff_ms();
        self.advance_next_allowed(now_ms.saturating_add(wait));
    }

    /// Release a slot when a caller aborts/panics before receiving an outcome
    /// (e.g. from an RAII guard), freeing concurrency and any half-open probe.
    pub fn release_aborted(&mut self) {
        self.in_flight = self.in_flight.saturating_sub(1);
        self.circuit.cancel_half_open_probe();
    }

    pub fn reset(&mut self) {
        self.in_flight = 0;
        self.next_allowed_ms = 0;
        self.backoff_step = 0;
        self.circuit.reset();
    }

    fn next_backoff_ms(&mut self) -> u64 {
        let shift = self.backoff_step.min(10);
        let wait = self
            .policy
            .base_backoff_ms
            .saturating_mul(1u64 << shift)
            .min(self.policy.max_backoff_ms);
        self.backoff_step = self.backoff_step.saturating_add(1);
        wait
    }

    fn advance_next_allowed(&mut self, target_ms: u64) {
        if target_ms > self.next_allowed_ms {
            self.next_allowed_ms = target_ms;
        }
    }
}

// ── Per-refresh miss budget ──────────────────────────────────────────────────

/// Hard cap on live cache misses consumed during one discovery refresh.
/// Cache hits never touch the budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullBudget {
    max_misses: u32,
    spent: u32,
}

impl PullBudget {
    pub const fn new(max_misses: u32) -> Self {
        Self {
            max_misses,
            spent: 0,
        }
    }

    pub const fn qobuz_discovery() -> Self {
        Self::new(QOBUZ_REFRESH_MISS_BUDGET)
    }

    pub const fn max_misses(&self) -> u32 {
        self.max_misses
    }

    pub const fn spent(&self) -> u32 {
        self.spent
    }

    pub const fn remaining(&self) -> u32 {
        self.max_misses.saturating_sub(self.spent)
    }

    pub const fn exhausted(&self) -> bool {
        self.spent >= self.max_misses
    }

    /// Spend one live-miss token if budget remains.
    pub fn try_consume(&mut self) -> bool {
        if self.spent >= self.max_misses {
            return false;
        }
        self.spent += 1;
        true
    }
}

// ── Tiered cache policies ────────────────────────────────────────────────────

/// Per-namespace cache policy with separate positive and negative TTLs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheTierPolicy {
    pub positive_ttl_s: u64,
    pub negative_ttl_s: u64,
    pub max_entries: usize,
}

impl CacheTierPolicy {
    pub const fn is_fresh(&self, stored_at_s: u64, now_s: u64, is_negative: bool) -> bool {
        let ttl = if is_negative {
            self.negative_ttl_s
        } else {
            self.positive_ttl_s
        };
        now_s.saturating_sub(stored_at_s) <= ttl
    }
}

/// Single source of truth for every API cache namespace's TTLs and entry cap.
pub struct CacheTiers;

impl CacheTiers {
    // Canonical namespace names
    pub const MB_ISRC: &'static str = "mb/isrc";
    pub const MB_BARCODE: &'static str = "mb/barcode";
    pub const LB_LOOKUP: &'static str = "lb/lookup";
    pub const QOBUZ_GENRE_LIST: &'static str = "qobuz/genre_list";
    pub const QOBUZ_ALBUM: &'static str = "qobuz/album";
    pub const MB_ARTIST: &'static str = "mb/artist";
    pub const LB_META_REC: &'static str = "lb/meta_rec";
    pub const LB_META_ARTIST: &'static str = "lb/meta_artist";
    pub const QOBUZ_RESOLVE: &'static str = "qobuz/resolve";
    pub const QOBUZ_LABEL: &'static str = "qobuz/label";
    pub const QOBUZ_SIMILAR_ARTISTS: &'static str = "qobuz/similar_artists";
    pub const LB_SIM_ARTISTS: &'static str = "lb/sim_artists";
    pub const LB_SIM_RECORDINGS: &'static str = "lb/sim_recordings";
    pub const QOBUZ_ALBUM_SUGGEST: &'static str = "qobuz/album_suggest";
    pub const QOBUZ_ARTIST: &'static str = "qobuz/artist";
    pub const QOBUZ_RADIO_ARTIST: &'static str = "qobuz/radio_artist";
    pub const QOBUZ_RADIO_ALBUM: &'static str = "qobuz/radio_album";
    pub const QOBUZ_RADIO_TRACK: &'static str = "qobuz/radio_track";
    pub const QOBUZ_FEATURED: &'static str = "qobuz/featured";
    pub const QOBUZ_SEARCH: &'static str = "qobuz/search";
    pub const QOBUZ_PLAYLIST: &'static str = "qobuz/playlist";

    /// Resolve the tiered cache policy for `namespace`.
    /// Unknown namespaces fall back to the conservative 24h / 6h / 500 tier.
    pub fn for_namespace(namespace: &str) -> CacheTierPolicy {
        let ns = namespace.trim().to_ascii_lowercase();
        match ns.as_str() {
            "mb/isrc" | "mb/barcode" | "lb/lookup" => CacheTierPolicy {
                positive_ttl_s: TTL_90_DAYS_S,
                negative_ttl_s: TTL_30_DAYS_S,
                max_entries: 5_000,
            },
            "qobuz/genre_list" => CacheTierPolicy {
                positive_ttl_s: TTL_30_DAYS_S,
                negative_ttl_s: TTL_24_HOURS_S,
                max_entries: 1,
            },
            "qobuz/album" | "album" => CacheTierPolicy {
                positive_ttl_s: TTL_30_DAYS_S,
                negative_ttl_s: TTL_7_DAYS_S,
                max_entries: 3_000,
            },
            "mb/artist" | "lb/meta_rec" | "lb/meta_artist" => CacheTierPolicy {
                positive_ttl_s: TTL_30_DAYS_S,
                negative_ttl_s: TTL_30_DAYS_S,
                max_entries: 5_000,
            },
            "qobuz/resolve" => CacheTierPolicy {
                positive_ttl_s: TTL_30_DAYS_S,
                negative_ttl_s: TTL_14_DAYS_S,
                max_entries: 2_000,
            },
            "qobuz/label" | "qobuz/similar_artists" | "lb/sim_artists" | "lb/sim_recordings" => {
                CacheTierPolicy {
                    positive_ttl_s: TTL_14_DAYS_S,
                    negative_ttl_s: TTL_14_DAYS_S,
                    max_entries: 2_000,
                }
            }
            "qobuz/album_suggest" | "qobuz/artist" | "artist" => CacheTierPolicy {
                positive_ttl_s: TTL_7_DAYS_S,
                negative_ttl_s: TTL_7_DAYS_S,
                max_entries: 1_000,
            },
            "qobuz/playlist" => CacheTierPolicy {
                positive_ttl_s: TTL_30_DAYS_S,
                negative_ttl_s: TTL_24_HOURS_S,
                max_entries: 200,
            },
            // qobuz/radio_*, qobuz/featured, qobuz/search, and any unknown namespace
            _ => CacheTierPolicy {
                positive_ttl_s: TTL_24_HOURS_S,
                negative_ttl_s: TTL_6_HOURS_S,
                max_entries: 500,
            },
        }
    }
}

// ── SHA-256 (128-bit hex filename hash) ──────────────────────────────────────

/// Pure FIPS 180-4 SHA-256 digest. Used by [`cache_filename_hex`] so both
/// desktop and Android name cache files identically without extra crates.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let (chunks, _) = msg.as_chunks::<64>();
    for chunk in chunks {
        let mut w = [0u32; 64];
        for (i, slot) in w[..16].iter_mut().enumerate() {
            let off = i * 4;
            *slot = u32::from_be_bytes([chunk[off], chunk[off + 1], chunk[off + 2], chunk[off + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// First 128 bits (32 lowercase hex chars) of SHA-256 over the normalized
/// cache key. Used as the safe, collision-resistant filename stem on disk.
pub fn cache_filename_hex(key: &str) -> String {
    let norm = cache_key(key);
    let digest = sha256(norm.as_bytes());
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(32);
    for &byte in &digest[..16] {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qobuz_discovery_enforces_concurrency_and_200ms_spacing() {
        let mut rl = HostRateLimiter::for_host(HostKind::QobuzDiscovery);
        assert_eq!(rl.try_acquire(1_000), AcquireOutcome::Granted);
        // Immediate second request must wait 200ms.
        assert_eq!(rl.try_acquire(1_000), AcquireOutcome::Wait { wait_ms: 200 });
        assert_eq!(rl.try_acquire(1_150), AcquireOutcome::Wait { wait_ms: 50 });
        assert_eq!(rl.try_acquire(1_200), AcquireOutcome::Granted);
        assert_eq!(rl.try_acquire(1_400), AcquireOutcome::Granted);
        assert_eq!(rl.in_flight(), 3);
        // Fourth concurrent call must wait even after 200ms spacing.
        assert_eq!(rl.try_acquire(2_000), AcquireOutcome::Wait { wait_ms: 200 });
        // Releasing one slot allows the fourth call immediately.
        rl.release_success(2_000, None, None);
        assert_eq!(rl.in_flight(), 2);
        assert_eq!(rl.try_acquire(2_000), AcquireOutcome::Granted);
        assert_eq!(rl.in_flight(), 3);
    }

    #[test]
    fn musicbrainz_enforces_1150ms_spacing_and_retry_after() {
        let mut rl = HostRateLimiter::for_host(HostKind::MusicBrainz);
        assert_eq!(rl.try_acquire(0), AcquireOutcome::Granted);
        assert_eq!(rl.try_acquire(500), AcquireOutcome::Wait { wait_ms: 1_150 });
        rl.release_success(100, None, None);
        assert_eq!(rl.try_acquire(1_000), AcquireOutcome::Wait { wait_ms: 150 });
        assert_eq!(rl.try_acquire(1_150), AcquireOutcome::Granted);
        // 503 with Retry-After: 400s trips circuit breaker for at least 400s.
        rl.release_status(1_200, 503, Some("400"), None, None);
        assert_eq!(rl.circuit_state(1_200), CircuitState::Open);
        match rl.try_acquire(2_000) {
            AcquireOutcome::CircuitOpen { retry_after_ms } => {
                assert!(retry_after_ms >= 399_000, "got {retry_after_ms}");
            }
            other => panic!("expected CircuitOpen, got {other:?}"),
        }
    }

    #[test]
    fn listenbrainz_enforces_1s_spacing_and_ratelimit_headers() {
        let mut rl = HostRateLimiter::for_host(HostKind::ListenBrainz);
        assert_eq!(rl.try_acquire(10_000), AcquireOutcome::Granted);
        // Remaining = 0, Reset-In = 12 -> pause 12_000ms.
        rl.release_success(10_100, Some("0"), Some("12"));
        assert_eq!(rl.try_acquire(15_000), AcquireOutcome::Wait { wait_ms: 7_100 });
        assert_eq!(rl.try_acquire(22_100), AcquireOutcome::Granted);
    }

    #[test]
    fn circuit_breaker_trips_on_three_5xx_and_recovers_via_half_open() {
        let mut cb = CircuitBreaker::with_thresholds(3, 5_000, 10_000);
        assert_eq!(cb.state(0), CircuitState::Closed);

        // Two 500s do not trip yet; a 404 resets the failure streak.
        cb.record_status(500, 100, None);
        cb.record_status(500, 200, None);
        assert_eq!(cb.state(200), CircuitState::Closed);
        cb.record_status(404, 300, None);
        assert_eq!(cb.state(300), CircuitState::Closed);

        // Three consecutive 500s trip the breaker for 5s.
        cb.record_status(500, 1_000, None);
        cb.record_status(502, 1_100, None);
        cb.record_status(500, 1_200, None);
        assert_eq!(cb.state(1_200), CircuitState::Open);
        assert!(cb.try_enter(5_000).is_err());

        // At 6_200ms it enters HalfOpen and permits exactly one probe.
        assert_eq!(cb.state(6_200), CircuitState::HalfOpen);
        assert!(cb.try_enter(6_200).is_ok());
        assert!(cb.try_enter(6_201).is_err(), "second concurrent probe must wait");

        // Probe failure re-opens immediately.
        cb.record_status(500, 6_300, None);
        assert_eq!(cb.state(6_300), CircuitState::Open);

        // Next HalfOpen probe succeeds -> Closed.
        assert_eq!(cb.state(11_300), CircuitState::HalfOpen);
        assert!(cb.try_enter(11_300).is_ok());
        cb.record_success();
        assert_eq!(cb.state(11_400), CircuitState::Closed);
    }

    #[test]
    fn circuit_breaker_trips_immediately_on_429() {
        let mut rl = HostRateLimiter::for_host(HostKind::QobuzDiscovery);
        assert_eq!(rl.try_acquire(0), AcquireOutcome::Granted);
        rl.release_status(50, 429, None, None, None);
        assert_eq!(rl.circuit_state(50), CircuitState::Open);
        match rl.try_acquire(100) {
            AcquireOutcome::CircuitOpen { retry_after_ms } => {
                assert!(retry_after_ms >= CIRCUIT_BREAKER_RATE_LIMIT_OPEN_MS - 100);
            }
            other => panic!("expected CircuitOpen on 429, got {other:?}"),
        }
    }

    #[test]
    fn pull_budget_enforces_hard_cap_of_20_misses() {
        let mut b = PullBudget::qobuz_discovery();
        assert_eq!(b.max_misses(), 20);
        assert_eq!(b.remaining(), 20);
        for _ in 0..20 {
            assert!(b.try_consume());
        }
        assert!(b.exhausted());
        assert_eq!(b.remaining(), 0);
        assert_eq!(b.spent(), 20);
        assert!(!b.try_consume());
    }

    #[test]
    fn cache_tiers_match_specification_table() {
        let isrc = CacheTiers::for_namespace(CacheTiers::MB_ISRC);
        assert_eq!(isrc.positive_ttl_s, 90 * 86_400);
        assert_eq!(isrc.negative_ttl_s, 30 * 86_400);
        assert_eq!(isrc.max_entries, 5_000);

        let gl = CacheTiers::for_namespace(CacheTiers::QOBUZ_GENRE_LIST);
        assert_eq!(gl.positive_ttl_s, 30 * 86_400);
        assert_eq!(gl.negative_ttl_s, 86_400);
        assert_eq!(gl.max_entries, 1);

        let album = CacheTiers::for_namespace(CacheTiers::QOBUZ_ALBUM);
        assert_eq!(album.positive_ttl_s, 30 * 86_400);
        assert_eq!(album.negative_ttl_s, 7 * 86_400);
        assert_eq!(album.max_entries, 3_000);
        assert!(album.is_fresh(0, 7 * 86_400, true));
        assert!(!album.is_fresh(0, 7 * 86_400 + 1, true));
        assert!(album.is_fresh(0, 30 * 86_400, false));

        let label = CacheTiers::for_namespace(CacheTiers::QOBUZ_LABEL);
        assert_eq!(label.positive_ttl_s, 14 * 86_400);
        assert_eq!(label.negative_ttl_s, 14 * 86_400);
        assert_eq!(label.max_entries, 2_000);

        let suggest = CacheTiers::for_namespace(CacheTiers::QOBUZ_ALBUM_SUGGEST);
        assert_eq!(suggest.positive_ttl_s, 7 * 86_400);
        assert_eq!(suggest.negative_ttl_s, 7 * 86_400);
        assert_eq!(suggest.max_entries, 1_000);

        let radio = CacheTiers::for_namespace(CacheTiers::QOBUZ_RADIO_ALBUM);
        assert_eq!(radio.positive_ttl_s, 86_400);
        assert_eq!(radio.negative_ttl_s, 6 * 3_600);
        assert_eq!(radio.max_entries, 500);

        let pl = CacheTiers::for_namespace(CacheTiers::QOBUZ_PLAYLIST);
        assert_eq!(pl.positive_ttl_s, 30 * 86_400);
        assert_eq!(pl.negative_ttl_s, 86_400);
        assert_eq!(pl.max_entries, 200);
    }

    #[test]
    fn sha256_matches_nist_vectors_and_filename_hex_is_32_chars() {
        let hex = |d: [u8; 32]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(
            hex(sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        let stem = cache_filename_hex("  ABC ");
        assert_eq!(stem.len(), 32);
        assert_eq!(stem, "ba7816bf8f01cfea414140de5dae2223");
    }

    #[test]
    fn rate_limit_429_respects_reset_in_when_retry_after_absent() {
        let mut rl = HostRateLimiter::for_host(HostKind::ListenBrainz);
        assert_eq!(rl.try_acquire(1_000), AcquireOutcome::Granted);
        rl.release_status(1_100, 429, None, Some("0"), Some("900"));
        assert_eq!(rl.circuit_state(1_100), CircuitState::Open);
        match rl.try_acquire(2_000) {
            AcquireOutcome::CircuitOpen { retry_after_ms } => {
                assert!(
                    retry_after_ms >= 899_000,
                    "429 with X-RateLimit-Reset-In: 900 must keep circuit open >= 900s, got {retry_after_ms}"
                );
            }
            other => panic!("expected CircuitOpen, got {other:?}"),
        }
    }

    #[test]
    fn release_aborted_frees_slot_and_half_open_probe() {
        let mut rl = HostRateLimiter::for_host(HostKind::QobuzDiscovery);
        assert_eq!(rl.try_acquire(0), AcquireOutcome::Granted);
        rl.release_status(50, 503, None, None, None);
        assert_eq!(rl.circuit_state(50), CircuitState::Open);
        // After cooldown, acquire half-open probe then abort it.
        let probe_t = 50 + CIRCUIT_BREAKER_OPEN_MS + 1;
        assert_eq!(rl.circuit_state(probe_t), CircuitState::HalfOpen);
        assert_eq!(rl.try_acquire(probe_t), AcquireOutcome::Granted);
        assert_eq!(rl.in_flight(), 1);
        rl.release_aborted();
        assert_eq!(rl.in_flight(), 0);
        // Another half-open probe must now be allowed once spacing passes.
        assert_eq!(rl.try_acquire(probe_t + 250), AcquireOutcome::Granted);
        rl.release_success(probe_t + 300, None, None);
        assert_eq!(rl.circuit_state(probe_t + 300), CircuitState::Closed);
    }
}
