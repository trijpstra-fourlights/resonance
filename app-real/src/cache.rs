//! The copies this app keeps on disk, and the two clear-ups the person asked
//! for: *clear the cached songs*, and *clear all cached data but keep me signed
//! in*.
//!
//! The original is an Android app and its own storage screen says exactly this.
//! Its strings (`res/values`, read this pass) are:
//!
//!   * `settings_player_storage_title` = "Storage & cache"
//!   * `settings_player_storage_cache` = "Cache"
//!   * `settings_player_storage_cache_max` = "Max cache size"
//!   * `settings_player_storage_cache_desc` = "We'll automatically clear older
//!     files when you reach this limit."
//!   * `settings_player_storage_delete_cache_warning` = "Clear app cache?"
//!   * `…_delete_cache_warning_button` = "Clear cache"
//!   * `…_delete_cache_warning_desc` = "This will free up space by removing
//!     temporary files. Your downloads and library won't be affected."
//!
//! and the limit itself is the player's own: the DEX holds
//! `InternalStream(databaseName=stream, legacyIndexSecretKey=secretKeyDefault,
//! folderName=stream, settingsCacheMaxSpaceKey=key.cache.max_space,
//! defaultMaxSpace=5000000000)` — a **5,000,000,000-byte** default for the
//! streamed-audio cache, with `key.cache.path` and `key.cache.storage` beside
//! it as the other two keys of that store.
//!
//! What this rebuild keeps, and what each of the two buttons removes:
//!
//!   * **the songs** — every track that has been played is kept under
//!     `<cache>/songs/`, so playing it again costs the Qobuz API nothing and
//!     needs no download. Clearing them is the original's "Clear cache" — the
//!     downloads and the library copy are not touched by it.
//!   * **everything else cached** — the covers, the saved copy of the account's
//!     library and any kept search replies. "Clear all cached data" removes
//!     those as well, and still leaves the sign-in alone: the token lives in the
//!     *config* folder (`qobuz.json`, see `paths`), which neither button goes
//!     near — the person asked for exactly that ("excluding token obviously").
//!
//! The song cache is capped twice: by the original's own byte figure, and by a
//! count, so a folder of very short tracks cannot grow without end. The oldest
//! files go first — the original's own sentence, "we'll automatically clear
//! older files when you reach this limit".

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::paths;

/// The original's own default for the streaming cache. See the module note:
/// `defaultMaxSpace=5000000000` beside `settingsCacheMaxSpaceKey=key.cache.max_space`.
pub const SONG_CACHE_BYTES: u64 = 5000000000;

/// How many songs are kept at most, whatever their size. The byte figure above
/// is the original's; this one is the rebuild's own guard, so a folder of very
/// short tracks cannot grow into thousands of files.
pub const SONG_CACHE_FILES: usize = 500;

/// The folder the played songs are kept in, under the platform's cache folder.
pub fn songs_dir() -> PathBuf {
    paths::cache_dir().join("songs")
}

/// A track id as a file name: Qobuz ids are digits, but a name is never trusted
/// into a path.
fn safe_id(track_id: &str) -> String {
    track_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

/// Where one track's streamed bytes are kept, in `dir`.
pub fn song_path_in(dir: &Path, track_id: &str, format: u32) -> PathBuf {
    dir.join(format!("{}-{format}.song", safe_id(track_id)))
}

/// What the player says about a track it is playing out of the cache: the
/// original's own two quality names, since the format number is all a cached
/// file carries. (`options_action_downloaded_cd_quality` = "Downloaded in CD
/// quality (16-bits / 44.1 kHz)", `options_action_downloaded_mp3_quality` =
/// "Downloaded in MP3 quality (320 kpbs)".)
pub fn cached_quality_label(format: u32) -> &'static str {
    match format {
        5 => "MP3 quality (320 kpbs)",
        6 => "CD quality (16-bits / 44.1 kHz)",
        7 => "Hi-Res (24-bits / 96 kHz)",
        27 => "Hi-Res (24-bits / 192 kHz)",
        _ => "a quality Qobuz served earlier",
    }
}

