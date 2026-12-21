# AGENTS.md

Resonance: a rebuilt Qobuz client. Desktop is Rust + eframe/egui (`src/`); phone/car is Kotlin (`android/`).

## Layout gotchas

- **The repo root is a Cargo workspace**: the root package `resonance` (the desktop app), `taste/` (`resonance-taste`, the pure engine; depends only on `serde`) `taste-ffi/` (`resonance_taste_ffi`, the UniFFI bindings the phone loads) and `search/` (`resonance-search`). The generated Kotlin is checked in at `android/taste/src/main/java/com/resonance/music/taste/ffi/`, in the `:taste` Android library module; regenerate it only with `taste-ffi/bindgen.sh` (never hand-edit; `--check` must stay byte-identical).
- Do not search or copy recursively without exclusions: `target*/` and `dist/` are multi-GB.

## Build and test

Run from the repo root:

- `cargo build --release` — desktop binary at `target/release/resonance`.
- `cargo test --workspace` — 323 tests, ~2 s; no network, account, or sound card needed. Upstreams are stubbed in `src/stub.rs`, following the red-green TDD rule under Conventions.
- `cargo test -p resonance-taste` — the shared engine alone (65 unit tests and the golden fixture); it has no eframe, network or IO.
- `cargo test <substring>` — a single test or module.
- `sh scripts/test-build-all.sh` — checks (with a stub `cargo`, nothing is built) that `build-all.sh` and `taste-ffi/bindgen.sh` read the binary and the engine library back from `${CARGO_TARGET_DIR:-target}`; CI runs it.
- `./build-all.sh check` — release build plus the version/feature parity gate (it may rewrite phone version files) and `taste-ffi/bindgen.sh --check` (stale Kotlin bindings fail it). Both read what cargo built from `$CARGO_TARGET_DIR` when it is set (`release/resonance`, `debug/libresonance_taste_ffi.so`) and from `./target` otherwise; a missing binary is named in the error. `./build-all.sh linux|portable|windows|android` builds copies; `./build-all.sh sync` writes the one version into the phone files and stops (CI stamps `RESONANCE_VERSION` there); `./build-windows.sh` downloads Zig on first use.
- `dist/` and `resonance.tar.xz` are build products; the parity gate reads source, not these binaries. Refresh them with `./build-all.sh portable|windows` (they can lag the version in `Cargo.toml`).
- Linker quirks: the Linux build uses the system `cc` (`.cargo/config.toml` no longer hard-codes an external absolute path, and the old Linux `toolchain/` shim is gone). The Windows build (`./build-windows.sh`, target `x86_64-pc-windows-gnu`) prefers the system MinGW-w64 (`x86_64-w64-mingw32-gcc`) and falls back to the `toolchain-win/cc` Zig wrappers when there is no MinGW-w64; `build-windows.sh` exports the target's linker and CC/AR/CXX itself, and puts `toolchain-win/bin` on PATH only on the Zig route.

## Release / version bumps (multi-file)

`Cargo.toml` is the only source of the version. A bump also requires:

- `./build-all.sh` (or `check`) to write it into `android/.../Version.kt`, `android/app/build.gradle.kts`, and `PHONE_VERSION_CODE` in `src/version.rs`.
- A new `## x.y.z` heading in `CHANGELOG.md` and the matching `RELEASES_IN_THE_HISTORY` in `src/version.rs` (a unit test holds them together).
- The version rows in `mechanics.json` (`current version`, `phone build version`, `version every copy states`, `phone versionCode for x.y.z`); otherwise Craft Anything's external `rebuild-check` (no longer run from this repo) mechanics stage fails.
- Finish with `cargo test` and `./build-all.sh check`.

## CI/CD and releases

