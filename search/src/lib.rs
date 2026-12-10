//! The shared search engine.
//!
//! The original hands the query to its server (`catalog/search`) and, on the
//! device, only ever runs a SQLite FTS4 `MATCH` over four columns. This rebuild
//! keeps the index local and shared: the desktop and the phone (through
//! `resonance_taste_ffi`) run this same code, so the two copies rank a query
//! identically.
//!
//! Three pieces live here, all of them pure:
//!
//! * [`index`] — the Meilisearch-shaped local index over the account's own
//!   catalogue: normalised tokens, prefix matching, typo tolerance, field
//!   weights and an exact-phrase bonus;
//! * [`rank`] — the one results page: library hits and every group of a live
//!   Qobuz reply merged, de-duplicated and scored by the rules in MECHANICS §2;
//! * [`throttle`] and [`cache`] — the brakes on the live API: one settled query
//!   in flight, and a TTL/LRU cache of replies.
//!
//! No IO, no clock, no globals: the time is passed in, and the apps own the
//! disk. That makes every rule in here a unit test rather than a live call.

pub mod cache;
pub mod index;
pub mod rank;
pub mod throttle;

pub use cache::{
    cache_key, CacheEntry, CachePolicy, QueryCache, ENTITY_CACHE_ENTRIES, SEARCH_CACHE_ENTRIES,
    TTL_S,
};
pub use index::{
    normalise, tokens_of, Hit, Kind, PlaylistDoc, Results, SearchIndex, Sort, FACET_DIMENSIONS,
    FIELD_NAMES, FIELD_WEIGHTS, N_FIELDS,
};
pub use rank::{quality_of, rank, Candidate, Page, Ranked, RemoteGroups, Story};
pub use throttle::{Throttle, DEFAULT_DEBOUNCE_MS, DEFAULT_MIN_QUERY};
