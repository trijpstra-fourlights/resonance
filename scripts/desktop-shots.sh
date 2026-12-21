#!/bin/sh
# The desktop window's screenshots, drawn without a Qobuz account or network.
#
#   scripts/desktop-shots.sh record  [DIR]   draw every scene and write DIR/*.png
#   scripts/desktop-shots.sh verify  [DIR]   draw again; fail if a scene differs from DIR/*.png
#   scripts/desktop-shots.sh compare [DIR]   the same comparison, never fails
#   scripts/desktop-shots.sh list            the shots, one file name per line
#
# DIR defaults to target/desktop-shots (git-ignored). The checked-in "before"
# set of the desktop UI pass is docs/ui-pass/desktop-baseline, so
#
#   scripts/desktop-shots.sh verify docs/ui-pass/desktop-baseline
#
# proves a change left every desktop screen as it was. verify and compare never
# write into DIR: the fresh shots and a NAME_diff.png per differing shot (the
# changed pixels in red over the new shot) go to a scratch folder the script
# names at the end. A PR that changes screens records its "after" shots with
# `record docs/ui-pass/desktop-<group>` and leaves the baseline alone.
#
# How a shot is made: the release binary runs with
#   --fixture tests/fixtures/desktop-sample --scene <scene> [--window-size WxH]
#   --screenshot <file>
# under a private Xvfb display. `--fixture` stands an invented sample account in
# for Qobuz (src/fixture.rs): no network, no sound, a frozen clock, covers drawn
# locally, the window clock pinned to the frame count and the pointer ignored —
# so the same build draws the same pixels on every run. Rendering is eframe's
# glow (OpenGL) backend on Mesa's llvmpipe software rasteriser; no GPU needed.
#
# Works from any checkout or git worktree. It builds `cargo build --release`
# itself (into $CARGO_TARGET_DIR when set, else the checkout's target/) — or set
# RESONANCE_BIN to a binary to skip the build. Give every worktree its own
# CARGO_TARGET_DIR: a target folder holds one release/resonance, whichever
# worktree built last, and cargo can report it as up to date for another
# worktree, so the shots then show the other branch's screens. Runs are serialised
# machine-wide with flock, because every run uses the same two folders: the
# binary is copied to /tmp/resonance-desktop-shots/ and the sample account's
# working folder is /tmp/resonance-fixture/ (both paths are drawn on the About
# and Qobuz screens, so they must not differ from run to run).
#
# Needs: xvfb-run (Xvfb), Mesa's OpenGL (libGL / llvmpipe), libxkbcommon-x11
# (Debian/Ubuntu: apt-get install xvfb libgl1-mesa-dri libxkbcommon-x11-0;
# Fedora: dnf install xorg-x11-server-Xvfb mesa-dri-drivers libxkbcommon-x11),
# and python3 with Pillow or ImageMagick's `compare` for verify/compare.
#
# Tolerance: a pixel counts as changed when one of its channels moves by more
# than SHOT_CHANNEL_TOLERANCE (default 24 of 255, enough for a different Mesa
# build's anti-aliasing, far too little for a changed colour or word); a shot
# differs when more than SHOT_PIXEL_TOLERANCE pixels changed (default 0).
set -eu

MODE=${1:-}
case "$MODE" in
    record|verify|compare|list|__draw) ;;
    *)
        sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//' >&2
        exit 2
        ;;
esac
shift

# Every shot: scene, optionally @WxH. 1440x900 is the window's default size,
# 900x600 its smallest. WIDE names every scene the fixture can open
# (SCENE_NAMES in src/fixture.rs, also listed by `resonance --help`): the unit
# test fixture::tests::the_desktop_shots_script_draws_every_scene fails when one
# is missing, and record/verify/compare report a scene the binary knows that is
# not drawn here.
WIDE="discover discover-idle search search-results search-no-results search-filtered-out for-you quick-pick queue queue-clear-confirm queue-empty queue-end library album artist remote-album remote-album-error remote-artist remote-artist-error row-menu playlists account settings template-delete-confirm about signed-out"
NARROW="discover search-results for-you queue library album artist account"

shots() {
    for s in $WIDE; do echo "$s"; done
    for s in $NARROW; do echo "$s@900x600"; done
}

file_of() {
    case "$1" in
        *@*) echo "${1%@*}-${1#*@}.png" ;;
        *) echo "$1.png" ;;
    esac
}