/// The bytes of a track already on disk, if it is there and not empty.
pub fn read_song_in(dir: &Path, track_id: &str, format: u32) -> Option<Vec<u8>> {
    let path = song_path_in(dir, track_id, format);
    let bytes = std::fs::read(&path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    // Touch it: the eviction rule is "oldest first", and playing a song is what
    // makes it young again.
    let _ = filetime_touch(&path);
    Some(bytes)
}

/// The bytes of a track already on disk, if it is there.
pub fn read_song(track_id: &str, format: u32) -> Option<Vec<u8>> {
    read_song_in(&songs_dir(), track_id, format)
}

/// Keep a played track's bytes. A file that cannot be written is not an error
/// worth stopping playback for — the music is playing either way.
pub fn write_song_in(dir: &Path, track_id: &str, format: u32, bytes: &[u8]) {
    if bytes.is_empty() || track_id.is_empty() {
        return;
    }
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = song_path_in(dir, track_id, format);
    if std::fs::write(&path, bytes).is_ok() {
        evict_in(dir, SONG_CACHE_FILES, SONG_CACHE_BYTES);
    }
}

/// Keep a played track's bytes, here.
pub fn write_song(track_id: &str, format: u32, bytes: &[u8]) {
    write_song_in(&songs_dir(), track_id, format, bytes);
}

/// The files in a folder, newest last.
fn song_files(dir: &Path) -> Vec<(PathBuf, SystemTime, u64)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        out.push((path, at, meta.len()));
    }
    out.sort_by_key(|(_, at, _)| *at);
    out
}

/// Bring a folder of songs back inside both caps by removing the oldest files
/// first. Returns how many files went and how many bytes that freed.
pub fn evict_in(dir: &Path, cap_files: usize, cap_bytes: u64) -> (usize, u64) {
    let files = song_files(dir);
    let mut total: u64 = files.iter().map(|(_, _, n)| *n).sum();
    let mut count = files.len();
    let mut removed = 0usize;
    let mut freed = 0u64;
    for (path, _, size) in files.iter() {
        if count <= cap_files && total <= cap_bytes {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            removed += 1;
            freed += size;
            count -= 1;
            total = total.saturating_sub(*size);
        }
    }
    (removed, freed)
}

/// What a folder holds: how many files, and how many bytes.
pub fn usage_in(dir: &Path) -> (usize, u64) {
    let files = song_files(dir);
    let bytes = files.iter().map(|(_, _, n)| *n).sum();
    (files.len(), bytes)
}

/// What the song cache holds right now.
pub fn songs_usage() -> (usize, u64) {
    usage_in(&songs_dir())
}

/// Everything under a folder, at any depth: how many files, how many bytes.
pub fn all_usage_in(root: &Path) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => stack.push(path),
                Ok(meta) => {
                    files += 1;
                    bytes += meta.len();
                }
                Err(_) => {}
            }
        }
    }
    (files, bytes)
}

/// Remove every file in a folder (the folder itself is left standing), and
/// report how many went and how many bytes that freed.
pub fn clear_dir_in(root: &Path) -> (usize, u64) {
    let (files, bytes) = all_usage_in(root);
    let mut dirs = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                dirs.push(path.clone());
                stack.push(path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
        dirs.push(dir);
    }
    // The folders themselves last, deepest first, so each one is empty by the
    // time it is removed. The root is left standing.
    dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for dir in dirs {
        if dir != root {
            let _ = std::fs::remove_dir(&dir);
        }
    }
    (files, bytes)
}

/// Empty the song cache — the original's own "Clear cache", which its screen
/// says leaves the downloads and the library alone.
pub fn clear_songs() -> (usize, u64) {
    clear_dir_in(&songs_dir())
}

/// Every cached copy this app keeps on this computer, and its total size.
pub fn all_usage() -> (usize, u64) {
    all_usage_in(&paths::cache_dir())
}

/// Empty every cached copy — covers, the saved library and the songs — and
/// leave the sign-in alone: the token is not in the cache folder at all (see
/// `paths::config_dir`, where `qobuz.json` lives).
pub fn clear_all() -> (usize, u64) {
    clear_dir_in(&paths::cache_dir())
}

/// "12 MB", "1.4 GB" — for the storage screen, which is where the person reads
/// how much of their disk this app is using.
pub fn human_bytes(n: u64) -> String {
    const KB: f64 = 1000.0;
    let n = n as f64;
    if n < KB {
        format!("{} B", n as u64)
    } else if n < KB * KB {
        format!("{:.0} kB", n / KB)
    } else if n < KB * KB * KB {
        format!("{:.1} MB", n / (KB * KB))
    } else {
        format!("{:.2} GB", n / (KB * KB * KB))
    }
}

