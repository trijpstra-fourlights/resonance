//! Resonance — a desktop music-discovery app.
//!
//! Built from the Craft Anything evidence (capture/, investigation.cany; removed
//! from this tree, see git history at 44a6c04) about the Android app
//! com.qobuz.music 10.1.3.0; see MECHANICS.md for what was observed there and
//! what this rebuild designed itself.
//!
//! The app is a **Qobuz client and nothing else**: it holds no catalogue of its
//! own, and every screen — Discover, Search, For You, Library, Playlists — is
//! built from the signed-in account's library (`favorite/getUserFavorites`,
//! `playlist/getUserPlaylists`) and from what gets played here. With no account
//! signed in it draws only its sign-in gate. `src/qobuz.rs` does the API work
//! and the OIDC/OAuth2 browser sign-in; the `--login`, `--token`, `--whoami`,
//! `--qobuz-search` and `--stream` switches below run that side of the app
//! without opening a window, so it can be checked from a shell.

mod account_ui;
mod app;
mod artwork;
mod audio;
mod cache;
mod catalog;
mod dial;
mod features;
mod fixture;
mod handoff;
mod impressions;
mod listen;
mod paths;
mod plays;
mod providers;
mod qobuz;
mod rating_prefs;
mod search;
mod search_cache;
mod settings;
mod shell;
mod stream;
mod taste_text;
mod theme;
mod version;

/// Stand-ins for the services a test may not reach — Qobuz above all. Compiled
/// only for `cargo test`, so the released program carries none of it; the rule
/// it serves ("stub freely for upstream services") is in agents.md.
#[cfg(test)]
mod stub;

use resonance_taste as taste;

use std::time::Duration;

fn usage() {
    println!("Resonance — music discovery from your Qobuz account");
    println!();
    println!("The app keeps no catalogue of its own: every screen is built from the");
    println!("signed-in Qobuz account's library and plays. With no account it shows only");
    println!("the sign-in gate.");
    println!();
    println!("usage: resonance [options]");
    println!();
    println!(
        "  --screenshot <file.png>  draw about 120 frames, save the window as a PNG, then exit"
    );
    println!(
        "  --view <name>            which screen to open: discover (default), search, for-you,"
    );
    println!("                           quick-pick, queue, library, playlists, account, settings, about");
    println!("  --query <text>           start with this in the search box");
    println!(
        "  --open <address>         finish the sign-in from the address a browser ended on: a"
    );
    println!("                           window that is already open takes it and completes the sign-in,");
    println!(
        "                           and one that is not opens signed in. `resonance 'resonance://"
    );
    println!("                           oauth?code=…'` (a bare address) does the same, which is how the");
    println!(
        "                           system hands a link back to the program that registered it"
    );
    println!(
        "  --cpu-info               which system and CPU instructions this copy was built for"
    );
    println!("  --version                which version this copy is, and what changed in it");
    println!("  --version-history        every release, newest first");
    println!("  --settings               the suggestion settings and the templates kept here");
    println!("  --taste-stats            how the taste playlists are doing: plays from taste surfaces, skip and");
    println!("                           completion rates, split by source and by block of the day (saved play log)");
    println!("  --rating-settings        the original's seven item-rating settings in force, read out of");
    println!("                           ITEM_RATING_SETTINGS_PREFS as the phone app reads them");
    println!("  --export-settings <file> [name]  write the settings in use to a shareable file");
    println!("  --import-settings <file> keep a shared settings file as a template and use it");
    println!(
        "  --install-handler        make this program the thing a `resonance://` link opens, so a"
    );
    println!("                           browser can hand a finished sign-in back to it");
    println!("  --help                   this text");
    println!();
    println!("Screenshots without an account (development):");
    println!("  --fixture <dir>          stand the invented sample account in <dir>/world.json in for Qobuz:");
    println!("                           its own working folder under the temp folder, no network, no sound,");
    println!("                           a frozen clock (tests/fixtures/desktop-sample; scripts/desktop-shots.sh)");
    println!("  --scene <name>           with --fixture, the state to open in: {}", fixture::SCENE_NAMES.join(", "));
    println!("  --window-size <W>x<H>    open the window at this size (default 1440x900, smallest 900x600)");
    println!();
    println!("Qobuz (no window opened):");
    println!("  --login [seconds]        sign in through the Qobuz OAuth2/OIDC browser flow (default 300s)");
    println!(
        "  --token <user_auth_token>  use a token copied from a signed-in play.qobuz.com session"
    );
    println!("  --callback <address>     finish a sign-in from the address the browser ended on");
    println!("  --whoami                 show the signed-in Qobuz account");
    println!("  --qobuz-search <query>   run the live catalog/search call");
    println!(
        "  --qobuz-search-raw <query>  print that call's whole reply, as JSON (for a fixture)"
    );
    println!("  --qobuz-album <id>       print one album/get reply as JSON");
    println!("  --qobuz-artist <id>      print one artist/get?extra=albums reply as JSON");
    println!("  --qobuz-track <id>       print one track/get reply as JSON");
    println!(
        "  --stream <track_id> [format]  resolve a signed stream URL (5=MP3, 6=CD, 7=96k, 27=192k)"
    );
    println!(
        "  --media-check <track_id> ask Qobuz for every quality and print what came back (format,"
    );
    println!(
        "                           bit depth, CDN host, and any restriction code in the reply)"
    );
    println!("  --logout                 forget the stored Qobuz session");
    println!("  --audio-check            list the audio outputs this computer offers and whether one opens");
    println!("  --search-check [query]   search the saved library without opening a window, and count how many");
    println!("                           times the result list is rebuilt over 120 drawn frames (default query: neon)");
    println!("  --upstream-check         fetch the suggestion engine's outside candidates and list every release,");
    println!("                           its kind and its size, and whether the album shelf will offer it");
    println!("  --feature-check          the features every copy of this app must keep, and whether this");
    println!("                           build and the phone copy still carry each one (app/FEATURES.md)");
    println!("  --version-check          which version each copy states — this program, the phone and the");
    println!(
        "                           phone's whole store number — and whether they are all the same"
    );
    println!("  --must-keep              the same list to read: every feature, and which copies carry it");
    println!();
    println!("With no options it opens normally.");
}

fn parse_view(name: &str) -> Option<app::View> {
    match name {
        "discover" => Some(app::View::Discover),
        "search" => Some(app::View::Search),
        "for-you" | "foryou" => Some(app::View::ForYou),
        "quick-pick" | "quickpick" | "dial" => Some(app::View::QuickPick),
        "queue" => Some(app::View::Queue),
        "library" => Some(app::View::Library),
        "playlists" => Some(app::View::Playlists),
        "account" | "qobuz" => Some(app::View::Account),
        "settings" | "config" => Some(app::View::Settings),
        "about" | "build" => Some(app::View::About),
        _ => None,
    }
}

