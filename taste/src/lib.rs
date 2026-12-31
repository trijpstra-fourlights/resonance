//! The shared recommendation engine.
//!
//! The original posts `DynamicSuggestionsRequest(limit, listenedTracksIds,
//! tracksToAnalyse)` to `dynamic/suggest` and shows whatever comes back — the
//! formula lives on the server, and the "related" data it does keep locally is a
//! `similar_album` join table, i.e. the "top 50 similar artists" the person is
//! unhappy with. This crate is the rebuild's own answer: a taste profile built
//! from the listening history, scored with inverse document frequency, an
//! exploration term and a diversity pass.
//!
//! It is pure: no IO, no globals, no clock. `RatingSettings` and `Tuning` are
//! handed in, and the ages in `PlayEvent` are pre-computed by the caller. The
//! desktop app and the phone (through `resonance-taste-ffi`) run this same code.

pub mod engine;
pub mod model;
pub mod reasons;
pub mod signals;
pub mod variety;

#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod test_support;

pub use engine::*;
pub use model::{Album, Artist, Catalog, Catalogue, Track};
pub use reasons::Reason;
pub use signals::{
    is_conglomerate_name, label_specificity, label_specificity_from, CandidateProvenance,
    CreditLink, CreditRole, EntityTags, EntityTarget, Impressions, LabelMetadata, LibrarySignals,
    SignalContribution, SignalStore, SimilarityEdge, SimilarityKind, WeightedTag,
    CONGLOMERATE_DAMPING, DEFAULT_CONGLOMERATE_RELEASES, DEFAULT_LABEL_RELEASES,
    IMPRESSIONS_CAP, IMPRESSIONS_MAX_AGE_S, IMPRESSION_DECAY_DAYS, LABEL_SPECIFICITY_PIVOT,
    LIBRARY_EXPANDED_ALBUM_BOOST, LIBRARY_PLAYLIST_WEIGHT, SHOWN_ARTIST_PENALTY_SHARE,
    SHOWN_RECENTLY_PENALTY,
};
pub use variety::{
    day_part, stratified_seed_order, upstream_seed_order, variety_jitter, variety_seed,
    VARIETY_JITTER,
};
