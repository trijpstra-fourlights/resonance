#!/bin/sh
# Make a copy of Resonance for another computer.
#
# Rust decides at compile time which CPU instructions the program may use, and
# a copy built for a newer instruction set will not start on an older CPU: the
# operating system stops it before its first line runs. A plain `cargo build
# --release` makes the plain x86-64 copy, which starts anywhere; this script
# makes the copies for newer instruction sets as well.
#
#   ./build-portable.sh            x86-64-v3 — AVX2. Intel Haswell (2013),
#                                  AMD Excavator (2015) and anything newer.
#   ./build-portable.sh v2         x86-64-v2 — SSE4.2. 2009 and newer.
#   ./build-portable.sh baseline   plain x86-64 — any 64-bit Intel/AMD CPU.
#   ./build-portable.sh v4         x86-64-v4 — AVX-512, same as the default.
#   ./build-portable.sh native     whatever this computer's CPU supports.
#
# The result is left in dist/ (for example dist/resonance-v3) and the build
# happens in its own target folder, so the normal build is not disturbed.
#
# Run `./dist/resonance-v3 --cpu-info` to see which instruction set a copy was
# built for.
set -e
cd "$(dirname "$0")"

which="${1:-v3}"
if [ $# -gt 0 ]; then
    shift
fi

case "$which" in
    baseline) cpu="x86-64" ;;
    v2)       cpu="x86-64-v2" ;;
    v3)       cpu="x86-64-v3" ;;
    v4)       cpu="x86-64-v4" ;;
    native)   cpu="native" ;;
    *)
        echo "unknown target '$which' — use baseline, v2, v3, v4 or native" >&2
        exit 2
        ;;
esac

# An explicit --target (the host triple) keeps RUSTFLAGS off build scripts and
# proc-macros: without it, cargo compiles those with target-cpu too, and a v4
# build script then dies with SIGILL on a build machine without AVX-512 (CI
# run 48657840738, zerocopy's build script). With --target, only the shipped
# binary gets the CPU level, so any x86-64 machine can build any copy.
host=$(rustc -vV | sed -n 's/^host: //p')

echo "building for $cpu (this takes a few minutes)"
RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C target-cpu=$cpu" \
    CARGO_TARGET_DIR="target-$which" \
    cargo build --release --target "$host" "$@"

mkdir -p dist
cp "target-$which/$host/release/resonance" "dist/resonance-$which"
chmod +x "dist/resonance-$which"
echo
echo "done: dist/resonance-$which  (copy this file to the other computer; it needs $cpu)"
