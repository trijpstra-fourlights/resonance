#!/bin/sh
# Fail unless APK is signed with the key in KEYSTORE.
#
#   sh scripts/apk-signer-check.sh APK KEYSTORE
#
# Why: the phone updates itself, and Android only installs an update over an
# app signed with the same key. Until 2026-12-15 every dev APK was signed with
# a key the build had just made, although the release workflow restored a
# fixed debug keystore first: the person had to uninstall before every update
# ("lijkt erop dat ik elke keer hem moet deinstallen om de kunnen updaten").
# The release workflow and CI now hand the keystore to Gradle by path
# (RESONANCE_DEBUG_KEYSTORE, read in android/app/build.gradle.kts) and run this
# after the build, so a wrong key fails the build instead of reaching a phone.
#
# The keystore is the Android debug one: alias androiddebugkey, store and key
# password "android". The APK's certificate is read with
# `keytool -printcert -jarfile` (its JAR signature: the phone's minSdk is 23,
# below 24, so AGP writes one beside the v2 signature); an APK with no JAR
# signature (minSdk 24 or more) is read with the Android SDK's `apksigner`
# instead, from the newest build-tools under ANDROID_HOME (else PATH). Both
# SHA-256 fingerprints are printed; certificate fingerprints are public.
#
# Needs a JDK's keytool on PATH or under JAVA_HOME. Tested by
# scripts/test-apk-signer-check.sh.
set -e

if [ $# -ne 2 ]; then
    echo "usage: $0 APK KEYSTORE" >&2
    exit 2
fi
apk=$1
store=$2

if [ -n "${JAVA_HOME:-}" ] && [ -x "$JAVA_HOME/bin/keytool" ]; then
    PATH="$JAVA_HOME/bin:$PATH"
fi

[ -f "$apk" ] || { echo "apk-signer-check: no APK at $apk" >&2; exit 1; }
[ -f "$store" ] || { echo "apk-signer-check: no keystore at $store" >&2; exit 1; }

# The "SHA256:" line of keytool's certificate print, as bare upper-case hex.
sha256_of() {
    sed -n 's/^[[:space:]]*SHA256:[[:space:]]*//p' | head -n 1 | tr -d ':[:space:]' | tr 'a-f' 'A-F'
}

want=$(keytool -list -v -keystore "$store" -storepass android -alias androiddebugkey 2>/dev/null | sha256_of)
if [ -z "$want" ]; then
    echo "apk-signer-check: $store cannot be opened as the debug keystore (alias androiddebugkey, password android)" >&2
    exit 1
fi

got=$(keytool -printcert -jarfile "$apk" 2>/dev/null | sha256_of)
if [ -z "$got" ]; then
    # no JAR signature: the v2/v3 block, through apksigner, first signer
    # (build-tools 36 prints "Signer #1 certificate SHA-256 digest: …",
    # 37 "V3.0 Signer: certificate SHA-256 digest: …"; the first one counts)
    # the SDK's own build-tools first: an apksigner elsewhere on PATH (a distro
    # package) can be older than the APK's signature scheme
    apksigner=$(ls -d "${ANDROID_HOME:-/nonexistent}"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -n 1)
    [ -n "$apksigner" ] || apksigner=$(command -v apksigner 2>/dev/null || true)
    if [ -n "$apksigner" ]; then
        printed=$("$apksigner" verify --print-certs "$apk" 2>&1 || true)
        got=$(printf '%s\n' "$printed" \
            | sed -n 's/^.*certificate SHA-256 digest:[[:space:]]*//p' | head -n 1 | tr -d ':[:space:]' | tr 'a-f' 'A-F')
        [ -n "$got" ] || printf 'apk-signer-check: %s said:\n%s\n' "$apksigner" "$printed" >&2
    fi
fi
if [ -z "$got" ]; then
    echo "apk-signer-check: no signing certificate could be read from $apk" >&2
    exit 1
fi

echo "keystore certificate SHA-256: $want"
echo "APK certificate SHA-256:      $got"
if [ "$want" != "$got" ]; then
    echo "apk-signer-check: $apk is not signed with the key in $store; it would not install over an existing copy" >&2
    exit 1
fi
echo "apk-signer-check: $apk is signed with the fixed key"
