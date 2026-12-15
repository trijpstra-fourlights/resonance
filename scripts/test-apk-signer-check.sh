#!/bin/sh
# Test `apk-signer-check.sh` with throwaway keys, so the release pipeline's
# guard against a phone APK signed with the wrong key is itself checked.
#
# Two keystores are made with `keytool`, a tiny jar is signed with the first by
# `jarsigner` (a JAR signature is what `keytool -printcert -jarfile` reads, and
# the phone APK carries one too: its minSdk is 23, below 24, so AGP writes the
# v1 signature beside v2), and the check must pass against the first keystore
# and fail against the second, and fail on a keystore it cannot open.
#
#   sh scripts/test-apk-signer-check.sh
#
# Needs a JDK (keytool, jarsigner, jar) on PATH or under JAVA_HOME. Nothing
# under version control is changed.
set -e

HERE=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

if [ -n "${JAVA_HOME:-}" ] && [ -x "$JAVA_HOME/bin/keytool" ]; then
    PATH="$JAVA_HOME/bin:$PATH"
fi

fail() {
    echo "test-apk-signer-check: $*" >&2
    exit 1
}

key() {
    keytool -genkeypair -keystore "$1" -storepass android -keypass android \
        -alias androiddebugkey -dname "CN=Android Debug,O=Android,C=US" \
        -keyalg RSA -keysize 2048 -validity 365 >/dev/null 2>&1 || fail "keytool could not make $1"
}

key "$tmp/right.keystore"
key "$tmp/other.keystore"
printf 'not a keystore' > "$tmp/broken.keystore"

mkdir "$tmp/content"
printf 'hello\n' > "$tmp/content/hello.txt"
(cd "$tmp/content" && jar cf "$tmp/signed.apk" hello.txt) || fail "jar failed"
jarsigner -keystore "$tmp/right.keystore" -storepass android -keypass android \
    "$tmp/signed.apk" androiddebugkey >/dev/null 2>&1 || fail "jarsigner failed"

sh "$HERE/apk-signer-check.sh" "$tmp/signed.apk" "$tmp/right.keystore" >/dev/null \
    || fail "an APK signed with the keystore's key was refused"

if sh "$HERE/apk-signer-check.sh" "$tmp/signed.apk" "$tmp/other.keystore" >/dev/null 2>&1; then
    fail "an APK signed with another key was accepted"
fi

if sh "$HERE/apk-signer-check.sh" "$tmp/signed.apk" "$tmp/broken.keystore" >/dev/null 2>&1; then
    fail "a keystore that cannot be opened was accepted"
fi

if sh "$HERE/apk-signer-check.sh" "$tmp/missing.apk" "$tmp/right.keystore" >/dev/null 2>&1; then
    fail "a missing APK was accepted"
fi

# An APK with no JAR signature (v2 only, as AGP writes once minSdk is 24 or
# more): keytool reads nothing, so the check must read it with apksigner. Only
# when an Android SDK with build-tools is at hand.
apksigner=$(ls -d "${ANDROID_HOME:-/nonexistent}"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -n 1)
if [ -n "$apksigner" ]; then
    zipalign=$(dirname "$apksigner")/zipalign
    aapt2=$(dirname "$apksigner")/aapt2
    platform=$(ls -d "$ANDROID_HOME"/platforms/android-* 2>/dev/null | sort -V | tail -n 1)
    mkdir "$tmp/v2"
    printf '<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="x.y"/>\n' > "$tmp/v2/AndroidManifest.xml"
    "$aapt2" link -o "$tmp/v2/unsigned.apk" --manifest "$tmp/v2/AndroidManifest.xml" -I "$platform/android.jar" --min-sdk-version 24 >/dev/null 2>&1 \
        || fail "aapt2 could not make a stand-in APK"
    "$zipalign" -f 4 "$tmp/v2/unsigned.apk" "$tmp/v2/aligned.apk" >/dev/null || fail "zipalign failed"
    "$apksigner" sign --ks "$tmp/right.keystore" --ks-pass pass:android --ks-key-alias androiddebugkey \
        --key-pass pass:android --min-sdk-version 24 --v1-signing-enabled false \
        --out "$tmp/v2/v2only.apk" "$tmp/v2/aligned.apk" >/dev/null 2>&1 || fail "apksigner sign failed"
    sh "$HERE/apk-signer-check.sh" "$tmp/v2/v2only.apk" "$tmp/right.keystore" >/dev/null \
        || fail "a v2-only APK signed with the keystore's key was refused"
    if sh "$HERE/apk-signer-check.sh" "$tmp/v2/v2only.apk" "$tmp/other.keystore" >/dev/null 2>&1; then
        fail "a v2-only APK signed with another key was accepted"
    fi
else
    echo "test-apk-signer-check: no Android build-tools under ANDROID_HOME; the v2-only case is not checked"
fi

echo "test-apk-signer-check: ok"
