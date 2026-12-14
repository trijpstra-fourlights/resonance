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
#   * a Windows C library, linker and C compiler. Two ways, tried in order:
#       1. a system MinGW-w64 (`x86_64-w64-mingw32-gcc` on PATH) is used as-is;
#       2. otherwise Zig is downloaded once (about 50 MB) into
#          ~/.cache/resonance-toolchain, and toolchain-win/ drives it.
#     Zig is only a fallback: its bundled mingw does not ship every Windows
#     API-set import library (`synchronization` among them), so a link with it
#     can stop even though the same link completes with a full MinGW-w64.
#   * the mingw `dlltool`, which a few Windows helper crates run at build time.
#     A system MinGW supplies `x86_64-w64-mingw32-dlltool`; without one,
#     LLVM's `llvm-dlltool` (the same tool under another name) is supplied by
#     toolchain-win/bin/ under the name those crates look for.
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

here="$(pwd)"
# Set to toolchain-win/bin only for the Zig fallback: a system MinGW-w64 has its
# own dlltool/ar/cc, and putting LLVM's dlltool over them on PATH makes the
# helper crates replace a good import library with a partial one.
HELPER_PATH=""

if command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
    # 2a. A system MinGW-w64. Its import libraries are complete, so Rust's link
    # line works unchanged. Exported by absolute name so a C build script, which
    # runs in its own directory, finds it too.
    echo "using the system MinGW-w64 at $(command -v x86_64-w64-mingw32-gcc)"
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
    export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc
    export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
    export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++
else
    # 2b. Zig, if there is no system MinGW. Downloaded once, then driven by
    # toolchain-win/cc and toolchain-win/ar.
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
        echo "Install MinGW-w64, or set RESONANCE_ZIG_DIR to a Zig folder." >&2
        exit 1
    fi
    export RESONANCE_ZIG="$ZIG_DIR/zig"
    echo "using $("$RESONANCE_ZIG" version) at $RESONANCE_ZIG"
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$here/toolchain-win/cc"
    export CC_x86_64_pc_windows_gnu="$here/toolchain-win/cc"
    export AR_x86_64_pc_windows_gnu="$here/toolchain-win/ar"
    export CXX_x86_64_pc_windows_gnu="$here/toolchain-win/cc"
    HELPER_PATH="$here/toolchain-win/bin:"
fi

# The rest of the build compares this file's timestamp, so keep it current.
touch .cargo/config.toml

# 3. Build, with the mingw-named helper tools visible only on the Zig route.
PATH="$HELPER_PATH$PATH" \
    cargo build --release --target "$TARGET" "$@"

mkdir -p dist
# Cargo wrote it into $CARGO_TARGET_DIR when that is set, ./target otherwise.
cp "${CARGO_TARGET_DIR:-target}/$TARGET/release/resonance.exe" dist/resonance.exe
echo
echo "done: dist/resonance.exe"
echo "Copy that one file to the Windows computer and run it. To check the copy:"
echo "  wine dist/resonance.exe --cpu-info"
