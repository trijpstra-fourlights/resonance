#!/bin/sh
# Build the Android app (phone + Android Auto) without an IDE.
#
# Android Studio bundles its own Gradle and JDK, but this script builds the same
# project from a shell so the result can be checked: `./build.sh assembleDebug`
# produces app/build/outputs/apk/debug/app-debug.apk.
#
# Two SDK variables are exported on this machine; AGP refuses to guess when both
# point at different trees, so the stale one is cleared here.
set -e

JAVA_HOME=${JAVA_HOME:-/usr/lib/jvm/java-17-openjdk}
# Debian and Ubuntu name the same JDK by its architecture.
if [ ! -d "$JAVA_HOME" ] && [ -d /usr/lib/jvm/java-17-openjdk-amd64 ]; then
    JAVA_HOME=/usr/lib/jvm/java-17-openjdk-amd64
fi
ANDROID_HOME=${ANDROID_HOME:-$HOME/Android/Sdk}
if [ ! -d "$ANDROID_HOME" ] && [ -d /opt/android-sdk ]; then
    ANDROID_HOME=/opt/android-sdk
fi
unset ANDROID_SDK_ROOT
export JAVA_HOME ANDROID_HOME

GRADLE=$(find "$HOME/.gradle/wrapper/dists" -maxdepth 6 -type f -path "*/bin/gradle" 2>/dev/null | sort -V | tail -1)
if [ -z "$GRADLE" ]; then
    if [ -x ./gradlew ]; then
        GRADLE=./gradlew
    else
        echo "No Gradle found. Open this folder in Android Studio, or install Gradle." >&2
        exit 1
    fi
fi

ANDROID_DIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$ANDROID_DIR/.." && pwd)
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-/opt/android-sdk/ndk/30.0.16248370}

# The shared taste engine. The JVM unit tests load the host build; the phone
# packages the NDK build (cargo ndk writes the three ABIs' `.so` files straight
# into the `:taste` library module's jniLibs folder, so they ship in its AAR and,
# through it, in the app).
cargo build --manifest-path "$ROOT/Cargo.toml" -p resonance_taste_ffi
(
    cd "$ROOT"
    cargo ndk --platform 23 \
        -t arm64-v8a -t armeabi-v7a -t x86_64 \
        -o "$ANDROID_DIR/taste/src/main/jniLibs" \
        build --release -p resonance_taste_ffi
)

TASK=${1:-assembleDebug}
shift 2>/dev/null || true
exec "$GRADLE" --project-dir "$ANDROID_DIR" "$TASK" --console=plain "$@"