/// The Qobuz work that does not need a window.
enum Action {
    Login(u64),
    Token(String),
    /// Finish a sign-in from an address pasted on the command line — the same
    /// path the Account screen's paste box runs, so it can be checked from a
    /// shell (a browser on another machine, a phone, or a WebView that refuses
    /// the redirect's scheme).
    Callback(String),
    Whoami,
    Logout,
    QobuzSearch(String),
    /// The same call, printed whole: how a reply becomes a test fixture without
    /// a test ever touching the live service.
    QobuzSearchRaw(String),
    QobuzAlbum(String),
    QobuzArtist(String),
    QobuzTrack(String),
    Stream {
        track_id: String,
        format: u32,
    },
    /// Every quality the app would ask Qobuz for one track, printed — what came
    /// back at each step, which format was served, the CDN host, and the reply's
    /// own `restrictions` codes. The answer to "why is this not playing, and why
    /// is it not hi-res?" without opening a window.
    MediaCheck(String),
    /// Not Qobuz work, but windowless too: the same audio-output walk the
    /// player makes, printed, so "no sound" can be checked from a shell.
    AudioCheck,
    /// The search screen's engine run without a window, over the library this
    /// computer last saved: how many times the result list is rebuilt for a
    /// stretch of drawn frames, with and without the cache.
    SearchCheck(String),
    /// The suggestion engine's two upstream sources run without a window, with
    /// every release they bring listed and whether the album shelf will offer it.
    UpstreamCheck,
    /// What the taste engine would offer right now, and why: the person asked
    /// "so not sure what is happening there" about the stretch suggestions, and
    /// this is how that question is answered without opening the window.
    SuggestCheck(usize),
    /// The features every copy of this app must keep, checked against the
    /// source of each copy (`app/features.json`, `app/FEATURES.md`).
    FeatureCheck,
    /// Which version each copy states, and whether they are all the latest —
    /// the other half of "all builds should have feature parity always".
    VersionCheck,
    /// The same list as a plain list to read — what the About screen's
    /// "What every copy of this app must keep" section shows.
    MustKeep,
    /// Which instruction set this copy was compiled to use — the answer to
    /// "will this file start on my other computer?".
    CpuInfo,
    /// Which version this is and what changed in it.
    Version,
    /// Every release, newest first.
    VersionHistory,
    /// The engine's own settings and the templates kept here, without a window.
    SettingsReport,
    /// How the taste playlists are doing, read off the saved play log: the
    /// share of plays started from a taste surface, the skip rate of those
    /// plays against library plays, the completion rate, and the same per
    /// block of the day — the numbers behind the report of 2026-12-14 ("as
    /// few skips as possible, and the taste playlists played as often as
    /// possible").
    TasteStats,
    /// The original's item-rating settings in force, read out of
    /// `ITEM_RATING_SETTINGS_PREFS` as `Lsu0;->U` reads them on the phone.
    RatingSettings,
    /// Write the settings in use right now to a shareable file.
    ExportSettings {
        path: String,
        name: String,
    },
    /// Read a shared settings file and keep it as a template.
    ImportSettings {
        path: String,
    },
    /// Make this program the thing a `resonance://` link opens: the desktop
    /// entry a browser needs in order to hand a sign-in address back
    /// (`handoff.rs`). The person asks for it; nothing is written otherwise.
    InstallHandler,
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot: Option<String> = None;
    let mut start_view: Option<app::View> = None;
    let mut start_query: Option<String> = None;
    // A sign-in address the system handed this program: `--open <address>`, or
    // a bare address as the first argument (which is how a browser opens a
    // registered link). See `handoff.rs`.
    let mut incoming_signin: Option<String> = None;
    let mut start_return: Option<String> = None;
    let mut action: Option<Action> = None;
    // The sample library (`fixture.rs`), the scene to open it in, and a window
    // size — the screenshot script's three knobs.
    let mut fixture_dir: Option<String> = None;
    let mut scene: Option<fixture::Scene> = None;
    let mut window_size: [f32; 2] = [1440.0, 900.0];
    let mut i = 1;
    while i < args.len() {
        let arg = args[i].clone();
        let take = |i: &mut usize, what: &str| -> String {
            if *i + 1 < args.len() {
                *i += 1;
                args[*i].clone()
            } else {
                eprintln!("{what} needs a value");
                std::process::exit(2);
            }
        };
        match arg.as_str() {
            "--screenshot" => screenshot = Some(take(&mut i, "--screenshot")),
            "--view" => match parse_view(&take(&mut i, "--view")) {
                Some(v) => start_view = Some(v),
                None => {
                    eprintln!("unknown view {}", args[i]);
                    std::process::exit(2);
                }
            },
            "--query" => start_query = Some(take(&mut i, "--query")),
            "--fixture" => fixture_dir = Some(take(&mut i, "--fixture")),
            "--scene" => match fixture::Scene::parse(&take(&mut i, "--scene")) {
                Some(s) => scene = Some(s),
                None => {
                    eprintln!(
                        "unknown scene {} — one of: {}",
                        args[i],
                        fixture::SCENE_NAMES.join(", ")
                    );
                    std::process::exit(2);
                }
            },
            "--window-size" => {
                let v = take(&mut i, "--window-size");
                match v
                    .split_once('x')
                    .and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?]))
                {
                    Some([w, h]) if w >= 1.0 && h >= 1.0 => window_size = [w, h],
                    _ => {
                        eprintln!("--window-size wants <width>x<height>, e.g. 900x600 (got {v})");
                        std::process::exit(2);
                    }
                }
            }
            "--login" => {
                let secs = if i + 1 < args.len() && args[i + 1].chars().all(|c| c.is_ascii_digit())
                {
                    take(&mut i, "--login").parse().unwrap_or(300)
                } else {
                    300
                };
                action = Some(Action::Login(secs.max(5)));
            }
            "--token" => action = Some(Action::Token(take(&mut i, "--token"))),
            "--callback" => action = Some(Action::Callback(take(&mut i, "--callback"))),
            "--whoami" => action = Some(Action::Whoami),
            "--logout" => action = Some(Action::Logout),
            "--audio-check" => action = Some(Action::AudioCheck),
            "--search-check" => {
                // The query is optional: `--search-check` alone uses the same
                // word the tests do.
                let q = if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                    take(&mut i, "--search-check")
                } else {
                    "neon".to_string()
                };
                action = Some(Action::SearchCheck(q));
            }
            "--upstream-check" => action = Some(Action::UpstreamCheck),
            "--suggest-check" => {
                let n = if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                    take(&mut i, "--suggest-check").parse().unwrap_or(20)
                } else {
                    20
                };
                action = Some(Action::SuggestCheck(n));
            }
            "--feature-check" | "--features" => action = Some(Action::FeatureCheck),
            "--version-check" | "--versions-check" => action = Some(Action::VersionCheck),
            "--must-keep" | "--feature-list" => action = Some(Action::MustKeep),
            "--settings" | "--config" => action = Some(Action::SettingsReport),
            "--taste-stats" => action = Some(Action::TasteStats),
            "--rating-settings" | "--rating-prefs" => action = Some(Action::RatingSettings),
            "--export-settings" => {
                let path = take(&mut i, "--export-settings");
                // The name is optional and the last thing on the line.
                let name = if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                    take(&mut i, "--export-settings")
                } else {
                    String::new()
                };
                action = Some(Action::ExportSettings { path, name });
            }
            "--import-settings" => {
                action = Some(Action::ImportSettings {
                    path: take(&mut i, "--import-settings"),
                })
            }
            "--cpu-info" => action = Some(Action::CpuInfo),
            "--version" | "-V" => action = Some(Action::Version),
            "--version-history" | "--versions" => action = Some(Action::VersionHistory),
            "--qobuz-search" => action = Some(Action::QobuzSearch(take(&mut i, "--qobuz-search"))),
            "--qobuz-search-raw" => {
                action = Some(Action::QobuzSearchRaw(take(&mut i, "--qobuz-search-raw")))
            }
            "--qobuz-album" => action = Some(Action::QobuzAlbum(take(&mut i, "--qobuz-album"))),
            "--qobuz-artist" => action = Some(Action::QobuzArtist(take(&mut i, "--qobuz-artist"))),
            "--qobuz-track" => action = Some(Action::QobuzTrack(take(&mut i, "--qobuz-track"))),
            "--stream" => {
                let track_id = take(&mut i, "--stream");
                let format =
                    if i + 1 < args.len() && args[i + 1].chars().all(|c| c.is_ascii_digit()) {
                        take(&mut i, "--stream").parse().unwrap_or(7)
                    } else {
                        7
                    };
                action = Some(Action::Stream { track_id, format });
            }
            "--media-check" => action = Some(Action::MediaCheck(take(&mut i, "--media-check"))),
            "--open" | "--return-uri" => {
                incoming_signin = Some(take(&mut i, "--open"));
            }
            "--install-handler" | "--register-handler" => action = Some(Action::InstallHandler),
            "--help" | "-h" => {
                usage();
                return Ok(());
            }
            other => {
                // A browser opening a registered link starts the program with
                // the address as its argument, so a bare address is the return
                // rather than a mistake.
                if handoff::looks_like_return(other) {
                    incoming_signin = Some(other.to_string());
                } else {
                    eprintln!("unknown option {other}");
                    usage();
                    std::process::exit(2);
                }
            }
        }
        i += 1;
    }

    // The sample library goes first: it moves the config, cache and data
    // folders, so it must be in place before anything below reads one.
    if let Some(dir) = &fixture_dir {
        let s = scene.unwrap_or(fixture::Scene::View(start_view.unwrap_or(app::View::Discover)));
        match fixture::activate(std::path::Path::new(dir), s) {
            Ok(f) => eprintln!(
                "sample library: {} · scene {:?} · files in {}",
                dir,
                f.scene,
                f.root.display()
            ),
            Err(e) => {
                eprintln!("--fixture {dir}: {e}");
                std::process::exit(2);
            }
        }
    } else if scene.is_some() {
        eprintln!("--scene needs --fixture <dir>");
        std::process::exit(2);
    }

    // The original reads its seven item-rating settings out of
    // ITEM_RATING_SETTINGS_PREFS when the app starts (`Lsu0;->U`); this does the
    // same, once, before anything scores — so the rating the engine runs on is
    // the person's own if they have written a preferences file and the
    // original's own defaults if they have not.
    rating_prefs::set_rating_settings(rating_prefs::load());

    if let Some(action) = action {
        run_action(action);
        return Ok(());
    }

    // A sign-in address the system opened this program with — the desktop's
    // own "the return intent reached the app". If a window is already open it
    // finishes the sign-in there and this launch is done; otherwise the address
    // goes into the window this launch starts, which finishes it on its first
    // frame. Either way the sign-in actually happens, and nothing opens a page
    // that draws nothing. See `handoff.rs` for what the original phone app does
    // instead and why that fails.
    if let Some(address) = incoming_signin {
        if let Err(e) = qobuz::parse_callback(&address) {
            eprintln!("{e}");
            std::process::exit(2);
        }
        match handoff::deliver(&address) {
            Ok(true) => {
                println!(
                    "handed the sign-in address to the window that is already open — it is finishing the sign-in now"
                );
                std::process::exit(0);
            }
            Ok(false) => start_return = Some(address),
            Err(e) => {
                eprintln!("({e}; finishing the sign-in in a new window instead)");
                start_return = Some(address);
            }
        }
    }

    if let Some(path) = &screenshot {
        if let Some(parent) = std::path::Path::new(path).parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(window_size)
            .with_min_inner_size([900.0, 600.0])
            .with_title(format!(
                "Resonance {} — music discovery",
                version::VERSION_TEXT
            )),
        ..Default::default()
    };

    let shot = screenshot.clone();
    eframe::run_native(
        "resonance",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::ResonanceApp::new_at(
                cc,
                shot.clone(),
                start_view,
                start_query.clone(),
                start_return.clone(),
            )))
        }),
    )
}

