//! Version tracking: what number this copy is, what changed in it, and what
//! this copy of the program has done since it was first opened.
//!
//! Three things are kept apart on purpose.
//!
//! * **The release notes** live in `app/CHANGELOG.md` — one `##` heading per
//!   release, then `- new: …`, `- better: …`, `- fix: …` lines. They are read
//!   into the program at compile time, so the history travels inside the
//!   executable and the same file is readable in the project folder. Editing a
//!   release note is editing one text file, not code.
//! * **The number itself** is `CARGO_PKG_VERSION` (in `Cargo.toml`), so the
//!   program, the window title and the release list can never disagree about
//!   what version is running.
//! * **What this computer has run** is a small JSON file under the app's data
//!   folder. It answers "have I already read the notes for this version?", which
//!   is what makes the What's new panel appear once after an update and not
//!   every launch.
//!
//! A screenshot run is not a use: `Tracker::open(false)` reads the record
//! without changing it, so the picture shows the real numbers rather than a
//! counter the checker inflated.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The release notes, compiled in from the file next to the source.
pub const CHANGELOG: &str = include_str!("../CHANGELOG.md");

/// How many releases the history holds, as of 1.30.0: 35 entries in
/// `CHANGELOG.md`, newest first. A number rather than a sentence, because the
/// sheet of values kept beside this program states it.
pub const RELEASES_IN_THE_HISTORY: usize = 36;

/// This build's version, from `Cargo.toml`.
pub const VERSION_TEXT: &str = env!("CARGO_PKG_VERSION");

/// Release notes file name, for the screens that offer to open it.
pub const CHANGELOG_FILE: &str = "CHANGELOG.md";

// ---------------------------------------------------------------------------
// One number, every copy
// ---------------------------------------------------------------------------

/// The whole number the phone and car copy states for this version.
///
/// Android names a build with one number instead of three parts, and the person
/// asked for this in as many words: *"bring the phone up to latest version and
/// make sure all builds always are at the latest version. All builds should have
/// feature parity always."* The features half is checked in `features.rs`; this
/// is the other half — the number.
///
/// It is derived from the version rather than kept beside it
/// (`major * 10000 + minor * 100 + patch`), so 1.22.0 is 12200 and there is no
/// second figure to remember: `build-all.sh` writes this same number into the
/// phone's `Version.kt` and `build.gradle.kts` out of `Cargo.toml` before it
/// builds anything, and `resonance --version-check` reads those files back and
/// says whether every copy states it. The test at the foot of this file fails
/// the build if the number here and the version in `Cargo.toml` ever disagree.
pub const PHONE_VERSION_CODE: u32 = 13100;

/// The whole number Android stores for a version: `major*10000 + minor*100 +
/// patch`. 1.22.0 → 12200, so the store-style number rises with the version
/// instead of being another hand-kept figure.
pub const fn version_code(version: Version) -> u32 {
    version.major as u32 * 10_000 + version.minor as u32 * 100 + version.patch as u32
}

// ---------------------------------------------------------------------------
// A version number
// ---------------------------------------------------------------------------

/// `major.minor.patch`, compared as numbers rather than as text — so 1.9.0 is
/// older than 1.10.0, which string comparison gets wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl Version {
    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self { major, minor, patch }
    }

    /// Parse `1.12.0`. Anything else (a leading `v`, a missing part, a
    /// pre-release suffix) is refused rather than guessed at.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let mut parts = text.split('.');
        let major = parts.next()?.parse::<u16>().ok()?;
        let minor = parts.next()?.parse::<u16>().ok()?;
        let patch = parts.next()?.parse::<u16>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self { major, minor, patch })
    }

    /// The name of the step between two versions: what kind of release this is,
    /// judged by the numbers alone. Used for the badge next to the version.
    pub fn step_from(&self, older: Version) -> &'static str {
        if self.major != older.major {
            "major"
        } else if self.minor != older.minor {
            "minor"
        } else {
            "patch"
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

// ---------------------------------------------------------------------------
// One release, and its changes
// ---------------------------------------------------------------------------

/// What kind of change a line describes. The first word of each bullet decides
/// it, so writing a release note needs no code at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    New,
    Better,
    Fix,
    Note,
}

