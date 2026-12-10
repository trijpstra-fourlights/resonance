#!/bin/sh
# Test the two release scripts without touching the real repository's history.
#
# `dev-version.sh` decides the rolling dev version from first-parent commits, so
# its test builds a throwaway repository in a temporary folder with a known
# shape and asks the script what it would stamp there. `release-notes.sh` is
# asked for a real section of this project's `CHANGELOG.md`.
#
#   sh scripts/test-dev-version.sh
#
# Run from anywhere. Nothing under version control is changed.
set -e

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail() {
    echo "test-dev-version: $*" >&2
    exit 1
}

write_version() {
    printf '[package]\nname = "x"\nversion = "%s"\n' "$1" > Cargo.toml
}

assert_version() {
    got=$(sh scripts/dev-version.sh)
    [ "$got" = "$1" ] || fail "expected $1, got '$got'"
}

# ---------------------------------------------------------------------------
# A throwaway repository whose history has a known number of commits after the
# commit that set the version.
# ---------------------------------------------------------------------------
repo="$tmp/repo"
mkdir -p "$repo/scripts"
cp "$HERE/dev-version.sh" "$repo/scripts/dev-version.sh"
cd "$repo"
git init -q -b main
git config user.email test@example.invalid
git config user.name Test

# The version-setting commit itself is n=0.
write_version 1.2.3
git add Cargo.toml
git commit -qm "version 1.2.3"
assert_version 1.2.3

# Two commits after it: 1.2.3 + 2.
printf 'one\n' > one.txt
git add one.txt
git commit -qm one
printf 'two\n' > two.txt
git add two.txt
git commit -qm two
assert_version 1.2.5

# A merge commit counts once on the first-parent line; the branch's own commit
# is not on that line and must not count.
git checkout -q -b topic
printf 'topic\n' > topic.txt
git add topic.txt
git commit -qm topic
git checkout -q main
git merge -q --no-ff -m "merge topic" topic
assert_version 1.2.6

# A new version resets the count: the bump commit is n=0 again.
write_version 1.3.0
git add Cargo.toml
git commit -qm "version 1.3.0"
vcommit=$(git rev-parse HEAD)
assert_version 1.3.0
# The optional revision argument is how the PR version guard asks what main's
# dev version is without checking main out.
got=$(sh scripts/dev-version.sh "$vcommit")
[ "$got" = "1.3.0" ] || fail "expected 1.3.0 at the version commit, got '$got'"
printf 'three\n' > three.txt
git add three.txt
git commit -qm three
assert_version 1.3.1

# The store number has room for only two patch digits: 1.2.99 + 1 must fail.
write_version 1.2.99
git add Cargo.toml
git commit -qm "version 1.2.99"
assert_version 1.2.99
printf 'cap\n' > cap.txt
git add cap.txt
git commit -qm cap
if sh scripts/dev-version.sh >/dev/null 2>&1; then
    fail "patch above 99 must fail instead of printing a version"
fi

# A version that is not three numbers is refused rather than guessed at.
write_version 1.2
git add Cargo.toml
git commit -qm "bad version"
if sh scripts/dev-version.sh >/dev/null 2>&1; then
    fail "an unparsable version must fail"
fi

# ---------------------------------------------------------------------------
# The release notes are one CHANGELOG section, and only that section.
# ---------------------------------------------------------------------------
cd "$ROOT"
notes=$(sh scripts/release-notes.sh 1.31.0)
printf '%s\n' "$notes" | grep -q '^## 1\.31\.0 ' \
    || fail "release-notes.sh did not start at the 1.31.0 heading"
printf '%s\n' "$notes" | grep -q 'recommender as a library' \
    || fail "release-notes.sh did not include the 1.31.0 body"
if printf '%s\n' "$notes" | grep -q '^## 1\.30\.0 '; then
    fail "release-notes.sh ran into the next release"
fi
if sh scripts/release-notes.sh 9.99.99 >/dev/null 2>&1; then
    fail "release-notes.sh must fail when the version is absent"
fi

echo "dev-version and release-notes: all cases pass"