fn run_action(action: Action) {
    match action {
        Action::Login(secs) => cmd_login(secs),
        Action::Token(t) => cmd_token(t),
        Action::Callback(c) => cmd_callback(c),
        Action::Whoami => cmd_whoami(),
        Action::Logout => cmd_logout(),
        Action::QobuzSearch(q) => cmd_search(q),
        Action::QobuzSearchRaw(q) => cmd_raw(
            "catalog/search",
            &[("query", q.as_str()), ("limit", "20"), ("offset", "0")],
        ),
        Action::QobuzAlbum(id) => cmd_raw("album/get", &[("album_id", id.as_str())]),
        Action::QobuzArtist(id) => cmd_raw(
            "artist/get",
            &[("artist_id", id.as_str()), ("extra", "albums")],
        ),
        Action::QobuzTrack(id) => cmd_raw("track/get", &[("track_id", id.as_str())]),
        Action::Stream { track_id, format } => cmd_stream(track_id, format),
        Action::AudioCheck => {
            print!("{}", audio::check_outputs());
        }
        Action::MediaCheck(id) => cmd_media_check(id),
        Action::SearchCheck(q) => cmd_search_check(q),
        Action::UpstreamCheck => cmd_upstream_check(),
        Action::SuggestCheck(n) => cmd_suggest_check(n),
        Action::FeatureCheck => cmd_feature_check(),
        Action::VersionCheck => cmd_version_check(),
        Action::MustKeep => cmd_must_keep(),
        Action::CpuInfo => cmd_cpu_info(),
        Action::Version => {
            print!("{}", version::version_report());
        }
        Action::VersionHistory => {
            print!("{}", version::history_report());
        }
        Action::SettingsReport => {
            print!("{}", settings::report(&settings::Settings::load()));
        }
        Action::TasteStats => cmd_taste_stats(),
        Action::RatingSettings => {
            print!("{}", rating_prefs::rating_settings_report());
        }
        Action::ExportSettings { path, name } => cmd_export_settings(path, name),
        Action::ImportSettings { path } => cmd_import_settings(path),
        Action::InstallHandler => cmd_install_handler(),
    }
}