impl ChangeKind {
    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "new" | "added" | "feature" => Some(Self::New),
            "better" | "improved" | "changed" => Some(Self::Better),
            "fix" | "fixed" => Some(Self::Fix),
            "note" | "notes" => Some(Self::Note),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Better => "better",
            Self::Fix => "fixed",
            Self::Note => "note",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub kind: ChangeKind,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: Version,
    /// `YYYY-MM-DD`, exactly as written in the changelog.
    pub date: String,
    pub title: String,
    pub changes: Vec<Change>,
}

impl Release {
    /// "1.12.0" — the short name shown on a badge.
    pub fn name(&self) -> String {
        self.version.to_string()
    }

    /// How many of each kind, for the one-line summary.
    pub fn tally(&self) -> (usize, usize, usize) {
        let mut counts = (0, 0, 0);
        for c in &self.changes {
            match c.kind {
                ChangeKind::New => counts.0 += 1,
                ChangeKind::Better => counts.1 += 1,
                ChangeKind::Fix => counts.2 += 1,
                ChangeKind::Note => {}
            }
        }
        counts
    }

    /// "3 new · 2 better · 1 fixed", skipping the parts that are zero.
    pub fn tally_line(&self) -> String {
        let (n, b, f) = self.tally();
        let mut parts = Vec::new();
        if n > 0 {
            parts.push(format!("{n} new"));
        }
        if b > 0 {
            parts.push(format!("{b} better"));
        }
        if f > 0 {
            parts.push(format!("{f} fixed"));
        }
        if parts.is_empty() {
            "notes only".to_string()
        } else {
            parts.join(" · ")
        }
    }
}

/// Parse the changelog. A line starting `## ` opens a release; a line starting
/// `- ` inside it is a change; everything else (the heading, the paragraph
/// explaining the numbering, blank lines) is prose for people.
fn parse_releases(text: &str) -> Vec<Release> {
    let mut out: Vec<Release> = Vec::new();
    // Whether the last line was a change that the next indented line continues:
    // a note written by hand wraps like any markdown list item, its later lines
    // indented under the bullet, and every one of them is part of the note.
    let mut open = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            open = false;
            continue;
        }
        let indented = trimmed.len() < line.len();
        let new_bullet = trimmed.starts_with("- ") || trimmed.starts_with("* ");
        if open && indented && !new_bullet {
            if let Some(change) = out.last_mut().and_then(|r| r.changes.last_mut()) {
                let more = trimmed.trim_end().replace('`', "").replace("**", "");
                change.text.push(' ');
                change.text.push_str(&more);
                continue;
            }
        }
        open = false;
        if let Some(rest) = line.strip_prefix("## ") {
            // `1.12.0 — 2026-11-10 — Version tracking`
            let mut fields = rest.split('\u{2014}').map(|s| s.trim());
            let name = fields.next().unwrap_or("").trim();
            let date = fields.next().unwrap_or("");
            let title: String = fields.collect::<Vec<_>>().join(" \u{2014} ");
            if let Some(version) = Version::parse(name) {
                if date.len() == 10 && date.as_bytes()[4] == b'-' {
                    out.push(Release {
                        version,
                        date: date.to_string(),
                        title: title.trim().to_string(),
                        changes: Vec::new(),
                    });
                    continue;
                }
            }
            out.push(Release {
                version: Version::new(0, 0, 0),
                date: String::new(),
                title: rest.trim().to_string(),
                changes: Vec::new(),
            });
            continue;
        }
        // A change is a bullet (`- `, `* `) or a line that simply opens with a
        // kind word and a colon. Both are accepted because this file is meant to
        // be written by hand: forgetting the dash should not lose a release note.
        let (is_bullet, item) = match trimmed.strip_prefix("- ") {
            Some(rest) => (true, rest),
            None => match trimmed.strip_prefix("* ") {
                Some(rest) => (true, rest),
                None => (false, trimmed),
            },
        };
        let (word, body) = match item.split_once(':') {
            Some((word, body)) => (word, body.trim()),
            None => ("", item.trim()),
        };
        let kind = match ChangeKind::parse(word) {
            Some(kind) => Some(kind),
            // A bullet that names no kind still counts as a note: the words are
            // the person's, and dropping a line they wrote would be worse.
            None if is_bullet => Some(ChangeKind::Note),
            None => None,
        };
        let Some(kind) = kind else { continue };
        let body = if kind == ChangeKind::Note && word.is_empty() {
            item.trim()
        } else {
            body
        };
        // The notes are written as markdown (a word wrapped in backticks, a
        // sentence bolded with `**`), and the app draws plain text: both come
        // off here so the panel and `--version` read as sentences rather than
        // showing the punctuation. The file stays valid markdown either way.
        let body = body.replace('`', "").replace("**", "");
        if let Some(release) = out.last_mut() {
            if !body.is_empty() && !body.contains('\n') {
                release.changes.push(Change {
                    kind,
                    text: body,
                });
                open = true;
            }
        }
    }
    // A heading that did not parse is not a release; drop those so the list a
    // screen draws only ever holds real versions.
    out.retain(|r| r.version != Version::new(0, 0, 0));
    out
}

