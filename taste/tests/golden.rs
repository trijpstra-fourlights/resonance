//! Golden fixtures for the shared engine.
//!
//! One catalogue, one listening history, one set of settings, and the output of
//! every entry point. The same fixture file is replayed from Kotlin through the
//! FFI, so the two apps are pinned to one set of answers.
//!
//! Run with `RESONANCE_TASTE_BLESS=1 cargo test -p resonance-taste --test golden`
//! to rewrite the `expected` block from the current engine.

use std::collections::HashSet;

use resonance_taste::{
    mix_from_history, radio_seed_plan, AlbumSuggestion, Catalog, PlayEvent, RatedItem,
    RatingSettings, Recommender, ShelfEntry, Suggestion, TasteProfile, Tuning,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
struct Input {
    catalog: Catalog,
    history: Vec<PlayEvent>,
    /// The local hour the profile is built for (`TasteProfile::build_for`),
    /// added 2026-12-14 so the fixture pins the time-of-day weighting; the
    /// history carries `local_hour` on most rows and two `skipped` rows, so the
    /// skip aversion and the FFI mapping of both `PlayEvent` fields are pinned
    /// too. The Kotlin replay passes the same hour (`nowHour`). Absent = no
    /// clock, as before.
    #[serde(default)]
    now_hour: Option<u8>,
    tuning: Tuning,
    rating: RatingSettings,
    skip: Vec<usize>,
    dismissed: Vec<usize>,
    dismissed_albums: Vec<usize>,
    suggest_n: usize,
    albums_n: usize,
    mix_target: usize,
    mix_seed: u64,
    top_n: usize,
    radio_albums: Vec<String>,
    radio_artists: Vec<String>,
    expected: Option<Expected>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct ProfileOut {
    plays: usize,
    window_plays: usize,
    top_genres: Vec<(String, f32)>,
    top_artists: Vec<(String, f32)>,
    top_labels: Vec<(String, f32)>,
    top_era: Option<(u16, f32)>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Expected {
    profile: ProfileOut,
    suggest: Vec<Suggestion>,
    suggest_albums: Vec<AlbumSuggestion>,
    cold_start_tracks: Vec<Suggestion>,
    cold_start_albums: Vec<AlbumSuggestion>,
    mix: Vec<usize>,
    top_rated: Vec<RatedItem>,
    radio_albums: Vec<String>,
    radio_artists: Vec<String>,
    shelf: Vec<ShelfEntry>,
}

fn compute(input: &Input) -> Expected {
    let cat = &input.catalog;
    let history = &input.history;
    let profile = TasteProfile::build_for(cat, history, input.now_hour);
    let rec = Recommender::with_settings(cat, input.tuning, input.rating);
    let skip: HashSet<usize> = input.skip.iter().copied().collect();
    let dismissed: HashSet<usize> = input.dismissed.iter().copied().collect();
    let dismissed_albums: HashSet<usize> = input.dismissed_albums.iter().copied().collect();

    let empty_profile = TasteProfile::build(cat, &[]);
    let no_skips: HashSet<usize> = HashSet::new();
    let no_albums: HashSet<usize> = HashSet::new();

    let (radio_albums, radio_artists) =
        radio_seed_plan(&input.radio_albums, &input.radio_artists);

    Expected {
        profile: ProfileOut {
            plays: profile.plays,
            window_plays: profile.window_plays,
            top_genres: profile.top_genres(5),
            top_artists: profile.top_artists(cat, 5),
            top_labels: profile.top_labels(5),
            top_era: profile.top_era(),
        },
        suggest: rec.suggest_skipping(
            cat,
            &profile,
            history,
            input.suggest_n,
            &skip,
            &dismissed,
        ),
        suggest_albums: rec.suggest_albums(cat, &profile, history, input.albums_n, &dismissed_albums),
        cold_start_tracks: rec.cold_start(cat, input.suggest_n, &no_skips, &no_albums),
        cold_start_albums: rec.suggest_albums(cat, &empty_profile, &[], input.albums_n, &no_albums),
        mix: mix_from_history(cat, history, &input.skip, input.mix_target, input.mix_seed),
        top_rated: resonance_taste::top_rated_items(cat, history, input.top_n, input.rating),
        radio_albums,
        radio_artists,
        shelf: rec.shelf_entries(cat, &profile, history, input.suggest_n, &skip, &dismissed),
    }
}

#[test]
fn the_golden_fixture_matches_the_engine() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/taste.json");
    let text = std::fs::read_to_string(path).expect("the fixture file");
    let input: Input = serde_json::from_str(&text).expect("the fixture parses");
    let actual = compute(&input);

    if std::env::var("RESONANCE_TASTE_BLESS").as_deref() == Ok("1") {
        let mut doc: serde_json::Value = serde_json::from_str(&text).expect("valid json");
        doc["expected"] = serde_json::to_value(&actual).expect("the output serialises");
        let mut pretty = serde_json::to_string_pretty(&doc).expect("pretty json");
        pretty.push('\n');
        std::fs::write(path, pretty).expect("write the fixture");
        eprintln!("blessed {path}");
        return;
    }

    let expected = input.expected.expect("the fixture has an expected block (bless it)");
    assert_eq!(actual, expected);
}
