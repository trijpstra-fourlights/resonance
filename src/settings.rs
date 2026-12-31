//! The engine's own settings, and the named templates they may be saved as.
//!
//! Everything here is a person's own choice about how the suggestion engine
//! should behave: the stretch share, whether EPs are offered on the album shelf,
//! whether a new discovery on the *track* shelf is offered as the whole release
//! it came from, and the handful of engine weights that used to be fixed in
//! code (`taste::Tuning`). The set is kept in `settings.json` beside the saved
//! sign-in, so it survives updates and a restart.
//!
//! A whole set can be given a **name** — a *template* — and several kept at once.
//! One click switches between them, so a person can try a way of listening
//! without losing the one they had. A template is also a plain JSON file when it
//! is written out (`Bundle`): small enough to paste into a message, and read
//! back in on another copy. That is what makes a setting *shareable*.

use crate::paths;
use resonance_taste::Tuning;
use serde::{Deserialize, Serialize};

/// Bumped when the shape of the file changes. An older file is read for the
/// fields it has and the rest defaulted, so a settings file never blocks an
/// update.
pub const SCHEMA: u32 = 1;

/// One named way of listening: a full set of engine settings under a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    /// A sentence on what this template does, shown beside the name.
    #[serde(default)]
    pub note: String,
    pub tuning: Tuning,
}

/// The file a single template is written to — and read back from — when it is
/// shared. It carries its own name and note so the person receiving it sees what
/// they are importing rather than a bare set of numbers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bundle {
    pub schema: u32,
    pub name: String,
    #[serde(default)]
    pub note: String,
    pub tuning: Tuning,
}

/// Everything the window keeps about the engine: the settings in use right now,
/// the name of the template they came from, and every template kept here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub schema: u32,
    /// The settings the engine is using right now.
    pub tuning: Tuning,
    /// The name of the template currently applied, or empty for the defaults
    /// with nothing applied.
    #[serde(default)]
    pub active: String,
    /// Every template kept here, in the order they are shown.
    #[serde(default)]
    pub templates: Vec<Template>,
    /// The Qobuz ids of the releases waved off the wheel. Kept here rather than
    /// in a template: it is a memory of what the person passed over, not a way
    /// of listening, so it does not travel in a shared template file. A Qobuz id
    /// is used rather than a catalogue index so it survives a rebuilt catalogue.
    #[serde(default)]
    pub waved_away: Vec<String>,
    /// The sound output chosen in Settings, as the operating system's own id
    /// for it (cpal's `DeviceId`, e.g. `alsa:pipewire`), or empty for the
    /// automatic choice (`audio::open_output`). Kept here rather than in a
    /// template: it belongs to this computer, not to a way of listening, so it
    /// does not travel in a shared template file. The person's ask of
    /// 2026-12-21: "this should just be settable in the settings".
    #[serde(default)]
    pub audio_output: String,
    /// Whether external music metadata enrichment (MusicBrainz & ListenBrainz)
    /// is enabled. Enabled by default (`true`); sends only artist names, track
    /// ISRCs, and release titles in small cached batches (never Qobuz
    /// credentials or user identity). Turning it off immediately stops
    /// MetaBrainz enrichment and removes `"musicbrainz"` / `"listenbrainz"`
    /// signals from the taste engine.
    #[serde(default = "default_external_metadata")]
    pub external_metadata: bool,
}

fn default_external_metadata() -> bool {
    true
}

/// The templates a fresh copy starts with, so "switch between a few and try
/// them out" is possible the moment the app opens rather than only after the
/// person has built their own. All three are ordinary templates: editing,
/// deleting or overwriting them loses nothing special.
fn starter_templates() -> Vec<Template> {
    let mut adventurous = Tuning::default();
    adventurous.exploration_share = 0.85;
    adventurous.novelty_weight = 0.50;
    adventurous.already_played_penalty = 0.65;
    adventurous.upstream_track_bonus = 0.85;
    adventurous.album_upstream_bonus = 0.85;
    adventurous.album_level_new_discoveries = true;
    adventurous.include_eps_in_albums = true;

    let mut comfortable = Tuning::default();
    comfortable.exploration_share = 0.15;
    comfortable.novelty_weight = 0.20;
    comfortable.already_played_penalty = 0.40;
    comfortable.upstream_track_bonus = 0.40;
    comfortable.album_upstream_bonus = 0.40;
    comfortable.album_level_new_discoveries = false;
    comfortable.include_eps_in_albums = false;

    vec![
        Template {
            name: "Balanced".to_string(),
            note: "the defaults — half of each batch is a stretch, albums only, a new \
                   discovery on the track shelf offered as its whole release"
                .to_string(),
            tuning: Tuning::default(),
        },
        Template {
            name: "Adventurous".to_string(),
            note: "most of each batch from outside your profile, a heavier new-to-you \
                   bonus, EPs allowed on the album shelf"
                .to_string(),
            tuning: adventurous,
        },
        Template {
            name: "Comfortable".to_string(),
            note: "mostly what you already like, a lighter new-to-you bonus, single \
                   tracks kept single on the track shelf"
                .to_string(),
            tuning: comfortable,
        },
    ]
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            tuning: Tuning::default(),
            active: "Balanced".to_string(),
            templates: starter_templates(),
            waved_away: Vec::new(),
            audio_output: String::new(),
            external_metadata: true,
        }
    }
}