/// `--install-handler`: put the desktop entry for this program where the
/// computer's link handler looks, so a browser can open the app with the
/// sign-in address it ended on. It writes one file, in the person's own folder,
/// and prints the one command that makes it the default for `resonance://`.
fn cmd_install_handler() {
    match handoff::install_entry() {
        Ok(path) => {
            println!("wrote {}", path.display());
            println!();
            println!("Make it the handler for a resonance:// link with:");
            println!(
                "  xdg-mime default {} x-scheme-handler/resonance",
                path.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "resonance.desktop".to_string())
            );
            println!();
            println!(
                "After that, a browser finishing a Qobuz sign-in on this computer opens the app \
                 with the address it ended on, and the sign-in is finished there: the window that \
                 is already open takes it on 127.0.0.1:{}, and a window that is not opens signed in.",
                handoff::HANDOFF_PORT
            );
        }
        Err(e) => {
            eprintln!("could not write the desktop entry: {e}");
            std::process::exit(1);
        }
    }
}

/// The instruction set this copy of the program was compiled to use.
///
/// Rust bakes the choice in at compile time (`-C target-cpu=…`), so a copy built
/// for x86-64-v4 (AVX-512) will not start on a machine that only has AVX2, and a
/// copy built for the plain x86-64 baseline is the one that runs anywhere.
/// `build-portable.sh` makes the older-CPU copies; this says which one you hold.
fn cpu_baseline() -> &'static str {
    if cfg!(target_feature = "avx512f") {
        "x86-64-v4"
    } else if cfg!(target_feature = "avx2") {
        "x86-64-v3"
    } else if cfg!(target_feature = "ssse3") {
        "x86-64-v2"
    } else {
        "x86-64 (baseline)"
    }
}

/// What a computer has to have for this copy to start.
fn cpu_needs() -> &'static str {
    if cfg!(target_feature = "avx512f") {
        "AVX-512 — Intel Skylake-X (2017) or AMD Zen 4 (2022) and newer"
    } else if cfg!(target_feature = "avx2") {
        "AVX2 — Intel Haswell (2013) or AMD Excavator (2015) and newer"
    } else if cfg!(target_feature = "ssse3") {
        "SSE4.2 — 2009 and newer"
    } else {
        "any 64-bit Intel or AMD CPU"
    }
}

/// Which operating system and processor this copy was built for, in the spelling
/// Rust uses for a build target. Like the instruction set above, it is fixed
/// when the program is built, so a copy always reports the system it was *made*
/// for rather than the one it happens to be running on.
fn build_target() -> &'static str {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "x86_64-pc-windows-gnu"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "x86_64-unknown-linux-gnu"
    } else {
        "an unrecognised target"
    }
}

/// `--search-check [query]`: the search screen's own engine, run without a
/// window, over the library this computer last saved.
///
/// The person reported the result list "being rebuilt 200 times a second or so".
/// The cause was that the search screen rebuilt it on every frame the window
/// drew, and the window draws at the display's own rate. This prints the
/// numbers: the same 120 frames the screenshot run draws, counted once with the
/// screen's cache in place and once without it. It touches no network — it uses
/// the local index built from the saved library.
fn cmd_search_check(query: String) {
    let (lib, user, saved_at) = match qobuz::newest_library_cache() {
        Some(found) => found,
        None => {
            eprintln!(
                "no saved library to search — open the app once with a Qobuz account signed in, then run this again"
            );
            std::process::exit(1);
        }
    };
    let cat = catalog::Catalog::from_qobuz(&lib);
    let index = search::build_index(&cat);

    // The same count the screenshot run draws before it takes its picture
    // (`screenshot_frame` in app.rs), so the two numbers mean the same thing.
    const FRAMES: usize = 120;
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;

    // 1. What the search screen does now: the list is rebuilt when an input
    //    changes, and a redraw with nothing changed is not a rebuild.
    let started = std::time::Instant::now();
    let mut cache = None;
    for _ in 0..FRAMES {
        cache = app::SearchCache::refreshed(
            cache,
            &index,
            &cat,
            &query,
            search::Sort::Relevance,
            None,
            None,
            1,
        );
    }
    let with_cache = started.elapsed();
    let cache = match cache {
        Some(c) => c,
        None => {
            eprintln!("the search produced no list at all");
            std::process::exit(1);
        }
    };

    // 2. What it did before: one full search pass per drawn frame.
    let started = std::time::Instant::now();
    for _ in 0..FRAMES {
        let mut res = index.search(&cat, &query, None, None);
        search::SearchIndex::reorder(&mut res.hits, search::Sort::Relevance, &cat);
    }
    let without_cache = started.elapsed();

    let mut kinds: Vec<String> = cache
        .by_kind
        .iter()
        .map(|(k, n)| format!("{n} {k}"))
        .collect();
    kinds.sort();

    println!("the search screen's own engine, over the library this computer saved");
    println!("  account      {user}");
    println!("  library read at unix {saved_at} (the saved copy, nothing is fetched)");
    println!(
        "  catalogue    {} tracks · {} albums · {} artists · {} playlists",
        cat.tracks.len(),
        cat.albums.len(),
        cat.artists.len(),
        cat.playlists.len()
    );
    println!("  query        \"{query}\"");
    println!("  finds        {} ({})", cache.hits.len(), kinds.join(", "));
    println!();
    println!(
        "  {FRAMES} frames drawn with the cache:     list rebuilt {} time{}  ({:.1} ms for all {FRAMES} frames)",
        cache.rebuilds,
        if cache.rebuilds == 1 { "" } else { "s" },
        ms(with_cache)
    );
    println!(
        "  {FRAMES} frames drawn without it:      list rebuilt {FRAMES} times ({:.1} ms)",
        ms(without_cache)
    );
    println!();
    println!(
        "  The window draws at the display's own rate — two hundred frames a second on a fast"
    );
    println!(
        "  monitor — so \"once per 120 frames\" against \"120 times per 120 frames\" is the same"
    );
    println!("  difference, at that rate, as once a second against two hundred.");
    println!();
    println!(
        "  In your own saved library: {} releases, {} of which may be offered as albums, and {}",
        cat.albums.len(),
        cat.released_albums(),
        cat.undescribed_releases()
    );
    println!(
        "  Qobuz has not described at all — those are held back rather than offered as albums."
    );
}

/// `--upstream-check`: the suggestion engine's two upstream sources, run without
/// a window, and a table of every release they brought — Qobuz's own kind for
/// it, its own size, and whether the album shelf will offer it.
///
/// This is the check for the person's first report ("albums suggested that have
/// only a single track"). It is the same `qobuz::upstream_tracks` the window
/// runs, over the same saved library, so what it prints is what the shelf gets.
/// `--taste-stats`: the saved play log, summed up (`plays::taste_stats`). The
/// signed-in account's log; with no session saved, the most recently written
/// log in the play-history folder, so the numbers can still be read.
fn cmd_taste_stats() {
    let (who, user) = match qobuz::Session::load().and_then(|s| s.user_id) {
        Some(u) => (format!("account {u}"), u),
        None => match newest_play_log() {
            Some((name, user)) => (format!("{name} (no session saved; the newest log)"), user),
            None => {
                eprintln!(
                    "no saved play log — sign in and play something in the window, then run this again"
                );
                std::process::exit(1);
            }
        },
    };
    let rows = plays::load(&user);
    println!("{who} · {}", plays::path(&user).display());
    print!("{}", plays::stats_report(&plays::taste_stats(&rows)));
}