/// Every release, newest first — the order the file is written in, and the
/// order the About screen draws. Parsed once.
pub fn releases() -> &'static [Release] {
    static CACHE: std::sync::OnceLock<Vec<Release>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        let mut list = parse_releases(CHANGELOG);
        // Defensive: the file is edited by hand, so order it rather than trust
        // it. Newest first everywhere in the app.
        list.sort_by(|a, b| b.version.cmp(&a.version));
        list
    })
}

/// The release this build is: the changelog entry for `CARGO_PKG_VERSION`.
/// If the file has no entry for it (a build before its notes were written),
/// a one-line stand-in is returned so the screens still work.
pub fn current() -> Release {
    let want = Version::parse(VERSION_TEXT).unwrap_or(Version::new(0, 0, 0));
    releases()
        .iter()
        .find(|r| r.version == want)
        .cloned()
        .unwrap_or_else(|| Release {
            version: want,
            date: "not dated".to_string(),
            title: "this build".to_string(),
            changes: Vec::new(),
        })
}

/// Releases newer than a version, newest first. `None` means "no record of what
/// ran before", which yields nothing: a fresh install has no update to announce.
pub fn newer_than(floor: Option<Version>) -> Vec<&'static Release> {
    match floor {
        Some(v) => releases().iter().filter(|r| r.version > v).collect(),
        None => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Which version each copy of the program states
// ---------------------------------------------------------------------------

/// One copy of the program, and the version it states in its own files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyVersion {
    /// Which copy this is: `desktop` or `phone`.
    pub copy: String,
    /// The copy in plain words, for a line the person reads.
    pub name: String,
    /// The file the version was read out of, relative to the project folder.
    pub file: String,
    /// The version that file states, exactly as it states it. Empty when the
    /// file could not be read.
    pub states: String,
    /// The whole number Android stores, when this is the file that states one.
    pub code: Option<u32>,
}

/// The project folder. Compiled in, so the check finds `Cargo.toml` and the
/// phone copy's sources however the program was started and from wherever.
fn project_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_project_file(rel: &str) -> Option<String> {
    std::fs::read_to_string(project_dir().join(rel)).ok()
}

/// The text between the first pair of double quotes that follows `needle`.
fn quoted_after(text: &str, needle: &str) -> Option<String> {
    let at = text.find(needle)? + needle.len();
    let rest = &text[at..];
    let open = rest.find('"')? + 1;
    let close = rest[open..].find('"')? + open;
    Some(rest[open..close].to_string())
}