impl Settings {
    /// Where the settings are kept: the same settings folder as the saved
    /// sign-in (see `paths`), a file of their own.
    pub fn path() -> std::path::PathBuf {
        paths::config_dir().join("settings.json")
    }

    /// Read the settings, or the defaults when there are none (or the file is
    /// damaged — settings must never stop the app from opening).
    pub fn load() -> Settings {
        let Ok(text) = std::fs::read_to_string(Self::path()) else {
            return Settings::default();
        };
        match serde_json::from_str::<Settings>(&text) {
            Ok(mut s) => {
                if s.schema == 0 {
                    s.schema = SCHEMA;
                }
                s
            }
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self) -> Result<std::path::PathBuf, String> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string());
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Apply a template by name: the engine's settings become its tuning and the
    /// name is remembered as the active one. Returns false when there is no such
    /// template.
    pub fn apply(&mut self, name: &str) -> bool {
        match self.templates.iter().find(|t| t.name == name) {
            Some(t) => {
                self.tuning = t.tuning;
                self.active = t.name.clone();
                true
            }
            None => false,
        }
    }

    /// Save the settings in use right now under a name, replacing a template of
    /// the same name. An empty name is refused.
    pub fn save_current_as(&mut self, name: &str, note: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let template = Template {
            name: name.to_string(),
            note: note.trim().to_string(),
            tuning: self.tuning,
        };
        match self.templates.iter_mut().find(|t| t.name == name) {
            Some(slot) => *slot = template,
            None => self.templates.push(template),
        }
        self.active = name.to_string();
        true
    }

    /// Forget a template by name. The settings in use are not disturbed.
    pub fn remove(&mut self, name: &str) {
        self.templates.retain(|t| t.name != name);
        if self.active == name {
            self.active.clear();
        }
    }

    /// Write the settings in use right now to a shareable file. Returns the path
    /// written.
    pub fn export_current(
        &self,
        name: &str,
        note: &str,
        path: &std::path::Path,
    ) -> Result<std::path::PathBuf, String> {
        let name = if name.trim().is_empty() {
            "shared settings".to_string()
        } else {
            name.trim().to_string()
        };
        let bundle = Bundle {
            schema: SCHEMA,
            name,
            note: note.trim().to_string(),
            tuning: self.tuning,
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("{}: {e}", parent.display()))?;
            }
        }
        let text = serde_json::to_string_pretty(&bundle).unwrap_or_else(|_| "{}".to_string());
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path.to_path_buf())
    }

    /// Read a shared file back in as a template without keeping it yet.
    pub fn read_bundle(path: &std::path::Path) -> Result<Template, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let bundle: Bundle =
            serde_json::from_str(&text).map_err(|e| format!("{}: not a settings file ({e})", path.display()))?;
        let name = if bundle.name.trim().is_empty() {
            "imported settings".to_string()
        } else {
            bundle.name.trim().to_string()
        };
        Ok(Template {
            name,
            note: bundle.note,
            tuning: bundle.tuning,
        })
    }

    /// Read a shared file and keep it as a template, applying it at once.
    /// Returns the name it was stored under.
    pub fn import(&mut self, path: &std::path::Path) -> Result<String, String> {
        let template = Self::read_bundle(path)?;
        let name = template.name.clone();
        match self.templates.iter_mut().find(|t| t.name == name) {
            Some(slot) => *slot = template,
            None => self.templates.push(template),
        }
        self.apply(&name);
        Ok(name)
    }
}