/// The newest `plays-<user>.jsonl` in the play-history folder, as (file name,
/// user part).
fn newest_play_log() -> Option<(String, String)> {
    let dir = paths::data_dir();
    let mut best: Option<(std::time::SystemTime, String, String)> = None;
    for entry in std::fs::read_dir(&dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(user) = name
            .strip_prefix("plays-")
            .and_then(|n| n.strip_suffix(".jsonl"))
        else {
            continue;
        };
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().map(|b| modified > b.0).unwrap_or(true) {
            best = Some((modified, name.clone(), user.to_string()));
        }
    }
    best.map(|(_, n, u)| (n, u))
}

fn cmd_suggest_check(n: usize) {
    let (lib, user, saved_at) = match qobuz::newest_library_cache() {
        Some(found) => found,
        None => {
            eprintln!(
                "no saved library to suggest from — open the app once with a Qobuz account signed in, then run this again"
            );
            std::process::exit(1);
        }
    };
    let cat = catalog::Catalog::from_qobuz(&lib);

    // The person's own listening, exactly as the window restores it: the saved
    // play log, and — when nothing has been played here yet — one library-seed
    // row per record the account holds, which is what the profile is built from
    // before anything is played (a seed row is not counted as a play).
    // Each restored row carries how the play ended (completed / skipped, from
    // the log's outcome lines) and the local hour it started — the same
    // mapping the window uses (`plays::restore_events`).
    let mut history: Vec<taste::PlayEvent> = Vec::new();
    let now = plays::now_unix();
    if let Some(session) = qobuz::Session::load() {
        if let Some(uid) = session.user_id {
            history = plays::restore_events(
                &plays::load(&uid),
                cat.tracks.iter().map(|t| t.qobuz_id.as_str()),
                0,
                now,
            );
        }
    }
    let played_here = history.iter().filter(|e| !e.is_library_seed()).count();
    if played_here == 0 {
        for i in 0..cat.tracks.len().min(200) {
            history.push(taste::PlayEvent {
                track_id: i,
                age_s: 0,
                completed: false,
                source: taste::PlaySource::LibrarySeed,
                skipped: false,
                local_hour: None,
            });
        }
    }

    let settings = settings::Settings::load();
    let tuning = settings.tuning.clone();
    // Built for the hour it is now, as the window builds it: plays started
    // near this hour of the day weigh more (`taste::time_of_day_factor`).
    let now_hour = plays::local_hour(now);
    let profile = taste::TasteProfile::build_for(&cat, &history, now_hour);
    let seen = taste::launch_and_play_counts(&history);
    let rec =
        taste::Recommender::with_settings(&cat, tuning.clone(), rating_prefs::rating_settings());

    println!(
        "suggestion check · account {user} · {} recordings in the catalogue ({} held, {} pulled from Qobuz)",
        cat.tracks.len(),
        cat.tracks.iter().filter(|t| t.in_library).count(),
        cat.upstream_count()
    );
    println!(
        "  the saved library is {} s old · {played_here} real plays on this computer{}",
        now.saturating_sub(saved_at),
        if played_here == 0 {
            " (none yet: the account's own library seeds the profile)"
        } else {
            ""
        }
    );
    println!(
        "  stretch share in force: {:.0}% of each batch, and a stretch is only ever a record this history has never touched",
        tuning.exploration_share * 100.0
    );
    println!(
        "  library share: at most {:.0}% of a batch is music the account holds · flow {:.2} · ranked for local hour {}",
        tuning.library_share() * 100.0,
        tuning.flow(),
        now_hour
            .map(|h| format!("{h:02}"))
            .unwrap_or_else(|| "unknown".to_string())
    );

    let no_skips = std::collections::HashSet::new();
    let no_dismissed = std::collections::HashSet::new();
    let batch = rec.suggest_skipping(&cat, &profile, &history, n, &no_skips, &no_dismissed);
    println!("\n── the tracks it would offer ({}) ──", batch.len());
    let mut stretch_tracks = 0usize;
    for (i, s) in batch.iter().enumerate() {
        let t = &cat.tracks[s.track_id];
        let plays_here = seen.get(&s.track_id).map(|c| c.1).unwrap_or(0);
        if s.exploratory {
            stretch_tracks += 1;
        }
        println!(
            "  {:>2}. {:<40} {:<26} {:<9} plays here: {:<3} {}",
            i + 1,
            clip(&t.title, 40),
            clip(cat.artist_name(t.artist_id), 26),
            if s.exploratory { "STRETCH" } else { "—" },
            plays_here,
            taste_text::first_reason(&s.reasons)
        );
    }
    println!(
        "  → {stretch_tracks} of {} are stretches; every one of them by an artist with no play in this history, and never a record that has been played",
        batch.len()
    );

    let shelf = rec.suggest_albums(&cat, &profile, &history, n.min(40), &no_dismissed);
    println!(
        "\n── the releases it would put on the shelf ({}) ──",
        shelf.len()
    );
    let mut stretch_albums = 0usize;
    for (i, s) in shelf.iter().enumerate() {
        if s.exploratory {
            stretch_albums += 1;
        }
        let al = &cat.albums[s.album_id];
        println!(
            "  {:>2}. {:<40} {:<26} {:<9} {}",
            i + 1,
            clip(&al.title, 40),
            clip(cat.artist_name(al.artist_id), 26),
            if s.exploratory { "STRETCH" } else { "—" },
            taste_text::first_reason(&s.reasons)
        );
    }
    println!(
        "  → {stretch_albums} of {} are stretches — the same rule: a release this history has never played a track of, by an artist it has never played",
        shelf.len()
    );
}

/// A line that fits the terminal: the check is read in a shell, so a long title
/// is cut rather than wrapped.
fn clip(s: &str, n: usize) -> String {
    let mut out: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        out.push('…');
    }
    out
}

