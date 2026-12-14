#!/bin/sh
# Test where `build-all.sh check` (and the `taste-ffi/bindgen.sh --check` it
# calls) look for what cargo built, without building anything.
#
# Cargo writes into $CARGO_TARGET_DIR when it is set and into ./target when it
# is not. Both scripts must read the binary and the engine library back from
# that same folder: a git worktree that builds into a private CARGO_TARGET_DIR
# must have its own fresh build checked, never a stale ./target/release/resonance
# or ./target/debug/libresonance_taste_ffi.so that happens to be lying there.
#
# The test copies the two scripts and the handful of files they read into a
# temporary tree, puts a stub `cargo` first on PATH (it records its arguments and
# builds nothing) and places small stand-in programs where cargo would have put
# the real ones.
#
#   sh scripts/test-build-all.sh
#
# Run from anywhere. Nothing under version control is changed.
set -e

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

KT_REL=android/taste/src/main/java/com/resonance/music/taste/ffi/resonance_taste_ffi.kt

fail() {
    echo "test-build-all: $*" >&2
    if [ -f "$tmp/out" ]; then
        echo "--- output of the last run:" >&2
        cat "$tmp/out" >&2
    fi
    exit 1
}

# The tree build-all.sh runs in: the files it reads, in their real state, so the
# phone version sync has nothing to write.
tree="$tmp/repo"
for f in build-all.sh Cargo.toml taste-ffi/bindgen.sh src/version.rs \
    android/app/build.gradle.kts \
    android/app/src/main/java/com/resonance/music/Version.kt "$KT_REL"; do
    mkdir -p "$tree/$(dirname "$f")"
    cp "$ROOT/$f" "$tree/$f"
done

# A stub cargo: records every call; `cargo run … uniffi-bindgen generate
# --library LIB --out-dir DIR` fails when LIB is not there (as the real
# generator does) and otherwise writes the checked-in bindings into DIR.
mkdir -p "$tmp/bin"
cat > "$tmp/bin/cargo" <<'SH'
#!/bin/sh
echo "cargo $*" >> "$TEST_LOG"
[ "$1" = run ] || exit 0
lib= out=
while [ $# -gt 0 ]; do
    case "$1" in
        --library) lib=$2; shift ;;
        --out-dir) out=$2; shift ;;
    esac
    shift
done
echo "bindgen-library $lib" >> "$TEST_LOG"
[ -f "$lib" ] || { echo "stub uniffi-bindgen: no library at $lib" >&2; exit 1; }
mkdir -p "$out/com/resonance/music/taste/ffi"
cp "$TEST_KT" "$out/com/resonance/music/taste/ffi/resonance_taste_ffi.kt"
SH
chmod +x "$tmp/bin/cargo"

# A stand-in desktop binary in DIR/release/resonance (and an engine library in
# DIR/debug). `good` answers the parity questions; `stale` fails them, so a run
# that reads the wrong folder cannot pass by accident.
place_build() { # dir good|stale
    mkdir -p "$1/release" "$1/debug"
    : > "$1/debug/libresonance_taste_ffi.so"
    if [ "$2" = good ]; then
        cat > "$1/release/resonance" <<'SH'
#!/bin/sh
echo "resonance $0 $*" >> "$TEST_LOG"
case "$1" in
    --feature-check) echo "every copy carries every feature"; echo "Verdict: clean" ;;
    --version) echo "Resonance 0.0.0 (test stand-in)" ;;
    --version-check) echo "every copy states 0.0.0" ;;
esac
SH
    else
        cat > "$1/release/resonance" <<'SH'
#!/bin/sh
echo "STALE resonance $0 $*" >> "$TEST_LOG"
echo "Verdict: NOT LEVEL (stale stand-in)"
exit 1
SH
    fi
    chmod +x "$1/release/resonance"
}

# Runs `build-all.sh check` in the tree; $1 is the CARGO_TARGET_DIR to set, or
# empty for none. Leaves its exit status in $status.
run_check() {
    : > "$tmp/log"
    status=0
    if [ -n "$1" ]; then
        (cd "$tree" && env PATH="$tmp/bin:$PATH" TEST_LOG="$tmp/log" \
            TEST_KT="$tree/$KT_REL" CARGO_TARGET_DIR="$1" \
            sh ./build-all.sh check) > "$tmp/out" 2>&1 || status=$?
    else
        (cd "$tree" && env -u CARGO_TARGET_DIR PATH="$tmp/bin:$PATH" \
            TEST_LOG="$tmp/log" TEST_KT="$tree/$KT_REL" \
            sh ./build-all.sh check) > "$tmp/out" 2>&1 || status=$?
    fi
}

clean_builds() {
    rm -rf "$tree/target" "$tmp/private"
}

# ---------------------------------------------------------------------------
# 1. No CARGO_TARGET_DIR: ./target is read, exactly as before.
# ---------------------------------------------------------------------------
clean_builds
place_build "$tree/target" good
run_check ""
[ "$status" -eq 0 ] || fail "check without CARGO_TARGET_DIR failed (status $status)"
grep -q "^resonance \./target/release/resonance --feature-check" "$tmp/log" ||
    fail "check without CARGO_TARGET_DIR did not run ./target/release/resonance"
grep -q "^bindgen-library target/debug/libresonance_taste_ffi.so$" "$tmp/log" ||
    fail "bindgen --check without CARGO_TARGET_DIR did not read target/debug"

# ---------------------------------------------------------------------------
# 2. CARGO_TARGET_DIR set: that folder is read, and a stale ./target is ignored.
# ---------------------------------------------------------------------------
clean_builds
place_build "$tree/target" stale
place_build "$tmp/private" good
run_check "$tmp/private"
[ "$status" -eq 0 ] || fail "check with CARGO_TARGET_DIR failed (status $status)"
grep -q "^resonance $tmp/private/release/resonance --feature-check" "$tmp/log" ||
    fail "check with CARGO_TARGET_DIR did not run \$CARGO_TARGET_DIR/release/resonance"
grep -q "^resonance $tmp/private/release/resonance --version-check" "$tmp/log" ||
    fail "the report did not ask \$CARGO_TARGET_DIR/release/resonance"
if grep -q "^STALE" "$tmp/log"; then
    fail "check with CARGO_TARGET_DIR ran the stale ./target/release/resonance"
fi
grep -q "^bindgen-library $tmp/private/debug/libresonance_taste_ffi.so$" "$tmp/log" ||
    fail "bindgen --check with CARGO_TARGET_DIR did not read \$CARGO_TARGET_DIR/debug"
grep -q "$tmp/private/release/resonance" "$tmp/out" ||
    fail "the report does not print the path of the binary it checked"

# ---------------------------------------------------------------------------
# 3. No binary where cargo should have put it: a clear error naming the path,
#    not a shell's "not found" read as a parity failure.
# ---------------------------------------------------------------------------
clean_builds
mkdir -p "$tmp/private"
run_check "$tmp/private"
[ "$status" -ne 0 ] || fail "check with no binary must fail"
grep -q "no desktop binary at $tmp/private/release/resonance" "$tmp/out" ||
    fail "check with no binary did not name the missing path"
if grep -q "PARITY FAILED" "$tmp/out"; then
    fail "a missing binary was reported as a parity failure"
fi

echo "build-all.sh and bindgen.sh: the binary and library come from \${CARGO_TARGET_DIR:-target} in all cases"
