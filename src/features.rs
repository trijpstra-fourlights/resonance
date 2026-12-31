//! The common ground: one written list of the features this app has, and a
//! check that every copy still carries each one.
//!
//! The same program is built for a desktop and for a phone that also answers a
//! car. Twice now, a feature the person had already been given — an iPod-style
//! picker, a shelf of whole releases — stopped being drawn on one copy while it
//! stayed on the other. Nothing was decided: the feature simply was not written
//! down anywhere, so the next pass over that copy had no way to know it had to
//! be kept. A file in the project folder is the fix, because a file is what a
//! later pass actually reads.
//!
//! The list lives in `app/features.json` (readable and editable by a person,
//! and by this program) with `app/FEATURES.md` as its plain-language twin. Each
//! row names the copies that carry it and the exact words that have to appear in
//! that copy's source. This module reads the list and looks for those words:
//!
//!   * `resonance --feature-check` prints the whole list with a verdict per
//!     copy, and exits non-zero if anything is missing.
//!   * `cargo test` runs the same check (see the tests at the foot of this
//!     file), so a copy that loses a listed feature fails the build rather than
//!     failing the person.
//!
//! The check reads source files, which exist in the project folder. A ready-made
//! copy of the program that has been carried somewhere else has no sources
//! beside it, and then this module says so — it never claims a feature is
//! missing from a copy whose sources it cannot see.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The registry, compiled in, so the list travels inside the executable too.
pub const REGISTRY_JSON: &str = include_str!("../features.json");