if [ "$MODE" = list ]; then
    for s in $(shots); do file_of "$s"; done
    exit 0
fi

# Inside the private display: draw every shot into $1 with binary $2 and the
# sample world in $3.
if [ "$MODE" = __draw ]; then
    out=$1 bin=$2 world=$3
    failed=0
    for s in $(shots); do
        scene=${s%@*}
        size=
        case "$s" in *@*) size=${s#*@} ;; esac
        file="$out/$(file_of "$s")"
        rm -f "$file"
        set -- --fixture "$world" --scene "$scene" --screenshot "$file"
        [ -n "$size" ] && set -- "$@" --window-size "$size"
        if ! "$bin" "$@" >"$out/.log" 2>&1 || [ ! -s "$file" ]; then
            echo "desktop-shots: $s failed:" >&2
            grep -v '^ALSA' "$out/.log" | tail -n 20 >&2 || true
            failed=1
        else
            echo "  $(file_of "$s")"
        fi
    done
    rm -f "$out/.log"
    exit $failed
fi

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
WORLD="$ROOT/tests/fixtures/desktop-sample"

DIR=${1:-$ROOT/target/desktop-shots}
case "$DIR" in /*) ;; *) DIR="$(pwd)/$DIR" ;; esac

command -v xvfb-run >/dev/null 2>&1 || {
    echo "desktop-shots: xvfb-run not found (Debian/Ubuntu: apt-get install xvfb; Fedora: dnf install xorg-x11-server-Xvfb)" >&2
    exit 1
}
if command -v ldconfig >/dev/null 2>&1 &&
   ! ldconfig -p 2>/dev/null | grep -q 'libxkbcommon-x11\.so'; then
    echo "desktop-shots: libxkbcommon-x11 not found; winit needs it for X11 (Debian/Ubuntu: apt-get install libxkbcommon-x11-0; Fedora: dnf install libxkbcommon-x11)" >&2
    exit 1
fi

if [ -n "${RESONANCE_BIN:-}" ]; then
    BIN=$RESONANCE_BIN
else
    cargo build --release --manifest-path "$ROOT/Cargo.toml" --bin resonance >&2
    BIN="${CARGO_TARGET_DIR:-$ROOT/target}/release/resonance"
fi
[ -x "$BIN" ] || { echo "desktop-shots: no binary at $BIN" >&2; exit 1; }

# The scenes this binary can open (its --help line for --scene) that no shot
# draws: a scene added to src/fixture.rs but not to WIDE above.
UNSHOT=
for scene in $("$BIN" --help 2>/dev/null |
    sed -n 's/.*--scene <name>.*the state to open in: //p' | tr ',' ' '); do
    case " $WIDE " in
        *" $scene "*) ;;
        *) UNSHOT="$UNSHOT $scene" ;;
    esac
done
if [ -n "$UNSHOT" ]; then
    echo "desktop-shots: $BIN can open scenes this script does not draw (add them to WIDE):$UNSHOT" >&2
fi

STAGE=/tmp/resonance-desktop-shots
mkdir -p "$STAGE"
# One run at a time on this machine (see the top of this file).
if command -v flock >/dev/null 2>&1; then
    exec 9>"$STAGE.lock"
    if ! flock -n 9; then
        echo "desktop-shots: another run holds $STAGE.lock — waiting for it…" >&2
        flock 9
    fi
else
    echo "desktop-shots: flock not found; do not run two of these at once" >&2
fi
cp "$BIN" "$STAGE/resonance.new"
mv "$STAGE/resonance.new" "$STAGE/resonance"

if [ "$MODE" = record ]; then
    OUT=$DIR
else
    [ -d "$DIR" ] || { echo "desktop-shots: no shots to compare with in $DIR" >&2; exit 1; }
    OUT=$(mktemp -d "${TMPDIR:-/tmp}/desktop-shots-XXXXXX")
fi
mkdir -p "$OUT"

echo "desktop-shots: drawing $(shots | wc -l | tr -d ' ') shots into $OUT" >&2
# A screen far bigger than the window, so the display's pointer (parked in its
# middle) is never over the window; the window opens at the top-left corner.
mkdir -p "$STAGE/home"
env -u WAYLAND_DISPLAY \
    HOME="$STAGE/home" TMPDIR=/tmp TZ=UTC LANG=C.UTF-8 LC_ALL=C.UTF-8 \
    WINIT_X11_SCALE_FACTOR=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe \
    RUST_BACKTRACE=1 \
    xvfb-run -a -s "-screen 0 3840x2160x24 -nolisten tcp" \
    sh "$0" __draw "$OUT" "$STAGE/resonance" "$WORLD"

if [ "$MODE" = record ]; then
    # Smaller files for the repository, the same pixels: Pillow's lossless
    # PNG optimiser, when it is there.
    if python3 -c 'import PIL' >/dev/null 2>&1; then
        python3 -I - "$OUT" <<'PY'
import glob, os, sys
from PIL import Image
for f in sorted(glob.glob(os.path.join(sys.argv[1], "*.png"))):
    if not f.endswith("_diff.png"):
        Image.open(f).save(f, optimize=True)
PY
    fi
    echo "desktop-shots: wrote $OUT" >&2
    exit 0
fi

# --- compare -------------------------------------------------------------
CHAN=${SHOT_CHANNEL_TOLERANCE:-24}
PIXELS=${SHOT_PIXEL_TOLERANCE:-0}

# Prints the number of changed pixels (or "size AxB vs CxD") and writes the
# diff picture. Pillow first, ImageMagick when Pillow is not there.
count_changed() { # expected actual diff
    if python3 -c 'import PIL' >/dev/null 2>&1; then
        python3 -I - "$1" "$2" "$3" "$CHAN" <<'PY'
import sys
from PIL import Image, ImageChops
expected, actual, diff, chan = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
a = Image.open(expected).convert("RGB")
b = Image.open(actual).convert("RGB")
if a.size != b.size:
    print(f"size {a.size[0]}x{a.size[1]} vs {b.size[0]}x{b.size[1]}")
    sys.exit(0)
d = ImageChops.difference(a, b)
r, g, bl = d.split()
worst = ImageChops.lighter(ImageChops.lighter(r, g), bl)
mask = worst.point(lambda v: 255 if v > chan else 0)
changed = mask.histogram()[255]
if changed:
    dim = Image.blend(b, Image.new("RGB", b.size, (0, 0, 0)), 0.6)
    dim.paste(Image.new("RGB", b.size, (255, 0, 0)), (0, 0), mask)
    dim.save(diff)
print(changed)
PY
    elif command -v compare >/dev/null 2>&1; then
        fuzz=$(( CHAN * 100 / 255 ))
        n=$(compare -metric AE -fuzz "${fuzz}%" "$1" "$2" "$3" 2>&1 >/dev/null || true)
        echo "${n%% *}"
    else
        echo "desktop-shots: need python3 with Pillow, or ImageMagick, to compare" >&2
        exit 1
    fi
}

status=0
for s in $(shots); do
    f=$(file_of "$s")
    name=${f%.png}
    if [ ! -f "$DIR/$f" ]; then
        echo "NEW      $f (not in $DIR)"
        status=1
        continue
    fi
    if [ ! -f "$OUT/$f" ]; then
        echo "MISSING  $f (not drawn)"
        status=1
        continue
    fi
    n=$(count_changed "$DIR/$f" "$OUT/$f" "$OUT/${name}_diff.png")
    case "$n" in
        size*) echo "DIFFERS  $f — $n"; status=1 ;;
        *)
            if [ "$n" -gt "$PIXELS" ]; then
                echo "DIFFERS  $f — $n pixels changed (see $OUT/${name}_diff.png)"
                status=1
            else
                echo "same     $f"
                rm -f "$OUT/${name}_diff.png"
            fi
            ;;
    esac
done
for f in "$DIR"/*.png; do
    [ -e "$f" ] || continue
    b=$(basename "$f")
    case "$b" in *_diff.png) continue ;; esac
    shots | while read -r s; do [ "$(file_of "$s")" = "$b" ] && echo yes; done | grep -q yes ||
        echo "EXTRA    $b (in $DIR, not a shot any more)"
done

for scene in $UNSHOT; do
    echo "UNSHOT   $scene (the binary opens it; no shot draws it)"
    status=1
done

echo "desktop-shots: fresh shots in $OUT" >&2
if [ "$MODE" = verify ] && [ $status -ne 0 ]; then
    echo "desktop-shots: some shots differ from $DIR" >&2
    exit 1
fi
[ $status -eq 0 ] && echo "desktop-shots: every shot matches $DIR" >&2
exit 0
