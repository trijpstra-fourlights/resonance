#!/bin/sh
# Regenerate the Kotlin bindings of the shared engine, the one recorded way.
#
# The bindings (`resonance_taste_ffi.kt`) are generated from the compiled
# library by UniFFI's own bindgen (`uniffi-bindgen generate --library`, UniFFI
# =0.29.5, the `cli` feature of this crate), not written by hand. They are
# checked in at
#
#   android/taste/src/main/java/com/resonance/music/taste/ffi/resonance_taste_ffi.kt
#
# — the Android library module `:taste`, which the phone app and any other app
# that takes the engine as an AAR both compile. `--no-format` keeps the output
# exactly what the generator writes (no ktlint pass), so the same command gives
# a byte-identical file on every machine.
#
#   taste-ffi/bindgen.sh          regenerate the checked-in file in place
#   taste-ffi/bindgen.sh --check  regenerate into a temporary folder and fail
#                                 when the checked-in file differs (stale
#                                 bindings after an FFI change)
#
# Run from anywhere; it works in the Cargo workspace (the repo root) itself.
# The library is read back from where cargo built it: $CARGO_TARGET_DIR/debug
# when CARGO_TARGET_DIR is set (a relative one counts from the repo root),
# target/debug otherwise.
set -e

ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT_DIR="$ROOT/android/taste/src/main/java"
REL=com/resonance/music/taste/ffi/resonance_taste_ffi.kt

mode=${1:-write}
case "$mode" in
    write|--check) ;;
    *)
        echo "usage: $0 [--check]" >&2
        exit 2
        ;;
esac

cd "$ROOT"
cargo build --quiet -p resonance_taste_ffi

generate() {
    cargo run --quiet -p resonance_taste_ffi --features cli --bin uniffi-bindgen -- \
        generate --library "${CARGO_TARGET_DIR:-target}/debug/libresonance_taste_ffi.so" \
        --language kotlin --no-format --out-dir "$1"
}

if [ "$mode" = "--check" ]; then
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    generate "$tmp"
    if diff -u "$OUT_DIR/$REL" "$tmp/$REL" > "$tmp/bindings.diff"; then
        echo "Kotlin bindings are current ($REL)"
    else
        echo "STALE KOTLIN BINDINGS: android/taste/src/main/java/$REL differs from" >&2
        echo "what the engine generates now. Run taste-ffi/bindgen.sh and commit the result." >&2
        head -40 "$tmp/bindings.diff" >&2
        exit 1
    fi
else
    generate "$OUT_DIR"
    echo "wrote android/taste/src/main/java/$REL"
fi
