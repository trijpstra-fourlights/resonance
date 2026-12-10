package com.resonance.music

/**
 * This build's own version, in one place.
 *
 * Every copy of Resonance carries the same number: the desktop program reads it
 * from its `Cargo.toml` (`src/version.rs`), the Windows copy is built from that
 * same source, and this phone build states it here and in `build.gradle.kts`.
 * When one copy gains something, the number moves for all of them, so "which
 * build am I holding?" is answered the same way wherever it is asked.
 *
 * The release notes for it are the desktop build's `CHANGELOG.md`, which travels
 * inside the desktop program and is readable with `--version-history`.
 *
 * What this copy must keep is written down in `app/FEATURES.md` — the common
 * ground for the desktop program and this app. The desktop's
 * `resonance --feature-check` reads the same list and reports whether this copy
 * still carries each feature, so a feature the person has been given cannot
 * quietly stop being drawn here again. Two already did: the iPod-style picker
 * and the shelf of whole releases on the For you screen.
 */
const val BUILD_NAME = "Resonance"
const val BUILD_VERSION = "1.31.0"

/** What this copy is, in one sentence, for the About card. */
const val BUILD_SUMMARY =
    "the same taste engine, rarity-weighted Meilisearch-style index and " +
        "whole-release suggestion shelf as the desktop copy, in a phone app that " +
        "also answers Android Auto. Since 1.22.0 it carries every feature the " +
        "desktop copy has — the row menus, the queue in the open, the For you " +
        "pages, songs kept on disk and the search brakes — so no copy is behind " +
        "another, which is what the person asked for."