/// The first run of digits that follows `needle`.
fn number_after(text: &str, needle: &str) -> Option<u32> {
    let at = text.find(needle)? + needle.len();
    let rest = &text[at..];
    let start = rest.find(|c: char| c.is_ascii_digit())?;
    rest[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .ok()
}

/// When a file was last written, `YYYY-MM-DD HH:MM` (UTC), or `None` if it is
/// not there.
pub fn written_at(rel: &str) -> Option<String> {
    let meta = std::fs::metadata(project_dir().join(rel)).ok()?;
    let ms = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    Some(stamp_of_ms(ms))
}

/// Every copy of the program, and the version each one states in its own files.
///
/// Three files state it: the desktop's `Cargo.toml` (`version`), the phone's
/// `Version.kt` (`BUILD_VERSION`) and its `build.gradle.kts` (`versionName` and
/// the whole number `versionCode`). A file that is not beside this program is
/// left out rather than guessed at — a copy that has been carried to another
/// computer has no sources travelling with it, and a check that invented an
/// answer there would be worse than no check.
pub fn copy_versions() -> Vec<CopyVersion> {
    let mut out: Vec<CopyVersion> = Vec::new();

    if let Some(text) = read_project_file("Cargo.toml") {
        out.push(CopyVersion {
            copy: "desktop".to_string(),
            name: "the desktop program this computer runs".to_string(),
            file: "Cargo.toml".to_string(),
            states: quoted_after(&text, "\nversion =").unwrap_or_default(),
            code: None,
        });
    }

    const PHONE_VERSION_KT: &str = "android/app/src/main/java/com/resonance/music/Version.kt";
    if let Some(text) = read_project_file(PHONE_VERSION_KT) {
        out.push(CopyVersion {
            copy: "phone".to_string(),
            name: "the phone and car app".to_string(),
            file: PHONE_VERSION_KT.to_string(),
            states: quoted_after(&text, "BUILD_VERSION =").unwrap_or_default(),
            code: None,
        });
    }

    const PHONE_GRADLE: &str = "android/app/build.gradle.kts";
    if let Some(text) = read_project_file(PHONE_GRADLE) {
        out.push(CopyVersion {
            copy: "phone".to_string(),
            name: "the phone and car app, as the store counts it".to_string(),
            file: PHONE_GRADLE.to_string(),
            states: quoted_after(&text, "versionName =").unwrap_or_default(),
            code: number_after(&text, "versionCode ="),
        });
    }

    out
}

/// Whether every copy states the same version, and whether the phone's whole
/// number is the one this version derives. `(level, copies)`.
pub fn parity() -> (bool, Vec<CopyVersion>) {
    let copies = copy_versions();
    let Some(now) = Version::parse(VERSION_TEXT) else {
        return (false, copies);
    };
    let mut level = !copies.is_empty();
    for c in &copies {
        if c.states != VERSION_TEXT {
            level = false;
        }
        if let Some(code) = c.code {
            if code != version_code(now) || code != PHONE_VERSION_CODE {
                level = false;
            }
        }
    }
    (level, copies)
}

/// The lines `--feature-check` prints before the feature list: which version
/// each copy states. Short, because it shares a screen with twenty-nine rows.
pub fn parity_lines() -> Vec<String> {
    let (level, copies) = parity();
    if copies.is_empty() {
        return vec![
            "  the project's own files are not beside this program, so which version".to_string(),
            "  each copy states could not be checked".to_string(),
        ];
    }
    let mut lines = Vec::new();
    for c in &copies {
        let states = if c.states.is_empty() {
            "not stated".to_string()
        } else {
            c.states.clone()
        };
        match c.code {
            Some(code) => lines.push(format!("  {:<10} {} (whole number {code})", c.copy, states)),
            None => lines.push(format!("  {:<10} {}", c.copy, states)),
        }
    }
    if level {
        lines.push(format!(
            "  every copy states the same version, and the phone's whole number is the one {VERSION_TEXT} derives"
        ));
    } else {
        lines.push(format!(
            "  NOT LEVEL: this program is {VERSION_TEXT} — see `resonance --version-check`"
        ));
    }
    lines
}

/// The text `--version-check` prints: every copy, the file it was read out of,
/// the version it states, and when the phone package on disk was built.
pub fn version_check_report() -> String {
    let (level, copies) = parity();
    let mut out = String::new();
    out.push_str("Every copy of Resonance, and the version each one states\n");
    out.push('\n');
    if copies.is_empty() {
        out.push_str("  the project's own files are not beside this program, so nothing could be read.\n");
        out.push_str("  Run this from the project folder (app/) to check every copy.\n");
        return out;
    }
    for c in &copies {
        let states = if c.states.is_empty() {
            "could not be read".to_string()
        } else {
            c.states.clone()
        };
        out.push_str(&format!("  {:<10} {:<9} {}\n", c.copy, states, c.file));
        if let Some(code) = c.code {
            out.push_str(&format!(
                "  {:<10} {:<9} {} (the whole number Android stores)\n",
                "", code, c.file
            ));
        }
    }

    const APK: &str = "android/app/build/outputs/apk/debug/app-debug.apk";
    if let Some(built) = written_at(APK) {
        out.push_str(&format!("\n  the phone package on disk was built {built}\n    {APK}\n"));
    }

    out.push('\n');
    if level {
        out.push_str(&format!(
            "Verdict: every copy states {VERSION_TEXT}, and the phone's whole number {PHONE_VERSION_CODE}\n\
             is the one {VERSION_TEXT} derives (major*10000 + minor*100 + patch).\n"
        ));
    } else {
        out.push_str(&format!(
            "Verdict: NOT LEVEL — this program is {VERSION_TEXT} and not every copy says so.\n\
             Run ./build-all.sh, which writes the number into the phone copy from Cargo.toml\n\
             before it builds anything.\n"
        ));
    }
    out
}

// ---------------------------------------------------------------------------
// Time, without a date library
// ---------------------------------------------------------------------------

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `YYYY-MM-DD` in UTC. The app shows dates of releases and of a copy's first
/// launch; a whole calendar library for three formats is not worth the weight,
/// so this is the standard civil-date conversion from days since 1970-01-01.
pub fn date_of_ms(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64;
    civil_from_days(days)
}

fn civil_from_days(days: i64) -> String {
    // Howard Hinnant's algorithm, shifted to a March-based year.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as i64; // 0..146096
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // 0..399
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // 0..365
    let mp = (5 * doy + 2) / 153; // 0..11
    let d = doy - (153 * mp + 2) / 5 + 1; // 1..31
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // 1..12
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// "2026-11-10T09:47" — a timestamp for the copy record, UTC, to the minute.
pub fn stamp_of_ms(ms: u64) -> String {
    let day = date_of_ms(ms);
    let mins = (ms / 60_000) % 1_440;
    format!("{day} {:02}:{:02}", mins / 60, mins % 60)
}

// ---------------------------------------------------------------------------
// What this copy has run
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunRecord {
    pub version: String,
    pub first_ms: u64,
    pub opens: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CopyLog {
    pub schema: u32,
    /// When this copy of the program was first opened.
    pub first_ms: u64,
    /// When it was last opened.
    pub last_ms: u64,
    /// How many times it has been opened.
    pub opens: u64,
    /// The version that last ran here, before this launch.
    pub last_version: String,
    /// The newest version whose release notes have been read. Empty until the
    /// person presses "Got it" on a What's new panel.
    pub acknowledged: String,
    /// One row per version this copy has run.
    pub runs: Vec<RunRecord>,
}

impl Default for CopyLog {
    fn default() -> Self {
        Self {
            schema: 1,
            first_ms: 0,
            last_ms: 0,
            opens: 0,
            last_version: String::new(),
            acknowledged: String::new(),
            runs: Vec::new(),
        }
    }
}

pub fn log_path() -> std::path::PathBuf {
    crate::paths::data_dir().join("versions.json")
}

pub fn load_log() -> CopyLog {
    let path = log_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return CopyLog::default();
    };
    match serde_json::from_str::<CopyLog>(&text) {
        Ok(mut log) => {
            if log.schema == 0 {
                log.schema = 1;
            }
            log
        }
        // A damaged record must never stop the app from opening; it is only a
        // note to self about versions.
        Err(_) => CopyLog::default(),
    }
}

pub fn save_log(log: &CopyLog) -> std::io::Result<std::path::PathBuf> {
    let path = log_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(log).unwrap_or_else(|_| "{}".to_string());
    std::fs::write(&path, text)?;
    Ok(path)
}

/// A loaded copy record plus the answer "is there anything new to tell?".
pub struct Tracker {
    pub log: CopyLog,
    /// The version that ran here last time, when there is one.
    pub previous: Option<Version>,
    /// True the very first time this copy is opened.
    pub first_run: bool,
    /// Releases newer than the version this person last read about.
    pub unseen: Vec<&'static Release>,
}

impl Tracker {
    /// Read the record. With `record` true this launch is written down (the
    /// normal case); with false nothing is changed (a screenshot run).
    pub fn open(record: bool) -> Self {
        let now = now_ms();
        let mut log = load_log();
        let previous = Version::parse(&log.last_version).filter(|_| log.opens > 0);
        let first_run = log.opens == 0;
        let unseen = Self::unseen_for(&log.acknowledged, previous);

        if record {
            log.opens += 1;
            log.last_ms = now;
            log.last_version = VERSION_TEXT.to_string();
            if log.first_ms == 0 {
                log.first_ms = now;
            }
            match log.runs.iter_mut().find(|r| r.version == VERSION_TEXT) {
                Some(row) => {
                    row.opens += 1;
                    if row.first_ms == 0 {
                        row.first_ms = now;
                    }
                }
                None => log.runs.push(RunRecord {
                    version: VERSION_TEXT.to_string(),
                    first_ms: now,
                    opens: 1,
                }),
            }
            log.runs.sort_by(|a, b| {
                Version::parse(&b.version)
                    .unwrap_or(Version::new(0, 0, 0))
                    .cmp(&Version::parse(&a.version).unwrap_or(Version::new(0, 0, 0)))
            });
            let _ = save_log(&log);
        }

        Self {
            log,
            previous,
            first_run,
            unseen,
        }
    }

    fn unseen_for(acknowledged: &str, previous: Option<Version>) -> Vec<&'static Release> {
        let floor = Version::parse(acknowledged).or(previous);
        newer_than(floor)
    }

    /// The notes have been read: remember it, so the panel does not return.
    pub fn acknowledge(&mut self) {
        self.log.acknowledged = VERSION_TEXT.to_string();
        self.unseen.clear();
        let _ = save_log(&self.log);
    }

    /// "first opened 2026-11-06 · opened 34 times · last opened 2026-11-10 09:47"
    pub fn use_line(&self) -> String {
        if self.first_run && self.log.first_ms == 0 {
            // A screenshot run reads the record without writing it, so the
            // first real launch is still ahead: do not dress 1970-01-01 up as
            // the day this copy was first opened.
            return "this copy has not been used yet — a picture-only run does not count".to_string();
        }
        if self.first_run {
            return format!(
                "first time this copy of the program has been opened here — {}",
                stamp_of_ms(self.log.first_ms)
            );
        }
        if self.log.opens == 0 {
            return "this copy has not been used yet".to_string();
        }
        format!(
            "first opened {} · opened {} time{} · last opened {}",
            date_of_ms(self.log.first_ms),
            self.log.opens,
            if self.log.opens == 1 { "" } else { "s" },
            stamp_of_ms(self.log.last_ms)
        )
    }
}

/// The text `--version` prints: the number, the date, what is in it, and where
/// the rest of the history lives.
pub fn version_report() -> String {
    let now = current();
    let mut out = String::new();
    out.push_str(&format!(
        "Resonance {} — {} — {}\n",
        now.name(),
        now.date,
        now.title
    ));
    out.push_str(&format!(
        "{} · {} releases in the history\n",
        now.tally_line(),
        RELEASES_IN_THE_HISTORY
    ));
    for c in &now.changes {
        out.push_str(&format!("  {:<7} {}\n", c.kind.label(), c.text));
    }
    out.push_str(&format!(
        "full history: {} ({})\n",
        CHANGELOG_FILE,
        releases()
            .last()
            .map(|r| format!("back to {}", r.name()))
            .unwrap_or_default()
    ));
    out
}

/// The text `--version-history` prints.
pub fn history_report() -> String {
    let mut out = String::new();
    for r in releases() {
        out.push_str(&format!("{}  {}  {}\n", r.name(), r.date, r.title));
        for c in &r.changes {
            out.push_str(&format!("    {:<7} {}\n", c.kind.label(), c.text));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_changelog_parses_into_releases() {
        let list = releases();
        assert!(list.len() >= 10, "only {} releases parsed", list.len());
        for r in list {
            assert!(
                r.date.len() == 10 && r.date.as_bytes()[4] == b'-',
                "{} has no date: {:?}",
                r.name(),
                r.date
            );
            assert!(!r.title.is_empty(), "{} has no title", r.name());
            assert!(
                !r.changes.is_empty(),
                "{} lists no changes, so it is not a release",
                r.name()
            );
            for c in &r.changes {
                assert!(
                    !c.text.is_empty() && !c.text.contains('\n'),
                    "{} has an empty change",
                    r.name()
                );
            }
        }
    }

    /// The number the sheet states and the number the file holds are the same
    /// one: this fails the build when a release is added and the count is not.
    #[test]
    fn the_stated_release_count_is_the_real_one() {
        assert_eq!(
            releases().len(),
            RELEASES_IN_THE_HISTORY,
            "CHANGELOG.md holds {} releases but this program states {RELEASES_IN_THE_HISTORY}",
            releases().len()
        );
    }

    #[test]
    fn the_current_version_is_the_newest_release() {
        let list = releases();
        let now = Version::parse(VERSION_TEXT).expect("Cargo.toml has a three-part version");
        assert_eq!(
            list[0].version, now,
            "the top of CHANGELOG.md is {} but this build is {}",
            list[0].name(),
            now
        );
        assert!(list.iter().filter(|r| r.version == now).count() == 1);
        assert_eq!(current().name(), VERSION_TEXT);
    }

    #[test]
    fn releases_are_newest_first_and_unique() {
        let list = releases();
        for pair in list.windows(2) {
            assert!(
                pair[0].version > pair[1].version,
                "{} is not newer than {}",
                pair[0].name(),
                pair[1].name()
            );
        }
    }

    #[test]
    fn versions_compare_as_numbers_not_text() {
        let a = Version::parse("1.9.0").unwrap();
        let b = Version::parse("1.10.0").unwrap();
        assert!(a < b, "1.9.0 must be older than 1.10.0");
        assert_eq!(a.step_from(Version::new(1, 8, 4)), "minor");
        assert_eq!(Version::new(2, 0, 0).step_from(a), "major");
        assert_eq!(Version::new(1, 9, 3).step_from(a), "patch");
    }

    #[test]
    fn a_bad_version_string_is_refused() {
        assert!(Version::parse("1.2").is_none());
        assert!(Version::parse("v1.2.3").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
        assert!(Version::parse("1.2.x").is_none());
        assert_eq!(Version::parse(" 1.12.0 ").unwrap(), Version::new(1, 12, 0));
    }

    #[test]
    fn only_the_releases_after_the_one_you_read_are_announced() {
        let now = Version::parse(VERSION_TEXT).unwrap();
        assert!(newer_than(Some(now)).is_empty(), "nothing is newer than now");
        assert!(newer_than(None).is_empty(), "a fresh install announces nothing");

        let older = Version::new(1, 10, 0);
        let since = newer_than(Some(older));
        assert!(!since.is_empty());
        assert!(since.iter().all(|r| r.version > older));
        assert_eq!(since[0].version, now);
        assert_eq!(
            since.len(),
            releases().iter().filter(|r| r.version > older).count()
        );
        // Strictly newest first.
        for pair in since.windows(2) {
            assert!(pair[0].version > pair[1].version);
        }
    }

    #[test]
    fn reading_the_notes_acknowledges_this_version() {
        let mut tracker = Tracker {
            log: CopyLog {
                acknowledged: "1.10.0".to_string(),
                ..CopyLog::default()
            },
            previous: None,
            first_run: false,
            unseen: newer_than(Some(Version::new(1, 10, 0))),
        };
        assert!(!tracker.unseen.is_empty());
        tracker.acknowledge();
        assert_eq!(tracker.log.acknowledged, VERSION_TEXT);
        assert!(tracker.unseen.is_empty());
        assert!(Tracker::unseen_for(&tracker.log.acknowledged, None).is_empty());
    }

    #[test]
    fn dates_are_utc_calendar_days() {
        assert_eq!(date_of_ms(0), "1970-01-01");
        assert_eq!(date_of_ms(86_400_000), "1970-01-02");
        assert_eq!(date_of_ms(951_782_400_000), "2000-02-29");
        assert_eq!(stamp_of_ms(951_782_400_000), "2000-02-29 00:00");
        assert_eq!(stamp_of_ms(951_782_400_000 + 3_600_000), "2000-02-29 01:00");
    }

    #[test]
    fn the_parse_keeps_the_kind_of_each_line() {
        let sample = "## 1.0.0 — 2026-01-01 — First\n- new: a thing\n- fix: another\n- better: a third\n- just prose\n- new: `--flag` in backticks\n";
        let list = parse_releases(sample);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].changes.len(), 5);
        assert_eq!(list[0].changes[0].kind, ChangeKind::New);
        assert_eq!(list[0].changes[1].kind, ChangeKind::Fix);
        assert_eq!(list[0].changes[2].kind, ChangeKind::Better);
        assert_eq!(list[0].changes[3].kind, ChangeKind::Note);
        // Markdown backticks come off: the app draws plain text.
        assert_eq!(list[0].changes[4].text, "--flag in backticks");
        assert_eq!(list[0].tally_line(), "2 new · 1 better · 1 fixed");
    }

    /// The release notes are written by hand as markdown, and the panel that
    /// draws them is plain text — so both kinds of emphasis come off rather than
    /// showing as punctuation on the screen.
    #[test]
    fn the_notes_lose_their_markdown_emphasis() {
        let sample = "## 1.0.0 — 2026-01-01 — First\n- new: **a bolded sentence.** and `code`\n";
        let list = parse_releases(sample);
        assert_eq!(list[0].changes[0].text, "a bolded sentence. and code");
    }

    /// A person editing the notes by hand may leave the dash off — the line is
    /// still theirs and must still show up.
    #[test]
    fn a_note_without_a_dash_still_parses() {
        let sample = "## 1.0.0 — 2026-01-01 — First\nnew: no dash here\nfix: nor here\n";
        let list = parse_releases(sample);
        assert_eq!(list[0].changes.len(), 2);
        assert_eq!(list[0].changes[0].kind, ChangeKind::New);
        assert_eq!(list[0].changes[1].kind, ChangeKind::Fix);
    }

    /// A note written over several lines (the bullet, then lines indented
    /// under it) is one change with all of its words: the About screen and the
    /// update notice drew only the first line ("… holds the").
    #[test]
    fn a_note_wrapped_over_several_lines_keeps_every_line() {
        let sample = "## 1.0.0 — 2026-01-01 — First\n\nA paragraph for people,\nover two lines.\n\n- build: the `:taste` module holds the\n  bindings and the `.so` files; it\n  refuses to package without them.\n- fix: a short one\n\nProse after a blank line is not part of it.\n";
        let list = parse_releases(sample);
        assert_eq!(list[0].changes.len(), 2);
        assert_eq!(
            list[0].changes[0].text,
            "the :taste module holds the bindings and the .so files; it refuses to package without them."
        );
        assert_eq!(list[0].changes[1].text, "a short one");
        // The real file: no note ends in the middle of its sentence any more.
        let held = releases()
            .iter()
            .flat_map(|r| r.changes.iter())
            .find(|c| c.text.starts_with("the :taste Android library module"))
            .expect("the 1.31.0 build note");
        assert!(held.text.contains("refuses to package without them"), "{}", held.text);
    }

    #[test]
    fn the_reports_are_never_empty() {
        let v = version_report();
        assert!(v.contains(VERSION_TEXT));
        assert!(v.contains(&current().title));
        let h = history_report();
        assert!(h.contains(&releases().last().unwrap().name()));
        assert!(h.lines().count() > releases().len());
    }

    /// The rule Android's whole number follows, and the number this build
    /// states: 1.22.0 is 12200.
    #[test]
    fn the_store_number_follows_the_version() {
        assert_eq!(version_code(Version::new(1, 22, 0)), 12200);
        assert_eq!(version_code(Version::new(2, 0, 0)), 20000);
        assert_eq!(version_code(Version::new(1, 9, 3)), 10903);
        let now = Version::parse(VERSION_TEXT).unwrap();
        assert_eq!(
            version_code(now),
            PHONE_VERSION_CODE,
            "PHONE_VERSION_CODE must be the number {VERSION_TEXT} derives — \
             build-all.sh writes it from Cargo.toml, and this test catches the day it stops"
        );
    }

    /// The person's ask of 2026-11-13: every copy at the latest version. This is
    /// the half of it that is a number — `features::check` covers the features.
    #[test]
    fn every_copy_states_the_same_version() {
        let (level, copies) = parity();
        let files: Vec<&str> = copies.iter().map(|c| c.file.as_str()).collect();
        assert!(
            copies.len() >= 3,
            "the project's own files should sit beside the program; read only {files:?}"
        );
        assert!(level, "{}", version_check_report());
        for c in &copies {
            assert_eq!(c.states, VERSION_TEXT, "{} states {}", c.file, c.states);
        }
        let codes: Vec<u32> = copies.iter().filter_map(|c| c.code).collect();
        assert_eq!(
            codes,
            vec![PHONE_VERSION_CODE],
            "the phone's whole number, read out of build.gradle.kts"
        );
        assert!(version_check_report().contains(VERSION_TEXT));
        assert!(parity_lines().last().unwrap().contains("every copy states the same"));
    }

    /// A file that is not there is reported as unread, never guessed at.
    #[test]
    fn a_missing_number_is_never_invented() {
        assert!(quoted_after("no quotes here", "\nversion =").is_none());
        assert!(number_after("versionCode = x", "versionCode =").is_none());
        assert_eq!(quoted_after("versionCode = 12200", "versionCode ="), None);
        assert_eq!(number_after("versionCode = 12200", "versionCode ="), Some(12200));
        assert_eq!(
            quoted_after("const val BUILD_VERSION = \"1.22.0\"", "BUILD_VERSION ="),
            Some("1.22.0".to_string())
        );
    }
}
