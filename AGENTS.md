# AGENTS.md

Resonance: a rebuilt Qobuz client. Desktop is Rust + eframe/egui (`src/`); phone/car is Kotlin (`android/`).

## Layout gotchas

- **The repo root is a Cargo workspace**: the root package `resonance` (the desktop app), `taste/` (`resonance-taste`, the pure engine; depends only on `serde`) `taste-ffi/` (`resonance_taste_ffi`, the UniFFI bindings the phone loads) and `search/` (`resonance-search`). The generated Kotlin is checked in at `android/taste/src/main/java/com/resonance/music/taste/ffi/`, in the `:taste` Android library module; regenerate it only with `taste-ffi/bindgen.sh` (never hand-edit; `--check` must stay byte-identical).
- Do not search or copy recursively without exclusions: `target*/` and `dist/` are multi-GB.

## Build and test

Run from the repo root:

- `cargo build --release` — desktop binary at `target/release/resonance`.
- `cargo test --workspace` — 169 tests, ~1 s; no network, account, or sound card needed. Upstreams are stubbed in `src/stub.rs`, following the red-green TDD rule under Conventions.
- `cargo test -p resonance-taste` — the shared engine alone (37 unit tests and the golden fixture); it has no eframe, network or IO.
- `cargo test <substring>` — a single test or module.
- `./build-all.sh check` — release build plus the version/feature parity gate (it may rewrite phone version files) and `taste-ffi/bindgen.sh --check` (stale Kotlin bindings fail it). `./build-all.sh linux|portable|windows|android` builds copies; `./build-windows.sh` downloads Zig on first use.
- `dist/` and `resonance.tar.xz` are build products; the parity gate reads source, not these binaries. Refresh them with `./build-all.sh portable|windows` (they can lag the version in `Cargo.toml`).
- Linker quirks: the Linux build uses the system `cc` (`.cargo/config.toml` no longer hard-codes an external absolute path, and the old Linux `toolchain/` shim is gone). The Windows build (`./build-windows.sh`, target `x86_64-pc-windows-gnu`) prefers the system MinGW-w64 (`x86_64-w64-mingw32-gcc`) and falls back to the `toolchain-win/cc` Zig wrappers when there is no MinGW-w64; `build-windows.sh` exports the target's linker and CC/AR/CXX itself, and puts `toolchain-win/bin` on PATH only on the Zig route.

## Release / version bumps (multi-file)

`Cargo.toml` is the only source of the version. A bump also requires:

- `./build-all.sh` (or `check`) to write it into `android/.../Version.kt`, `android/app/build.gradle.kts`, and `PHONE_VERSION_CODE` in `src/version.rs`.
- A new `## x.y.z` heading in `CHANGELOG.md` and the matching `RELEASES_IN_THE_HISTORY` in `src/version.rs` (a unit test holds them together).
- The version rows in `mechanics.json` (`current version`, `phone build version`, `version every copy states`, `phone versionCode for x.y.z`); otherwise Craft Anything's external `rebuild-check` (no longer run from this repo) mechanics stage fails.
- Finish with `cargo test` and `./build-all.sh check`.

## Feature parity is enforced, not optional

- `features.json` is machine-read; `FEATURES.md` is its human twin. Add a row when adding a feature; never delete or shorten one (retire it with a dated note). Raise `REQUIRED_FEATURES` in `src/features.rs`.
- `resonance --feature-check` and a unit test look for each row's exact markers in both copies. A copy that loses a feature, or is a version behind, fails the build. If a marked symbol is renamed, update its row; `features.json` and `CHANGELOG.md` are `include_str!`-compiled in, so rebuild before trusting `--feature-check` or `--version`.

## `mechanics.json` and `MECHANICS.md`

- Every value claimed from the original APK needs a `source` locator (DEX class/method/offset or native `.so` address) and is checked against the code by Craft Anything's external `rebuild-check` (no longer run from this repo) mechanics stage.
- Mark rebuild-chosen numbers `estimated`. Do not add a constant without a row, and keep the long rationale in `MECHANICS.md`.

## Headless checks (no window)

From the repo root, `target/release/resonance`:

- General: `--version`, `--version-history`, `--feature-check`, `--version-check`, `--must-keep`, `--settings`, `--rating-settings`, `--cpu-info`.
- Screenshot: `--screenshot <file.png> --view <discover|search|for-you|quick-pick|queue|library|playlists|account|settings|about>` draws ~120 frames then exits.
- Account-backed (uses the saved library): `--suggest-check [n]`, `--upstream-check`, `--search-check [q]`, `--media-check <track_id>`, `--stream <track_id> [5|6|7|27]`, `--qobuz-search <q>`, `--whoami`, `--audio-check`, `--login`, `--logout`.
- The app has no catalogue of its own: without a signed-in account it shows only the sign-in gate.
- Local state: `~/.config/resonance/qobuz.json` (session), `~/.cache/resonance/` (library, artwork, cached songs), `~/.local/share/resonance/` (play history). A session and library are already present on this machine.

## Android

- `cd android && ./build.sh assembleDebug` (or `testDebugUnitTest`). Needs JDK 17 and an Android SDK. The Gradle wrapper is checked in (`gradlew`, `gradle/wrapper/*`); `build.sh` prefers a system Gradle under `~/.gradle/wrapper/dists` and falls back to `./gradlew`. `emulator-5554` was used for on-device checks.
- The phone's engine is Rust: `build.sh` needs `cargo-ndk` and the NDK (`ANDROID_NDK_HOME`, default `/opt/android-sdk/ndk/30.0.16248370`). It builds `libresonance_taste_ffi.so` for `arm64-v8a`, `armeabi-v7a` and `x86_64` into `taste/src/main/jniLibs` (generated, ignored; the `:taste` module refuses to package without them), and a host build into `target/debug` for the JVM tests. `cargo install cargo-ndk` once per machine; the three `rustup target add …-linux-android` targets too.
- `android/taste` is the engine as an AAR library (`com.resonance:resonance-taste-android`, version read from the root `Cargo.toml`): the generated bindings, a Qobuz-keyed helper (`com.resonance.music.taste.qobuz`) and bundled R8 rules. `:app` depends on it as `project(":taste")`. `./build.sh :taste:testDebugUnitTest` runs its tests; `./build.sh :taste:publishToMavenLocal` publishes it. Integration docs for other apps: `android/taste/README.md`. Publishing to GitHub Packages is an external mutation; only on explicit request.

## Conventions

- Use red-green test driven development.
- When writing tests, stub upstream services out of our control; the test is about our program, not about services out of our control.
- Source docs and comments are deliberately long and provenance-heavy; preserve them, and cite evidence ids when extending `MECHANICS.md` or `FEATURES.md`.
- Tests never hit live Qobuz; use or extend `StubUpstream`.
- `checks/…`, `pinned/…`, `capture/…` and `investigation.cany/…` citations in `MECHANICS.md`/`mechanics.json` refer to Craft Anything evidence that is not in this tree (see git history at `44a6c04` and the external workspace).