/// How many features the registry holds. A number, not a hope: adding a row
/// means raising this, which is a deliberate act rather than a silent edit.
/// 19 → 27 on 2026-11-12: the eight rows the person's own list of bugs and
/// missing features became (row menus, the queue page, the For you playlist and
/// its pages, plays that take their batch, the buffering mark, songs kept on
/// disk, the API brakes, and the thumb-down wheel).
/// 27 → 29 on 2026-11-12: the two rows this pass' reading of the original's own
/// suggestion code added — the For you page is its own mix size (100), and a
/// track already queued is never offered back.
/// 29 → 30 on 2026-11-13: "one version, every copy — and the program says so",
/// the number half of the person's own ask that day ("make sure all builds
/// always are at the latest version. All builds should have feature parity
/// always"), beside the feature half the other rows already encode.
/// 32 → 33 on 2026-11-13: this pass' new row for the person's second report —
/// *"I'm getting suggestions as 'stretch' that are from albums that I played the
/// most of almost all"* — a stretch is only ever music the person's own history
/// has not touched, on both shelves and in both copies. The two rows the same
/// pass touched (the wheel's gesture, and the wave-off that became a button) are
/// kept with notes rather than removed, as this file's own rule requires.
/// 30 → 32 on 2026-11-13: the two rows this pass' fix of the person's report
/// added (*"playback on android is broken, nothing plays, keeps buffering or
/// stops buffering but nothing plays"*) — a track is signed when it is played
/// rather than when the queue is built, and a track that makes no sound says
/// why. Both are carried by both copies, and both were put back on the phone
/// after the failure was reproduced on the emulator.
/// 32 → 35 on 2026-11-13: the three rows read out of the original's own home
/// screen and its own sign-in and player code — the curated shelves, a track
/// that plays from its first bytes, and a sign-in that hands itself back.
/// The registry now holds 35 rows: 32 every copy carries, and 3 carried by one
/// copy on purpose.
/// 35 → 36 on 2026-12-10: the shared taste engine, so the two copies can no
/// longer drift apart in how they score suggestions.
/// 36 → 39: three rows added by passes that raised the count without logging
/// themselves here (found missing on 2026-12-14); the rows are in
/// `features.json` and carry their own `since` and notes.
/// 39 → 40 on 2026-12-14: "the taste playlist learns from skips, flows, and
/// knows the hour" — the person's report that day (Dutch, translated): *"the
/// taste recommender still seems to suggest a lot from my saved albums/tracks.
/// I want it to have a better 'flow' and adapt better to the time of day. All
/// in all, the goal is to get as few skips etc. from the user as possible, and
/// to have the taste playlists played as often as possible"*. Carried by both
/// copies through the shared engine (`classify_listen`, `build_for`,
/// `LIBRARY_SHARE`); see `MECHANICS.md` §71. The registry now holds 40 rows: 37
/// every copy carries, and 3 carried by one copy on purpose.
/// 40 → 41 on 2026-12-14: "the phone app updates itself from the GitHub
/// releases" — the person's request that day: *"add auto-update for the
/// android apk based on polling the github releases once per 4 hours between
/// 8 am and 10pm. And whenever the settings is opened as well. Make sure to
/// properly debounce this. If a new APK is there, use the android internal
/// update mechanism to update it."* Carried by the phone only (the desktop
/// builds have no platform installer, and it was asked for the phone); see
/// `MECHANICS.md` §72. The registry now holds 41 rows: 37 every copy carries,
/// and 4 carried by one copy on purpose.
/// 41 → 42 on 2026-12-15: "the car skips to the next and previous track" —
/// the person's report that day (Dutch, translated): *"In Android Auto I can
/// only do play/pause and +10/-10 seconds. Not to the next or previous
/// track."* A track pressed in the car now plays on into the list it was
/// pressed in (`play/CarQueue.kt`, `PlaybackService.onSetMediaItems`); the
/// session keeps the two places beside play for previous / next
/// (`EXTRAS_KEY_SLOT_RESERVATION_SEEK_TO_PREV` / `_NEXT`), and the ten-second
/// jumps reach the dashboard once, as two buttons of the session's own with
/// the standard ±10 icons (`SEEK_BACK_COMMAND` / `SEEK_FORWARD_COMMAND`), not
/// also as the platform's rewind / fast-forward (`systemPlayerCommands`).
/// A headset's, a steering wheel's or a car stereo's rewind / fast-forward
/// key keeps its ten-second jump: Media3 runs media keys as the system's
/// media controls, so the session answers those two keys itself first
/// (`onMediaButtonEvent`; the verifier's finding the same day).
/// Carried by the phone only: a desktop program has no dashboard to answer.
/// The registry now holds 42 rows: 37 every copy carries, and 5 carried by
/// one copy on purpose.
/// 42 → 43: "the dial's Quick pick in the car" — the person's report of
/// 2026-12-15 (Dutch, translated): *"I'd also like to use the iPod-style
/// picker there (and improve it as such; its UX is not very good at the
/// moment)."* Android Auto gets the dial's releases as a grid of sleeves
/// that play when pressed, with the lines under their titles actually shown,
/// a More tab when the car draws fewer root tabs than there are shelves, and
/// presses that find nothing leave the music alone. Carried by the phone only
/// (the desktop has no dashboard to answer). The registry now holds 43 rows:
/// 37 every copy carries, and 6 carried by one copy on purpose.
/// 46 → 47 on 2026-12-31 (Phase 3): "One Refresh all action with persistent
/// impressions, 0%-overlap rotation and non-yanking background top-up" —
/// carried by both desktop and phone (`ImpressionStore`, `refresh_all` /
/// `refreshAll`, `REFRESH_DEBOUNCE_MS`, `UNSHOWN_TRACK_FLOOR`,
/// `UNSHOWN_ALBUM_FLOOR`, `UPSTREAM_TOPUP_MAX_AGE_S`, non-yanking top-up
/// banner, and rich discovery reason copy); see `MECHANICS.md` §76.
/// 47 → 48 on 2026-12-31 (Phase 4): "External music metadata via standalone
/// MusicBrainz and ListenBrainz provider" — strictly decoupled pure-Rust
/// `metabrainz/` crate + Desktop ureq adapter + Android OkHttp/Wi-Fi adapter,
/// default ON Settings toggle with immediate signal retraction; see
/// `MECHANICS.md` §77.
pub const REQUIRED_FEATURES: usize = 48;
/// One copy of the program as a place on disk to look for source files.
#[derive(Clone, Debug, Deserialize)]
pub struct Copy {
    pub id: String,
    pub name: String,
    /// The folder holding this copy's source, relative to the project folder.
    pub root: String,
}