fn cmd_upstream_check() {
    let session = match qobuz::Session::load() {
        Some(s) => s,
        None => {
            eprintln!("not signed in — run `resonance --login` first");
            std::process::exit(1);
        }
    };
    let (lib, user, _) = match qobuz::newest_library_cache() {
        Some(found) => found,
        None => {
            eprintln!("no saved library to seed the radio from — open the app once first");
            std::process::exit(1);
        }
    };
    // The same seeds the window uses: the account's own records, cut to the
    // original's own twenty of each kind by `taste::radio_seed_plan`.
    let album_seeds: Vec<String> = lib
        .albums
        .iter()
        .filter(|a| !a.id.is_empty())
        .take(qobuz::UPSTREAM_SEEDS)
        .map(|a| a.id.clone())
        .collect();
    let artist_seeds: Vec<String> = lib
        .artists
        .iter()
        .filter(|a| !a.id.is_empty())
        .take(qobuz::UPSTREAM_ARTIST_SEEDS)
        .map(|a| a.id.clone())
        .collect();
    let (seeds, artists) = taste::radio_seed_plan(&album_seeds, &artist_seeds);
    println!(
        "upstream check · account {user} · {} album seeds, {} artist seeds",
        seeds.len(),
        artists.len()
    );

    let api = session.api();
    let started = std::time::Instant::now();
    let (tracks, notes) = qobuz::upstream_tracks(&api, &seeds, &artists);
    let fetched = started.elapsed();

    let mut cat = catalog::Catalog::from_qobuz(&lib);
    let added = cat.add_upstream_tracks(&tracks);
    println!(
        "  fetched {added} candidate tracks in {:.1} s ({} notes)",
        fetched.as_secs_f64(),
        notes.len()
    );
    for n in notes.iter().take(6) {
        println!("    note: {n}");
    }

    // Every release the fetch brought: a release counts as upstream when all of
    // the tracks of it that the catalogue holds came from there.
    let mut rows: Vec<(bool, String, String, String)> = Vec::new();
    let mut offered = 0usize;
    let mut left_out = 0usize;
    let mut undescribed = 0usize;
    for a in cat.albums.iter() {
        if a.track_ids.is_empty() || a.track_ids.iter().any(|&t| cat.tracks[t].in_library) {
            continue;
        }
        if a.is_released_album() {
            offered += 1;
        } else if a.release_type.trim().is_empty()
            && a.product_type.trim().is_empty()
            && a.tracks_count == 0
        {
            undescribed += 1;
        } else {
            left_out += 1;
        }
        let size = match a.known_size() {
            Some(1) => "1 track".to_string(),
            Some(n) => format!("{n} tracks"),
            None => "size not given".to_string(),
        };
        rows.push((
            a.is_released_album(),
            size,
            a.kind_label().to_string(),
            format!("{} — {}", cat.artist_name(a.artist_id), a.title),
        ));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.3.cmp(&b.3)));
    println!();
    println!(
        "  {} releases came from the two upstream sources",
        rows.len()
    );
    println!(
        "    offered on the album shelf        {offered}\n    singles and EPs, left out          {left_out}\n    Qobuz has not described them       {undescribed}"
    );
    println!();
    for (is_album, size, kind, who) in rows.iter().take(80) {
        println!(
            "    {} {:>9}  {:<12}  {who}",
            if *is_album { "album " } else { "out   " },
            size,
            kind
        );
    }
    if rows.len() > 80 {
        println!("    … and {} more", rows.len() - 80);
    }
}

/// `--export-settings <file> [name]`: write the settings in use right now to a
/// file that can be handed to somebody else and read back with
/// `--import-settings`.
fn cmd_export_settings(path: String, name: String) {
    let settings = settings::Settings::load();
    let path = std::path::PathBuf::from(path.trim());
    let name = if name.trim().is_empty() {
        settings.active.clone()
    } else {
        name
    };
    match settings.export_current(&name, "", &path) {
        Ok(p) => {
            println!(
                "wrote {} — send it to anyone; they read it back with `resonance --import-settings {}`",
                p.display(),
                p.display()
            );
            println!(
                "it carries: {}",
                settings::summarize(&settings::Template {
                    name: if name.trim().is_empty() {
                        "shared settings".to_string()
                    } else {
                        name.trim().to_string()
                    },
                    note: String::new(),
                    tuning: settings.tuning,
                })
            );
        }
        Err(e) => {
            eprintln!("could not write: {e}");
            std::process::exit(1);
        }
    }
}

/// `--import-settings <file>`: read a shared settings file, keep it as a
/// template on this computer and switch to it.
fn cmd_import_settings(path: String) {
    let mut settings = settings::Settings::load();
    let path = std::path::PathBuf::from(path.trim());
    match settings.import(&path) {
        Ok(name) => match settings.save() {
            Ok(saved) => {
                println!("read \"{name}\" in and switched to it");
                println!();
                print!("{}", settings::report(&settings));
                println!("settings kept at {}", saved.display());
            }
            Err(e) => {
                eprintln!("read the file but could not save the settings: {e}");
                std::process::exit(1);
            }
        },
        Err(e) => {
            eprintln!("could not read: {e}");
            std::process::exit(1);
        }
    }
}

/// The features every copy of this app must keep, and whether each copy still
/// carries them. `app/FEATURES.md` is the readable list, `app/features.json` the
/// one this reads; the same check runs as a unit test, so a build that loses a
/// listed feature fails instead of the person finding out on the screen.
///
/// The version each copy states is printed first and checked too: the person
/// asked for both halves in one breath — *"make sure all builds always are at
/// the latest version. All builds should have feature parity always."* A copy
/// that has lost a feature and a copy that is a version behind are the same kind
/// of failure, so `build-all.sh` runs this one command before it builds
/// anything, and this exits non-zero for either.
fn cmd_feature_check() {
    let (level, copies) = version::parity();
    println!("── every copy's version, before the feature list");
    if copies.is_empty() {
        println!("  the project's own files are not beside this program, so which version each");
        println!("  copy states could not be checked (run this from the project folder)");
    } else {
        for line in version::parity_lines() {
            println!("{line}");
        }
    }
    println!();

    let report = match features::check(&features::project_dir()) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("the feature registry (app/features.json) could not be read: {e}");
            std::process::exit(2);
        }
    };
    print!("{}", report.text());
    for copy in report.unchecked() {
        eprintln!("note: the {copy} copy's sources are not beside this program, so it could not be checked");
    }
    if !report.passed() {
        for line in report.missing() {
            eprintln!("missing: {line}");
        }
    }
    if !report.passed() || !level {
        if !level {
            eprintln!(
                "not level: run `resonance --version-check` to see which copy is behind \
                 (./build-all.sh writes the number into every copy from Cargo.toml)"
            );
        }
        std::process::exit(1);
    }
}

/// `--version-check`: which version each copy states — this program, the phone
/// app and the phone's whole store number — and whether they are all the latest
/// one. The number half of the person's ask, beside `--feature-check`'s half.
fn cmd_version_check() {
    print!("{}", version::version_check_report());
    if !version::parity().0 {
        std::process::exit(1);
    }
}

/// The features every copy must keep, as a list to read — the same lines the
/// About screen's own section shows (`features::about_lines`).
fn cmd_must_keep() {
    let reg = match features::registry() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("the feature registry (app/features.json) could not be read: {e}");
            std::process::exit(2);
        }
    };
    println!(
        "The features every copy of this app must keep — {} of them, from app/FEATURES.md:",
        reg.features.len()
    );
    println!();
    for line in features::about_lines() {
        println!("  {line}");
    }
    println!();
    println!(
        "Every copy carries {} of them; the rest are single-copy on purpose and say why in the file.",
        features::shared_count()
    );
    println!("Run with --feature-check to have each copy's source checked against this list.");
}

