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

echo "test-apk-signer-check: ok"