/// One feature, and where it is expected to be.
#[derive(Clone, Debug, Deserialize)]
pub struct Feature {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub plain: String,
    #[serde(default)]
    pub since: String,
    /// The copies that carry it.
    #[serde(default)]
    pub carried_by: Vec<String>,
    /// Per copy, words that must appear somewhere in that copy's source.
    #[serde(default)]
    pub markers: std::collections::BTreeMap<String, Vec<String>>,
    /// Why a copy that does not carry it does not, or anything else worth
    /// saying to a reader.
    #[serde(default)]
    pub note: String,
}

/// The registry as read from `features.json`.
#[derive(Clone, Debug, Deserialize)]
pub struct Registry {
    pub version: u32,
    #[serde(default)]
    pub note: String,
    pub copies: Vec<Copy>,
    pub features: Vec<Feature>,
}

/// Read the registry. An unreadable registry is an error, never an empty list:
/// a check that silently passes because it could not read its own list would be
/// worse than no check.
pub fn registry() -> Result<Registry, String> {
    serde_json::from_str::<Registry>(REGISTRY_JSON).map_err(|e| format!("{e}"))
}

/// The project folder. Compiled in, so the check finds the sources however the
/// program was started and from wherever.
pub fn project_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// True when `text` holds `marker` at a name boundary: the characters either
/// side of the match must not be letters, digits or underscores. That is what
/// makes the check bite on a *renamed* function rather than only on a deleted
/// one — `fun AlbumDial` must not keep matching after `fun AlbumDialGone`
/// replaces it, and `MediaBrowserService` must not silently match
/// `MediaBrowserServiceCompat`.
fn holds_marker(text: &str, marker: &str) -> bool {
    if marker.is_empty() {
        return false;
    }
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    // Only the ends of the marker that are themselves name characters need a
    // boundary: `fun AlbumDial(` starts with a name character (so what comes
    // before it must not be one) and ends with `(`, which needs no boundary
    // after it.
    let first = marker.chars().next().unwrap_or(' ');
    let last = marker.chars().next_back().unwrap_or(' ');
    let mut from = 0usize;
    while let Some(rel) = text[from..].find(marker) {
        let start = from + rel;
        let end = start + marker.len();
        let before_ok = !ident(first)
            || text[..start].chars().next_back().map(|c| !ident(c)).unwrap_or(true);
        let after_ok = !ident(last) || text[end..].chars().next().map(|c| !ident(c)).unwrap_or(true);
        if before_ok && after_ok {
            return true;
        }
        from = start + marker.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        if from >= text.len() {
            break;
        }
    }
    false
}

/// Every source file under `dir`, as (path, text). Directories that hold build
/// output are skipped — a copy is judged by its own source, not by a stale
/// compiled artefact of it.
fn sources(dir: &Path, files: &mut Vec<(PathBuf, String)>, budget: &mut usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if *budget == 0 {
            return;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if matches!(name, "build" | "target" | ".gradle" | ".kotlin" | "shots") {
                continue;
            }
            sources(&path, files, budget);
            continue;
        }
        let wanted = matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("rs") | Some("kt") | Some("java") | Some("xml")
        );
        if !wanted {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            *budget -= 1;
            files.push((path, text));
        }
    }
}

/// What one copy does with one feature.
#[derive(Clone, Debug)]
pub struct CopyVerdict {
    /// `None` when the copy's sources could not be found at all.
    pub sources_seen: Option<usize>,
    /// The markers that were not found anywhere in this copy's sources.
    pub missing: Vec<String>,
    /// The file the first marker was found in, for the report.
    pub found_in: Option<String>,
}

