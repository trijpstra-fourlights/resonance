//! The original's `ITEM_RATING_SETTINGS_PREFS` file on this computer.
//!
//! The engine crate only parses the text and carries the defaults; everything
//! that touches the filesystem or holds a process-wide value lives here, in the
//! app, so the crate stays pure.

use resonance_taste::{
    RatingSettings, RATING_CEILING, RATING_PREF_KEYS, RATING_PREFS_FILE,
};

/// Where these preferences live on this computer: `paths::config_dir()`, the
/// same folder as the saved sign-in and the engine settings, under the
/// original's own file name.
pub fn path() -> std::path::PathBuf {
    crate::paths::config_dir().join(RATING_PREFS_FILE)
}

/// Read the preferences from one path, or the original's defaults when it is
/// absent or unreadable.
pub fn load_from(path: &std::path::Path) -> RatingSettings {
    match std::fs::read_to_string(path) {
        Ok(text) => RatingSettings::parse(&text),
        Err(_) => RatingSettings::default(),
    }
}

/// Read this computer's preferences file.
pub fn load() -> RatingSettings {
    load_from(&path())
}

/// The rating settings in force for this run. The original's defaults until
/// `set_rating_settings` puts a loaded set in their place — which the program
/// does once, at start-up, and the tests never do, so a test sees the defaults
/// whatever the person's own preferences file happens to say.
static IN_USE: std::sync::OnceLock<RatingSettings> = std::sync::OnceLock::new();

pub fn rating_settings() -> RatingSettings {
    IN_USE.get().copied().unwrap_or_default()
}

/// Put a loaded set in force (the first call wins; a later one is ignored).
pub fn set_rating_settings(s: RatingSettings) {
    let _ = IN_USE.set(s);
}

/// The text `--rating-settings` prints: the seven values in force under the
/// names the original's own `toString()` gives them, and where they came from.
pub fn rating_settings_report() -> String {
    let s = rating_settings();
    let path = path();
    let mut out = String::new();
    out.push_str("Resonance — the original's item-rating settings\n");
    out.push_str(&format!("  file      {}\n", path.display()));
    out.push_str(&format!(
        "  source    {}\n",
        if path.exists() {
            "read from that file"
        } else {
            "absent — the original's own defaults are in use"
        }
    ));
    out.push_str(&format!("  rollingDayCount           {}\n", s.rolling_day_count));
    out.push_str(&format!(
        "  launchedAtDecayDayCount   {}\n",
        s.launched_at_decay_day_count
    ));
    out.push_str(&format!("  maxLaunches               {}\n", s.max_launches));
    out.push_str(&format!("  maxPlays                  {}\n", s.max_plays));
    out.push_str(&format!("  lastLaunchWeight          {}\n", s.last_launch_weight));
    out.push_str(&format!("  launchCountWeight         {}\n", s.launch_count_weight));
    out.push_str(&format!("  playCountWeight           {}\n", s.play_count_weight));
    out.push_str(&format!("  rating ceiling            {}\n", RATING_CEILING));
    out.push_str(&format!(
        "\n  {} of the seven are read from {RATING_PREFS_FILE} under the original's own\n  \
         six keys; rollingDayCount is hard-coded by the original (Lsu0;->U, classes.dex\n  \
         offset 0038) and is not read from the file.\n",
        RATING_PREF_KEYS.len()
    ));
    out
}
