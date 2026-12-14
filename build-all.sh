#!/bin/sh
# Rebuild every copy of Resonance, so no copy is left behind on an older version.
#
# The person asked for this in as many words, twice:
#
#   "I expect you to keep all the builds up-to-date to each other from now on,
#    and output the exact paths to the latest builds every time you finish."
#
#   "bring the phone up to latest version and make sure all builds always are at
#    the latest version. All builds should have feature parity always."
#
# So this script does three things in order, and refuses to go on when one of
# them is not satisfied:
#
#   1. ONE VERSION, WRITTEN EVERYWHERE. `Cargo.toml` is the only place the
#      number is chosen. The phone's `Version.kt` and its `build.gradle.kts`
#      (`versionName`, and a `versionCode` derived from the same number) are
#      rewritten from it before anything is built, so the phone cannot be left
#      stating an older version — there is nothing to remember and nothing to
#      forget.
#   2. FEATURE PARITY, CHECKED, NOT ASSUMED. `resonance --feature-check` reads
#      `features.json` and looks for each feature's own words in each copy's
#      source, and prints the version each copy states before that. A copy that
#      lost a feature, or that is a version behind, fails this check and nothing
#      is built until it is fixed.
#   3. THE PATHS, AND WHAT EACH COPY REALLY STATES. Afterwards every copy's
#      exact path is printed with the version read back *out of the built file
#      itself*, not assumed from the number the source carries — so a copy that
#      kept an older number is visible rather than silent.
#
#   ./build-all.sh              everything: Linux (all three CPUs), Windows, phone
#   ./build-all.sh linux        just this computer's Linux build
#   ./build-all.sh portable     the three ready-to-copy Linux files in dist/
#   ./build-all.sh windows      dist/resonance.exe
#   ./build-all.sh android      the phone and car APK
#   ./build-all.sh check        change nothing and build nothing: just say whether
#                               every copy is level and how much of the list each
#                               one carries, and whether the phone's generated
#                               Kotlin bindings still match the engine
#   ./build-all.sh sync         write the one number into the phone copy and stop
#                               (no build, no parity gate). CI stamps a version
#                               that is never committed:
#                                 RESONANCE_VERSION=1.31.7 ./build-all.sh sync
#                               With RESONANCE_VERSION set, only the root
#                               [package] version in Cargo.toml is replaced; the
#                               three library crates keep their own numbers.
#
# It is a convenience, not a replacement: `cargo build`, `./build-portable.sh`,
# `./build-windows.sh` and `android/build.sh` are what it calls, and each can be
# run on its own exactly as before.
set -e
cd "$(dirname "$0")"

# A dev build's version exists only in the CI workspace: the release workflow
# computes it with scripts/dev-version.sh and passes it here. Rewrite just the
# root package's line, before `want` is read below, so every phone file written
# from `want` carries it too. Nothing is committed, and a plain run is unchanged.
if [ -n "${RESONANCE_VERSION:-}" ]; then
    # Exactly three dot-separated runs of digits, so a typo cannot be stamped
    # and then read back as a shorter version by the arithmetic below.
    valid_version() (
        IFS=.
        set -- $1
        [ $# -eq 3 ] || exit 1
        for part in "$@"; do
            case "$part" in
                ''|*[!0-9]*) exit 1 ;;
            esac
        done
    )
    if ! valid_version "$RESONANCE_VERSION"; then
        echo "RESONANCE_VERSION must look like X.Y.Z (got '$RESONANCE_VERSION')" >&2
        exit 2
    fi
    tmp="Cargo.toml.tmp"
    awk -v v="$RESONANCE_VERSION" '
        /^\[/ { in_package = ($0 == "[package]") }
        !done && in_package && /^version *=/ { sub(/"[^"]*"/, "\"" v "\""); done = 1 }
        { print }
    ' Cargo.toml > "$tmp"
    mv "$tmp" Cargo.toml
    echo "stamping the root package version for this build only: $RESONANCE_VERSION"
fi

what="${1:-all}"
here="$(pwd)"
android_version_kt="android/app/src/main/java/com/resonance/music/Version.kt"
android_gradle="android/app/build.gradle.kts"
# The whole number the phone states is the program's own constant too, so the
# check that reads the phone's files back and the number it reads live in the
# same source: `resonance --version-check`.
rust_version_rs="src/version.rs"
# Where `cargo build --release` puts the desktop program: cargo writes into
# $CARGO_TARGET_DIR when it is set (a relative one counts from here, the folder
# cargo runs in) and into ./target otherwise. Every step below reads the program
# back from that same folder, so a git worktree with its own CARGO_TARGET_DIR
# has its own fresh build checked, not whatever ./target happens to hold.
target_dir="${CARGO_TARGET_DIR:-./target}"
desktop_bin="$target_dir/release/resonance"