fn cmd_cpu_info() {
    println!(
        "this copy of Resonance was built for {} ({}).",
        build_target(),
        cpu_baseline()
    );
    println!("it starts on {}.", cpu_needs());
    println!();
    println!("A copy built for a newer instruction set will not start on an older CPU:");
    println!("the operating system stops it before its first line runs.");
    println!();
    if cfg!(target_os = "windows") {
        println!("It is linked against a MinGW-w64 Windows C library (the system one, or");
        println!("the copy Zig carries when there is no system MinGW-w64), so nothing has");
        println!("to be installed beside it: this one file is the whole program.");
        println!("It starts on Windows 10 or newer, on any 64-bit Intel or AMD CPU; a copy");
        println!("for a different processor is made by building it again with `-C target-cpu=…`.");
    } else {
        println!("To make one for an older computer, run ./build-portable.sh in the project");
        println!("folder — v3 (AVX2) is the default there, and v2, v4, baseline and native");
        println!("also work. ./build-windows.sh makes the Windows copy.");
    }
}

fn fetch_credentials() -> qobuz::Credentials {
    eprintln!("fetching the Qobuz app credentials from play.qobuz.com…");
    match qobuz::Credentials::fetch(&qobuz::agent()) {
        Ok(mut c) => {
            if c.app_id.is_empty() {
                c.app_id = qobuz::WEB_APP_ID.to_string();
            }
            c
        }
        Err(e) => {
            // The bundle belongs to the web player. Without it the app still
            // knows the original Android client's own app_secret and OAuth
            // secret — decoded out of libqobuzsecrets.so — so a signed-in
            // account can still sign its stream URLs. The browser sign-in stays
            // on the web app_id it is registered against.
            eprintln!(
                "  bundle unavailable: {e}\n  using the original app's own credentials (from libqobuzsecrets.so)"
            );
            let mut c = qobuz::native_credentials();
            c.app_id = qobuz::WEB_APP_ID.to_string();
            c
        }
    }
}

fn cmd_login(timeout_s: u64) {
    let creds = fetch_credentials();
    println!("app_id      {}", creds.app_id);
    println!(
        "app_secret  {}",
        if creds.app_secret.is_empty() {
            "(not in the bundle — stream URLs will need it)"
        } else {
            "found"
        }
    );
    println!(
        "signing key {}",
        if creds.signing_secret.is_empty() {
            "(not in the bundle — track/getFileUrl will be refused)"
        } else {
            "found"
        }
    );
    println!(
        "private_key {}",
        if creds.private_key.is_empty() {
            "(not in the bundle — the code exchange needs it)"
        } else {
            "found"
        }
    );
    // The original Android app's own values, decoded out of its native library.
    let native = qobuz::native_credentials();
    println!(
        "the original app's own  app_id {} · app_secret {} · oAuth secret {} (libqobuzsecrets.so)",
        native.app_id,
        if native.app_secret.is_empty() {
            "missing"
        } else {
            "found"
        },
        if native.signing_secret.is_empty() {
            "missing"
        } else {
            "found"
        }
    );

    let pending = match qobuz::PendingLogin::start(&creds) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("could not start the OAuth redirect listener: {e}");
            std::process::exit(1);
        }
    };

    println!();
    println!("Open this URL in your browser and sign in to Qobuz:");
    println!("  {}", pending.authorize_url);
    println!();
    println!(
        "Qobuz redirects back to {} — the code is caught there.",
        pending.redirect_uri
    );
    if let Err(e) = qobuz::open_in_browser(&pending.authorize_url) {
        eprintln!("({e})");
    }
    println!("Waiting up to {timeout_s}s for the redirect…");

    match pending.finish(Duration::from_secs(timeout_s)) {
        Ok(mut session) => {
            let api = session.api();
            match api.account() {
                Ok((name, id, plan)) => {
                    println!(
                        "signed in as {name}{}{}",
                        id.as_ref()
                            .map(|i| format!(" (user {i})"))
                            .unwrap_or_default(),
                        plan.as_ref()
                            .map(|p| format!(" on {p}"))
                            .unwrap_or_default()
                    );
                    session.display_name = Some(name);
                    session.user_id = id;
                    session.plan = plan;
                }
                Err(e) => eprintln!("token accepted, but user/get failed: {e}"),
            }
            match session.save() {
                Ok(p) => println!("session saved to {}", p.display()),
                Err(e) => eprintln!("could not save the session: {e}"),
            }
        }
        Err(e) => {
            eprintln!("sign-in failed: {e}");
            std::process::exit(1);
        }
    }
}

fn cmd_token(token: String) {
    let creds = fetch_credentials();
    let mut session = qobuz::Session {
        app_id: creds.app_id.clone(),
        app_secret: creds.app_secret.clone(),
        signing_secret: creds.signing_secret.clone(),
        token,
        user_id: None,
        display_name: None,
        plan: None,
    };
    match session.api().account() {
        Ok((name, id, plan)) => {
            println!(
                "token is valid: {name}{}{}",
                id.as_ref()
                    .map(|i| format!(" (user {i})"))
                    .unwrap_or_default(),
                plan.as_ref()
                    .map(|p| format!(" on {p}"))
                    .unwrap_or_default()
            );
            session.display_name = Some(name);
            session.user_id = id;
            session.plan = plan;
        }
        Err(e) => {
            eprintln!("Qobuz rejected the token: {e}");
            std::process::exit(1);
        }
    }
    match session.save() {
        Ok(p) => println!("session saved to {}", p.display()),
        Err(e) => eprintln!("could not save the session: {e}"),
    }
}

/// `--callback <address>`: read the sign-in code out of the address the browser
/// ended on and swap it for a token. The same reader the Account screen's paste
/// box runs, so the "browser on another machine / phone WebView refused the
/// scheme" path can be checked from a shell.
fn cmd_callback(raw: String) {
    let cb = match qobuz::parse_callback(&raw) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    if let Some(err) = &cb.error {
        eprintln!(
            "Qobuz refused the sign-in: {err}{}",
            cb.error_description
                .as_ref()
                .map(|d| format!(" — {d}"))
                .unwrap_or_default()
        );
        std::process::exit(1);
    }
    let code = cb.code.clone().unwrap_or_default();
    println!(
        "read a code of {} characters{}",
        code.chars().count(),
        cb.state
            .as_ref()
            .map(|s| format!(" · state {s}"))
            .unwrap_or_default()
    );
    let creds = fetch_credentials();
    let app_id = if creds.app_id.is_empty() {
        qobuz::WEB_APP_ID.to_string()
    } else {
        creds.app_id.clone()
    };
    let mut session = match qobuz::exchange_code(&app_id, &creds.private_key, &code) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sign-in failed: {e}");
            std::process::exit(1);
        }
    };
    session.app_secret = creds.app_secret.clone();
    session.signing_secret = creds.signing_secret.clone();
    match session.api().account() {
        Ok((name, id, plan)) => {
            println!(
                "signed in as {name}{}{}",
                id.as_ref()
                    .map(|i| format!(" (user {i})"))
                    .unwrap_or_default(),
                plan.as_ref()
                    .map(|p| format!(" on {p}"))
                    .unwrap_or_default()
            );
            session.display_name = Some(name);
            session.user_id = id;
            session.plan = plan;
        }
        Err(e) => eprintln!("token accepted, but user/get failed: {e}"),
    }
    match session.save() {
        Ok(p) => println!("session saved to {}", p.display()),
        Err(e) => eprintln!("could not save the session: {e}"),
    }
}

