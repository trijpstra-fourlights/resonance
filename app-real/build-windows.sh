#!/bin/sh
# Make a Windows copy of Resonance.
#
#   ./build-windows.sh            the normal build
#   ./build-windows.sh --cpu-info  passes anything on to cargo
#
# The result is dist/resonance.exe — one file, copy it to the Windows computer
# and run it. Nothing else has to be installed there.
#
# What this needs, and what it does about it:
#
#   * the Rust standard library for Windows. Installed here if missing.
#   * a Windows C library, linker and C compiler. There is no Microsoft
#     toolchain on this computer and none is needed: Zig is downloaded once
#     (about 50 MB) into ~/.cache/resonance-toolchain, and toolchain-win/ drives
#     it. It is used only for the Windows target.
#   * the mingw `dlltool`, which a few Windows helper crates run at build time.
#     LLVM's `llvm-dlltool` is the same tool under another name, and
#     toolchain-win/bin/ supplies it under the name they look for.
#
# The Linux build is untouched: only a plain `cargo build` still makes the Linux
# program, and this script's extra tooling is only put on PATH for its own run.
set -e
cd "$(dirname "$0")"

TARGET=x86_64-pc-windows-gnu
ZIG_VERSION=0.17.1
ZIG_HOST=zig-x86_64-linux-$ZIG_VERSION
ZIG_DIR="${RESONANCE_ZIG_DIR:-$HOME/.cache/resonance-toolchain/$ZIG_HOST}"

# 1. The Rust standard library for Windows.
if ! rustup target list --installed 2>/dev/null | grep -qx "$TARGET"; then
    echo "installing the Rust standard library for Windows…"
    rustup target add "$TARGET"
fi

# 2. Zig, if it is not here yet.
if [ ! -x "$ZIG_DIR/zig" ]; then
    echo "downloading Zig $ZIG_VERSION (one time, about 50 MB)…"
    mkdir -p "$(dirname "$ZIG_DIR")"
    url="https://ziglang.org/download/$ZIG_VERSION/$ZIG_HOST.tar.xz"
    tmp="$(dirname "$ZIG_DIR")/$ZIG_HOST.tar.xz"
    if command -v curl >/dev/null 2>&1; then
        curl -fL --progress-bar -o "$tmp" "$url"
    elif command -v wget >/dev/null 2>&1; then
        wget -O "$tmp" "$url"
    else
        echo "build-windows.sh: neither curl nor wget is available to download Zig." >&2
        exit 1
    fi
    tar -xJf "$tmp" -C "$(dirname "$ZIG_DIR")"
    rm -f "$tmp"
fi

if [ ! -x "$ZIG_DIR/zig" ]; then
    echo "build-windows.sh: Zig is not at $ZIG_DIR/zig" >&2
    echo "Set RESONANCE_ZIG to a zig binary, or RESONANCE_ZIG_DIR to its folder." >&2
    exit 1
fi
export RESONANCE_ZIG="$ZIG_DIR/zig"
echo "using $("$RESONANCE_ZIG" version) at $RESONANCE_ZIG"

# The rest of the build compares this file's timestamp, so keep it current.
touch .cargo/config.toml

# 3. Build, with the mingw-named helpers visible.
here="$(pwd)"
PATH="$here/toolchain-win/bin:$PATH" \
    cargo build --release --target "$TARGET" "$@"

mkdir -p dist
cp "target/$TARGET/release/resonance.exe" dist/resonance.exe
echo
echo "done: dist/resonance.exe"
echo "Copy that one file to the Windows computer and run it. To check the copy:"
echo "  wine dist/resonance.exe --cpu-info"