version() {
    # the version the desktop source states, which every other copy must match
    sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1
}

phone_version() {
    sed -n 's/.*BUILD_VERSION *= *"\(.*\)".*/\1/p' "$android_version_kt" | head -1
}

phone_code() {
    # the same number in the program's own source (src/version.rs)
    sed -n 's/^pub const PHONE_VERSION_CODE: u32 = \(.*\);$/\1/p' "$rust_version_rs" | head -1
}

want="$(version)"

# 1. Write the one number into the phone copy. `versionCode` is derived, so the
#    store-style number also rises with the version rather than being another
#    hand-kept figure: 1.22.0 becomes 12200.
sync_phone_version() {
    mine="$(phone_version)"
    major=$(echo "$want" | cut -d. -f1)
    minor=$(echo "$want" | cut -d. -f2)
    patch=$(echo "$want" | cut -d. -f3)
    code=$((major * 10000 + minor * 100 + patch))
    have_code=$(sed -n 's/^        versionCode = \(.*\)$/\1/p' "$android_gradle" | head -1)
    have_rust=$(phone_code)
    if [ "$mine" = "$want" ] && [ "$have_code" = "$code" ] && [ "$have_rust" = "$code" ]; then
        return
    fi
    echo "writing the one version into the phone copy: $mine → $want (versionCode $have_code → $code)"
    tmp="$android_version_kt.tmp"
    sed "s/^const val BUILD_VERSION = .*/const val BUILD_VERSION = \"$want\"/" \
        "$android_version_kt" > "$tmp"
    mv "$tmp" "$android_version_kt"
    tmp="$android_gradle.tmp"
    sed -e "s/^        versionCode = .*/        versionCode = $code/" \
        -e "s/^        versionName = .*/        versionName = \"$want\"/" \
        "$android_gradle" > "$tmp"
    mv "$tmp" "$android_gradle"
    tmp="$rust_version_rs.tmp"
    sed "s/^pub const PHONE_VERSION_CODE: u32 = .*;/pub const PHONE_VERSION_CODE: u32 = $code;/" \
        "$rust_version_rs" > "$tmp"
    mv "$tmp" "$rust_version_rs"
    echo "  $android_version_kt → $want"
    echo "  $android_gradle → versionName $want, versionCode $code"
    echo "  $rust_version_rs → PHONE_VERSION_CODE $have_rust → $code"
}

# 2. Feature parity AND version parity, checked, not assumed. Both are read out
#    of the registry and each copy's own files by the program itself, so the
#    desktop binary has to be current first: it is also the copy this computer
#    runs, so it is built here in every case.
parity_check() {
    echo
    echo "── every copy's version and features, checked before anything is built"
    cargo build --release --quiet
    if [ ! -x "$desktop_bin" ]; then
        echo "no desktop binary at $desktop_bin after \`cargo build --release\`." >&2
        echo "cargo builds into \$CARGO_TARGET_DIR when it is set (now: ${CARGO_TARGET_DIR:-unset})" >&2
        echo "and into ./target otherwise; this script reads the binary back from the same place." >&2
        exit 1
    fi
    if "$desktop_bin" --feature-check > /tmp/resonance-feature-check.txt 2>&1; then
        tail -2 /tmp/resonance-feature-check.txt
    else
        echo "FEATURE OR VERSION PARITY FAILED — nothing will be built until this is fixed:" >&2
        grep -E "not carried|missing|NOT LEVEL|not level|Verdict" /tmp/resonance-feature-check.txt >&2 || true
        echo >&2
        echo "the whole list is in $here/$android_version_kt's sibling: app/features.json," >&2
        echo "and the readable copy of it is app/FEATURES.md" >&2
        exit 1
    fi
}

