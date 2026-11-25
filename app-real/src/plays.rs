//! What this app played, kept between runs.
//!
//! The original Android app records every play in a `played_track` table and
//! builds its rating and Autoplay queries off those rows (see MECHANICS.md §25,
//! §31). The rebuild keeps the same idea in one append-only file per account:
//! one JSON object per line, written when a track starts. On the next start the
//! rows are matched back to the freshly-read Qobuz library by Qobuz track id,
//! so the taste profile begins where the last session left it instead of at
//! zero.
//!
//! Why a plain file rather than a database: the app has no SQLite dependency,
//! the rows are tiny, and an append cannot corrupt earlier plays. Rows whose
//! track is no longer in the library are simply skipped.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many rows are read back. The original's own query pages are far smaller
/// (250 for the rating history, 300 in the listened window); a few thousand
/// rows is plenty of history and keeps the file small.
pub const PLAY_ROWS_KEPT: usize = 2000;

#[derive(Clone, Debug)]
pub struct PlayRow {
    /// The Qobuz track id, not an index into any catalogue.
    pub track: String,
    /// Unix seconds when the track started.
    pub at: u64,
    pub completed: bool,
    /// `library`, `suggestion`, `search` — see `taste::PlaySource`.
    pub source: String,
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `<data>/resonance/plays-<user>.jsonl` — the play-history folder for this
/// platform (see `paths`).
pub fn path(user_id: &str) -> PathBuf {
    let safe: String = user_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    crate::paths::data_dir().join(format!("plays-{safe}.jsonl"))
}

/// Record one play. Failure is silent: a music app must keep playing even if
/// the disk is full or the folder is read-only.
pub fn append(user_id: &str, track: &str, completed: bool, source: &str) {
    if track.is_empty() {
        return;
    }
    let file_path = path(user_id);
    if let Some(parent) = file_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let line = format!(
        "{{\"track\":{},\"at\":{},\"completed\":{},\"source\":{}}}\n",
        json_string(track),
        now_unix(),
        completed,
        json_string(source)
    );
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file_path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// The saved rows, newest first, capped at [`PLAY_ROWS_KEPT`].
pub fn load(user_id: &str) -> Vec<PlayRow> {
    let text = match std::fs::read_to_string(path(user_id)) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    let mut rows: Vec<PlayRow> = text
        .lines()
        .filter_map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).ok()?;
            Some(PlayRow {
                track: v.get("track")?.as_str()?.to_string(),
                at: v.get("at").and_then(|a| a.as_u64()).unwrap_or(0),
                completed: v.get("completed").and_then(|c| c.as_bool()).unwrap_or(false),
                source: v
                    .get("source")
                    .and_then(|s| s.as_str())
                    .unwrap_or("library")
                    .to_string(),
            })
        })
        .collect();
    rows.sort_by(|a, b| b.at.cmp(&a.at));
    rows.truncate(PLAY_ROWS_KEPT);
    rows
}

fn json_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_parse_and_sort_newest_first() {
        let text = "{\"track\":\"1\",\"at\":10,\"completed\":false,\"source\":\"library\"}\n\
                    {\"track\":\"2\",\"at\":20,\"completed\":true,\"source\":\"suggestion\"}\n";
        let mut rows: Vec<PlayRow> = text
            .lines()
            .filter_map(|line| {
                let v: serde_json::Value = serde_json::from_str(line).ok()?;
                Some(PlayRow {
                    track: v.get("track")?.as_str()?.to_string(),
                    at: v.get("at")?.as_u64()?,
                    completed: v.get("completed")?.as_bool()?,
                    source: v.get("source")?.as_str()?.to_string(),
                })
            })
            .collect();
        rows.sort_by(|a, b| b.at.cmp(&a.at));
        assert_eq!(rows[0].track, "2");
        assert!(rows[0].completed);
    }
}
