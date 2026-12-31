//! The engine's own tests, moved here with the code and rewritten against the
//! crate's catalogue model instead of a `QobuzLibrary`.

use super::*;
use crate::engine::{flow_anchor, rating_history};
use crate::model::Catalog;
use crate::test_support::{add_upstream, Lib, TAlbum, TRt};
use std::collections::HashSet;

fn empty_skip() -> HashSet<usize> {
    HashSet::new()
}

fn empty_dismissed() -> HashSet<usize> {
    HashSet::new()
}

fn rt(id: &str, title: &str, artist_id: &str, artist: &str) -> TRt {
    TRt::new(id, title, artist_id, artist)
}

fn rt_album(
    id: &str,
    title: &str,
    artist_id: &str,
    artist: &str,
    album: &str,
    album_id: &str,
) -> TRt {
    let mut t = rt(id, title, artist_id, artist);
    t.album = album.into();
    t.album_id = album_id.into();
    // A release the tests only need for its ordering: Qobuz has described it,
    // so the album shelf will offer it.
    t.album_release_type = "album".into();
    t.album_product_type = "album".into();
    t.album_tracks_count = 2;
    t
}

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
) -> TRt {
    let mut t = rt(id, title, artist_id, artist);
    t.album = album.into();
    t.album_id = album_id.into();
    t.album_release_type = release_type.into();
    t.album_product_type = product_type.into();
    t.album_tracks_count = tracks_count;
    t
}

fn rt_album_undescribed(
    id: &str,
    title: &str,
    artist_id: &str,
    artist: &str,
    album: &str,
    album_id: &str,
) -> TRt {
    let mut t = rt_album(id, title, artist_id, artist, album, album_id);
    t.album_release_type.clear();
    t.album_product_type.clear();
    t.album_tracks_count = 0;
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
            skipped: false,
            local_hour: None,
        })
        .collect()
}

fn catalog_of(lib: Lib) -> Catalog {
    lib.into_catalog()
}

/// Pins the formula re-derived from `Lw27;->a` (classes3.dex offsets
/// 00ec–0170): round(100·exp(−age/decay))·e + round(100·min(1,launches/c))·f
/// + round(100·min(1,plays/d))·g, with the defaults (7d, 5, 30, 4, 2, 3).
#[test]
fn item_rating_matches_the_original() {
    let d = DEFAULT_RATING_SETTINGS;
    assert_eq!(item_rating(d, 0, 5, 30), 900.0);
    assert_eq!(item_rating(d, 7 * 86_400, 0, 0), 148.0);
    assert_eq!(item_rating(d, 0, 1, 1), 449.0);
}

/// `Lw27;->a` reads its launch history a page of 250 rows at a time, newest
/// first, so a track is scored from at most the newest RATING_HISTORY_PAGE rows
/// — whatever order the history is held in.
#[test]
fn rating_history_is_read_a_page_of_250_rows_at_a_time() {
    let row = |track_id: usize, age_s: u64| PlayEvent {
        track_id,
        age_s,
        completed: true,
        source: PlaySource::Library,
        skipped: false,
        local_hour: None,
    };
    let history: Vec<PlayEvent> = (0..300).map(|i| row(i % 5, 300 - i as u64)).collect();
    let page = rating_history(&history);
    assert_eq!(page.len(), RATING_HISTORY_PAGE);
    assert_eq!(page[0].age_s, 1, "the newest row is kept");
    assert_eq!(page[249].age_s, 250, "the 50 oldest rows fall outside the page");
    let short = vec![row(0, 1)];
    assert_eq!(rating_history(&short).len(), 1);
}

/// The page is chosen **by age**, not by position: a history holding the saved
/// plays newest-first and then a flood of library-seed rows must still rate the
/// plays.
#[test]
fn the_rating_page_is_the_newest_rows_whatever_order_the_history_is_in() {
    let play = |track_id: usize, age_s: u64| PlayEvent {
        track_id,
        age_s,
        completed: true,
        source: PlaySource::Library,
        skipped: false,
        local_hour: None,
    };
    let seed = |track_id: usize, age_s: u64| PlayEvent {
        track_id,
        age_s,
        completed: false,
        source: PlaySource::LibrarySeed,
        skipped: false,
        local_hour: None,
    };
    let mut history = vec![play(7, 60), play(8, 120)];
    history.extend((0..600).map(|i| seed(i, 3_600 + i as u64 * 13_000)));
    let cat = catalog_of(Lib { tracks: (0..9).map(|i| rt(&format!("{i}"), "T", "1", "A")).collect(), ..Default::default() });

    let counts = launch_and_play_counts(&history);
    assert_eq!(counts[&7].1, 1, "the newest real play is a launch");
    assert_eq!(counts[&8].1, 1, "and so is the other");
    assert!(!counts.contains_key(&0), "no seed is rated — a seed is not a played_track row");
    assert_eq!(top_rated_items(&cat, &history, 10, DEFAULT_RATING_SETTINGS).len(), 2);
}