/// Give a file a fresh timestamp without rewriting it, so "oldest first" means
/// "least recently played first".
fn filetime_touch(path: &Path) -> std::io::Result<()> {
    let file = std::fs::OpenOptions::new().write(true).open(path)?;
    // Appending nothing is not enough for a read-only handle, but reopening for
    // writing updates the modified time on every platform this app ships for.
    file.set_len(file.metadata()?.len())?;
    let now = SystemTime::now();
    let _ = file.set_modified(now);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("resonance-cache-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temp folder for the test");
        dir
    }

    /// The person's own ask, at the level of one file: a song played once is
    /// written, and reading it back gives exactly those bytes — so playing it
    /// again needs no download and no Qobuz call.
    #[test]
    fn a_song_on_disk_is_read_back_byte_for_byte() {
        let dir = temp_dir("read-back");
        assert!(read_song_in(&dir, "0123", 6).is_none());
        write_song_in(&dir, "0123", 6, b"streamed bytes");
        assert_eq!(read_song_in(&dir, "0123", 6).as_deref(), Some(&b"streamed bytes"[..]));
        // A different format is a different file: the two qualities do not
        // overwrite one another.
        assert!(read_song_in(&dir, "0123", 5).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A track id that is not a plain name cannot escape the folder.
    #[test]
    fn a_playful_track_id_stays_inside_the_folder() {
        let dir = temp_dir("safe-name");
        let path = song_path_in(&dir, "../../etc/passwd", 6);
        assert_eq!(path.parent(), Some(dir.as_path()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The caps are the original's byte figure and this rebuild's count, and the
    /// *oldest* files are the ones that go.
    #[test]
    fn the_cache_evicts_the_oldest_files_first_when_it_is_full() {
        let dir = temp_dir("evict");
        write_song_in(&dir, "old", 6, b"aaaa");
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_song_in(&dir, "middle", 6, b"bbbb");
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_song_in(&dir, "new", 6, b"cccc");
        // Room for two files only: the oldest goes.
        let (removed, freed) = evict_in(&dir, 2, u64::MAX);
        assert_eq!(removed, 1);
        assert_eq!(freed, 4);
        assert!(read_song_in(&dir, "old", 6).is_none(), "the oldest file survived");
        assert!(read_song_in(&dir, "middle", 6).is_some());
        assert!(read_song_in(&dir, "new", 6).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The byte cap works on its own too, and leaves the folder inside the cap.
    #[test]
    fn the_byte_limit_is_respected() {
        let dir = temp_dir("bytes");
        write_song_in(&dir, "one", 6, &vec![1u8; 40]);
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_song_in(&dir, "two", 6, &vec![2u8; 40]);
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_song_in(&dir, "three", 6, &vec![3u8; 40]);
        evict_in(&dir, 1000, 80);
        let (files, bytes) = usage_in(&dir);
        assert!(bytes <= 80, "{bytes} bytes left, more than the 80-byte cap");
        assert_eq!(files, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Clearing the songs empties the song folder and nothing else — the saved
    /// library copy beside it is exactly what the original's own screen promises
    /// ("your downloads and library won't be affected").
    #[test]
    fn clearing_the_songs_leaves_everything_beside_them_alone() {
        let root = temp_dir("clear-songs");
        let songs = root.join("songs");
        write_song_in(&songs, "a", 6, b"1234");
        std::fs::write(root.join("library-1.json"), b"{\"kept\": true}").unwrap();
        let (files, bytes) = clear_dir_in(&songs);
        assert_eq!(files, 1);
        assert_eq!(bytes, 4);
        assert_eq!(songs_usage_of(&songs), (0, 0));
        assert!(root.join("library-1.json").exists(), "the library copy was cleared with the songs");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Clear-all empties every cached copy under one folder — covers, the saved
    /// library and the songs — and reports what it freed.
    #[test]
    fn clearing_everything_empties_the_folder_at_every_depth() {
        let root = temp_dir("clear-all");
        write_song_in(&root.join("songs"), "a", 6, b"1234");
        write_song_in(&root.join("covers"), "md5", 5, b"cover bytes");
        std::fs::write(root.join("library-1.json"), b"{}").unwrap();
        let (files, bytes) = clear_dir_in(&root);
        assert_eq!(files, 3);
        assert_eq!(bytes, 4 + 11 + 2);
        assert_eq!(all_usage_in(&root), (0, 0));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The song cache's own two caps, and the sizes the Storage screen prints.
    #[test]
    fn the_caps_and_the_size_wording_are_the_ones_the_screen_states() {
        assert_eq!(SONG_CACHE_BYTES, 5000000000);
        assert_eq!(SONG_CACHE_FILES, 500);
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(999), "999 B");
        assert_eq!(human_bytes(12_000), "12 kB");
        assert_eq!(human_bytes(12_500_000), "12.5 MB");
        assert_eq!(human_bytes(1_400_000_000), "1.40 GB");
        // The original's own quality names, for a track played out of the cache.
        assert!(cached_quality_label(6).contains("CD quality"));
        assert!(cached_quality_label(5).contains("MP3 quality"));
    }

    fn songs_usage_of(dir: &Path) -> (usize, u64) {
        let files = song_files(dir);
        (files.len(), files.iter().map(|(_, _, n)| *n).sum())
    }
}