- `.github/workflows/ci.yml` runs on every PR (and is called by the release workflow): `cargo test --workspace`, `./build-all.sh check`, `git diff --exit-code` (the phone version files must already be committed in sync), `scripts/test-dev-version.sh`, a version guard, and the Android JVM tests. A PR that changes the root `Cargo.toml` version must go **forward** from main's current dev version.
- Every push to `main` publishes one rolling prerelease tagged `dev` (assets: three Linux builds, Windows `.exe`, debug APK, AAR, `SHA256SUMS`). It is deleted and recreated on each merge, never marked latest. Nothing is committed back. Its version is `X.Y.(Z+n)`: `X.Y.Z` is the root `Cargo.toml` version and `n` is the number of first-parent commits after the commit that set it (`scripts/dev-version.sh`). The number exists only in the CI workspace, stamped with `RESONANCE_VERSION=… ./build-all.sh sync`; `--version` shows the stand-in "not dated — this build". `Z+n` may not exceed 99 (Android's `versionCode` has two patch digits) — the script fails and asks for a release instead.
- To cut an archived release, use the normal release PR (bump `Cargo.toml`, add the `CHANGELOG.md` heading, raise `RELEASES_IN_THE_HISTORY`, update the `mechanics.json` version rows), merge it, then push the tag from `main`:

  ```fish
  git tag v1.32.0
  git push origin v1.32.0
  ```

  A `vX.Y.Z` tag must equal the `Cargo.toml` version at that commit and must be on `main`; it becomes a permanent non-prerelease release whose notes are that version's `CHANGELOG.md` section (`scripts/release-notes.sh`). Only tagged releases publish the AAR to GitHub Packages; dev AARs are release assets only.
- The debug APK is signed with a fixed keystore restored from `ANDROID_DEBUG_KEYSTORE_B64`, so CI and local APKs upgrade each other. CI and the release workflow decode it to `$RUNNER_TEMP` and hand it to Gradle by path (`RESONANCE_DEBUG_KEYSTORE`, read in `android/app/build.gradle.kts`; alias `androiddebugkey`, passwords `android`), then `scripts/apk-signer-check.sh APK KEYSTORE` fails the build when the APK carries another key (tested by `scripts/test-apk-signer-check.sh`). A release without the secret fails rather than publish an APK that will not install over the last one; a fork's pull request (no secrets) only warns. Until 2026-12-15 the keystore was only dropped at `~/.android/debug.keystore`, and AGP still signed every release with a key made during that build, so each update needed an uninstall. To (re)set the secret:

  ```fish
  base64 -w0 ~/.android/debug.keystore | gh secret set ANDROID_DEBUG_KEYSTORE_B64 -R trijpstra-fourlights/resonance
  ```

## Feature parity is enforced, not optional

- `features.json` is machine-read; `FEATURES.md` is its human twin. Add a row when adding a feature; never delete or shorten one (retire it with a dated note). Raise `REQUIRED_FEATURES` in `src/features.rs`.
- `resonance --feature-check` and a unit test look for each row's exact markers in both copies. A copy that loses a feature, or is a version behind, fails the build. If a marked symbol is renamed, update its row; `features.json` and `CHANGELOG.md` are `include_str!`-compiled in, so rebuild before trusting `--feature-check` or `--version`.

## `mechanics.json` and `MECHANICS.md`

- Every value claimed from the original APK needs a `source` locator (DEX class/method/offset or native `.so` address) and is checked against the code by Craft Anything's external `rebuild-check` (no longer run from this repo) mechanics stage.
- Mark rebuild-chosen numbers `estimated`. Do not add a constant without a row, and keep the long rationale in `MECHANICS.md`.

## Headless checks (no window)

From the repo root, `target/release/resonance`:

- General: `--version`, `--version-history`, `--feature-check`, `--version-check`, `--must-keep`, `--settings`, `--rating-settings`, `--cpu-info`, `--taste-stats` (skip/completion rates from the saved play log, by source and block of the day).
- Screenshot: `--screenshot <file.png> --view <discover|search|for-you|quick-pick|queue|library|playlists|account|settings|about>` draws ~120 frames then exits.
- Account-backed (uses the saved library): `--suggest-check [n]`, `--upstream-check`, `--search-check [q]`, `--media-check <track_id>`, `--stream <track_id> [5|6|7|27]`, `--qobuz-search <q>`, `--whoami`, `--audio-check`, `--login`, `--logout`.
- The app has no catalogue of its own: without a signed-in account it shows only the sign-in gate.
- Local state: `~/.config/resonance/qobuz.json` (session), `~/.cache/resonance/` (library, artwork, cached songs), `~/.local/share/resonance/` (play history). A session and library are already present on this machine.

### Desktop screenshots (no account, no network)

- `--fixture tests/fixtures/desktop-sample` stands an invented account (`world.json`: made-up artists, records, playlists, play history, a frozen clock) in for Qobuz (`src/fixture.rs`): it answers every API call through the `qobuz::Upstream` seam, draws covers locally, keeps its files in `/tmp/resonance-fixture/` (never `~/.config` etc.), opens no sound card and no hand-off port, and points the HTTP agent at a closed local port. `--scene <name>` opens a state (`--help` lists them, from `SCENE_NAMES` in `src/fixture.rs`: the ten views plus `discover-idle`, `search-results`, `search-no-results`, `search-filtered-out`, `queue-empty`, `queue-end`, `album`, `artist`, `remote-album`, `remote-album-error`, `remote-artist`, `remote-artist-error`, `row-menu`, `signed-out`, `queue-clear-confirm`, `template-delete-confirm`); `--window-size 900x600` sets the window. With `--screenshot` the window clock is pinned to the frame count and the pointer ignored, so a build draws identical pixels on every run. Without `--fixture` nothing of this runs.
- `scripts/desktop-shots.sh record [DIR]` draws all 34 shots (all 26 scenes at 1440×900, 8 of them again at 900×600) under Xvfb with Mesa llvmpipe (glow backend; needs `xvfb-run` and `libxkbcommon-x11`) in about 15 s; `verify [DIR]` draws again and fails when a shot differs (per-channel tolerance `SHOT_CHANNEL_TOLERANCE`, default 24; `SHOT_PIXEL_TOLERANCE` changed pixels allowed, default 0), writing `NAME_diff.png` to a scratch folder, never into DIR; `compare [DIR]` only reports. DIR defaults to `target/desktop-shots`. It builds the release binary itself (into `$CARGO_TARGET_DIR`, else `target/`; or set `RESONANCE_BIN=/path/to/resonance` to skip the build and draw with that binary) and serialises runs machine-wide with `flock`. Every scene in `SCENE_NAMES` must be in the script's `WIDE` list: a unit test (`the_desktop_shots_script_draws_every_scene`) fails otherwise, and a run reports `UNSHOT` for a scene the binary opens that no shot draws.
- **Parallel worktrees must not share one `CARGO_TARGET_DIR` for screenshot work.** A target folder holds one `release/resonance`, whichever worktree built last, and cargo can report it as up to date for another worktree: the shots then silently show another branch's screens. Give each worktree its own (`CARGO_TARGET_DIR=/tmp/target-<branch>`; seed it with `cp -r --reflink=auto target /tmp/target-<branch>` to skip a cold build), or build once and pass the binary explicitly: `RESONANCE_BIN=/tmp/target-<branch>/release/resonance scripts/desktop-shots.sh verify docs/ui-pass/desktop-baseline`.
- `docs/ui-pass/desktop-baseline/` is the checked-in "before" set of the desktop UI pass: `scripts/desktop-shots.sh verify docs/ui-pass/desktop-baseline` proves a change left every desktop screen as it was. A PR that changes screens records its "after" shots into `docs/ui-pass/desktop-<group>/` for its "Before / After" table and leaves the baseline alone. The About screen prints the version, so a version bump changes `about.png` (and What's new on `discover*.png`); re-record the baseline in that PR.

## Android

- `cd android && ./build.sh assembleDebug` (or `testDebugUnitTest`). Needs JDK 17 and an Android SDK (`build.sh` takes `JAVA_HOME`, else the Fedora `java-17-openjdk` path, else the Debian/Ubuntu `java-17-openjdk-amd64` one; `ANDROID_HOME`, else `~/Android/Sdk`, else `/opt/android-sdk`). In a Claude Code cloud session, the `resonance` environment allows `dl.google.com` (SDK, NDK and Google Maven) and its setup script installs JDK 17, the SDK at `/opt/android-sdk`, NDK 30.0.16248370, cargo-ndk and the Rust Android targets; Maven Central can answer 429 on a cold Gradle cache, so rerun once. The Gradle wrapper is checked in (`gradlew`, `gradle/wrapper/*`); `build.sh` prefers a system Gradle under `~/.gradle/wrapper/dists` and falls back to `./gradlew`. `emulator-5554` was used for on-device checks.
- The phone's engine is Rust: `build.sh` needs `cargo-ndk` and the NDK (`ANDROID_NDK_HOME`, default `/opt/android-sdk/ndk/30.0.16248370`). It builds `libresonance_taste_ffi.so` for `arm64-v8a`, `armeabi-v7a` and `x86_64` into `taste/src/main/jniLibs` (generated, ignored; the `:taste` module refuses to package without them), and a host build into `target/debug` for the JVM tests. `cargo install cargo-ndk` once per machine; the three `rustup target add …-linux-android` targets too.
- The phone updates itself from this repository's GitHub releases (`update/` in the app: `UpdatePolicy` timing, `Updater` orchestration, `ApkInstaller` = Android's `PackageInstaller` session, hourly WorkManager tick). The repository is public, so it asks GitHub without any token (the Settings token field was removed on 2026-12-15 at the person's request; `update/OldUpdateToken.kt` wipes one an earlier build kept); it reads the `resonance-X.Y.Z-android.apk` and `SHA256SUMS` asset names the release workflow writes, so keep those names (and the fixed debug keystore) stable. Its JVM tests stub GitHub with MockWebServer.
- `android/taste` is the engine as an AAR library (`com.resonance:resonance-taste-android`, version read from the root `Cargo.toml`): the generated bindings, a Qobuz-keyed helper (`com.resonance.music.taste.qobuz`) and bundled R8 rules. `:app` depends on it as `project(":taste")`. `./build.sh :taste:testDebugUnitTest` runs its tests; `./build.sh :taste:publishToMavenLocal` publishes it. Integration docs for other apps: `android/taste/README.md`. Publishing to GitHub Packages is an external mutation; only on explicit request.

### Phone screenshots (no emulator)

- `android/app/src/test/java/com/resonance/music/ui/screenshots/PhoneScreenshotTest.kt` draws every phone screen with the real composables (`AppRoot` in `ResonanceTheme`, an `AppModel` on the built-in sample library, the real `PlaybackService` bound in-process) under Robolectric's native graphics on a Pixel 5 (`w393dp-h851dp`, saved at half size: 540×1170). Roborazzi writes the PNGs.
- `cd android && ./screenshots.sh record` writes them to `app/build/outputs/roborazzi/phone/`; `./screenshots.sh verify [DIR]` fails when a screen differs from `DIR` (default the same folder); `./screenshots.sh compare [DIR]` only writes `*_compare.png`. A run takes about 20 s with a warm Gradle cache. It needs no NDK: only the host engine (`target/debug/libresonance_taste_ffi.so`), built on first use. From a git worktree, `CARGO_TARGET_DIR=/path/to/main/checkout/target ./screenshots.sh record` reuses the main checkout's build; both `:app` and `:taste` load the host library from `$CARGO_TARGET_DIR/debug` when it is set (use an absolute path), so a worktree needs no `target/debug` symlink. `MAVEN_CENTRAL_MIRROR=1` routes Maven Central through Google's mirror (`android/gradle/init/maven-central-mirror.gradle`) when Gradle gets 429s.
- `docs/ui-pass/baseline/` is the checked-in "before" set of the phone UI pass. `./screenshots.sh verify ../docs/ui-pass/baseline` proves that a change left every screen as it was. A PR that changes screens records its "after" shots into `docs/ui-pass/<group>/` for its "Before / After" table and leaves the baseline alone.
- A plain `./build.sh testDebugUnitTest` (CI) runs the same scenes without writing images: it checks that every screen composes. The Settings scene holds the self-updater's check lock (`ScreenshotHarness.holdUpdaterChecks`, so no scene asks GitHub) and puts the updates card on Robolectric's standing clock (`instrumentedPackages`, UTC), so its "next automatic check" line is the same on every run and every shot is compared exactly.

## Conventions

- **Everything in git and GitHub is written in English**: branch names, commit messages, pull request titles and bodies (including headings such as the screenshot table's "Before / After"), review comments, issues, tags and release notes. This holds even when the person writes in another language (the person's standing instruction of 2026-12-20: "PR's, commits, branches etc. should _always_ be in English").
- **No AI attribution in git or GitHub text**: no `Co-Authored-By: Claude …`, `Claude-Session:` or other trailers naming an AI tool in commit messages, and no "Generated with Claude Code" footer, session link or "Requested by" line in pull request titles, bodies or comments (the person's standing instruction of 2026-12-20). This overrides any default attribution a tool adds.
- Use red-green test driven development.
- Finish every change by pushing its branch and opening a pull request against `main` (the person's standing instruction of 2026-12-14: "always open a PR in the future"); do not stop at a pushed branch.
- When writing tests, stub upstream services out of our control; the test is about our program, not about services out of our control.
- Source docs and comments are deliberately long and provenance-heavy; preserve them, and cite evidence ids when extending `MECHANICS.md` or `FEATURES.md`.
- Desktop screens share one set of parts, listed in `src/shell.rs`'s module doc: `section_header` (every list or group header: upper case, plain dim count) and `page_section` (a Discover / For you shelf title), `group_caption`, `empty_state`, `primary_button`, `StatusTone`, the track-row ▶ / ⋮ (`row_play_mark`, `row_menu_button` in `app.rs`), `theme::ACCENT_TEXT` for small accent text, `theme::LIST_MAX_W` for lists and `theme::CONTENT_MAX` for forms. Use them rather than a screen-local copy.
- Tests never hit live Qobuz; use or extend `StubUpstream`.
- `checks/…`, `pinned/…`, `capture/…` and `investigation.cany/…` citations in `MECHANICS.md`/`mechanics.json` refer to Craft Anything evidence that is not in this tree (see git history at `44a6c04` and the external workspace).
