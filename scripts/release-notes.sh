#!/bin/sh
# Print one release's section of CHANGELOG.md, for a GitHub release's notes.
#
# The changelog is written by hand, one `## X.Y.Z — YYYY-MM-DD — Title` heading
# per release (the separator is an em dash, U+2014). This prints that heading
# and everything after it up to the next `## ` heading, and nothing else.
#
#   scripts/release-notes.sh 1.31.0            the 1.31.0 section
#   scripts/release-notes.sh v1.31.0           the same (a leading v is ignored)
#
# Exits non-zero when the version has no section, so a tagged release cannot be
# published with empty notes.
set -e

if [ $# -ne 1 ]; then
    echo "usage: $0 <version>" >&2
    exit 2
fi

version=${1#v}
CHANGELOG=$(cd "$(dirname "$0")/.." && pwd)/CHANGELOG.md

if [ ! -f "$CHANGELOG" ]; then
    echo "release-notes: $CHANGELOG does not exist" >&2
    exit 1
fi

awk -v want="$version" '
    BEGIN { emitting = 0; found = 0 }
    /^## / {
        if (emitting) exit
        heading = $0
        sub(/^## /, "", heading)
        split(heading, parts, " ")
        if (parts[1] == want) {
            emitting = 1
            found = 1
            print
            next
        }
    }
    emitting { print }
    END { if (!found) exit 1 }
' "$CHANGELOG"