fn cmd_whoami() {
    let session = match qobuz::Session::load() {
        Some(s) => s,
        None => {
            println!(
                "not signed in (no session at {})",
                qobuz::Session::config_path().display()
            );
            return;
        }
    };
    match session.api().account() {
        Ok((name, id, plan)) => println!(
            "{name}{}{}\napp_id {}\ntoken …{}",
            id.map(|i| format!(" (user {i})")).unwrap_or_default(),
            plan.map(|p| format!(" on {p}")).unwrap_or_default(),
            session.app_id,
            &session.token[session.token.len().saturating_sub(6)..]
        ),
        Err(e) => println!("stored token no longer works: {e}"),
    }
}

fn cmd_logout() {
    match qobuz::Session::clear() {
        Ok(()) => println!("signed out"),
        Err(e) => eprintln!("could not remove the session: {e}"),
    }
}

fn cmd_search(query: String) {
    let session = match qobuz::Session::load() {
        Some(s) => s,
        None => {
            // Qobuz answers an account-less catalog/search with 401, and this
            // app has no catalogue of its own to fall back on.
            eprintln!("not signed in — run `resonance --login` first (the app has no catalogue of its own)");
            std::process::exit(1);
        }
    };
    let api = session.api();
    match api.catalog_search(&query, 20, 0, None) {
        Ok(r) => {
            println!(
                "catalog/search \"{}\": {} tracks, {} albums, {} artists, {} playlists",
                r.query,
                r.tracks.len(),
                r.albums.len(),
                r.artists.len(),
                r.playlists.len()
            );
            for t in r.tracks.iter().take(20) {
                println!(
                    "  [{}] {} — {} · {}{}",
                    t.id,
                    t.title,
                    t.artist,
                    qobuz::fmt_duration(t.duration_s),
                    if t.hires { " · Hi-Res" } else { "" }
                );
            }
            for a in r.albums.iter().take(10) {
                println!(
                    "  album [{}] {} — {} ({} tracks, {}, {})",
                    a.id,
                    a.title,
                    a.artist,
                    a.tracks_count,
                    a.kind_label(),
                    a.release_date
                );
            }
            for a in r.artists.iter().take(10) {
                println!("  artist [{}] {} ({} albums)", a.id, a.name, a.albums_count);
            }
            for p in r.playlists.iter().take(10) {
                println!(
                    "  playlist [{}] {} — {} ({} tracks)",
                    p.id, p.title, p.owner, p.tracks_count
                );
            }
        }
        Err(e) => {
            eprintln!("catalog/search failed: {e}");
            std::process::exit(1);
        }
    }
}

/// One Qobuz reply, printed as it arrived — how a live answer becomes a test
/// fixture. It prints the body only: the session token is in a header the
/// server already answered, and is never included here.
fn cmd_raw(endpoint: &str, params: &[(&str, &str)]) {
    let Some(session) = qobuz::Session::load() else {
        eprintln!(
            "not signed in — run `resonance --login` first (the app has no catalogue of its own)"
        );
        std::process::exit(1);
    };
    let api = session.api();
    match api.get(endpoint, params) {
        Ok(v) => match serde_json::to_string_pretty(&v) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                eprintln!("the reply could not be printed as JSON: {e}");
                std::process::exit(1);
            }
        },
        Err(e) => {
            eprintln!("{endpoint} failed: {e}");
            std::process::exit(1);
        }
    }
}

fn cmd_stream(track_id: String, format: u32) {
    let mut session = match qobuz::Session::load() {
        Some(s) => s,
        None => {
            eprintln!("not signed in — run `resonance --login` first");
            std::process::exit(1);
        }
    };
    // A session saved before the player's signing secret was read heals itself
    // here, so `--stream` does not keep failing with the old 400.
    if session.signing_secret.is_empty() {
        if let Ok(c) = qobuz::Credentials::fetch(&qobuz::agent()) {
            if !c.signing_secret.is_empty() {
                session.signing_secret = c.signing_secret;
                let _ = session.save();
            }
        }
    }
    match session.api().track_file_url(&track_id, format, "stream") {
        Ok(f) => {
            println!("track {} · {}", f.track_id, f.quality_label());
            println!("{}", f.url);
        }
        Err(e) => {
            eprintln!("getFileUrl failed: {e}");
            std::process::exit(1);
        }
    }
}

/// `--media-check <track_id>`: ask Qobuz for one track in every quality the app
/// will ever ask for, and print what came back — the answer to "why is this
/// track not playing, and why is it not hi-res?" without opening a window.
///
/// It walks `qobuz::stream_format_ladder(7)` — hi-res, then CD, then MP3 320 —
/// and for each step prints the HTTP outcome, the format Qobuz actually served,
/// the mime type, the bit depth and sample rate, the CDN host the signed URL
/// points at, and every `restrictions` code in the reply. A reply that serves a
/// lower format than was asked for is called out, because that is exactly what
/// this account's `streaming-studio` plan does with `format_id=7`
/// (`FormatRestrictedByFormatAvailability`, measured 2026-11-13).
fn cmd_media_check(track_id: String) {
    let session = match qobuz::Session::load() {
        Some(s) => s,
        None => {
            eprintln!("not signed in — run `resonance --login` first");
            std::process::exit(1);
        }
    };
    if !session.can_sign_streams() {
        eprintln!(
            "no signing secret in the saved session — run `resonance --stream {track_id}` \
             once to read it from the player bundle, or Account → Re-read the credentials"
        );
        std::process::exit(1);
    }
    let api = session.api();
    println!(
        "media check · track {track_id} · account {:?}",
        session.plan
    );
    let ladder = qobuz::stream_format_ladder(7);
    println!(
        "the walk: {}",
        ladder
            .iter()
            .map(|f| format!("{f} ({})", crate::cache::cached_quality_label(*f)))
            .collect::<Vec<_>>()
            .join(" → ")
    );
    for fmt in ladder {
        match api.track_file_url(&track_id, fmt, "stream") {
            Ok(f) => {
                let host = url_host(&f.url);
                println!(
                    "  asked {} · served {} · {} · url host {}",
                    fmt,
                    f.format_id.clone().unwrap_or_else(|| "?".into()),
                    f.quality_label(),
                    if host.is_empty() {
                        "—".to_string()
                    } else {
                        host
                    }
                );
                match f.restriction_note(fmt) {
                    Some(note) => println!("      restriction: {note}"),
                    None => println!("      no restriction: Qobuz served exactly this quality"),
                }
            }
            Err(e) => println!("  asked {fmt} · refused: {e}"),
        }
    }
    println!(
        "what this means: a track that is refused at every step above cannot be streamed by \
         this account; one that answers with a lower format still plays, at that quality."
    );
}

/// The host of a signed stream URL, without the token-carrying query. Read here
/// rather than with a URL crate: the app already has no dependency for it, and
/// this only ever needs the part between `://` and the first `/`.
fn url_host(url: &str) -> String {
    url.split_once("://")
        .map(|(_, rest)| rest.split('/').next().unwrap_or("").to_string())
        .unwrap_or_default()
}
