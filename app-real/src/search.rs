//! The desktop's face of the shared search engine.
//!
//! The engine itself lives in `app-real/search` (`resonance-search`) so the
//! desktop and the phone run exactly the same code. This module only re-exports
//! it under the names the rest of the app already uses, and builds the desktop
//! catalogue's index with its playlists — playlists are not part of the shared
//! catalogue trait, so they are handed in separately.

#[allow(unused_imports)]
pub use resonance_search::{
    normalise, tokens_of, Hit, Kind, PlaylistDoc, Results, SearchIndex, Sort, FACET_DIMENSIONS,
    FIELD_NAMES, FIELD_WEIGHTS, N_FIELDS,
};

use crate::catalog::Catalog;

/// Build the index for the desktop catalogue, including the account's playlists
/// in the same pass as its tracks.
pub fn build_index(cat: &Catalog) -> SearchIndex {
    let playlists: Vec<PlaylistDoc> = cat
        .playlists
        .iter()
        .map(|p| PlaylistDoc {
            id: p.id,
            title: p.title.clone(),
            description: p.description.clone(),
            tag: p.tag.clone(),
        })
        .collect();
    SearchIndex::build_with_playlists(cat, &playlists)
}