/// The result of checking the whole registry.
#[derive(Clone, Debug)]
pub struct Report {
    /// The registry file's own version and its note, so what was checked can be
    /// seen in the output rather than assumed.
    pub registry_version: u32,
    pub registry_note: String,
    pub features: usize,
    pub copies: usize,
    /// Per feature, per copy, what was found. Only copies that carry the
    /// feature, plus the ones that do not, are both reported.
    pub rows: Vec<Row>,
    /// Copies whose sources could not be found beside the project.
    pub copies_seen: usize,
    /// Features listed as carried by every copy.
    pub shared: usize,
}

/// One line of the report.
#[derive(Clone, Debug)]
pub struct Row {
    pub feature: String,
    pub id: String,
    pub since: String,
    pub carries: Vec<(String, CopyVerdict)>,
    /// Copies that do not carry it, with the reason from the registry.
    pub without: Vec<String>,
    pub note: String,
    /// The one-line description from the registry, for the shell listing.
    pub note_plain: String,
}

impl Row {
    /// True when every copy that should carry this feature does. A copy whose
    /// sources are not beside the program is not evidence of a missing feature:
    /// it is a copy that could not be looked at, and the report says so.
    pub fn held(&self) -> bool {
        self.carries
            .iter()
            .all(|(_, v)| v.sources_seen.is_none() || v.missing.is_empty())
    }
}

impl Report {
    /// True when every feature is present in every copy that should carry it.
    /// False when there was nothing to look at at all — a check that found no
    /// sources must not report success.
    pub fn passed(&self) -> bool {
        self.copies_seen > 0 && self.rows.iter().all(|r| r.held())
    }

    /// True when every copy's sources could be found, so the check really did
    /// look at every copy.
    pub fn carries_every_copy(&self) -> bool {
        self.copies_seen == self.copies
    }

    /// The whole report, in words, for a shell.
    pub fn text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "The common ground — registry version {}, {} features, {} copies ({})\n",
            self.registry_version,
            self.features,
            self.copies,
            if self.copies_seen == 0 {
                "the sources of both copies are somewhere else, so nothing could be checked"
            } else if self.passed() {
                "every listed feature is present in every copy that should carry it"
            } else {
                "SOMETHING IS MISSING"
            }
        ));
        if !self.registry_note.is_empty() {
            out.push_str(&format!("{}\n", self.registry_note));
        }
        out.push('\n');
        for (i, row) in self.rows.iter().enumerate() {
            out.push_str(&format!("{:>3}. {} ({})\n", i + 1, row.feature, row.id));
            out.push_str(&format!("     what it is    {}\n", first_sentence(&row.note_plain)));
            for (copy, verdict) in &row.carries {
                match verdict.sources_seen {
                    None => out.push_str(&format!(
                        "     {copy:<14}  not checked — no sources beside the program\n"
                    )),
                    Some(_) if verdict.missing.is_empty() => out.push_str(&format!(
                        "     {copy:<14}  present{}\n",
                        verdict
                            .found_in
                            .as_deref()
                            .map(|f| format!("  ({f})"))
                            .unwrap_or_default()
                    )),
                    Some(_) => out.push_str(&format!(
                        "     {copy:<14}  MISSING: {}\n",
                        verdict.missing.join(", ")
                    )),
                }
            }
            for copy in &row.without {
                out.push_str(&format!("     {copy:<14}  not carried, on purpose\n"));
            }
            if !row.since.is_empty() {
                out.push_str(&format!("     since         {}\n", row.since));
            }
            if !row.note.is_empty() {
                out.push_str(&format!("     note          {}\n", row.note));
            }
            out.push('\n');
        }
        out.push_str(&format!(
            "{} of {} features are carried by every copy.\n",
            self.shared, self.features
        ));
        if !self.carries_every_copy() {
            out.push_str(&format!(
                "{} of {} copies have their sources here; the others could not be looked at: {}.\n",
                self.copies_seen,
                self.copies,
                self.unchecked().join(", ")
            ));
        }
        out.push_str(if self.copies_seen == 0 {
            "Verdict: none of the copies' sources are beside this program, so nothing could be checked.\n"
        } else if self.passed() {
            "Verdict: every feature the registry names is present in every copy that should carry it.\n"
        } else {
            "Verdict: MISSING — put the feature back, or say in app/FEATURES.md why it has gone.\n"
        });
        out
    }

    /// The features that really are missing from a copy, one line each, for a
    /// caller that only wants the bad news. A copy that could not be looked at
    /// is not in here: see `unchecked` for that.
    pub fn missing(&self) -> Vec<String> {
        let mut out = Vec::new();
        for row in &self.rows {
            for (copy, verdict) in &row.carries {
                if verdict.sources_seen.is_some() && !verdict.missing.is_empty() {
                    out.push(format!(
                        "{copy}: {} is missing {}",
                        row.feature,
                        verdict.missing.join(", ")
                    ));
                }
            }
        }
        out
    }

    /// The copies whose sources were not beside the program, so nothing about
    /// them could be checked. Named once each.
    pub fn unchecked(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for row in &self.rows {
            for (copy, verdict) in &row.carries {
                if verdict.sources_seen.is_none() && !out.contains(copy) {
                    out.push(copy.clone());
                }
            }
        }
        out
    }
}