/// The line a settings report prints for one template — the name, its note and
/// the two settings asked for by name, so `--settings` reads as a summary rather
/// than a wall of numbers.
pub fn summarize(t: &Template) -> String {
    format!(
        "{} — EPs on the album shelf: {} · new discoveries as whole releases: {} · stretch {:.0}%",
        t.name,
        if t.tuning.include_eps_in_albums { "yes" } else { "no" },
        if t.tuning.album_level_new_discoveries { "yes" } else { "no" },
        (t.tuning.exploration_share * 100.0).round()
    )
}

/// A sensible default place to write a template meant to be shared: the home
/// folder, where a person can find it to attach to a message. Windows sets
/// `USERPROFILE` rather than `HOME`, so both are tried.
pub fn default_share_path() -> String {
    // A `--fixture` run shares into its own working folder, so the path on
    // the Settings screen is the same on every computer.
    if let Some(f) = crate::fixture::active() {
        return f.root.join("resonance-settings.json").display().to_string();
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_default();
    if home.is_empty() {
        "resonance-settings.json".to_string()
    } else {
        format!("{home}/resonance-settings.json")
    }
}

/// The text `--settings` prints: the settings in use, then every template kept
/// here, and where the file lives.
pub fn report(settings: &Settings) -> String {
    let mut out = String::new();
    out.push_str("Resonance — suggestion settings\n");
    out.push_str(&format!("  file      {}\n", Settings::path().display()));
    out.push_str(&format!(
        "  in use    {}\n",
        if settings.active.is_empty() {
            "(defaults, no template)".to_string()
        } else {
            settings.active.clone()
        }
    ));
    let t = settings.tuning;
    out.push_str(&format!(
        "  include EP suggestions in albums  {}\n",
        if t.include_eps_in_albums { "on" } else { "off" }
    ));
    out.push_str(&format!(
        "  new discoveries as whole releases {}\n",
        if t.album_level_new_discoveries { "on" } else { "off" }
    ));
    out.push_str(&format!("  stretch share                     {:.0}%\n", (t.exploration_share * 100.0).round()));
    out.push_str(&format!("  novelty weight                    {:.2}\n", t.novelty_weight));
    out.push_str(&format!("  already-played penalty            {:.2}\n", t.already_played_penalty));
    out.push_str(&format!("  upstream bonus (track)            {:.2}\n", t.upstream_track_bonus));
    out.push_str(&format!("  upstream bonus (album)            {:.2}\n", t.album_upstream_bonus));
    out.push_str(&format!("  album already-played penalty      {:.2}\n", t.album_already_played_penalty));
    out.push_str(&format!("  diversity weight                  {:.2}\n", t.diversity_weight));
    // The report of 2026-12-14: at most this share of a track batch (and of
    // the album shelf) is music the account already holds, and how strongly a
    // batch is put in a listening order (`resonance_taste::sequence_for_flow`).
    out.push_str(&format!("  library share                     {:.0}%\n", (t.library_share() * 100.0).round()));
    out.push_str(&format!("  known-artist share                {:.0}%\n", (t.known_artist_share() * 100.0).round()));
    out.push_str(&format!("  flow                              {:.2}\n", t.flow()));
    out.push_str(&format!("  max tracks per artist             {}\n", t.max_per_artist));
    out.push_str(&format!("  max albums per artist             {}\n", t.max_albums_per_artist));
    out.push_str(&format!(
        "  external music metadata           {}\n",
        if settings.external_metadata {
            "on (MusicBrainz & ListenBrainz)"
        } else {
            "off"
        }
    ));
    out.push_str(&format!("\n  {} template(s) kept here:\n", settings.templates.len()));
    for t in &settings.templates {
        let mark = if t.name == settings.active { "*" } else { " " };
        out.push_str(&format!("   {mark} {}\n", summarize(t)));
    }
    out.push_str(
        "\n  Export one to share it with someone:  resonance --export-settings <file> [name]\n  \
         Read a shared one back in:            resonance --import-settings <file>\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("resonance-settings-test-{}-{}", std::process::id(), name));
        p
    }

    /// The two settings the person asked for by name begin in the sensible
    /// place: EPs off (the shelf is albums), new discoveries as whole releases on.
    /// The sound output starts on the automatic choice, and a settings file
    /// written before the choice existed still reads (and keeps its other
    /// settings) with the automatic choice filled in.
    #[test]
    fn the_sound_output_starts_automatic_and_old_files_still_read() {
        assert_eq!(Settings::default().audio_output, "");
        let mut old = serde_json::to_value(Settings::default()).unwrap();
        old.as_object_mut().unwrap().remove("audio_output");
        old["active"] = serde_json::json!("Comfortable");
        let back: Settings = serde_json::from_value(old).unwrap();
        assert_eq!(back.audio_output, "");
        assert_eq!(back.active, "Comfortable");
        let mut chosen = Settings::default();
        chosen.audio_output = "alsa:pipewire".to_string();
        let text = serde_json::to_string(&chosen).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap().audio_output, "alsa:pipewire");
    }

    #[test]
    fn the_defaults_are_albums_only_and_whole_release_discoveries() {
        let s = Settings::default();
        assert!(!s.tuning.include_eps_in_albums);
        assert!(s.tuning.album_level_new_discoveries);
        assert_eq!(s.tuning.exploration_share, resonance_taste::EXPLORATION_SHARE);
    }

    /// A starter set exists, and every starter is an ordinary template that
    /// applies.
    #[test]
    fn starter_templates_are_kept_and_can_be_applied() {
        let mut s = Settings::default();
        assert!(s.templates.len() >= 3, "a fresh copy should offer a few to try");
        assert!(s.apply("Adventurous"));
        assert!(s.tuning.include_eps_in_albums, "Adventurous turns EPs on");
        assert!(s.apply("Comfortable"));
        assert!(!s.tuning.album_level_new_discoveries, "Comfortable keeps tracks single");
        assert!(!s.apply("no such template"));
    }

    /// Something written to share reads back as the same tuning, and a file that
    /// is not a bundle is refused rather than half-read.
    #[test]
    fn a_template_round_trips_through_a_shared_file() {
        let mut s = Settings::default();
        s.tuning.include_eps_in_albums = true;
        s.tuning.exploration_share = 0.42;
        let path = tmp("bundle.json");
        s.export_current("Night drive", "for sharing", &path).unwrap();
        let t = Settings::read_bundle(&path).unwrap();
        assert_eq!(t.name, "Night drive");
        assert_eq!(t.tuning, s.tuning, "the shared file carries the exact tuning");
        let _ = std::fs::remove_file(&path);

        let bad = tmp("not-a-bundle.json");
        std::fs::write(&bad, "{\"hello\":1}").unwrap();
        assert!(Settings::read_bundle(&bad).is_err(), "a non-bundle file must be refused");
        let _ = std::fs::remove_file(&bad);
    }

    /// The two knobs the report of 2026-12-14 brought (how much of a batch may
    /// be music the account already holds, and how strongly a batch is put in
    /// a listening order) start at the engine's own defaults, survive an older
    /// settings file that does not name them, and are printed by `--settings`.
    #[test]
    fn the_library_share_and_flow_knobs_default_parse_and_print() {
        let s = Settings::default();
        assert_eq!(s.tuning.library_share, resonance_taste::LIBRARY_SHARE);
        assert_eq!(s.tuning.flow, resonance_taste::FLOW_WEIGHT);
        let old: Tuning = serde_json::from_str("{\"exploration_share\":0.3}").unwrap();
        assert_eq!(old.library_share, resonance_taste::LIBRARY_SHARE);
        assert_eq!(old.flow, resonance_taste::FLOW_WEIGHT);
        let mut s = Settings::default();
        s.tuning.library_share = 0.4;
        s.tuning.flow = 0.15;
        let text = report(&s);
        assert!(text.contains("library share                     40%"), "{text}");
        assert!(text.contains("flow                              0.15"), "{text}");
    }

    /// Saving the current settings under a name and applying another template,
    /// then coming back, restores exactly what was saved.
    #[test]
    fn a_saved_template_can_be_left_and_returned_to() {
        let mut s = Settings::default();
        s.tuning.novelty_weight = 0.11;
        assert!(s.save_current_as("Mine", "just so"));
        s.apply("Adventurous");
        assert_ne!(s.tuning.novelty_weight, 0.11);
        assert!(s.apply("Mine"));
        assert_eq!(s.tuning.novelty_weight, 0.11);
        s.remove("Mine");
        assert!(!s.templates.iter().any(|t| t.name == "Mine"));
    }

    #[test]
    fn external_metadata_defaults_on_upgrades_old_files_and_prints_in_report() {
        assert!(Settings::default().external_metadata);
        let mut old = serde_json::to_value(Settings::default()).unwrap();
        old.as_object_mut().unwrap().remove("external_metadata");
        let upgraded: Settings = serde_json::from_value(old).unwrap();
        assert!(upgraded.external_metadata);

        let off = Settings {
            external_metadata: false,
            ..Settings::default()
        };
        let json = serde_json::to_string(&off).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert!(!back.external_metadata);
        assert!(report(&Settings::default()).contains("on (MusicBrainz & ListenBrainz)"));
        assert!(report(&off).contains("external music metadata           off"));
    }
}
