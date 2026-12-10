//! The engine's own tests, moved here with the code and rewritten against the
//! crate's catalogue model instead of a `QobuzLibrary`.

use super::*;
use crate::engine::rating_history;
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
    };
    let seed = |track_id: usize, age_s: u64| PlayEvent {
        track_id,
        age_s,
        completed: false,
        source: PlaySource::LibrarySeed,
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
        PlayEvent { track_id: 0, age_s: 10, completed: true, source: PlaySource::Library },
        PlayEvent { track_id: 99, age_s: 5, completed: true, source: PlaySource::Library },
        PlayEvent { track_id: 1, age_s: 20, completed: true, source: PlaySource::Library },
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
            assert_eq!(*reason, Reason::WholeReleaseOfTrack);
            assert!(*exploratory);
        }
        _ => unreachable!(),
    }
}