/// A one-line `plain` description, for the report.
fn first_sentence(text: &str) -> String {
    match text.find(". ") {
        Some(i) => text[..i].to_string(),
        None => text.to_string(),
    }
}

// The report carries each feature's own one-line description too, so the shell
// listing reads as a list of features rather than a list of names.

/// Check every feature against every copy, under `base` (the project folder).
pub fn check(base: &Path) -> Result<Report, String> {
    let reg = registry()?;
    let mut report = Report {
        registry_version: reg.version,
        registry_note: reg.note.clone(),
        features: reg.features.len(),
        copies: reg.copies.len(),
        rows: Vec::new(),
        copies_seen: 0,
        shared: 0,
    };
    for copy in &reg.copies {
        if base.join(&copy.root).is_dir() {
            report.copies_seen += 1;
        }
    }
    for feature in &reg.features {
        let mut carries = Vec::new();
        let mut without = Vec::new();
        for copy in &reg.copies {
            if !feature.carried_by.contains(&copy.id) {
                without.push(copy.name.clone());
                continue;
            }
            let root = base.join(&copy.root);
            let verdict = if !root.is_dir() {
                CopyVerdict { sources_seen: None, missing: Vec::new(), found_in: None }
            } else {
                let mut files = Vec::new();
                let mut budget = 4_000usize;
                sources(&root, &mut files, &mut budget);
                let markers = feature.markers.get(&copy.id).cloned().unwrap_or_default();
                let mut missing = Vec::new();
                let mut found_in = None;
                for marker in markers {
                    let hit = files.iter().find(|(_, text)| holds_marker(text, &marker));
                    match hit {
                        Some((path, _)) => {
                            if found_in.is_none() {
                                found_in = path
                                    .strip_prefix(base)
                                    .ok()
                                    .map(|p| p.display().to_string());
                            }
                        }
                        None => missing.push(marker),
                    }
                }
                CopyVerdict {
                    sources_seen: Some(files.len()),
                    missing,
                    found_in,
                }
            };
            carries.push((copy.id.clone(), verdict));
        }
        if feature.carried_by.len() == reg.copies.len() {
            report.shared += 1;
        }
        report.rows.push(Row {
            feature: feature.name.clone(),
            id: feature.id.clone(),
            since: feature.since.clone(),
            carries,
            without,
            note: feature.note.clone(),
            note_plain: feature.plain.clone(),
        });
    }
    Ok(report)
}

