# AGENTS.md

Resonance: a rebuilt Qobuz client. Desktop is Rust + eframe/egui (`app-real/src`); phone/car is Kotlin (`app-real/android`). The repo also carries the Craft Anything investigation state that produced it.

## Layout gotchas

- **Work in `app-real/`.** Everything runnable (Cargo project, build scripts, `features.json`, `mechanics.json`, `android/`) lives there.
- **`app` at the repo root is an absolute symlink** to the live Craft Anything workspace, `/home/thomas/Documents/Craft Anything/com-qobuz-music-10-1-3-0-26102008-minapi/app-real`. It matches `app-real/` today but is a separate copy: edits through `app/` change the external workspace, not this repo.
- `craft.json`, `feed.json`, `usage.json`, `investigation.cany/`, `checks/`, `pinned/` are generated tool state and evidence, not source. Do not hand-edit them.
- Do not search or copy recursively without exclusions: `app-real/target*` and `dist/` are multi-GB, `pinned/2` is 4 GB, `checks/` is 83 MB.

## Build and test

Run from `app-real/`:

- `cargo build --release` — desktop binary at `target/release/resonance`.
- `cargo test` — 163 tests, ~1 s; no network, account, or sound card needed. Upstreams are stubbed in `src/stub.rs`, following the red-green TDD rule in `app-real/AGENTS.md`.
- `cargo test <substring>` — a single test or module.
- `./build-all.sh check` — release build plus the version/feature parity gate (it may rewrite phone version files). `./build-all.sh linux|portable|windows|android` builds copies; `./build-windows.sh` downloads Zig on first use.
- `dist/` and `resonance.tar.xz` are build products; the parity gate reads source, not these binaries. Refresh them with `./build-all.sh portable|windows` (they can lag the version in `Cargo.toml`).
- Linker quirk: `.cargo/config.toml` hard-codes the external absolute path `.../app-real/toolchain/cc` because this build environment has no C compiler. Do not remove it; if the external path moves, point it at the local `app-real/toolchain/cc`.

## Release / version bumps (multi-file)

`Cargo.toml` is the only source of the version. A bump also requires:

- `./build-all.sh` (or `check`) to write it into `android/.../Version.kt`, `android/app/build.gradle.kts`, and `PHONE_VERSION_CODE` in `src/version.rs`.
- A new `## x.y.z` heading in `CHANGELOG.md` and the matching `RELEASES_IN_THE_HISTORY` in `src/version.rs` (a unit test holds them together).
- The version rows in `mechanics.json` (`current version`, `phone build version`, `version every copy states`, `phone versionCode for x.y.z`); otherwise the external `rebuild-check` mechanics stage fails.
- Finish with `cargo test` and `./build-all.sh check`.

## Feature parity is enforced, not optional

- `features.json` is machine-read; `FEATURES.md` is its human twin. Add a row when adding a feature; never delete or shorten one (retire it with a dated note). Raise `REQUIRED_FEATURES` in `src/features.rs`.
- `resonance --feature-check` and a unit test look for each row's exact markers in both copies. A copy that loses a feature, or is a version behind, fails the build. If a marked symbol is renamed, update its row; `features.json` and `CHANGELOG.md` are `include_str!`-compiled in, so rebuild before trusting `--feature-check` or `--version`.

## `mechanics.json` and `MECHANICS.md`

- Every value claimed from the original APK needs a `source` locator (DEX class/method/offset or native `.so` address) and is checked against the code by the external `rebuild-check` mechanics stage.
- Mark rebuild-chosen numbers `estimated`. Do not add a constant without a row, and keep the long rationale in `MECHANICS.md`.

## Headless checks (no window)

From `app-real/`, `target/release/resonance`:

- General: `--version`, `--version-history`, `--feature-check`, `--version-check`, `--must-keep`, `--settings`, `--rating-settings`, `--cpu-info`.
- Screenshot: `--screenshot <file.png> --view <discover|search|for-you|quick-pick|queue|library|playlists|account|settings|about>` draws ~120 frames then exits.
- Account-backed (uses the saved library): `--suggest-check [n]`, `--upstream-check`, `--search-check [q]`, `--media-check <track_id>`, `--stream <track_id> [5|6|7|27]`, `--qobuz-search <q>`, `--whoami`, `--audio-check`, `--login`, `--logout`.
- The app has no catalogue of its own: without a signed-in account it shows only the sign-in gate.
- Local state: `~/.config/resonance/qobuz.json` (session), `~/.cache/resonance/` (library, artwork, cached songs), `~/.local/share/resonance/` (play history). A session and library are already present on this machine.

## Android

- `cd android && ./build.sh assembleDebug` (or `testDebugUnitTest`). Needs JDK 17 and an Android SDK; it finds a system Gradle under `~/.gradle/wrapper/dists` because no wrapper is checked in. `emulator-5554` was used for on-device checks.

## Conventions

- Source docs and comments are deliberately long and provenance-heavy; preserve them, and cite evidence ids when extending `MECHANICS.md` or `FEATURES.md`.
- Tests never hit live Qobuz; use or extend `StubUpstream`.
- Craft CLI wrappers (`checks/deep*/ca.sh`, `checks/deep32/craft`) point at the external live workspace, not this copy.
