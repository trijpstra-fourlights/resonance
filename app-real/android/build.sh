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
ANDROID_HOME=${ANDROID_HOME:-$HOME/Android/Sdk}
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

TASK=${1:-assembleDebug}
shift 2>/dev/null || true
exec "$GRADLE" --project-dir "$(dirname "$0")" "$TASK" --console=plain "$@"