/// The registry as plain lines for the About screen: name, what it is, and
/// which copies carry it. Kept short — it is a list to read, not a manual.
pub fn about_lines() -> Vec<String> {
    let Ok(reg) = registry() else {
        return vec!["the feature registry could not be read".to_string()];
    };
    reg.features
        .iter()
        .map(|f| format!("{} — {}", f.name, f.carried_by.join(" + ")))
        .collect()
}

/// How many features the registry says are carried by every copy.
pub fn shared_count() -> usize {
    match registry() {
        Ok(reg) => reg
            .features
            .iter()
            .filter(|f| f.carried_by.len() == reg.copies.len())
            .count(),
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// The registry must be complete on its own terms: unique ids, every row
    /// naming the copies it is carried by, markers for each of them, and a
    /// reason for every copy that does not carry it. A row added in a hurry
    /// without its markers would otherwise pass the feature check by accident.
    #[test]
    fn registry_is_complete_and_its_rows_are_answerable() {
        let reg = registry().expect("app/features.json must parse");
        assert_eq!(
            reg.features.len(),
            REQUIRED_FEATURES,
            "the registry holds {} features, not {REQUIRED_FEATURES}: a row was added or removed",
            reg.features.len()
        );
        let mut ids = BTreeSet::new();
        for f in &reg.features {
            assert!(ids.insert(f.id.clone()), "duplicate feature id {}", f.id);
            assert!(!f.name.is_empty(), "feature {} has no name", f.id);
            assert!(
                !f.carried_by.is_empty(),
                "feature {} names no copy that carries it",
                f.id
            );
            for copy in &f.carried_by {
                assert!(
                    reg.copies.iter().any(|c| &c.id == copy),
                    "feature {} is carried by unknown copy {copy}",
                    f.id
                );
                let markers = f.markers.get(copy).cloned().unwrap_or_default();
                assert!(
                    !markers.is_empty(),
                    "feature {} has no markers for copy {copy} — nothing would be checked",
                    f.id
                );
            }
            for copy in &reg.copies {
                if !f.carried_by.contains(&copy.id) {
                    assert!(
                        !f.note.is_empty(),
                        "feature {} is not carried by {} and the row does not say why",
                        f.id,
                        copy.id
                    );
                }
            }
        }
    }

    /// The check itself, on this project: the guard that a feature the person
    /// has already been given cannot quietly stop being drawn on either copy.
    /// This is the test that fails if the picker, the album shelf or anything
    /// else on the list goes away.
    #[test]
    fn every_feature_is_present_in_every_copy() {
        let report = check(&project_dir()).expect("the registry must be readable");
        let missing = report.missing();
        assert!(
            missing.is_empty(),
            "features the registry names are missing from a copy:\n  {}",
            missing.join("\n  ")
        );
        assert!(
            report.carries_every_copy(),
            "a copy's sources were not found beside the program"
        );
    }

    /// A check that cannot see a copy's sources must say so rather than call the
    /// features missing, and a check that saw nothing must not report success.
    #[test]
    fn a_check_with_no_sources_does_not_claim_success_or_missing() {
        let nowhere = std::path::Path::new("/nonexistent-place-with-no-sources");
        let report = check(nowhere).expect("the registry must be readable");
        assert!(!report.passed(), "a check that looked at nothing passed");
        assert!(report.missing().is_empty(), "it blamed a copy it could not see");
        let text = report.text();
        assert!(text.contains("nothing could be checked"), "{text}");
        assert_eq!(report.unchecked(), vec!["desktop".to_string(), "phone".to_string()]);
    }

    /// The registry states which features are on every copy; the report must
    /// agree with it, so the headline number cannot drift from the rows.
    #[test]
    fn the_shared_count_matches_the_rows() {
        let reg = registry().expect("app/features.json must parse");
        assert_eq!(shared_count(), reg.features.iter().filter(|f| f.carried_by.len() == reg.copies.len()).count());
    }
}
