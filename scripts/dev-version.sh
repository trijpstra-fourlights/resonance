#!/bin/sh
# The version a rolling dev build of main carries.
#
# Every merge to main becomes a downloadable build without committing anything
# back. The number is X.Y.(Z+n):
#
#   X.Y.Z  the [package] version in the root `Cargo.toml` at the commit being
#          built — the version a human last committed for a release;
#   n      how many first-parent commits sit after the commit that set that
#          version. The version-setting commit itself is n=0, the next commit
#          is n=1, and a merge commit counts once (the branch's own commits are
#          not on the first-parent line).
#
# So a fresh release commit stamps exactly its own version, and every later
# merge moves the patch part forward. Nothing is written to the repository: the
# workflow passes the result to `RESONANCE_VERSION=… ./build-all.sh sync`, which
# stamps only the CI workspace.
#
#   scripts/dev-version.sh [rev]     rev defaults to HEAD
#
# The walk needs full history (`fetch-depth: 0` in the workflow). The patch part
# has two digits of room because Android's versionCode is
# major*10000 + minor*100 + patch; above 99 the script fails and asks for a
# release instead of letting two builds collide on a phone.
set -e

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

rev=${1:-HEAD}

# The root [package] version in the Cargo.toml at one commit. Only the first
# top-level `version = "…"` line, which is the package's; dependency versions
# are not at the start of a line.
version_at() {
    git show "$1:Cargo.toml" 2>/dev/null \
        | sed -n 's/^version *= *"\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)".*$/\1/p' \
        | head -1
}

current=$(version_at "$rev")
if [ -z "$current" ]; then
    echo "dev-version: no three-part [package] version at $rev:Cargo.toml" >&2
    exit 1
fi

# How many first-parent commits, starting at rev, still carry this version. The
# earliest one in the walk is the commit that set it, so commits after it =
# matches - 1.
matches=0
for commit in $(git rev-list --first-parent "$rev"); do
    if [ "$(version_at "$commit")" = "$current" ]; then
        matches=$((matches + 1))
    else
        break
    fi
done
after=$((matches - 1))

case "$current" in
    *.*.*) ;;
    *)
        echo "dev-version: '$current' is not a three-part version" >&2
        exit 1
        ;;
esac
major=${current%%.*}
rest=${current#*.}
minor=${rest%%.*}
patch=${rest#*.}
case "$major$minor$patch" in
    *[!0-9]*|"")
        echo "dev-version: '$current' is not made of three numbers" >&2
        exit 1
        ;;
esac

new_patch=$((patch + after))
if [ "$new_patch" -gt 99 ]; then
    echo "dev-version: $major.$minor.$new_patch is beyond the patch cap (99)." >&2
    echo "Cut a release: bump the minor version in Cargo.toml (with a CHANGELOG" >&2
    echo "entry and the matching RELEASES_IN_THE_HISTORY) instead of shipping" >&2
    echo "another dev build." >&2
    exit 1
fi

printf '%s.%s.%s\n' "$major" "$minor" "$new_patch"
