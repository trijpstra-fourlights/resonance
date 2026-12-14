//! Where the app keeps its files.
//!
//! The original is an Android app, so the platform decided this for it: the
//! library, the search history and the play history all live under the app's
//! own private folders, and Android hands them over. A desktop program has to
//! choose, and the choice is not the same on every system:
//!
//! * **Linux, macOS** — the XDG variables when they are set
//!   (`XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, `XDG_DATA_HOME`), and their usual
//!   fallbacks under the home folder otherwise: `~/.config`, `~/.cache`,
//!   `~/.local/share`.
//! * **Windows** — `%APPDATA%` for settings, `%LOCALAPPDATA%` for the cached
//!   copies and the play history. Those are the folders Windows programs are
//!   expected to use, and the ones Windows users' backup tools already know.
//!
//! Windows normally does not set `HOME` at all, which is why this exists: before
//! it, the Windows copy resolved every one of these to `.` and wrote its saved
//! sign-in, its play history and its cover cache into whatever folder it
//! happened to be started from — a download folder, a USB stick, or a
//! read-only directory where nothing could be saved at all.

use std::path::PathBuf;

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var(name)
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// Settings: the saved Qobuz sign-in lives here, as `qobuz.json`.
pub fn config_dir() -> PathBuf {
    // A `--fixture` run keeps its files in its own working folder.
    if let Some(dir) = crate::fixture::config_dir() {
        return dir;
    }
    if cfg!(windows) {
        if let Some(base) = env_dir("APPDATA") {
            return base.join("Resonance");
        }
    }
    if let Some(base) = env_dir("XDG_CONFIG_HOME") {
        return base.join("resonance");
    }
    env_dir("HOME")
        .map(|h| h.join(".config").join("resonance"))
        .unwrap_or_else(|| PathBuf::from("resonance"))
}

/// Cached downloads that can be fetched again: cover art, and the saved copy of
/// the Qobuz library.
pub fn cache_dir() -> PathBuf {
    // A `--fixture` run keeps its files in its own working folder.
    if let Some(dir) = crate::fixture::cache_dir() {
        return dir;
    }
    if cfg!(windows) {
        if let Some(base) = env_dir("LOCALAPPDATA") {
            return base.join("Resonance").join("cache");
        }
    }
    if let Some(base) = env_dir("XDG_CACHE_HOME") {
        return base.join("resonance");
    }
    env_dir("HOME")
        .map(|h| h.join(".cache").join("resonance"))
        .unwrap_or_else(|| PathBuf::from("resonance"))
}

/// The play history — the record of what has been listened to, which is what the
/// taste profile is built from, so unlike a cache it is worth keeping.
pub fn data_dir() -> PathBuf {
    // A `--fixture` run keeps its files in its own working folder.
    if let Some(dir) = crate::fixture::data_dir() {
        return dir;
    }
    if cfg!(windows) {
        if let Some(base) = env_dir("LOCALAPPDATA") {
            return base.join("Resonance").join("data");
        }
    }
    if let Some(base) = env_dir("XDG_DATA_HOME") {
        return base.join("resonance");
    }
    env_dir("HOME")
        .map(|h| h.join(".local").join("share").join("resonance"))
        .unwrap_or_else(|| PathBuf::from("resonance"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every folder ends with the app's own name, and none of them is the bare
    /// current directory — writing into `.` is the bug these replace.
    #[test]
    fn each_folder_is_named_after_the_app_and_is_not_the_current_directory() {
        for dir in [config_dir(), cache_dir(), data_dir()] {
            assert_ne!(dir, PathBuf::from("."), "a folder resolved to the working directory");
            assert_ne!(dir, PathBuf::from(""), "a folder came back empty");
            let lower = dir.to_string_lossy().to_lowercase();
            assert!(
                lower.contains("resonance"),
                "{dir:?} is not under the app's own folder"
            );
        }
    }

    /// On this machine the XDG variables are honoured, so a Linux user's files
    /// keep landing exactly where they landed before this existed.
    #[test]
    fn xdg_variables_are_honoured_when_they_are_set() {
        if cfg!(windows) {
            return;
        }
        std::env::set_var("XDG_CONFIG_HOME", "/tmp/resonance-test/config");
        assert_eq!(config_dir(), PathBuf::from("/tmp/resonance-test/config/resonance"));
        std::env::set_var("XDG_CACHE_HOME", "/tmp/resonance-test/cache");
        assert_eq!(cache_dir(), PathBuf::from("/tmp/resonance-test/cache/resonance"));
        std::env::set_var("XDG_DATA_HOME", "/tmp/resonance-test/data");
        assert_eq!(data_dir(), PathBuf::from("/tmp/resonance-test/data/resonance"));
        std::env::remove_var("XDG_CONFIG_HOME");
        std::env::remove_var("XDG_CACHE_HOME");
        std::env::remove_var("XDG_DATA_HOME");
    }
}