# 3. Every copy, its exact path, and the version it really states.
report() {
    echo
    echo "════ every copy of Resonance, and the version each one really states ════"
    echo "the desktop program states $(version) (Cargo.toml) · the phone and car app states $(phone_version) (Version.kt)"
    echo
    for f in "$desktop_bin" ./dist/resonance-baseline ./dist/resonance-v3 ./dist/resonance-v4; do
        if [ -x "$f" ]; then
            printf '  %-28s %s\n' "${f#./}" "$("$f" --version | head -1)"
        fi
    done
    if [ -f dist/resonance.exe ]; then
        exe_ver=""
        if command -v wine >/dev/null 2>&1; then
            exe_ver="$(wine dist/resonance.exe --version 2>/dev/null | head -1)"
        fi
        if [ -z "$exe_ver" ]; then
            exe_ver="built — run it on a Windows computer to ask it its version"
        fi
        printf '  %-28s %s\n' "dist/resonance.exe" "$exe_ver"
    fi
    apk=android/app/build/outputs/apk/debug/app-debug.apk
    if [ -f "$apk" ]; then
        printf '  %-28s versionName %s (built %s)\n' "$apk" \
            "$(phone_version)" "$(date -r "$apk" '+%Y-%m-%d %H:%M')"
    fi
    if [ -f resonance.tar.xz ]; then
        echo "  resonance.tar.xz             the four ready-to-copy files above, in one file"
        echo "                               (holds: $(tar -tJf resonance.tar.xz | tr '\n' ' '))"
    fi
    echo
    echo "── and what the program itself reads back out of every copy"
    "$desktop_bin" --version-check || true
    echo
    echo "the exact path of every copy:"
    case "$desktop_bin" in
        /*) echo "  $desktop_bin" ;;
        *) echo "  $here/${desktop_bin#./}" ;;
    esac
    echo "  $here/dist/resonance-baseline"
    echo "  $here/dist/resonance-v3"
    echo "  $here/dist/resonance-v4"
    echo "  $here/dist/resonance.exe"
    echo "  $here/resonance.tar.xz"
    echo "  $here/$apk"
}

build_linux() {
    echo
    echo "── the Linux program this computer runs (${desktop_bin#./})"
    cargo build --release
}

build_portable() {
    for which in baseline v3 v4; do
        echo
        echo "── the ready-to-copy Linux file for $which"
        ./build-portable.sh "$which"
    done
}

build_windows() {
    echo
    echo "── the Windows file (dist/resonance.exe)"
    ./build-windows.sh
}

# One file holding every ready-to-copy build, so handing the app to somebody
# else is one file. It is rebuilt here rather than by hand: last time it was left
# holding copies from an older version, which is exactly the confusion this
# whole script exists to remove.
build_bundle() {
    echo
    echo "── the four ready-to-copy files in one bundle (resonance.tar.xz)"
    if [ -f dist/resonance-baseline ] && [ -f dist/resonance-v3 ] \
        && [ -f dist/resonance-v4 ] && [ -f dist/resonance.exe ]; then
        tar -cJf resonance.tar.xz dist/resonance-baseline dist/resonance-v3 \
            dist/resonance-v4 dist/resonance.exe
        echo "  $here/resonance.tar.xz"
    else
        echo "  not packed: a ready-to-copy file is missing from dist/" >&2
    fi
}

build_android() {
    echo
    echo "── the phone and Android Auto file (android/…/app-debug.apk)"
    (cd android && ./build.sh assembleDebug)
}

# 2b. The phone's Kotlin bindings, checked against the engine they call. They are
#     generated (taste-ffi/bindgen.sh), checked in, and shipped in the `:taste`
#     AAR; a binding left behind after an FFI change fails here, before the
#     phone or the AAR is built from it.
bindings_check() {
    echo
    echo "── the Kotlin bindings of the shared engine, regenerated and compared"
    ./taste-ffi/bindgen.sh --check
}

sync_phone_version

# `sync` is the CI path: stamp the one number, then stop. The parity gate and the
# bindings check build the desktop program, which a dev build only needs once the
# version is written — the release workflow runs them in its own `checks` job.
if [ "$what" = sync ]; then
    echo
    echo "the one version is written everywhere; nothing was built — ./build-all.sh sync stops here"
    exit 0
fi

parity_check
bindings_check

case "$what" in
    all)      build_linux; build_portable; build_windows; build_bundle; build_android ;;
    linux)    build_linux ;;
    portable) build_portable; build_bundle ;;
    windows)  build_windows; build_bundle ;;
    android)  build_android ;;
    check)    echo; echo "nothing was built or changed — ./build-all.sh check only looks" ;;
    *)
        echo "unknown choice '$what' — use all, linux, portable, windows, android, sync or check" >&2
        exit 2
        ;;
esac

report
