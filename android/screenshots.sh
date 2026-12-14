#!/bin/sh
# The phone's screenshots, drawn on the JVM: Robolectric renders the real
# screens (app/src/test/.../ui/screenshots/PhoneScreenshotTest.kt) and
# Roborazzi writes or compares the PNGs. No emulator, and no NDK: only the
# host build of the engine is needed, which is reused when it is already there.
#
#   ./screenshots.sh record  [DIR]   draw every screen and write DIR/*.png
#   ./screenshots.sh verify  [DIR]   fail if any screen differs from DIR/*.png
#   ./screenshots.sh compare [DIR]   write *_compare.png diffs against DIR, never fail
#
# DIR defaults to app/build/outputs/roborazzi/phone (git-ignored). The
# checked-in "before" set of the UI pass is ../docs/ui-pass/baseline, so
# `./screenshots.sh verify ../docs/ui-pass/baseline` proves a change left every
# screen as it was. A screen that differs leaves NAME_actual.png and
# NAME_compare.png beside NAME.png in DIR (git-ignored under docs/ui-pass).
#
# From a git worktree, point CARGO_TARGET_DIR at a checkout that has already
# built the engine (e.g. CARGO_TARGET_DIR=/path/to/main/target) to skip the
# ~20 s host build. MAVEN_CENTRAL_MIRROR=1 fetches Maven Central artifacts from
# Google's mirror instead (for 429s on a cold cache). Extra arguments after DIR
# go to Gradle.
set -e

MODE=${1:-record}
case "$MODE" in
    record|verify|compare) ;;
    *) echo "usage: $0 record|verify|compare [DIR] [gradle args…]" >&2; exit 2 ;;
esac
shift 2>/dev/null || true

DIR=
if [ $# -gt 0 ] && [ "${1#-}" = "$1" ]; then
    DIR=$1
    shift
    mkdir -p "$DIR"
    DIR=$(cd "$DIR" && pwd)
fi

JAVA_HOME=${JAVA_HOME:-/usr/lib/jvm/java-17-openjdk}
if [ ! -d "$JAVA_HOME" ] && [ -d /usr/lib/jvm/java-17-openjdk-amd64 ]; then
    JAVA_HOME=/usr/lib/jvm/java-17-openjdk-amd64
fi
ANDROID_HOME=${ANDROID_HOME:-$HOME/Android/Sdk}
if [ ! -d "$ANDROID_HOME" ] && [ -d /opt/android-sdk ]; then
    ANDROID_HOME=/opt/android-sdk
fi
unset ANDROID_SDK_ROOT
export JAVA_HOME ANDROID_HOME

ANDROID_DIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$ANDROID_DIR/.." && pwd)

# The engine's host library, which the JVM tests load through JNA.
CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/target}
export CARGO_TARGET_DIR
if [ ! -f "$CARGO_TARGET_DIR/debug/libresonance_taste_ffi.so" ] &&
   [ ! -f "$CARGO_TARGET_DIR/debug/libresonance_taste_ffi.dylib" ]; then
    cargo build --manifest-path "$ROOT/Cargo.toml" -p resonance_taste_ffi
fi

GRADLE=$(find "$HOME/.gradle/wrapper/dists" -maxdepth 6 -type f -path "*/bin/gradle" 2>/dev/null | sort -V | tail -1)
[ -n "$GRADLE" ] || GRADLE="$ANDROID_DIR/gradlew"

set -- -Proborazzi.test."$MODE"=true "$@"
# Maven Central can answer Gradle with 429 on a shared cloud egress; Google's
# mirror of it serves the same artifacts (gradle/init/maven-central-mirror.gradle).
[ "${MAVEN_CENTRAL_MIRROR:-0}" = 1 ] &&
    set -- --init-script "$ANDROID_DIR/gradle/init/maven-central-mirror.gradle" "$@"
[ -n "$DIR" ] && set -- -PresonanceShotsDir="$DIR" "$@"

# --rerun: the screens are drawn again even when no source changed, so a
# deleted or edited PNG is always written or checked anew.
exec "$GRADLE" --project-dir "$ANDROID_DIR" --console=plain \
    :app:testDebugUnitTest --rerun \
    --tests 'com.resonance.music.ui.screenshots.*' \
    "$@"