/// `Lw27;->a` pages its **two** flows differently: launches at 250, plays at 24.
#[test]
fn the_play_page_holds_at_most_twenty_four_finished_rows() {
    let row = |track_id: usize, age_s: u64, completed: bool| PlayEvent {
        track_id,
        age_s,
        completed,
        source: PlaySource::Library,
        skipped: false,
        local_hour: None,
    };
    let mut history: Vec<PlayEvent> = (0..30).map(|i| row(0, 30 - i as u64, true)).collect();
    history.push(row(0, 1, false));

    let c = launch_and_play_counts(&history);
    let (newest, launches, plays) = c[&0];
    assert_eq!(launches, 31, "every row in the window is a launch");
    assert_eq!(plays, PLAY_HISTORY_PAGE as u32, "only the newest 24 finished rows are plays");
    assert_eq!(newest, 1, "and the stamp is the most recent row of all");
    let mut with_seed = history.clone();
    with_seed.push(PlayEvent {
        track_id: 0,
        age_s: 0,
        completed: true,
        source: PlaySource::LibrarySeed,
        skipped: false,
        local_hour: None,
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
    assert_eq!(p.max_launches, DEFAULT_RATING_SETTINGS.max_launches);
    assert_eq!(p.last_launch_weight, DEFAULT_RATING_SETTINGS.last_launch_weight);
}

#[test]
fn a_missing_or_damaged_preferences_file_keeps_the_defaults() {
    assert_eq!(RatingSettings::parse(""), RatingSettings::default());
    let junk = "<map><int name=\"ITEM_RATING_SETTINGS_PREF_PLAY_MAX_COUNT\" value=\"lots\" /></map>";
    assert_eq!(
        RatingSettings::parse(junk),
        RatingSettings::default(),
        "a value that is not a number must not become one"
    );
}

#[test]
fn rolling_day_count_is_not_read_from_the_preferences() {
    let text = "<int name=\"rollingDayCount\" value=\"30\" />\
                ITEM_RATING_SETTINGS_PREF_LAST_LAUNCH_DECAY=1\n";
    let s = RatingSettings::parse(text);
    assert_eq!(s.rolling_day_count, DEFAULT_RATING_SETTINGS.rolling_day_count);
    assert_eq!(s.launched_at_decay_day_count, 1, "the key it does carry is read");
}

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
    assert_eq!(item_rating_terms(s, 0, 0, 12).2, 900);
    assert_eq!(item_rating_terms(s, 0, 3, 0).1, 100);
    assert_eq!(item_rating_terms(s, 14 * 86_400, 0, 0).0, 37 * 6);
    assert_eq!(item_rating_terms(DEFAULT_RATING_SETTINGS, 0, 5, 30), (400, 200, 300));
}

#[test]
fn the_rating_breakdown_is_the_three_terms_joined_with_a_plus() {
    let d = DEFAULT_RATING_SETTINGS;
    assert_eq!(item_rating_breakdown(d, 0, 5, 30), "400 + 200 + 300");
    assert_eq!(item_rating_breakdown(d, 7 * 86_400, 0, 0), "148 + 0 + 0");
    for (age, launches, plays) in [(0u64, 0u32, 0u32), (3_600, 2, 7), (10 * 86_400, 9, 40)] {
        let (r, l, p) = item_rating_terms(d, age, launches, plays);
        assert_eq!(r + l + p, item_rating(d, age, launches, plays) as u32);
        assert_eq!(item_rating_breakdown(d, age, launches, plays), format!("{r} + {l} + {p}"));
    }
}

#[test]
fn top_rated_items_are_ordered_descending_by_the_rating() {
    let row = |track_id: usize, age_s: u64, completed: bool| PlayEvent {
        track_id,
        age_s,
        completed,
        source: PlaySource::Library,
        skipped: false,
        local_hour: None,
    };
    let mut history: Vec<PlayEvent> = (0..30).map(|_| row(0, 1, true)).collect();
    history.extend((0..5).map(|_| row(0, 1, false)));
    history.push(row(2, 1, false));
    history.push(row(1, 7 * 86_400, false));
    let cat = catalog_of(Lib {
        tracks: (0..4).map(|i| rt(&format!("{i}"), "T", "1", "A")).collect(),
        ..Default::default()
    });

    let top = top_rated_items(&cat, &history, 10, DEFAULT_RATING_SETTINGS);
    assert_eq!(top.len(), 3);
    assert_eq!(top[0].track_id, 0);
    assert_eq!(top[0].rating, 840, "thirty plays, capped by the 24-row play page");
    assert_eq!(top[0].breakdown, "400 + 200 + 240");
    assert_eq!(top[2].track_id, 1, "the week-old single launch is rated lowest");
    assert!(top.windows(2).all(|w| w[0].rating > w[1].rating), "descending: {top:?}");

    let mut with_seed = history.clone();
    with_seed.push(PlayEvent {
        track_id: 3,
        age_s: 0,
        completed: true,
        source: PlaySource::LibrarySeed,
        skipped: false,
        local_hour: None,
    });
    assert!(top_rated_items(&cat, &with_seed, 10, DEFAULT_RATING_SETTINGS)
        .iter()
        .all(|i| i.track_id != 3));

    assert_eq!(top_rated_items(&cat, &history, 2, DEFAULT_RATING_SETTINGS).len(), 2);
    assert!(top_rated_items(&cat, &history, 0, DEFAULT_RATING_SETTINGS).is_empty());
}

#[test]
fn the_rating_rounds_like_lt09_g() {
    let d = DEFAULT_RATING_SETTINGS;
    assert_eq!(item_rating_terms(d, 7 * 86_400, 0, 0).0, 37 * LAST_LAUNCH_WEIGHT);
    assert_ne!(item_rating_terms(d, 7 * 86_400, 0, 0).0, 36 * LAST_LAUNCH_WEIGHT);
    let (_, launch_term, play_term) = item_rating_terms(d, 0, 1, 1);
    assert_eq!(launch_term, 20 * LAUNCH_COUNT_WEIGHT);
    assert_eq!(play_term, 3 * PLAY_COUNT_WEIGHT);
}

#[test]
fn the_analysed_window_matches_lcx8() {
    assert_eq!(suggestion_window(0), 0..0);
    assert_eq!(suggestion_window(3), 0..0);
    assert_eq!(suggestion_window(5), 0..0);
    assert_eq!(suggestion_window(50), 0..45);
    let w = suggestion_window(1000);
    assert_eq!(w, 695..995);
    assert_eq!(w.len(), LISTENED_WINDOW);
    assert_eq!(1000 - w.end, TRACKS_TO_ANALYSE);
}

#[test]
fn library_seeds_shape_the_profile_without_counting_as_plays() {
    let mut lib = Lib::default();
    lib.tracks.push(rt("1", "Orange Sky", "9", "Ada Larkin"));
    let cat = catalog_of(lib);
    let history = vec![PlayEvent {
        track_id: 0,
        age_s: 3_600,
        completed: false,
        source: PlaySource::LibrarySeed,
        skipped: false,
        local_hour: None,
    }];
    let profile = TasteProfile::build(&cat, &history);
    assert_eq!(profile.plays, 0, "a library seed is not a play");
    assert!(!profile.is_empty(), "but it still gives the profile a shape");
    assert_eq!(profile.top_genres(1)[0].0, "Neo-Soul");
}

#[test]
fn a_mix_gives_each_artist_at_most_three_tracks() {
    let mut lib = Lib::default();
    for i in 0..6 {
        lib.tracks.push(rt(&format!("a{i}"), &format!("A{i}"), "1", "Ada"));
    }
    lib.tracks.push(rt("b0", "B0", "2", "Bo"));
    let cat = catalog_of(lib);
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

#[test]
fn a_mix_draws_from_the_artists_ten_newest_plays() {
    let mut lib = Lib::default();
    for i in 0..15 {
        lib.tracks.push(rt(&format!("a{i}"), &format!("A{i}"), "1", "Ada"));
    }
    let cat = catalog_of(lib);
    let mix = mix_from_history(&cat, &plays(15), &[], 3, 99);
    assert_eq!(mix.len(), 3);
    assert!(
        mix.iter().all(|t| *t < MIX_ARTIST_POOL),
        "only the newest {MIX_ARTIST_POOL} plays are in the pool, got {mix:?}"
    );
}

#[test]
fn a_mix_reads_at_most_fifty_played_rows() {
    let mut lib = Lib::default();
    for i in 0..60 {
        lib.tracks
            .push(rt(&format!("a{i}"), &format!("A{i}"), &format!("{}", i + 1), &format!("Artist {i}")));
    }
    let cat = catalog_of(lib);
    let mix = mix_from_history(&cat, &plays(60), &[], 60, 5);
    assert_eq!(mix.len(), PLAYED_TRACK_QUERY_CAP);
    assert!(mix.iter().all(|t| *t < PLAYED_TRACK_QUERY_CAP));
}

#[test]
fn an_upstream_record_outranks_an_equally_affine_library_one() {
    let mut lib = Lib::default();
    lib.tracks.push(rt("lib1", "Held", "1", "Ada"));
    let mut cat = catalog_of(lib);
    add_upstream(&mut cat, &[rt("up1", "Suggested", "1", "Ada")]);
    assert_eq!(cat.tracks[0].genre, cat.tracks[1].genre);
    assert_eq!(cat.tracks[0].artist_id, cat.tracks[1].artist_id);
    assert!(cat.tracks[0].in_library && !cat.tracks[1].in_library);

    let rec = Recommender::new(&cat);
    let history = vec![PlayEvent {
        track_id: 0,
        age_s: 3_600,
        completed: false,
        source: PlaySource::LibrarySeed,
        skipped: false,
        local_hour: None,
    }];
    let profile = TasteProfile::build(&cat, &history);
    let out = rec.suggest_skipping(&cat, &profile, &history, 2, &empty_skip(), &empty_dismissed());
    assert_eq!(out[0].track_id, 1, "the upstream record leads: it is new music");
    assert!(!out[0].exploratory);
}

#[test]
fn a_wider_stretch_yields_more_new_records() {
    let mut lib = Lib::default();
    for i in 0..10 {
        lib.tracks.push(rt(
            &format!("lib{i}"),
            &format!("Held {i}"),
            &format!("{}", i + 1),
            &format!("Artist {i}"),
        ));
    }
    let mut cat = catalog_of(lib);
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
    add_upstream(&mut cat, &upstream);

    let mut rec = Recommender::new(&cat);
    let history = plays(10);
    let profile = TasteProfile::build(&cat, &history);
    let fresh = |v: &[Suggestion]| v.iter().filter(|s| !cat.tracks[s.track_id].in_library).count();

    rec.tuning.exploration_share = 0.0;
    let low = rec.suggest_skipping(&cat, &profile, &history, 10, &empty_skip(), &empty_dismissed());
    rec.tuning.exploration_share = MAX_EXPLORATION;
    let high = rec.suggest_skipping(&cat, &profile, &history, 10, &empty_skip(), &empty_dismissed());
    assert!(fresh(&high) >= fresh(&low), "a wider stretch never yields fewer new records");
    assert!(fresh(&high) > 0, "a full stretch reaches the upstream records");
    assert_eq!(high.len(), 10);
}

#[test]
fn a_record_from_an_artist_you_play_most_is_never_a_stretch() {
    let mut lib = Lib::default();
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
    let mut cat = catalog_of(lib);
    add_upstream(&mut cat, &[rt_album("up1", "Suggested", "1", "Ada", "The One They Play", "100")]);

    let history: Vec<PlayEvent> = (0..12)
        .map(|i| PlayEvent {
            track_id: i,
            age_s: 3_600,
            completed: true,
            source: PlaySource::Library,
            skipped: false,
            local_hour: None,
        })
        .collect();
    let rec = Recommender::new(&cat);
    let profile = TasteProfile::build(&cat, &history);
    let fav_artist = cat.artists[0].id;

    let batch =
        rec.suggest_skipping(&cat, &profile, &history, 10, &empty_skip(), &empty_dismissed());
    assert_eq!(batch.len(), 10, "the batch fills from the eight records never played here");
    for s in &batch {
        let tr = &cat.tracks[s.track_id];
        if tr.artist_id == fav_artist {
            assert!(
                !s.exploratory,
                "a stretch was claimed for '{}', by the artist this account plays most",
                tr.title
            );
            assert!(
                !s.reasons.iter().any(|r| r.is_stretch()),
                "a stretch reason was given for '{}': {:?}",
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

    let shelf = rec.suggest_albums(&cat, &profile, &history, 5, &empty_dismissed());
    assert_eq!(shelf.len(), 5, "the shelf is never handed over short");
    for s in &shelf {
        let al = &cat.albums[s.album_id];
        if al.artist_id == fav_artist {
            assert!(
                !s.exploratory,
                "a stretch was claimed for the release '{}', by the artist this account plays most",
                al.title
            );
        }
    }
}

#[test]
fn a_queued_track_is_never_offered_back_and_the_batch_still_fills() {
    let mut lib = Lib::default();
    for i in 0..8 {
        lib.tracks.push(rt(
            &format!("lib{i}"),
            &format!("Held {i}"),
            &format!("{}", i + 1),
            &format!("Artist {i}"),
        ));
    }
    let cat = catalog_of(lib);
    let rec = Recommender::new(&cat);
    let history = plays(8);
    let profile = TasteProfile::build(&cat, &history);

    let all = rec.suggest_skipping(&cat, &profile, &history, 6, &empty_skip(), &empty_dismissed());
    assert_eq!(all.len(), 6);
    let queued = all[0].track_id;

    let mut skip = HashSet::new();
    skip.insert(queued);
    let without = rec.suggest_skipping(&cat, &profile, &history, 6, &skip, &empty_dismissed());
    assert!(
        without.iter().all(|s| s.track_id != queued),
        "a track that is already queued is not offered again"
    );
    assert_eq!(without.len(), 6, "the page is filled from the rest of the catalogue");
}

#[test]
fn the_tracks_a_batch_was_seeded_with_are_never_offered_back() {
    assert!(EXCLUDE_SEED_TRACKS, "the original's second filter is on");

    let mut lib = Lib::default();
    for i in 0..8 {
        lib.tracks.push(rt(
            &format!("lib{i}"),
            &format!("Held {i}"),
            &format!("{}", i + 1),
            &format!("Artist {i}"),
        ));
    }
    let cat = catalog_of(lib);
    let rec = Recommender::new(&cat);
    let history: Vec<PlayEvent> = (0..8)
        .map(|i| PlayEvent {
            track_id: i,
            age_s: (i as u64) * 600, // i = 0 is the youngest
            completed: true,
            source: PlaySource::Library,
            skipped: false,
            local_hour: None,
        })
        .collect();
    let seeds = seed_track_ids(&history);
    assert_eq!(seeds.len(), TRACKS_TO_ANALYSE);
    for young in 0..5 {
        assert!(seeds.contains(&young), "the {young}th youngest play is a seed");
    }
    assert!(!seeds.contains(&7), "the oldest play is not a seed");

    let profile = TasteProfile::build(&cat, &history);
    let without = rec.suggest_skipping(&cat, &profile, &history, 8, &seeds, &empty_dismissed());
    assert!(
        without.iter().all(|s| !seeds.contains(&s.track_id)),
        "a track the batch was seeded with never comes back as a suggestion"
    );
}

#[test]
fn the_two_suggestion_sizes_are_the_originals_own() {
    assert_eq!(SUGGESTION_LIMIT_HISTORY, 50);
    assert_eq!(SUGGESTION_LIMIT_MIX, 100);
    assert_eq!(SUGGESTION_BATCH, SUGGESTION_LIMIT_MIX);
    assert_eq!(AUTOPLAY_LIMIT, SUGGESTION_LIMIT_HISTORY);
    assert!(SUGGESTION_BATCH > AUTOPLAY_LIMIT, "the page is bigger than the autoplay fill");
    assert!(EXCLUDE_QUEUED_TRACKS, "the original's filter is on");
    assert_ne!(SUGGESTION_LIMIT_HISTORY, SUGGESTION_LIMIT_MIX);
}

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

    // a seed that is only whitespace is blank after trimming, and a padded id is
    // kept trimmed.
    let blanks = vec!["   ".to_string(), " c ".to_string()];
    assert_eq!(radio_seed_plan(&blanks, &[]).0, vec!["c".to_string()]);
}

#[test]
fn the_album_suggester_offers_one_release_per_artist() {
    let mut lib = Lib::default();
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
        lib.tracks
            .push(rt_album(&format!("b{alb}"), &format!("Bo {alb}"), "2", "Bo", &format!("Rel {alb}"), alb));
    }
    lib.tracks.push(rt_album("c30", "Cyd 30", "3", "Cyd", "Rel 30", "30"));

    let cat = catalog_of(lib);
    let rec = Recommender::new(&cat);
    let history = plays(cat.tracks.len());
    let profile = TasteProfile::build(&cat, &history);
    let shelf = rec.suggest_albums(&cat, &profile, &history, 5, &empty_dismissed());

    let mut artists: Vec<usize> = shelf.iter().map(|s| cat.albums[s.album_id].artist_id).collect();
    assert!(!artists.is_empty());
    let before = artists.len();
    artists.sort_unstable();
    artists.dedup();
    assert_eq!(artists.len(), before, "no artist appears twice in the shelf");
    assert_eq!(shelf.len(), 3, "three artists hold releases, so three are offered");
}

#[test]
fn an_upstream_release_leads_the_album_shelf() {
    let mut lib = Lib::default();
    lib.tracks.push(rt_album("lib1", "Held", "1", "Ada", "Held Release", "7"));
    let mut cat = catalog_of(lib);
    add_upstream(&mut cat, &[rt_album("up1", "New", "1", "Ada", "New Release", "8")]);

    let rec = Recommender::new(&cat);
    let history = vec![PlayEvent {
        track_id: 0,
        age_s: 3_600,
        completed: false,
        source: PlaySource::LibrarySeed,
        skipped: false,
        local_hour: None,
    }];
    let profile = TasteProfile::build(&cat, &history);
    let shelf = rec.suggest_albums(&cat, &profile, &history, 2, &empty_dismissed());
    assert_eq!(
        cat.albums[shelf[0].album_id].qobuz_id, "8",
        "the release the person does not hold leads the shelf"
    );
    assert!(!shelf[0].exploratory);
}

#[test]
fn the_album_shelf_leaves_singles_out() {
    let mut lib = Lib::default();
    lib.albums.push(TAlbum::new(
        "alb1",
        "Slow Light",
        "1",
        "Ada",
        "Neo-Soul",
        "Northline",
        1998,
        4,
        "album",
        "album",
    ));
    lib.tracks.push(rt_album("t1", "Orange Sky", "1", "Ada", "Slow Light", "alb1"));
    lib.albums.push(TAlbum::new(
        "alb2",
        "Blue Hour",
        "2",
        "Bo",
        "Neo-Soul",
        "Northline",
        2024,
        1,
        "single",
        "single",
    ));
    lib.tracks.push(rt_album("t2", "Blue Hour", "2", "Bo", "Blue Hour", "alb2"));
    lib.tracks
        .push(rt_album_undescribed("t3", "Kept Out", "3", "Cyd", "Unknown Kind", "alb3"));
    lib.albums.push(TAlbum::new(
        "alb3",
        "Unknown Kind",
        "3",
        "Cyd",
        "Neo-Soul",
        "Northline",
        2025,
        0,
        "",
        "",
    ));
    lib.tracks.push(rt_album_of(
        "t4",
        "One Long Piece",
        "4",
        "Dee",
        "One Long Piece",
        "alb4",
        "album",
        "album",
        1,
    ));

    let cat = catalog_of(lib);
    let rec = Recommender::new(&cat);
    let history = plays(cat.tracks.len());
    let profile = TasteProfile::build(&cat, &history);
    let shelf = rec.suggest_albums(&cat, &profile, &history, 10, &empty_dismissed());

    let titles: Vec<&str> = shelf.iter().map(|s| cat.albums[s.album_id].title.as_str()).collect();
    assert!(titles.contains(&"Slow Light"), "the album is offered");
    assert!(!titles.contains(&"Blue Hour"), "the single is not: {titles:?}");
    assert!(!titles.contains(&"Unknown Kind"), "an undescribed release is held back: {titles:?}");
    assert!(titles.contains(&"One Long Piece"), "because Qobuz calls it an album: {titles:?}");
    let slow = cat.albums.iter().find(|a| a.title == "Slow Light").expect("the album row");
    assert_eq!(slow.size(), 4, "the release's four tracks, not the one loaded");
}

#[test]
fn the_ep_setting_puts_eps_on_the_album_shelf() {
    let album = |id: &str, title: &str, rt: &str, pt: &str, count: u32, artist: &str, aid: &str| {
        TAlbum::new(id, title, aid, artist, "Neo-Soul", "Northline", 2020, count, rt, pt)
    };
    let mut lib = Lib::default();
    lib.albums.push(album("a1", "A Real Album", "album", "album", 10, "Ada", "1"));
    lib.tracks.push(rt_album("a1t", "Album Track", "1", "Ada", "A Real Album", "a1"));
    lib.albums.push(album("e1", "Short Player", "epmini", "album", 5, "Bo", "2"));
    lib.tracks.push(rt_album("e1t", "EP Track", "2", "Bo", "Short Player", "e1"));
    lib.albums.push(album("s1", "One Song", "single", "single", 1, "Cyd", "3"));
    lib.tracks.push(rt_album("s1t", "One Song", "3", "Cyd", "One Song", "s1"));

    let cat = catalog_of(lib);
    let history = plays(cat.tracks.len());
    let profile = TasteProfile::build(&cat, &history);
    let titles = |shelf: &[AlbumSuggestion]| -> Vec<String> {
        shelf.iter().map(|s| cat.albums[s.album_id].title.clone()).collect()
    };

    let mut rec = Recommender::new(&cat);
    let off = titles(&rec.suggest_albums(&cat, &profile, &history, 10, &empty_dismissed()));
    assert!(off.iter().any(|t| t == "A Real Album"), "{off:?}");
    assert!(!off.iter().any(|t| t == "Short Player"), "an EP is left out by default: {off:?}");
    assert!(!off.iter().any(|t| t == "One Song"), "a single is never offered: {off:?}");

    rec.tuning.include_eps_in_albums = true;
    let on = titles(&rec.suggest_albums(&cat, &profile, &history, 10, &empty_dismissed()));
    assert!(on.iter().any(|t| t == "Short Player"), "an EP is offered when asked for: {on:?}");
    assert!(!on.iter().any(|t| t == "One Song"), "a single is still never offered: {on:?}");
}

#[test]
fn waving_a_sleeve_away_teaches_the_shelf_rather_than_hiding_one_card() {
    let mut lib = Lib::default();
    lib.tracks.push(rt_album("a1", "Ada One", "1", "Ada", "Ada One", "101"));
    lib.tracks.push(rt_album("a2", "Ada Two", "1", "Ada", "Ada Two", "102"));
    lib.tracks.push(rt_album("b1", "Bo One", "2", "Bo", "Bo One", "201"));
    lib.tracks.push(rt_album("c1", "Cass One", "3", "Cass", "Cass One", "301"));

    let cat = catalog_of(lib);
    let history = plays(cat.tracks.len());
    let profile = TasteProfile::build(&cat, &history);
    let mut rec = Recommender::new(&cat);
    rec.tuning.max_albums_per_artist = 2;
    let title = |s: &AlbumSuggestion| cat.albums[s.album_id].title.clone();

    let before = rec.suggest_albums(&cat, &profile, &history, 10, &empty_dismissed());
    assert!(before.iter().any(|s| title(s) == "Ada Two"), "both Ada releases ride the shelf");
    assert!(before
        .iter()
        .all(|s| !s.reasons.iter().any(|r| matches!(r, Reason::LessLikeWavedAway))));

    let ada_one = cat.albums.iter().position(|a| a.title == "Ada One").expect("Ada One");
    let mut dismissed = HashSet::new();
    dismissed.insert(ada_one);
    let after = rec.suggest_albums(&cat, &profile, &history, 10, &dismissed);

    assert!(
        !after.iter().any(|s| title(s) == "Ada One"),
        "the waved-away release itself never comes back"
    );
    assert!(
        after
            .iter()
            .any(|s| title(s) == "Ada Two"
                && s.reasons.iter().any(|r| matches!(r, Reason::LessLikeWavedAway))),
        "her other release is pushed down — the artist was learned, not just the record"
    );
    assert!(
        after
            .iter()
            .filter(|s| title(s) == "Cass One")
            .all(|s| !s.reasons.iter().any(|r| matches!(r, Reason::LessLikeWavedAway))),
        "a release by another artist is untouched by the swipe"
    );
}

#[test]
fn a_new_discovery_is_offered_as_a_whole_release_when_asked_for() {
    let mut lib = Lib::default();
    lib.tracks.push(rt_album("held", "Held", "1", "Ada", "Held Release", "7"));
    let mut cat = catalog_of(lib);
    add_upstream(&mut cat, &[rt_album("new", "New", "1", "Ada", "New Release", "8")]);
    assert!(cat.tracks[0].in_library && !cat.tracks[1].in_library);

    let on = Tuning::default();
    assert!(on.album_level_new_discoveries, "the album-level treatment is on by default");
    assert!(track_offered_as_release(&cat, &on, 1), "a new discovery is offered as its release");
    assert!(!track_offered_as_release(&cat, &on, 0), "a track the person holds stays a track");
    assert!(!track_offered_as_release(&cat, &on, 999), "an out-of-range id is not offered");

    let mut off = on;
    off.album_level_new_discoveries = false;
    assert!(!track_offered_as_release(&cat, &off, 1), "off, it stays a single track");
}

/// Out-of-range track ids are skipped, never indexed: the phone's `getOrNull`
/// rule, adopted by the core. This is the regression that lets a short history
/// meet a shrunken catalogue without panicking.
#[test]
fn out_of_range_track_ids_are_skipped_in_profile_mix_and_ratings() {
    let mut lib = Lib::default();
    for i in 0..3 {
        lib.tracks.push(rt(&format!("{i}"), "T", "1", "A"));
    }
    let cat = catalog_of(lib);
    let history = vec![
        PlayEvent { track_id: 0, age_s: 10, completed: true, source: PlaySource::Library, skipped: false, local_hour: None },
        PlayEvent { track_id: 99, age_s: 5, completed: true, source: PlaySource::Library, skipped: false, local_hour: None },
        PlayEvent { track_id: 1, age_s: 20, completed: true, source: PlaySource::Library, skipped: false, local_hour: None },
    ];
    let profile = TasteProfile::build(&cat, &history);
    assert_eq!(profile.plays, 2, "the bad row is not a play");
    let mix = mix_from_history(&cat, &history, &[], 10, 1);
    assert!(mix.iter().all(|t| *t < 3));
    assert_eq!(mix.len(), 2);
    assert_eq!(top_rated_items(&cat, &history, 10, DEFAULT_RATING_SETTINGS).len(), 2);
}

/// The exploration share is read from the tuning and clamped to 0..1: a slider
/// cannot ask for more than the whole batch.
#[test]
fn the_exploration_share_is_clamped_to_the_whole_batch() {
    let such = Tuning { exploration_share: 2.0, ..Tuning::default() };
    assert_eq!(such.exploration(), 1.0);
    let none = Tuning { exploration_share: -1.0, ..Tuning::default() };
    assert_eq!(none.exploration(), 0.0);
}

/// Cold start applies the same two exclusions as the warm pass: queued/seeded
/// tracks, and the tracks of a release the person waved away.
#[test]
fn cold_start_applies_skip_and_dismissed() {
    let mut lib = Lib::default();
    for i in 0..4 {
        lib.tracks.push(rt_album(
            &format!("{i}"),
            "T",
            "1",
            "A",
            &format!("Rel {i}"),
            &format!("{i}"),
        ));
    }
    let cat = catalog_of(lib);
    let rec = Recommender::new(&cat);
    let mut skip = HashSet::new();
    skip.insert(0);
    let mut dismissed = HashSet::new();
    dismissed.insert(cat.tracks[1].album_id);
    let out = rec.cold_start(&cat, 10, &skip, &dismissed);
    assert!(out.iter().all(|s| s.track_id != 0));
    assert!(out.iter().all(|s| s.track_id != 1));
    assert_eq!(out.len(), 2);
}

/// The album cold start is upstream first, then popularity, then the release's
/// own size.
#[test]
fn album_cold_start_orders_upstream_then_popularity_then_size() {
    let mut lib = Lib::default();
    // three library albums with descending popularity, one upstream
    for (id, title, pop) in [("1", "Big", 30u32), ("2", "Small", 10), ("3", "Undescribed", 0)] {
        lib.albums.push(TAlbum::new(
            id,
            title,
            id,
            "A",
            "Neo-Soul",
            "N",
            2000,
            pop,
            "album",
            "album",
        ));
        lib.tracks.push(rt_album(&format!("t{id}"), "T", id, "A", title, id));
    }
    let mut cat = catalog_of(lib);
    add_upstream(&mut cat, &[rt_album("up", "New", "9", "B", "New Release", "9")]);
    let rec = Recommender::new(&cat);
    let profile = TasteProfile::build(&cat, &[]);
    let out = rec.suggest_albums(&cat, &profile, &[], 4, &empty_dismissed());
    let titles: Vec<&str> = out.iter().map(|s| cat.albums[s.album_id].title.as_str()).collect();
    assert_eq!(titles[0], "New Release", "upstream first: {titles:?}");
    assert_eq!(titles[1], "Big", "then the catalogue's own popularity: {titles:?}");
    assert_eq!(titles[2], "Small", "{titles:?}");
}

/// A new-discovery pick is offered as its whole release, and two picks from one
/// release collapse into a single entry.
#[test]
fn shelf_entries_collapse_picks_from_one_release() {
    let mut lib = Lib::default();
    lib.tracks.push(rt_album("held", "Held", "1", "Ada", "Held Release", "7"));
    let mut cat = catalog_of(lib);
    // three upstream tracks from one artist and one release
    add_upstream(
        &mut cat,
        &[
            rt_album("n1", "New 1", "2", "Bo", "New Release", "8"),
            rt_album("n2", "New 2", "2", "Bo", "New Release", "8"),
        ],
    );
    let history = plays(1);
    let profile = TasteProfile::build(&cat, &history);
    let rec = Recommender::new(&cat);
    let entries = rec.shelf_entries(&cat, &profile, &history, 3, &empty_skip(), &empty_dismissed());
    let releases: Vec<&ShelfEntry> = entries
        .iter()
        .filter(|e| matches!(e, ShelfEntry::Release { .. }))
        .collect();
    assert_eq!(releases.len(), 1, "two picks from one release collapse into one: {entries:?}");
    match releases[0] {
        ShelfEntry::Release { album_id, track_ids, reason, exploratory, .. } => {
            assert_eq!(cat.albums[*album_id].title, "New Release");
            assert_eq!(track_ids.len(), 2);
            assert!(
                matches!(reason, Reason::UpstreamTrack | Reason::StretchFromQobuzTrack),
                "release shelf preserves the underlying taste reason, got {reason:?}"
            );
            assert!(*exploratory);
        }
        _ => unreachable!(),
    }
}

// ── 2026-12-14: skips, time of day, library share, flow ─────────────────────
// The person's report of 2026-12-14 (translated): "the taste recommender still
// seems to suggest a lot from my saved albums/tracks. I want it to have a
// better 'flow' and adapt better to the time of day … as few skips as
// possible, and the taste playlists played as often as possible". Each rule
// below is the rebuild's own (see the constants' docs); these pin it.

use crate::model::{Album, Artist, Track};

fn ev(track_id: usize, age_s: u64, completed: bool, skipped: bool, source: PlaySource) -> PlayEvent {
    PlayEvent { track_id, age_s, completed, source, skipped, local_hour: None }
}

fn ev_at(track_id: usize, age_s: u64, hour: Option<u8>) -> PlayEvent {
    PlayEvent {
        track_id,
        age_s,
        completed: true,
        source: PlaySource::Library,
        skipped: false,
        local_hour: hour,
    }
}

/// One track spec for [`hand_catalog`]: (artist, genre, parent, label, year,
/// duration, in_library). Every track is its own one-track album.
type Spec<'a> = (usize, &'a str, &'a str, &'a str, u16, u32, bool);

fn hand_catalog(specs: &[Spec]) -> Catalog {
    let n_artists = specs.iter().map(|s| s.0).max().unwrap_or(0) + 1;
    let artists = (0..n_artists)
        .map(|i| Artist {
            id: i,
            qobuz_id: format!("ar{i}"),
            name: format!("Artist {i}"),
            main_genre: String::new(),
            plays: 0,
            cover: None,
        })
        .collect();
    let mut tracks = Vec::new();
    let mut albums = Vec::new();
    for (i, s) in specs.iter().enumerate() {
        tracks.push(Track {
            id: i,
            qobuz_id: format!("t{i}"),
            title: format!("Track {i}"),
            artist_id: s.0,
            album_id: i,
            genre: s.1.into(),
            parent_genre: s.2.into(),
            label: s.3.into(),
            year: s.4,
            duration_s: s.5,
            hires: false,
            plays: 0,
            cover: None,
            in_library: s.6,
        });
        albums.push(Album {
            id: i,
            qobuz_id: format!("al{i}"),
            title: format!("Album {i}"),
            artist_id: s.0,
            genre: s.1.into(),
            parent_genre: s.2.into(),
            label: s.3.into(),
            year: s.4,
            hires: false,
            track_ids: vec![i],
            plays: 0,
            popularity: 0.0,
            cover: None,
            tracks_count: 10,
            release_type: "album".into(),
            product_type: "album".into(),
        });
    }
    Catalog { tracks, albums, artists }
}

fn sugg(t: usize) -> Suggestion {
    Suggestion { track_id: t, score: 0.0, reasons: vec![], exploratory: false }
}

fn ids(v: &[Suggestion]) -> Vec<usize> {
    v.iter().map(|s| s.track_id).collect()
}

// ── A5: classify_listen ─────────────────────────────────────────────────────

#[test]
fn classify_listen_with_an_unknown_duration() {
    assert_eq!(classify_listen(0, 0), ListenOutcome::Skipped);
    assert_eq!(classify_listen(SKIP_EARLY_S - 1, 0), ListenOutcome::Skipped);
    assert_eq!(classify_listen(SKIP_EARLY_S, 0), ListenOutcome::Partial);
    assert_eq!(classify_listen(UNKNOWN_DURATION_COMPLETED_S - 1, 0), ListenOutcome::Partial);
    assert_eq!(classify_listen(UNKNOWN_DURATION_COMPLETED_S, 0), ListenOutcome::Completed);
}

#[test]
fn classify_listen_at_its_boundaries() {
    // a 300 s track: completed from 255 s (0.85), skipped under 150 s (0.5)
    assert_eq!(classify_listen(300, 300), ListenOutcome::Completed);
    assert_eq!(classify_listen(255, 300), ListenOutcome::Completed);
    assert_eq!(classify_listen(254, 300), ListenOutcome::Partial);
    assert_eq!(classify_listen(150, 300), ListenOutcome::Partial);
    assert_eq!(classify_listen(149, 300), ListenOutcome::Skipped);
    assert_eq!(classify_listen(29, 300), ListenOutcome::Skipped);
    // a 1000 s track: the "within ten seconds of the end" rule is not needed,
    // the share rule already holds; the 30 s rule is dominated by the half
    assert_eq!(classify_listen(850, 1000), ListenOutcome::Completed);
    assert_eq!(classify_listen(499, 1000), ListenOutcome::Skipped);
    // a 40 s interlude: heard to within ten seconds of its end is completed,
    // even though that is under the 30 s skip line's reach
    assert_eq!(classify_listen(30, 40), ListenOutcome::Completed);
    assert_eq!(classify_listen(29, 40), ListenOutcome::Skipped);
    // a 20 s sting: ten seconds in is within ten of the end
    assert_eq!(classify_listen(10, 20), ListenOutcome::Completed);
    assert_eq!(classify_listen(9, 20), ListenOutcome::Skipped);
    // listening past the end (a scrub back) is still completed
    assert_eq!(classify_listen(900, 300), ListenOutcome::Completed);
}

#[test]
fn listen_outcomes_round_trip_their_keys_and_flags() {
    for o in [ListenOutcome::Completed, ListenOutcome::Partial, ListenOutcome::Skipped] {
        assert_eq!(ListenOutcome::from_key(o.key()), Some(o));
    }
    assert_eq!(ListenOutcome::from_key("nonsense"), None);
    assert_eq!(ListenOutcome::Completed.flags(), (true, false));
    assert_eq!(ListenOutcome::Partial.flags(), (false, false));
    assert_eq!(ListenOutcome::Skipped.flags(), (false, true));
}

#[test]
fn an_old_play_row_without_the_new_fields_still_parses() {
    let row: PlayEvent =
        serde_json::from_str(r#"{"track_id":3,"age_s":60,"completed":true,"source":"library"}"#)
            .unwrap();
    assert!(!row.skipped);
    assert_eq!(row.local_hour, None);
    let t: Tuning = serde_json::from_str(r#"{"exploration_share":0.3}"#).unwrap();
    assert_eq!(t.library_share, LIBRARY_SHARE);
    assert_eq!(t.flow, FLOW_WEIGHT);
}

// ── A2: time of day ─────────────────────────────────────────────────────────

#[test]
fn the_time_of_day_factor_is_one_at_the_hour_and_falls_to_twelve_hours_away() {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
    assert!(close(time_of_day_factor(8, 8), 1.0));
    assert!(close(time_of_day_factor(8, 20), 1.0 - TIME_OF_DAY_WEIGHT));
    assert!(close(time_of_day_factor(8, 14), 1.0 - TIME_OF_DAY_WEIGHT * 0.5));
    // circular: 23:00 and 01:00 are two hours apart, like 01:00 and 03:00
    assert!(close(time_of_day_factor(23, 1), time_of_day_factor(1, 3)));
    assert!(close(time_of_day_factor(1, 23), time_of_day_factor(23, 1)));
    assert!(time_of_day_factor(8, 9) > time_of_day_factor(8, 10));
    // an hour above 23 is read modulo 24
    assert!(close(time_of_day_factor(25, 1), 1.0));
}

#[test]
fn plays_near_the_current_hour_weigh_more() {
    let cat = hand_catalog(&[
        (0, "Jazz", "Jazz", "L", 2000, 300, true),
        (1, "Metal", "Rock", "M", 2000, 300, true),
    ]);
    let history = vec![ev_at(0, 3_600, Some(8)), ev_at(1, 3_600, Some(20))];
    let morning = TasteProfile::build_for(&cat, &history, Some(8));
    let evening = TasteProfile::build_for(&cat, &history, Some(20));
    let anytime = TasteProfile::build_for(&cat, &history, None);
    assert!(morning.artist[&0] > morning.artist[&1], "{morning:?}");
    assert!(evening.artist[&1] > evening.artist[&0], "{evening:?}");
    assert!((anytime.artist[&0] - anytime.artist[&1]).abs() < 1e-6);
    assert_eq!(TasteProfile::build(&cat, &history), anytime, "build is build_for(.., None)");

    // an unknown hour counts fully: it is not pushed down like a far one
    let history = vec![ev_at(0, 3_600, None), ev_at(1, 3_600, Some(20))];
    let morning = TasteProfile::build_for(&cat, &history, Some(8));
    assert!(morning.artist[&0] > morning.artist[&1]);
}

// ── A3: skips teach the engine ──────────────────────────────────────────────

#[test]
fn a_skip_adds_no_positive_weight_and_a_partial_play_keeps_its_share() {
    let cat = hand_catalog(&[
        (0, "Jazz", "Jazz", "L", 2000, 300, true),
        (1, "Metal", "Rock", "M", 2000, 300, true),
        (2, "Folk", "Folk", "N", 2000, 300, true),
        (3, "Pop", "Pop", "O", 2000, 300, true),
    ]);
    let history = vec![
        ev(0, 60, false, true, PlaySource::Suggestion), // skipped
        ev(1, 60, true, false, PlaySource::Library),    // completed
        ev(2, 60, false, false, PlaySource::Library),   // partial
    ];
    let p = TasteProfile::build(&cat, &history);
    assert!(!p.artist.contains_key(&0), "a skipped artist gains no liking: {p:?}");
    assert!(!p.genre.contains_key("Jazz"));
    assert_eq!(p.plays, 2, "a skip is not counted as a play");
    let ratio = p.artist[&2] / p.artist[&1];
    assert!((ratio - PARTIAL_PLAY_WEIGHT).abs() < 1e-4, "partial = {PARTIAL_PLAY_WEIGHT}: {ratio}");
    assert!(p.skipped_artist[&0] > 0.0);
    assert!(p.skipped_genre["Jazz"] > 0.0);
    assert!(p.skipped_track[&0] > 0.0);

    // skips alone leave the profile empty (cold start), exactly as before
    let only_skips = TasteProfile::build(&cat, &[ev(0, 60, false, true, PlaySource::Library)]);
    assert!(only_skips.is_empty());
}

#[test]
fn skip_aversion_saturates_and_is_cancelled_by_completed_plays() {
    let cat = hand_catalog(&[
        (0, "Jazz", "Jazz", "L", 2000, 300, true),
        (1, "Metal", "Rock", "M", 2000, 300, true),
    ]);
    let mut history = Vec::new();
    for _ in 0..3 {
        history.push(ev(0, 60, false, true, PlaySource::Suggestion));
    }
    for _ in 0..5 {
        history.push(ev(1, 60, true, false, PlaySource::Suggestion));
    }
    history.push(ev(1, 60, false, true, PlaySource::Suggestion));
    let p = TasteProfile::build(&cat, &history);
    let hated = p.skipped_artist[&0];
    let loved = p.skipped_artist[&1];
    assert!(hated > 0.9 && hated <= 1.0, "skipped 3×, never finished: {hated}");
    assert!(loved < 0.15, "finished 5×, skipped once: {loved}");
    assert!(p.skipped_genre["Jazz"] > 0.9);
    assert!(p.skipped_genre["Metal"] < 0.15);
    assert!(p.skipped_track[&0] > 0.9);
    assert!(p.skipped_track[&1] < 0.15);
}

/// A shelf over: a played library track (artist 0) and upstream candidates by
/// artists 1..=3, all equally affine; artist 1's other track is the one skipped.
fn skip_shelf() -> Catalog {
    hand_catalog(&[
        (0, "Soul", "Soul", "L", 2000, 300, true),  // 0 played
        (1, "Soul", "Soul", "L", 2000, 300, false), // 1 by the skipped artist
        (2, "Soul", "Soul", "L", 2000, 300, false), // 2
        (3, "Soul", "Soul", "L", 2000, 300, false), // 3
        (1, "Soul", "Soul", "L", 2000, 300, false), // 4 the skipped track
        (4, "Soul", "Soul", "L", 2000, 300, false), // 5
    ])
}

fn plain_tuning() -> Tuning {
    Tuning { exploration_share: 0.0, flow: 0.0, library_share: 1.0, ..Tuning::default() }
}

#[test]
fn a_skipped_track_and_its_artist_fall_down_the_track_shelf() {
    let cat = skip_shelf();
    let rec = Recommender::with_tuning(&cat, plain_tuning());
    let base = vec![ev(0, 60, true, false, PlaySource::Library)];
    let mut skipped = base.clone();
    for _ in 0..3 {
        skipped.push(ev(4, 120, false, true, PlaySource::Suggestion));
    }
    let before = rec.suggest_skipping(
        &cat,
        &TasteProfile::build(&cat, &base),
        &base,
        6,
        &empty_skip(),
        &empty_dismissed(),
    );
    let after = rec.suggest_skipping(
        &cat,
        &TasteProfile::build(&cat, &skipped),
        &skipped,
        6,
        &empty_skip(),
        &empty_dismissed(),
    );
    let pos = |v: &[Suggestion], t: usize| v.iter().position(|s| s.track_id == t);
    assert_eq!(pos(&before, 1), Some(0), "with no skips the first equal candidate leads: {before:?}");
    let after_ids = ids(&after);
    for fresh in [2, 3, 5] {
        assert!(
            pos(&after, 1).is_none_or(|p| p > pos(&after, fresh).unwrap()),
            "a track by the skipped artist falls below every equal fresh one: {after_ids:?}"
        );
    }
}

/// The penalty itself, measured on the raw score: with diversity, exploration,
/// flow and the library cap off, and the skipped artist's other track held out,
/// a pick's score is its taste score, so the difference between the profile and
/// the same profile with its skip aversions cleared is exactly the penalty.
#[test]
fn the_skip_penalties_are_subtracted_from_the_score() {
    let cat = skip_shelf();
    let tuning = Tuning { diversity_weight: 0.0, max_per_artist: 10, max_albums_per_artist: 10, ..plain_tuning() };
    let rec = Recommender::with_tuning(&cat, tuning);
    let mut history = vec![ev(0, 60, true, false, PlaySource::Library)];
    for _ in 0..3 {
        history.push(ev(4, 120, false, true, PlaySource::Suggestion));
    }
    let p = TasteProfile::build(&cat, &history);
    let mut q = p.clone();
    q.skipped_artist.clear();
    q.skipped_genre.clear();
    q.skipped_track.clear();
    let (st, sa, sg) = (
        p.skipped_track.get(&4).copied().unwrap_or(0.0),
        p.skipped_artist.get(&1).copied().unwrap_or(0.0),
        p.skipped_genre.get("Soul").copied().unwrap_or(0.0),
    );
    assert!(st > 0.9 && sa > 0.5 && sg > 0.0, "{p:?}");

    let hold_out: HashSet<usize> = [1].into_iter().collect();
    let score_of = |prof: &TasteProfile| {
        rec.suggest_skipping(&cat, prof, &history, 6, &hold_out, &empty_dismissed())
            .into_iter()
            .find(|s| s.track_id == 4)
            .map(|s| s.score)
            .unwrap()
    };
    let want = SKIPPED_TRACK_PENALTY * st + SKIPPED_ARTIST_PENALTY * sa + SKIPPED_GENRE_PENALTY * sg;
    let got = score_of(&q) - score_of(&p);
    assert!((got - want).abs() < 1e-4, "track penalty {got}, want {want}");

    let album_score = |prof: &TasteProfile| {
        rec.suggest_albums(&cat, prof, &history, 6, &hold_out)
            .into_iter()
            .find(|a| a.album_id == 4)
            .map(|a| a.score)
            .unwrap()
    };
    let want = ALBUM_SKIPPED_TRACK_SHARE * SKIPPED_TRACK_PENALTY * st
        + SKIPPED_ARTIST_PENALTY * sa
        + SKIPPED_GENRE_PENALTY * sg;
    let got = album_score(&q) - album_score(&p);
    assert!((got - want).abs() < 1e-4, "release penalty {got}, want {want}");
}

#[test]
fn a_skipped_artist_is_never_a_stretch() {
    let cat = skip_shelf();
    let history = vec![
        ev(0, 60, true, false, PlaySource::Library),
        ev(4, 60, false, true, PlaySource::Suggestion),
    ];
    let p = TasteProfile::build(&cat, &history);
    assert!(!artist_outside_the_listening(&p, 1), "artist 1 was skipped: it is known");
    assert!(artist_outside_the_listening(&p, 2));
    let rec = Recommender::with_tuning(&cat, Tuning { exploration_share: 1.0, ..plain_tuning() });
    let out = rec.suggest_skipping(&cat, &p, &history, 6, &empty_skip(), &empty_dismissed());
    for s in out.iter().filter(|s| s.exploratory) {
        assert_ne!(cat.tracks[s.track_id].artist_id, 1, "{out:?}");
    }
}

#[test]
fn a_skipped_artist_falls_down_the_album_shelf() {
    let cat = skip_shelf();
    let rec = Recommender::with_tuning(&cat, plain_tuning());
    let base = vec![ev(0, 60, true, false, PlaySource::Library)];
    let mut skipped = base.clone();
    for _ in 0..3 {
        skipped.push(ev(4, 120, false, true, PlaySource::Suggestion));
    }
    let before = rec.suggest_albums(&cat, &TasteProfile::build(&cat, &base), &base, 6, &empty_dismissed());
    let after =
        rec.suggest_albums(&cat, &TasteProfile::build(&cat, &skipped), &skipped, 6, &empty_dismissed());
    let first_artist = |v: &[AlbumSuggestion]| cat.albums[v[0].album_id].artist_id;
    assert_eq!(first_artist(&before), 1, "{before:?}");
    assert_ne!(first_artist(&after), 1, "{after:?}");
}

// ── A4: source weights and the seed fade ────────────────────────────────────

#[test]
fn library_seeds_fade_as_real_listening_grows() {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
    assert!(close(library_seed_weight(0), 0.70));
    assert!(close(library_seed_weight(40), 0.35));
    assert!(close(library_seed_weight(120), 0.175));

    let cat = hand_catalog(&[
        (0, "Jazz", "Jazz", "L", 2000, 300, true),
        (1, "Metal", "Rock", "M", 2000, 300, true),
    ]);
    let mut history = vec![ev(0, 0, false, false, PlaySource::LibrarySeed)];
    history.extend((0..120).map(|_| ev(1, 0, true, false, PlaySource::Library)));
    let p = TasteProfile::build(&cat, &history);
    let play_sum = 120.0 * (1.0 + (121.0f32).ln());
    let expected = 0.175 / play_sum;
    let ratio = p.artist[&0] / p.artist[&1];
    assert!((ratio - expected).abs() < expected * 1e-3, "seed/play = {ratio}, want {expected}");
}

#[test]
fn a_finished_taste_playlist_play_counts_as_much_as_a_library_play() {
    assert_eq!(source_weight(PlaySource::Suggestion), SOURCE_WEIGHT_SUGGESTION);
    assert_eq!(SOURCE_WEIGHT_SUGGESTION, SOURCE_WEIGHT_LIBRARY);
    assert_eq!(source_weight(PlaySource::Search), SOURCE_WEIGHT_SEARCH);
    let cat = hand_catalog(&[
        (0, "Jazz", "Jazz", "L", 2000, 300, true),
        (1, "Metal", "Rock", "M", 2000, 300, true),
    ]);
    let history = vec![
        ev(0, 60, true, false, PlaySource::Suggestion),
        ev(1, 60, true, false, PlaySource::Library),
    ];
    let p = TasteProfile::build(&cat, &history);
    assert!((p.artist[&0] - p.artist[&1]).abs() < 1e-6, "{p:?}");
}

// ── A6: the library share ───────────────────────────────────────────────────

fn library_and_upstream(n_lib: usize, n_up: usize) -> Catalog {
    let mut specs: Vec<Spec> = Vec::new();
    for i in 0..n_lib {
        specs.push((i + 1, "Soul", "Soul", "L", 2000, 300, true));
    }
    for i in 0..n_up {
        specs.push((n_lib + i + 1, "Soul", "Soul", "L", 2000, 300, false));
    }
    // the played record, by artist 0, last
    specs.push((0, "Soul", "Soul", "L", 2000, 300, true));
    hand_catalog(&specs)
}

#[test]
fn at_most_a_quarter_of_a_batch_is_the_library() {
    let cat = library_and_upstream(20, 20);
    let played = cat.tracks.len() - 1;
    let history = vec![ev(played, 60, true, false, PlaySource::Library)];
    let profile = TasteProfile::build(&cat, &history);
    for exploration in [0.0, 0.5] {
        // no upstream bonus: library and upstream are exactly as affine, and
        // the library rows come first in the catalogue, so only the cap can
        // keep them out
        let tuning = Tuning {
            upstream_track_bonus: 0.0,
            exploration_share: exploration,
            ..Tuning::default()
        };
        let rec = Recommender::with_tuning(&cat, tuning);
        let out = rec.suggest_skipping(&cat, &profile, &history, 10, &empty_skip(), &empty_dismissed());
        assert_eq!(out.len(), 10);
        let lib = out.iter().filter(|s| cat.tracks[s.track_id].in_library).count();
        assert!(lib <= 3, "ceil(10 × 0.25) = 3 library tracks at most, got {lib}: {out:?}");
    }
}

#[test]
fn the_library_cap_never_leaves_a_batch_short() {
    let cat = library_and_upstream(20, 2);
    let played = cat.tracks.len() - 1;
    let history = vec![ev(played, 60, true, false, PlaySource::Library)];
    let profile = TasteProfile::build(&cat, &history);
    let rec = Recommender::new(&cat);
    let out = rec.suggest_skipping(&cat, &profile, &history, 10, &empty_skip(), &empty_dismissed());
    assert_eq!(out.len(), 10, "{out:?}");
    let up = out.iter().filter(|s| !cat.tracks[s.track_id].in_library).count();
    assert_eq!(up, 2, "both upstream tracks are in");
}

#[test]
fn the_stretch_never_picks_a_library_track() {
    let cat = library_and_upstream(10, 3);
    let played = cat.tracks.len() - 1;
    let history = vec![ev(played, 60, true, false, PlaySource::Library)];
    let profile = TasteProfile::build(&cat, &history);
    let rec = Recommender::with_tuning(&cat, Tuning { exploration_share: 1.0, ..Tuning::default() });
    let out = rec.suggest_skipping(&cat, &profile, &history, 8, &empty_skip(), &empty_dismissed());
    assert_eq!(out.len(), 8);
    for s in &out {
        if s.reasons.contains(&Reason::StretchOutside) || s.reasons.contains(&Reason::StretchFromQobuzTrack) {
            assert!(!cat.tracks[s.track_id].in_library, "a stretch is discovery: {s:?}");
        }
    }
}

#[test]
fn at_most_a_quarter_of_the_album_shelf_is_the_library() {
    let cat = library_and_upstream(8, 8);
    let played = cat.tracks.len() - 1;
    let history = vec![ev(played, 60, true, false, PlaySource::Library)];
    let profile = TasteProfile::build(&cat, &history);
    let tuning = Tuning { album_upstream_bonus: 0.0, ..Tuning::default() };
    let rec = Recommender::with_tuning(&cat, tuning);
    let out = rec.suggest_albums(&cat, &profile, &history, 4, &empty_dismissed());
    assert_eq!(out.len(), 4);
    let lib = out.iter().filter(|a| cat.tracks[cat.albums[a.album_id].track_ids[0]].in_library).count();
    assert!(lib <= 1, "ceil(4 × 0.25) = 1, got {lib}: {out:?}");

    let short = library_and_upstream(8, 1);
    let history = vec![ev(short.tracks.len() - 1, 60, true, false, PlaySource::Library)];
    let profile = TasteProfile::build(&short, &history);
    let rec = Recommender::with_tuning(&short, tuning);
    assert_eq!(rec.suggest_albums(&short, &profile, &history, 4, &empty_dismissed()).len(), 4);
}

#[test]
fn cold_start_leads_with_music_the_account_does_not_hold() {
    let mut cat = library_and_upstream(3, 2);
    for t in cat.tracks.iter_mut() {
        t.plays = if t.in_library { 100 } else { 1 };
    }
    let rec = Recommender::new(&cat);
    let out = rec.cold_start(&cat, 4, &empty_skip(), &empty_dismissed());
    assert!(!cat.tracks[out[0].track_id].in_library);
    assert!(!cat.tracks[out[1].track_id].in_library);
    assert!(cat.tracks[out[2].track_id].in_library);
}

// ── A7: flow ────────────────────────────────────────────────────────────────

#[test]
fn transition_similarity_reads_the_two_records_own_metadata() {
    let cat = hand_catalog(&[
        (0, "Jazz", "Jazz", "Blue", 1960, 300, true),
        (1, "Jazz", "Jazz", "Blue", 1960, 300, true),
        (2, "Metal", "Rock", "Loud", 2020, 100, true),
        (3, "Bebop", "Jazz", "Blue", 1970, 150, true),
        (4, "", "", "", 0, 0, true),
    ]);
    let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
    assert!(close(transition_similarity(&cat, 0, 1), 1.0));
    // nothing shared; 40 years apart; durations 300 vs 100 → 1 − 200/300
    assert!(close(transition_similarity(&cat, 0, 2), TRANSITION_DURATION * (1.0 - 200.0 / 300.0)));
    // same parent and label, ten years apart, half the length
    let want = TRANSITION_SAME_PARENT + TRANSITION_ERA * 0.5 + TRANSITION_SAME_LABEL + TRANSITION_DURATION * 0.5;
    assert!(close(transition_similarity(&cat, 0, 3), want));
    assert!(close(transition_similarity(&cat, 3, 0), want), "symmetric");
    // unknowns never match
    assert!(close(transition_similarity(&cat, 4, 4), 0.0));
    assert!(close(transition_similarity(&cat, 0, 99), 0.0));
}

fn genre_cat(genres: &[(usize, &'static str)]) -> Catalog {
    let specs: Vec<Spec> = genres
        .iter()
        .map(|(a, g)| (*a, *g, *g, "L", 2000, 300, false))
        .collect();
    hand_catalog(&specs)
}

#[test]
fn flow_zero_leaves_the_order_alone() {
    let cat = genre_cat(&[(0, "Jazz"), (1, "Metal"), (2, "Jazz"), (3, "Metal")]);
    let picks: Vec<Suggestion> = (0..4).map(sugg).collect();
    assert_eq!(ids(&sequence_for_flow(&cat, picks.clone(), Some(1), 0.0)), vec![0, 1, 2, 3]);
    assert_eq!(ids(&sequence_for_flow(&cat, picks, None, -1.0)), vec![0, 1, 2, 3]);
}

#[test]
fn flow_groups_a_batch_that_alternates_two_genres() {
    let g: Vec<(usize, &str)> =
        (0..8).map(|i| (i, if i % 2 == 0 { "Jazz" } else { "Metal" })).collect();
    let cat = genre_cat(&g);
    let picks: Vec<Suggestion> = (0..8).map(sugg).collect();
    let out = sequence_for_flow(&cat, picks, None, 1.0);
    assert_eq!(out.len(), 8);
    let mut sorted = ids(&out);
    sorted.sort();
    assert_eq!(sorted, (0..8).collect::<Vec<_>>(), "the same picks, reordered");
    let changes = out
        .windows(2)
        .filter(|w| cat.tracks[w[0].track_id].genre != cat.tracks[w[1].track_id].genre)
        .count();
    assert!(changes <= 2, "7 genre changes in, {changes} out: {:?}", ids(&out));
    assert_eq!(out[0].track_id, 0, "with no anchor the top pick opens");
}

#[test]
fn flow_never_puts_one_artist_twice_in_a_row_when_it_can_avoid_it() {
    let cat = genre_cat(&[(0, "Jazz"), (0, "Jazz"), (1, "Jazz"), (1, "Jazz"), (2, "Jazz"), (2, "Jazz")]);
    let picks: Vec<Suggestion> = (0..6).map(sugg).collect();
    let out = sequence_for_flow(&cat, picks, None, 1.0);
    for w in out.windows(2) {
        assert_ne!(
            cat.tracks[w[0].track_id].artist_id,
            cat.tracks[w[1].track_id].artist_id,
            "{:?}",
            ids(&out)
        );
    }
}

#[test]
fn flow_continues_from_the_anchor() {
    // rank 0 is Jazz, rank 1 Metal; the track just played (5) is Metal
    let cat = genre_cat(&[(0, "Jazz"), (1, "Metal"), (2, "Jazz"), (3, "Metal"), (4, "Jazz"), (5, "Metal")]);
    let picks: Vec<Suggestion> = (0..5).map(sugg).collect();
    let out = sequence_for_flow(&cat, picks, Some(5), FLOW_WEIGHT);
    assert_eq!(cat.tracks[out[0].track_id].genre, "Metal", "{:?}", ids(&out));
}

#[test]
fn flow_keeps_every_pick_within_a_window_of_its_rank() {
    // rank 0 is the odd one out; everything else flows from the anchor
    let mut g: Vec<(usize, &str)> = vec![(0, "Jazz")];
    g.extend((1..20).map(|i| (i, "Metal")));
    g.push((20, "Metal")); // the anchor
    let cat = genre_cat(&g);
    let picks: Vec<Suggestion> = (0..20).map(sugg).collect();
    let out = sequence_for_flow(&cat, picks, Some(20), 1.0);
    for (pos, s) in out.iter().enumerate() {
        assert!(pos < s.track_id + FLOW_WINDOW, "track {} moved to {pos}: {:?}", s.track_id, ids(&out));
    }
    let top = out.iter().position(|s| s.track_id == 0).unwrap();
    assert!(top < FLOW_WINDOW, "the top pick stays near the front: {top}");
    assert!(top > 0, "but the flow did move it off the anchor's genre");
}

#[test]
fn the_track_shelf_is_sequenced_and_its_stretch_is_spread_through_it() {
    // 12 upstream, equally affine apart from their genre, plus one played track
    let mut specs: Vec<Spec> = Vec::new();
    for i in 0..12 {
        let g = if i % 2 == 0 { "Soul" } else { "Funk" };
        specs.push((i + 1, g, g, "L", 2000, 300, false));
    }
    specs.push((0, "Soul", "Soul", "L", 2000, 300, true));
    let cat = hand_catalog(&specs);
    let history = vec![ev(12, 60, true, false, PlaySource::Library)];
    let profile = TasteProfile::build(&cat, &history);
    let at = |flow: f32, exploration: f32| {
        let rec = Recommender::with_tuning(
            &cat,
            Tuning { flow, exploration_share: exploration, ..Tuning::default() },
        );
        rec.suggest_skipping(&cat, &profile, &history, 10, &empty_skip(), &empty_dismissed())
    };
    let plain = at(0.0, 0.5);
    let flowing = at(1.0, 0.5);
    let mut a = ids(&plain);
    let mut b = ids(&flowing);
    a.sort();
    b.sort();
    assert_eq!(a, b, "flow reorders, it does not choose");
    let stretch_at: Vec<usize> = plain
        .iter()
        .enumerate()
        .filter(|(_, s)| s.reasons.contains(&Reason::StretchFromQobuzTrack))
        .map(|(i, _)| i)
        .collect();
    assert!(!stretch_at.is_empty(), "{plain:?}");
    assert!(stretch_at[0] < plain.len() / 2, "the stretch is spread, not a block at the end: {stretch_at:?}");
}

// ── Review follow-ups (2026-12-14) ──────────────────────────────────────────

/// A history made only of skips leaves the profile empty (skips are no
/// positive evidence, and `is_empty` keeps its meaning), so the batch comes from
/// the cold start. The cold start must still hear the skips: the tracks just
/// skipped are not offered straight back, and their artist falls behind fresh
/// ones — before this, the very tracks skipped led the next batch again by
/// their catalogue popularity.
#[test]
fn a_history_of_only_skips_does_not_offer_the_skipped_tracks_back() {
    // tracks 0..=3 by artist 0, 4..=9 by artists 1..=6; popularity 100..91
    let mut specs: Vec<Spec> = Vec::new();
    for i in 0..10usize {
        let artist = if i < 4 { 0 } else { i - 3 };
        specs.push((artist, "Pop", "Pop", "L", 2000, 200, false));
    }
    let mut cat = hand_catalog(&specs);
    for (i, t) in cat.tracks.iter_mut().enumerate() {
        t.plays = 100 - i as u32;
    }
    let history: Vec<PlayEvent> =
        (0..3).map(|t| ev(t, 60, false, true, PlaySource::Suggestion)).collect();
    let profile = TasteProfile::build_for(&cat, &history, None);
    assert!(profile.is_empty(), "skips alone are no profile");
    let rec = Recommender::new(&cat);
    let out = rec.suggest_skipping(&cat, &profile, &history, 5, &empty_skip(), &empty_dismissed());
    assert_eq!(ids(&out), vec![4, 5, 6, 7, 8], "no skipped track, no skipped artist: {out:?}");
    // never handed over short: with nothing else left, the skipped come last
    let all = rec.suggest_skipping(&cat, &profile, &history, 10, &empty_skip(), &empty_dismissed());
    assert_eq!(all.len(), 10);
    assert_eq!(&ids(&all)[7..], &[0, 1, 2], "{all:?}");
}

/// The flow's anchor is the track the person is listening on from: the newest
/// row that is not a library seed and was not skipped (a skip is the person
/// moving away from it). Rows of equal age — the desktop pushes every play of
/// the running session with age 0 — go to the one appended last, the same tie
/// rule as `listen::mark_outcome`.
#[test]
fn the_flow_anchor_is_the_newest_unskipped_play_and_ties_go_to_the_last_row() {
    let seed = PlayEvent { source: PlaySource::LibrarySeed, ..ev(9, 0, false, false, PlaySource::Library) };
    let history = vec![
        ev(1, 0, true, false, PlaySource::Library),
        ev(2, 0, true, false, PlaySource::Library),
        ev(3, 0, false, true, PlaySource::Suggestion),
        seed,
        ev(4, 500, true, false, PlaySource::Library),
        ev(99, 0, true, false, PlaySource::Library),
    ];
    assert_eq!(flow_anchor(&history, 10), Some(2));
    assert_eq!(flow_anchor(&history[3..4], 10), None, "seeds are no anchor");
    assert_eq!(flow_anchor(&history[2..3], 10), None, "a lone skip is no anchor");
}

/// Report of 2026-12-20: "de suggestions zijn elke keer hetzelfde". Without a
/// seed the engine is the fixed function it always was; two seeds give two
/// different batches over a catalogue whose candidates fit about equally well,
/// and one seed gives one batch however often it is asked.
#[test]
fn a_variety_seed_changes_the_batch_and_no_seed_keeps_it() {
    let mut lib = Lib::default();
    for i in 0..10 {
        lib.tracks.push(rt_album(
            &format!("lib{i}"),
            &format!("Saved {i}"),
            &format!("{}", i),
            &format!("Saved artist {i}"),
            &format!("Saved album {i}"),
            &format!("sa{i}"),
        ));
    }
    let mut cat = catalog_of(lib);
    let upstream: Vec<_> = (0..80)
        .map(|i| {
            rt_album(
                &format!("up{i}"),
                &format!("New {i}"),
                &format!("{}", i + 100),
                &format!("Newcomer {i}"),
                &format!("New album {i}"),
                &format!("na{i}"),
            )
        })
        .collect();
    add_upstream(&mut cat, &upstream);
    let history = plays(10);
    let profile = TasteProfile::build(&cat, &history);
    let batch = |seed: u64| -> Vec<usize> {
        Recommender::new(&cat)
            .with_seed(seed)
            .suggest_skipping(&cat, &profile, &history, 20, &empty_skip(), &empty_dismissed())
            .into_iter()
            .map(|s| s.track_id)
            .collect()
    };
    let albums = |seed: u64| -> Vec<usize> {
        Recommender::new(&cat)
            .with_seed(seed)
            .suggest_albums(&cat, &profile, &history, 10, &empty_dismissed())
            .into_iter()
            .map(|s| s.album_id)
            .collect()
    };
    assert_eq!(batch(0), batch(0), "no seed: the same batch every time");
    let (a, b) = (variety_seed(1, 20_000, 9), variety_seed(2, 20_000, 9));
    assert_eq!(batch(a), batch(a), "one seed: one batch");
    assert_ne!(batch(a), batch(b), "two seeds: two batches");
    assert_ne!(albums(a), albums(b), "the album shelf follows the seed too");
    assert_eq!(batch(a).len(), 20, "a seed never shortens the batch");
}

/// Report of 2026-12-20: "de suggesties komen nog steeds voor 80% uit m'n
/// bestaande library … 'ja dit is een stretch' maar dat is gewoon een ding wat
/// ik zelf heb opgeslagen". A Qobuz pull of few artists with many tracks each
/// fills the batch before the library does, and a saved record is never a
/// stretch, on either shelf.
#[test]
fn qobuz_fills_the_batch_before_the_library() {
    let mut lib = Lib::default();
    for i in 0..200 {
        lib.tracks.push(rt_album(
            &format!("lib{i}"),
            &format!("Saved {i}"),
            &format!("{}", i % 50),
            &format!("Saved artist {}", i % 50),
            &format!("Saved album {i}"),
            &format!("sa{i}"),
        ));
    }
    let mut cat = catalog_of(lib);
    // ten radio artists, six tracks each
    let upstream: Vec<_> = (0..60)
        .map(|i| {
            rt_album(
                &format!("up{i}"),
                &format!("New {i}"),
                &format!("{}", 1000 + i % 10),
                &format!("Radio artist {}", i % 10),
                &format!("Radio album {}", i % 10),
                &format!("ra{}", i % 10),
            )
        })
        .collect();
    add_upstream(&mut cat, &upstream);
    let history = plays(20);
    let profile = TasteProfile::build(&cat, &history);
    let rec = Recommender::new(&cat);
    let batch = rec.suggest_skipping(&cat, &profile, &history, 40, &empty_skip(), &empty_dismissed());
    assert_eq!(batch.len(), 40);
    let held = batch.iter().filter(|s| cat.tracks[s.track_id].in_library).count();
    assert!(held <= 10, "at most a quarter from the library while Qobuz has enough: {held} of 40");
    for s in &batch {
        assert!(
            !(s.exploratory && cat.tracks[s.track_id].in_library),
            "a saved track is never a stretch"
        );
    }
    let albums = rec.suggest_albums(&cat, &profile, &history, 20, &empty_dismissed());
    for a in &albums {
        let held = cat.albums[a.album_id].track_ids.iter().all(|t| cat.tracks[*t].in_library);
        assert!(!(a.exploratory && held), "a saved release is never a stretch");
        assert!(
            !a.reasons.contains(&Reason::StretchOutside) || !held,
            "a saved release is never called a stretch"
        );
    }
}

// ── Phase 1: Core Taste Algorithm & Provider-Agnostic Signal Contract ────────

use crate::signals::{
    CreditLink, CreditRole, EntityTags, EntityTarget, Impressions, LabelMetadata, LibrarySignals,
    SignalContribution, SignalStore, SimilarityEdge, SimilarityKind, WeightedTag,
};
use crate::variety::stratified_seed_order;

#[test]
fn niche_indie_label_beats_known_artist_repeat_and_regional_major_imprint() {
    // Listener plays tracks on both a tiny indie label ("Upset The Rhythm") and
    // a regional major imprint ("Universal Music Latvia"), all in "Indie Rock".
    // Candidates (all upstream, same genre & era):
    //   track 2: unplayed track by already-known top artist 0
    //   track 3: brand-new artist 2 on regional major "Universal Music Latvia" (albums_count = 25)
    //   track 4: brand-new artist 3 on tiny indie "Upset The Rhythm" (albums_count = 25)
    let cat = hand_catalog(&[
        (0, "Indie Rock", "Rock", "Upset The Rhythm", 2022, 210, true), // 0 played (indie)
        (1, "Indie Rock", "Rock", "Universal Music Latvia", 2022, 210, true), // 1 played (major)
        (0, "Indie Rock", "Rock", "Upset The Rhythm", 2022, 210, false), // 2 known artist repeat
        (2, "Indie Rock", "Rock", "Universal Music Latvia", 2022, 210, false), // 3 new artist, regional major
        (3, "Indie Rock", "Rock", "Upset The Rhythm", 2022, 210, false), // 4 new artist, tiny indie
    ]);
    let history = vec![
        ev(0, 3_600, true, false, PlaySource::Library),
        ev(0, 7_200, true, false, PlaySource::Library),
        ev(1, 3_600, true, false, PlaySource::Library),
        ev(1, 7_200, true, false, PlaySource::Library),
    ];
    let mut signals = SignalStore::new();
    signals.set_provider(
        "catalog-a",
        SignalContribution {
            provider: "catalog-a".into(),
            labels: vec![
                LabelMetadata {
                    label_key: "Upset The Rhythm".into(),
                    total_releases: Some(25),
                    parent_group: None,
                    is_conglomerate: None,
                },
                LabelMetadata {
                    label_key: "Universal Music Latvia".into(),
                    total_releases: Some(25),
                    parent_group: None,
                    is_conglomerate: None,
                },
            ],
            ..Default::default()
        },
    );
    let profile =
        TasteProfile::build_with_signals(&cat, &history, None, &LibrarySignals::default(), &signals);
    let tuning = Tuning {
        exploration_share: 0.0,
        flow: 0.0,
        diversity_weight: 0.0,
        known_artist_share: 1.0, // pure score order without cap masking
        ..Tuning::default()
    };
    let rec = Recommender::with_tuning(&cat, tuning).with_signals(signals);
    let out = rec.suggest_skipping(&cat, &profile, &history, 5, &empty_skip(), &empty_dismissed());
    let pos = |t: usize| out.iter().position(|s| s.track_id == t).unwrap();
    assert_eq!(
        out[0].track_id, 4,
        "brand-new artist on tiny indie label must rank #1, got {out:?}"
    );
    assert!(
        pos(4) < pos(2),
        "niche indie new artist ({}) must outrank known-artist repeat ({}): {out:?}",
        pos(4),
        pos(2)
    );
    assert!(
        pos(4) < pos(3),
        "niche indie ({}) must outrank regional major imprint ({}) at identical albums_count: {out:?}",
        pos(4),
        pos(3)
    );
    assert!(
        out[0]
            .reasons
            .iter()
            .any(|r| matches!(r, Reason::NicheLabel { label, .. } if label == "Upset The Rhythm")),
        "niche label reason should surface: {:?}",
        out[0].reasons
    );
}

#[test]
fn content_similarity_mmr_separates_unrelated_unheard_artists_and_caps_backfill() {
    let cat = hand_catalog(&[
        (0, "Jazz", "Jazz", "Label X", 1972, 260, false),
        (1, "Electronic", "Electronic", "Label Y", 2023, 240, false),
        (0, "Jazz", "Jazz", "Label X", 1974, 250, false),
    ]);
    let signals = SignalStore::new();
    let unrelated = content_similarity_tracks(&cat, &signals, 0, 1);
    let related = content_similarity_tracks(&cat, &signals, 0, 2);
    assert!(
        unrelated < 0.10,
        "unrelated unheard tracks (1972 Jazz vs 2023 Electronic) must have ~0 similarity, got {unrelated}"
    );
    assert!(
        related > 0.70,
        "same artist/label/genre/era tracks must have high content similarity, got {related}"
    );

    // Backfill test: 1 known artist with 10 upstream tracks (would flood raw backfill),
    // plus 12 diverse unheard artists with 1 upstream track each. With exploration_share = 0.5
    // and known_artist_share = 0.25, the batch of 12 must not dump > max_per_artist from artist 0
    // and must keep known artists ≤ 25%.
    let mut specs: Vec<Spec> = vec![(0, "Rock", "Rock", "L0", 2005, 220, true)];
    for _ in 0..10 {
        specs.push((0, "Rock", "Rock", "L0", 2005, 220, false));
    }
    for i in 1..=12usize {
        specs.push((i, "Rock", "Rock", "L_other", 2005, 220, false));
    }
    let cat2 = hand_catalog(&specs);
    let history = vec![ev(0, 60, true, false, PlaySource::Library)];
    let profile = TasteProfile::build(&cat2, &history);
    let rec = Recommender::with_tuning(
        &cat2,
        Tuning {
            flow: 0.0,
            ..Tuning::default()
        },
    );
    let out = rec.suggest_skipping(&cat2, &profile, &history, 12, &empty_skip(), &empty_dismissed());
    assert_eq!(out.len(), 12);
    let known = out
        .iter()
        .filter(|s| cat2.tracks[s.track_id].artist_id == 0)
        .count();
    assert!(
        known <= 3,
        "known artist cap (25% of 12 = 3) and max_per_artist (2) must hold through backfill, got {known}: {out:?}"
    );
    assert!(
        known <= MAX_PER_ARTIST,
        "artist 0 must not exceed max_per_artist={MAX_PER_ARTIST} when 12 other artists exist, got {known}"
    );
}

#[test]
fn zero_overlap_refresh_all_and_graceful_degradation_when_pool_exhausted() {
    let mut specs: Vec<Spec> = vec![(0, "Soul", "Soul", "L0", 2000, 220, true)];
    for i in 1..=24usize {
        specs.push((i, "Soul", "Soul", "L1", 2000, 220, false));
    }
    let cat = hand_catalog(&specs);
    let history = vec![ev(0, 60, true, false, PlaySource::Library)];
    let profile = TasteProfile::build(&cat, &history);

    let rec1 = Recommender::new(&cat).with_seed(variety_seed(1, 20_000, 10));
    let batch1 = rec1.suggest_excluding(
        &cat,
        &profile,
        &history,
        10,
        &empty_skip(),
        &empty_dismissed(),
        &HashSet::new(),
    );
    assert_eq!(batch1.len(), 10);
    let exclude1: HashSet<usize> = batch1.iter().map(|s| s.track_id).collect();
    let mut imp = Impressions::default();
    for &t in &exclude1 {
        imp.track_last_shown_age_s.insert(t, 5);
        imp.artist_last_shown_age_s
            .insert(cat.tracks[t].artist_id, 5);
    }

    let rec2 = Recommender::new(&cat)
        .with_seed(variety_seed(2, 20_000, 10))
        .with_impressions(imp.clone());
    let batch2 = rec2.suggest_excluding(
        &cat,
        &profile,
        &history,
        10,
        &empty_skip(),
        &empty_dismissed(),
        &exclude1,
    );
    assert_eq!(batch2.len(), 10);
    let overlap: usize = batch2
        .iter()
        .filter(|s| exclude1.contains(&s.track_id))
        .count();
    assert_eq!(
        overlap, 0,
        "second Refresh all must have 0% overlap while pool allows, got {overlap}"
    );

    // Exhausted pool: excluding 22 of 25 tracks still returns a full batch of 10 (graceful degradation).
    let exclude_many: HashSet<usize> = (1..=22).collect();
    let batch3 = rec2.suggest_excluding(
        &cat,
        &profile,
        &history,
        10,
        &empty_skip(),
        &empty_dismissed(),
        &exclude_many,
    );
    assert_eq!(
        batch3.len(),
        10,
        "when non-excluded pool is smaller than n, gracefully backfill to full batch"
    );
    // Album exclusion: 0% overlap too.
    let alb1 = rec1.suggest_albums_excluding(&cat, &profile, &history, 8, &empty_dismissed(), &HashSet::new());
    let ex_alb: HashSet<usize> = alb1.iter().map(|a| a.album_id).collect();
    let alb2 = rec2.suggest_albums_excluding(&cat, &profile, &history, 8, &empty_dismissed(), &ex_alb);
    assert_eq!(alb2.len(), 8);
    assert_eq!(
        alb2.iter().filter(|a| ex_alb.contains(&a.album_id)).count(),
        0,
        "album Refresh all must have 0% overlap while pool allows"
    );
}

#[test]
fn full_library_signals_and_flat_non_rotting_library_seeds() {
    // Catalogue with 1 loaded track (Rock, artist 0) plus an UNEXPANDED saved album
    // (Ambient, Warp Records, artist 1, track_ids = []) and a followed artist 2 (Jazz).
    let mut cat = hand_catalog(&[(0, "Rock", "Rock", "Plain", 2000, 200, true)]);
    cat.artists.push(Artist {
        id: 1,
        qobuz_id: "ar1".into(),
        name: "Boards".into(),
        main_genre: "Ambient".into(),
        plays: 0,
        cover: None,
    });
    cat.artists.push(Artist {
        id: 2,
        qobuz_id: "ar2".into(),
        name: "Miles".into(),
        main_genre: "Jazz".into(),
        plays: 0,
        cover: None,
    });
    cat.albums.push(Album {
        id: 1,
        qobuz_id: "al_warp".into(),
        title: "Geogaddi".into(),
        artist_id: 1,
        genre: "Ambient".into(),
        parent_genre: "Electronic".into(),
        label: "Warp Records".into(),
        year: 2002,
        hires: true,
        track_ids: vec![], // unexpanded!
        plays: 0,
        popularity: 10.0,
        cover: None,
        tracks_count: 14,
        release_type: "album".into(),
        product_type: "album".into(),
    });
    let lib_sig = LibrarySignals {
        saved_album_ids: vec![1],
        followed_artist_ids: vec![2],
        playlist_track_counts: vec![],
    };
    let profile =
        TasteProfile::build_with_signals(&cat, &[], None, &lib_sig, &SignalStore::default());
    assert!(!profile.is_empty(), "saved albums & followed artists build a non-empty profile");
    assert!(
        profile.label.contains_key("Warp Records"),
        "unexpanded saved album label must enter profile: {:?}",
        profile.label
    );
    assert!(
        profile.genre.contains_key("Ambient") && profile.genre.contains_key("Jazz"),
        "unexpanded album genre and followed artist genre must enter profile: {:?}",
        profile.genre
    );
    assert!(profile.artist.contains_key(&1) && profile.artist.contains_key(&2));

    // LibrarySeed must NOT rot after 100 days.
    let cat2 = hand_catalog(&[
        (0, "Jazz", "Jazz", "L1", 2000, 200, true),
        (1, "Metal", "Rock", "L2", 2000, 200, true),
    ]);
    let history = vec![
        ev(0, 0, false, false, PlaySource::LibrarySeed),
        ev(1, 100 * 86_400, false, false, PlaySource::LibrarySeed),
    ];
    let p2 = TasteProfile::build(&cat2, &history);
    assert!(
        (p2.artist[&0] - p2.artist[&1]).abs() < 1e-5,
        "100-day-old LibrarySeed must have equal weight to fresh LibrarySeed: {:?}",
        p2.artist
    );

    // seed_track_ids must exclude LibrarySeed rows.
    assert!(
        seed_track_ids(&history).is_empty(),
        "LibrarySeed rows are not real plays and must not be excluded by seed_track_ids"
    );

    // 600 flat LibrarySeed rows with age_s = 0 must never crowd real plays out
    // of rating_history / launch_and_play_counts / top_rated_items.
    let mut many_seeds: Vec<PlayEvent> = (0..600)
        .map(|i| ev(i % 2, 0, false, false, PlaySource::LibrarySeed))
        .collect();
    many_seeds.push(ev(0, 3_600, true, false, PlaySource::Library));
    let counts = launch_and_play_counts(&many_seeds);
    assert_eq!(
        counts.get(&0).map(|&(_, l, p)| (l, p)),
        Some((1, 1)),
        "flat age_s=0 LibrarySeed rows must not evict real plays from rating_history"
    );
}

#[test]
fn multi_provider_signals_merge_corroborate_and_retract_cleanly() {
    // 1 played track (artist 0) + 3 unheard upstream candidates (artists 1, 2, 3) with identical basic metadata.
    // Provider "catalog-a" endorses artist 1 (1 seed) and artist 2 (2 seeds via artist 0 + artist 4).
    // Provider "graph-b" ALSO endorses artist 2 (multi-provider corroboration!) and attaches tags + producer credit to artist 3.
    let cat = hand_catalog(&[
        (0, "Rock", "Rock", "Plain", 2010, 220, true),  // 0 played
        (4, "Rock", "Rock", "Plain", 2010, 220, true),  // 1 played (second seed)
        (1, "Rock", "Rock", "Plain", 2010, 220, false), // 2 single-seed, single-provider
        (2, "Rock", "Rock", "Plain", 2010, 220, false), // 3 multi-seed + multi-provider corroborated
        (3, "Rock", "Rock", "Plain", 2010, 220, false), // 4 shared producer + matching tags
    ]);
    let history = vec![
        ev(0, 3_600, true, false, PlaySource::Library),
        ev(1, 3_600, true, false, PlaySource::Library),
    ];
    let mut signals = SignalStore::new();
    signals.set_provider(
        "catalog-a",
        SignalContribution {
            provider: "catalog-a".into(),
            similarity_edges: vec![
                SimilarityEdge {
                    seed: EntityTarget::Artist { id: 0 },
                    candidate: EntityTarget::Artist { id: 1 },
                    weight: 0.7,
                    kind: SimilarityKind::SimilarArtist,
                },
                SimilarityEdge {
                    seed: EntityTarget::Artist { id: 0 },
                    candidate: EntityTarget::Artist { id: 2 },
                    weight: 0.7,
                    kind: SimilarityKind::SimilarArtist,
                },
                SimilarityEdge {
                    seed: EntityTarget::Artist { id: 4 },
                    candidate: EntityTarget::Artist { id: 2 },
                    weight: 0.7,
                    kind: SimilarityKind::SimilarArtist,
                },
            ],
            ..Default::default()
        },
    );
    signals.set_provider(
        "graph-b",
        SignalContribution {
            provider: "graph-b".into(),
            similarity_edges: vec![SimilarityEdge {
                seed: EntityTarget::Artist { id: 0 },
                candidate: EntityTarget::Artist { id: 2 },
                weight: 0.8,
                kind: SimilarityKind::CoListen,
            }],
            entity_tags: vec![
                EntityTags {
                    target: EntityTarget::Artist { id: 0 },
                    tags: vec![WeightedTag { name: "krautrock".into(), weight: 1.0 }],
                },
                EntityTags {
                    target: EntityTarget::Artist { id: 3 },
                    tags: vec![WeightedTag { name: "krautrock".into(), weight: 1.0 }],
                },
            ],
            credits: vec![
                CreditLink {
                    target: EntityTarget::Track { id: 0 },
                    person_name: "Conny Plank".into(),
                    role: CreditRole::Producer,
                    via_artist_name: Some("Artist 0".into()),
                },
                CreditLink {
                    target: EntityTarget::Track { id: 4 },
                    person_name: "Conny Plank".into(),
                    role: CreditRole::Producer,
                    via_artist_name: None,
                },
            ],
            ..Default::default()
        },
    );

    let tuning = Tuning {
        exploration_share: 0.0,
        flow: 0.0,
        diversity_weight: 0.0,
        ..Tuning::default()
    };
    let profile =
        TasteProfile::build_with_signals(&cat, &history, None, &LibrarySignals::default(), &signals);
    let rec = Recommender::with_tuning(&cat, tuning).with_signals(signals.clone());
    let out = rec.suggest_skipping(&cat, &profile, &history, 5, &empty_skip(), &empty_dismissed());
    let score_of = |v: &[Suggestion], t: usize| v.iter().find(|s| s.track_id == t).unwrap().score;
    assert!(
        score_of(&out, 3) > score_of(&out, 2),
        "multi-seed & multi-provider corroborated candidate (3) must outrank single-seed (2): {out:?}"
    );
    let s3 = out.iter().find(|s| s.track_id == 3).unwrap();
    assert!(
        s3.reasons
            .iter()
            .any(|r| matches!(r, Reason::CoListenedWith { via_artists, .. } if via_artists.len() >= 2)),
        "corroborated candidate should report CoListenedWith via multiple artists: {:?}",
        s3.reasons
    );
    let s4 = out.iter().find(|s| s.track_id == 4).unwrap();
    assert!(
        s4.reasons
            .iter()
            .any(|r| matches!(r, Reason::SharedCollaborator { name, .. } if name == "Conny Plank")),
        "shared producer should produce SharedCollaborator: {:?}",
        s4.reasons
    );
    assert!(
        s4.reasons
            .iter()
            .any(|r| matches!(r, Reason::TagMatch { tags } if tags.iter().any(|t| t == "krautrock"))),
        "matching tags should produce TagMatch: {:?}",
        s4.reasons
    );

    // Retracting "graph-b" cleanly removes its boost and reasons.
    let mut retracted = signals;
    retracted.remove_provider("graph-b");
    let profile_after = TasteProfile::build_with_signals(
        &cat,
        &history,
        None,
        &LibrarySignals::default(),
        &retracted,
    );
    let rec_after = Recommender::with_tuning(&cat, tuning).with_signals(retracted);
    let out_after =
        rec_after.suggest_skipping(&cat, &profile_after, &history, 5, &empty_skip(), &empty_dismissed());
    assert!(
        score_of(&out_after, 4) < score_of(&out, 4) - 0.10,
        "retracting graph-b must remove tag + credit boost from track 4"
    );
    let s4_after = out_after.iter().find(|s| s.track_id == 4).unwrap();
    assert!(
        !s4_after
            .reasons
            .iter()
            .any(|r| matches!(r, Reason::SharedCollaborator { .. } | Reason::TagMatch { .. })),
        "retracted provider reasons must vanish: {:?}",
        s4_after.reasons
    );
}

#[test]
fn shelf_entries_preserve_reasons_exploratory_flag_and_backfill_collapsed_slots() {
    // 1 played library artist (Ada), 2 upstream tracks on one release by Ada (KNOWN artist -> exploratory = false),
    // plus 2 upstream tracks on distinct releases by unheard artists Bo and Cyd (exploratory = true).
    let mut lib = Lib::default();
    lib.tracks.push(rt_album("held", "Held", "1", "Ada", "Held Release", "7"));
    let mut cat = catalog_of(lib);
    add_upstream(
        &mut cat,
        &[
            rt_album("a_new1", "Ada New 1", "1", "Ada", "Ada New Release", "8"),
            rt_album("a_new2", "Ada New 2", "1", "Ada", "Ada New Release", "8"),
            rt_album("b1", "Bo 1", "2", "Bo", "Bo Release", "9"),
            rt_album("c1", "Cyd 1", "3", "Cyd", "Cyd Release", "10"),
        ],
    );
    let history = plays(1);
    let profile = TasteProfile::build(&cat, &history);
    let rec = Recommender::with_tuning(
        &cat,
        Tuning {
            known_artist_share: 1.0,
            flow: 0.0,
            ..Tuning::default()
        },
    );
    // Ask for 3 entries: even though a_new1 and a_new2 collapse into 1 Release entry,
    // shelf_entries must backfill so we still get 3 entries!
    let entries = rec.shelf_entries(&cat, &profile, &history, 3, &empty_skip(), &empty_dismissed());
    assert_eq!(entries.len(), 3, "collapsed duplicate-album slots must backfill to n: {entries:?}");

    for e in &entries {
        if let ShelfEntry::Release {
            album_id,
            reason,
            exploratory,
            ..
        } = e
        {
            assert_ne!(
                *reason,
                Reason::WholeReleaseOfTrack,
                "underlying taste reason must be preserved, not erased to WholeReleaseOfTrack"
            );
            let artist_id = cat.albums[*album_id].artist_id;
            if artist_id == cat.tracks[0].artist_id {
                assert!(
                    !*exploratory,
                    "an upstream release by an already-known artist must NOT be marked exploratory=true"
                );
            } else {
                assert!(*exploratory, "unheard artist upstream release should stay exploratory=true");
            }
        }
    }
}

#[test]
fn smooth_era_kernel_bridges_decade_boundaries_and_stratified_seeds_cover_clusters() {
    assert!(era_kernel(1999, 2000) > 0.99);
    assert!(era_kernel(2000, 2008) > 0.55 && era_kernel(2000, 2008) < 0.65);
    assert!(era_kernel(1960, 2020) < 0.01);

    // Eclectic library: 10 Jazz tracks + 10 Electronic tracks + 10 Classical tracks.
    let mut specs: Vec<Spec> = Vec::new();
    for i in 0..10usize {
        specs.push((i, "Jazz", "Jazz", "LJ", 1965, 240, true));
    }
    for i in 10..20usize {
        specs.push((i, "Techno", "Electronic", "LE", 2020, 240, true));
    }
    for i in 20..30usize {
        specs.push((i, "Classical", "Classical", "LC", 1980, 240, true));
    }
    let cat = hand_catalog(&specs);
    let history: Vec<PlayEvent> = (0..30)
        .map(|i| ev(i, 3_600, true, false, PlaySource::Library))
        .collect();
    let recently: HashSet<usize> = [0, 1, 2].into_iter().collect();
    let seeds = stratified_seed_order(
        &cat,
        &history,
        &LibrarySignals::default(),
        &recently,
        None,
        variety_seed(7, 20_000, 10),
    );
    assert_eq!(seeds.len(), 30);
    let top3_genres: HashSet<&str> = seeds[..3]
        .iter()
        .map(|&t| cat.tracks[t].parent_genre.as_str())
        .collect();
    assert_eq!(
        top3_genres.len(),
        3,
        "stratified_seed_order top 3 must cover all 3 clusters, got {top3_genres:?}"
    );
}

#[test]
fn stretch_prefers_adjacent_bridges_over_disconnected_candidates() {
    let cat = hand_catalog(&[
        (0, "Post-Rock", "Rock", "Constellation", 2002, 300, true), // 0 played
        (1, "Pop", "Pop", "Universal Music UK", 2024, 180, false),  // 1 disconnected chart pop
        (2, "Ambient", "Electronic", "Constellation", 2004, 300, false), // 2 unheard artist, adjacent niche-label + band bridge!
    ]);
    let history = vec![ev(0, 3_600, true, false, PlaySource::Library)];
    let mut signals = SignalStore::new();
    signals.set_provider(
        "catalog-a",
        SignalContribution {
            provider: "catalog-a".into(),
            labels: vec![LabelMetadata {
                label_key: "Constellation".into(),
                total_releases: Some(40),
                parent_group: None,
                is_conglomerate: None,
            }],
            credits: vec![
                CreditLink {
                    target: EntityTarget::Artist { id: 0 },
                    person_name: "Efrim Menuck".into(),
                    role: CreditRole::BandMember,
                    via_artist_name: Some("Artist 0".into()),
                },
                CreditLink {
                    target: EntityTarget::Artist { id: 2 },
                    person_name: "Efrim Menuck".into(),
                    role: CreditRole::BandMember,
                    via_artist_name: None,
                },
            ],
            ..Default::default()
        },
    );
    let profile =
        TasteProfile::build_with_signals(&cat, &history, None, &LibrarySignals::default(), &signals);
    let rec = Recommender::with_tuning(
        &cat,
        Tuning {
            exploration_share: 1.0,
            flow: 0.0,
            ..Tuning::default()
        },
    )
    .with_signals(signals);
    let out = rec.suggest_skipping(&cat, &profile, &history, 1, &empty_skip(), &empty_dismissed());
    assert_eq!(
        out[0].track_id, 2,
        "stretch must prefer adjacent bridge (2) over disconnected pop (1), got {out:?}"
    );
}

#[test]
fn album_known_artist_cap_impression_fatigue_and_editorial_band_reasons() {
    // 1 played artist (0) with 6 upstream albums + 6 unheard artists (1..=6) with 1 upstream album each.
    let mut specs: Vec<Spec> = vec![(0, "Jazz", "Jazz", "L0", 2005, 240, true)];
    for _ in 0..6 {
        specs.push((0, "Jazz", "Jazz", "L0", 2005, 240, false));
    }
    for i in 1..=6usize {
        specs.push((i, "Jazz", "Jazz", "L1", 2005, 240, false));
    }
    let cat = hand_catalog(&specs);
    let history = vec![ev(0, 3_600, true, false, PlaySource::Library)];

    let mut signals = SignalStore::new();
    signals.set_provider(
        "editorial-provider",
        SignalContribution {
            provider: "editorial-provider".into(),
            provenance: vec![crate::signals::CandidateProvenance {
                target: EntityTarget::Album { id: 7 }, // artist 1
                channel: "editorial".into(),
                editorial_shelf: Some("Press Awards".into()),
            }],
            credits: vec![
                CreditLink {
                    target: EntityTarget::Artist { id: 0 },
                    person_name: "Alice Coltrane".into(),
                    role: CreditRole::Founder,
                    via_artist_name: Some("Artist 0".into()),
                },
                CreditLink {
                    target: EntityTarget::Artist { id: 2 },
                    person_name: "Alice Coltrane".into(),
                    role: CreditRole::BandMember,
                    via_artist_name: None,
                },
            ],
            ..Default::default()
        },
    );

    let profile =
        TasteProfile::build_with_signals(&cat, &history, None, &LibrarySignals::default(), &signals);
    let rec = Recommender::with_tuning(
        &cat,
        Tuning {
            max_albums_per_artist: 4,
            exploration_share: 0.0,
            ..Tuning::default()
        },
    )
    .with_signals(signals);
    let albums = rec.suggest_albums(&cat, &profile, &history, 6, &empty_dismissed());
    assert_eq!(albums.len(), 6);
    let known = albums
        .iter()
        .filter(|a| cat.albums[a.album_id].artist_id == 0)
        .count();
    assert!(
        known <= 1,
        "album shelf known_artist_share (floor(6*0.25)=1) must cap known artists: got {known}"
    );
    let ed = albums.iter().find(|a| a.album_id == 7).unwrap();
    assert!(
        ed.reasons
            .iter()
            .any(|r| matches!(r, Reason::EditorialPick { shelf, .. } if shelf == "Press Awards")),
        "editorial provenance must produce EditorialPick: {:?}",
        ed.reasons
    );
    let band = albums
        .iter()
        .find(|a| cat.albums[a.album_id].artist_id == 2)
        .unwrap();
    assert!(
        band.reasons
            .iter()
            .any(|r| matches!(r, Reason::BandConnection { member, .. } if member == "Alice Coltrane")),
        "band member credit must produce BandConnection: {:?}",
        band.reasons
    );

    // Impression fatigue: showing album 8 just now (age 10s) penalizes it below an unshown identical album (9).
    let mut imp = Impressions::default();
    imp.album_last_shown_age_s.insert(8, 10);
    let rec_imp = Recommender::with_tuning(
        &cat,
        Tuning {
            exploration_share: 0.0,
            diversity_weight: 0.0,
            ..Tuning::default()
        },
    )
    .with_impressions(imp);
    let with_imp = rec_imp.suggest_albums(&cat, &profile, &history, 12, &empty_dismissed());
    let s8 = with_imp.iter().find(|a| a.album_id == 8).unwrap().score;
    let s9 = with_imp.iter().find(|a| a.album_id == 9).unwrap().score;
    assert!(
        s9 > s8 + 0.30,
        "just-shown album (8: {s8}) must suffer impression fatigue below unshown twin (9: {s9})"
    );
}

#[test]
fn shelf_entries_excluding_respects_caps_and_zero_overlap_without_headroom_inflation() {
    // 8 high-scoring library tracks across 8 known artists + 16 upstream tracks
    // across 16 distinct unheard artists (1 album each).
    let mut specs: Vec<Spec> = Vec::new();
    for a in 0..8usize {
        specs.push((a, "Indie Rock", "Rock", "L0", 2020, 210, true));
    }
    for a in 8..24usize {
        specs.push((a, "Indie Rock", "Rock", "L1", 2020, 210, false));
    }
    let cat = hand_catalog(&specs);
    let history: Vec<PlayEvent> = (0..8)
        .map(|t| ev(t, 3_600, true, false, PlaySource::LibrarySeed))
        .collect();
    let profile = TasteProfile::build(&cat, &history);

    // Zero upstream bonus so library tracks outscore upstream tracks;
    // library_share = 0.25 and known_artist_share = 0.25 must STILL cap the
    // 12-entry shelf at <= 3 library / known-artist entries!
    let rec = Recommender::with_tuning(
        &cat,
        Tuning {
            upstream_track_bonus: 0.0,
            library_share: 0.25,
            known_artist_share: 0.25,
            exploration_share: 0.0,
            flow: 0.0,
            ..Tuning::default()
        },
    );
    let entries = rec.shelf_entries(&cat, &profile, &history, 12, &empty_skip(), &empty_dismissed());
    assert_eq!(entries.len(), 12);
    let lib_entries = entries
        .iter()
        .filter(|e| matches!(e, ShelfEntry::Track { .. }))
        .count();
    assert!(
        lib_entries <= 3,
        "shelf_entries(n=12) must respect library_share=0.25 (<=3), got {lib_entries}"
    );

    // Zero-overlap exclusion when 14 fresh upstream releases exist for n = 10:
    // headroom inflation must NOT prematurely pull excluded albums back in.
    let mut specs2: Vec<Spec> = vec![(0, "Jazz", "Jazz", "L0", 2005, 220, true)];
    for a in 1..=20usize {
        specs2.push((a, "Jazz", "Jazz", "L1", 2005, 220, false));
    }
    let cat2 = hand_catalog(&specs2);
    let history2 = vec![ev(0, 3_600, true, false, PlaySource::Library)];
    let profile2 = TasteProfile::build(&cat2, &history2);
    let rec2 = Recommender::with_tuning(
        &cat2,
        Tuning {
            exploration_share: 0.25,
            flow: 0.6,
            ..Tuning::default()
        },
    );
    let first = rec2.shelf_entries(
        &cat2,
        &profile2,
        &history2,
        6,
        &HashSet::from([0usize]),
        &empty_dismissed(),
    );
    let excl_albums: HashSet<usize> = first
        .iter()
        .filter_map(|e| match e {
            ShelfEntry::Release { album_id, .. } => Some(*album_id),
            _ => None,
        })
        .collect();
    assert_eq!(excl_albums.len(), 6);
    let second = rec2.shelf_entries_excluding(
        &cat2,
        &profile2,
        &history2,
        10,
        &HashSet::from([0usize]),
        &empty_dismissed(),
        &HashSet::new(),
        &excl_albums,
    );
    assert_eq!(second.len(), 10);
    for e in &second {
        if let ShelfEntry::Release { album_id, .. } = e {
            assert!(
                !excl_albums.contains(album_id),
                "excluded album {album_id} leaked back into shelf_entries_excluding when 14 fresh albums existed"
            );
        }
    }
}

#[test]
fn mmr_pool_cap_never_starves_brand_new_artists_behind_600_known_artists() {
    // 320 known artists × 2 upstream tracks (= 640 high-scoring known-artist
    // tracks) + 15 unheard artists × 1 upstream track (slightly lower score).
    let mut specs: Vec<Spec> = Vec::new();
    let mut history: Vec<PlayEvent> = Vec::new();
    for a in 0..320usize {
        // Library seed track for artist a
        let lib_tid = specs.len();
        specs.push((a, "Rock", "Rock", "L0", 2015, 200, true));
        history.push(ev(lib_tid, 3_600, true, false, PlaySource::LibrarySeed));
        // 2 upstream tracks by the same known artist
        specs.push((a, "Rock", "Rock", "L0", 2015, 200, false));
        specs.push((a, "Rock", "Rock", "L0", 2015, 200, false));
    }
    // 15 brand-new unheard artists in a different genre/era/label so known-artist
    // tracks rank strictly above them in raw score order.
    for a in 320..335usize {
        specs.push((a, "Ambient", "Electronic", "L1", 1975, 200, false));
    }
    let cat = hand_catalog(&specs);
    let profile = TasteProfile::build(&cat, &history);
    let rec = Recommender::with_tuning(
        &cat,
        Tuning {
            known_artist_share: 0.25,
            exploration_share: 0.0,
            flow: 0.0,
            novelty_weight: 0.10, // known-artist tracks score strictly higher than unheard tracks
            ..Tuning::default()
        },
    );
    let out = rec.suggest_skipping(&cat, &profile, &history, 12, &empty_skip(), &empty_dismissed());
    assert_eq!(out.len(), 12);
    let known_count = out
        .iter()
        .filter(|s| cat.tracks[s.track_id].artist_id < 320)
        .count();
    assert!(
        known_count <= 3,
        "known-artist cap (<=3 of 12) must not be starved by >600 known-artist candidates, got {known_count}"
    );
}

#[test]
fn stretch_pass_respects_max_per_artist_and_max_albums_per_artist() {
    // 1 played artist (0) + 4 unheard artists (1..=4).
    // Artist 1 has 2 albums (both bridged via collaborator credit); artists 2..=4 have 1 album each.
    let specs: Vec<Spec> = vec![
        (0, "Post-Rock", "Rock", "L0", 2002, 300, true),  // album 0 (played)
        (1, "Post-Rock", "Rock", "L1", 2002, 300, false), // album 1 (artist 1)
        (1, "Post-Rock", "Rock", "L2", 2003, 300, false), // album 2 (artist 1)
        (2, "Post-Rock", "Rock", "L3", 2002, 300, false), // album 3 (artist 2)
        (3, "Post-Rock", "Rock", "L4", 2002, 300, false), // album 4 (artist 3)
        (4, "Folk", "Folk", "L5", 2002, 300, false),      // album 5 (artist 4)
    ];
    let cat = hand_catalog(&specs);
    let history = vec![ev(0, 3_600, true, false, PlaySource::Library)];
    let mut signals = SignalStore::new();
    signals.set_provider(
        "credits",
        SignalContribution {
            provider: "credits".into(),
            credits: vec![
                CreditLink {
                    target: EntityTarget::Artist { id: 0 },
                    person_name: "Steve Albini".into(),
                    role: CreditRole::Producer,
                    via_artist_name: Some("Artist 0".into()),
                },
                CreditLink {
                    target: EntityTarget::Artist { id: 1 },
                    person_name: "Steve Albini".into(),
                    role: CreditRole::Producer,
                    via_artist_name: None,
                },
            ],
            ..Default::default()
        },
    );
    let profile =
        TasteProfile::build_with_signals(&cat, &history, None, &LibrarySignals::default(), &signals);
    let rec = Recommender::with_tuning(
        &cat,
        Tuning {
            max_albums_per_artist: 1,
            max_per_artist: 1,
            exploration_share: 0.25,
            flow: 0.0,
            ..Tuning::default()
        },
    )
    .with_signals(signals);

    let albums = rec.suggest_albums(&cat, &profile, &history, 4, &empty_dismissed());
    let artist1_albums = albums
        .iter()
        .filter(|a| cat.albums[a.album_id].artist_id == 1)
        .count();
    assert!(
        artist1_albums <= 1,
        "album stretch pass must respect max_albums_per_artist=1, got {artist1_albums} in {albums:?}"
    );

    let tracks = rec.suggest_skipping(&cat, &profile, &history, 4, &empty_skip(), &empty_dismissed());
    let artist1_tracks = tracks
        .iter()
        .filter(|s| cat.tracks[s.track_id].artist_id == 1)
        .count();
    assert!(
        artist1_tracks <= 1,
        "track stretch pass must respect max_per_artist=1, got {artist1_tracks} in {tracks:?}"
    );
}

#[test]
fn heavily_skipped_library_track_does_not_act_as_positive_similarity_seed() {
    let cat = hand_catalog(&[
        (0, "Rock", "Rock", "L0", 2018, 210, true),  // 0 played
        (1, "Pop", "Pop", "L1", 2018, 210, true),    // 1 library track, heavily skipped
        (2, "Rock", "Rock", "L2", 2018, 210, false), // 2 candidate endorsed by skipped track 1
        (3, "Rock", "Rock", "L3", 2018, 210, false), // 3 twin candidate with no endorsement
    ]);
    let history = vec![
        ev(0, 3_600, true, false, PlaySource::Library),
        ev(1, 3_600, false, true, PlaySource::Library),
        ev(1, 7_200, false, true, PlaySource::Library),
        ev(1, 10_800, false, true, PlaySource::Library),
    ];
    let mut signals = SignalStore::new();
    signals.set_provider(
        "graph",
        SignalContribution {
            provider: "graph".into(),
            similarity_edges: vec![SimilarityEdge {
                seed: EntityTarget::Track { id: 1 },
                candidate: EntityTarget::Artist { id: 2 },
                weight: 1.0,
                kind: SimilarityKind::CoListen,
            }],
            ..Default::default()
        },
    );
    let profile =
        TasteProfile::build_with_signals(&cat, &history, None, &LibrarySignals::default(), &signals);
    let rec = Recommender::with_tuning(
        &cat,
        Tuning {
            exploration_share: 0.0,
            diversity_weight: 0.0,
            flow: 0.0,
            ..Tuning::default()
        },
    )
    .with_signals(signals);
    let out = rec.suggest_skipping(&cat, &profile, &history, 4, &empty_skip(), &empty_dismissed());
    let s2 = out.iter().find(|s| s.track_id == 2).unwrap();
    let s3 = out.iter().find(|s| s.track_id == 3).unwrap();
    assert!(
        (s2.score - s3.score).abs() < 1e-4,
        "skipped library track must not boost co-listen candidate 2 ({}) over twin 3 ({})",
        s2.score,
        s3.score
    );
}



