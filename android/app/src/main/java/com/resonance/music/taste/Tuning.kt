package com.resonance.music.taste

/**
 * Every knob of the suggestion engine in one place, so a whole way of listening
 * can be saved, named, handed to somebody else and switched between.
 *
 * Each field's default is exactly the constant the engine used before this
 * existed, so a fresh [Tuning] changes nothing about the suggestions; a person
 * moves the ones they care about. The desktop build carries this same set (its
 * `taste::Tuning`), and the two are kept field for field the same, so a
 * template exported from one copy reads into the other.
 */
data class Tuning(
    /** The share of a batch drawn from outside the taste profile. */
    val explorationShare: Float = EXPLORATION_SHARE,
    /** How hard a track already played is pushed down, × its item rating / ceiling. */
    val alreadyPlayedPenalty: Float = ALREADY_PLAYED_PENALTY,
    /** Bonus for a candidate whose artist or genre is unfamiliar. */
    val noveltyWeight: Float = NOVELTY_WEIGHT,
    /** Redundancy subtracted between two picks already made (the diversity pass). */
    val diversityWeight: Float = DIVERSITY_WEIGHT,
    /** Bonus for a track from the upstream (`album/suggest` / radio) source. */
    val upstreamTrackBonus: Float = UPSTREAM_NOVELTY_WEIGHT,
    /** Hard ceiling on how many tracks by one artist a batch may hold. */
    val maxPerArtist: Int = MAX_PER_ARTIST,
    /** How hard a release whose tracks are worn out is pushed down the album shelf. */
    val albumAlreadyPlayedPenalty: Float = ALBUM_ALREADY_PLAYED_PENALTY,
    /** Bonus for a release the account does not hold — the point of a discovery shelf. */
    val albumUpstreamBonus: Float = ALBUM_UPSTREAM_BONUS,
    /** The most releases by one artist an album batch may hold. */
    val maxAlbumsPerArtist: Int = MAX_ALBUMS_PER_ARTIST,
    /** Offer **EPs** on the album shelf beside the albums. Qobuz's own
     *  `release_type` still decides what an EP is; singles are never offered
     *  either way. Off by default. */
    val includeEpsInAlbums: Boolean = false,
    /** On the *track* shelf, present a new-discovery suggestion as the whole
     *  release it came from — so one suggestion is something to listen to for an
     *  hour rather than a single song. Tracks the account already holds stay
     *  tracks. On by default. */
    val albumLevelNewDiscoveries: Boolean = true,
    /** The most of a batch (and of the album shelf) that may be music the
     *  account already holds, 0..1 — the engine's [LIBRARY_SHARE], a quarter.
     *  Added 2026-12-14: the person reported that the taste list "still
     *  suggests a lot from my saved albums/tracks". The cap is lifted only when
     *  the catalogue has too little else, so a batch is never short. The
     *  desktop's `taste::Tuning::library_share`. */
    val libraryShare: Float = LIBRARY_SHARE,
    /** How much a batch's order follows smooth transitions from one track to
     *  the next against the raw score rank, 0..1 — the engine's [FLOW_WEIGHT].
     *  0 keeps the score order. Added 2026-12-14 for the same report ("I want
     *  it to have a better 'flow'"). The desktop's `taste::Tuning::flow`. */
    val flow: Float = FLOW_WEIGHT,
    /** Maximum share of a discovery batch that may come from already-known
     *  artists, 0..1 — the engine's [KNOWN_ARTIST_SHARE] (0.25 by default,
     *  ensuring ≥75% brand-new artists when candidates exist). Lifted only
     *  when the pool has too few new artists. The desktop's
     *  `taste::Tuning::known_artist_share`. */
    val knownArtistShare: Float = KNOWN_ARTIST_SHARE
) {
    /** The stretch share, clamped the way the slider and the engine expect it. */
    fun share(): Float = explorationShare.coerceIn(0f, 1f)

    companion object {
        /** One knob a slider shows: its label, how to read it, how to write it
         *  back, and the range the slider covers. */
        data class Knob(
            val label: String,
            val get: (Tuning) -> Float,
            val set: (Tuning, Float) -> Tuning,
            val range: ClosedFloatingPointRange<Float>
        )

        /** The knobs a slider shows, in the order they are shown. */
        val KNOBS: List<Knob> = listOf(
            Knob("Stretch share", { t -> t.explorationShare }, { t, v -> t.copy(explorationShare = v) }, 0f..1f),
            Knob("Already-played penalty", { t -> t.alreadyPlayedPenalty }, { t, v -> t.copy(alreadyPlayedPenalty = v) }, 0f..1f),
            Knob("Novelty bonus", { t -> t.noveltyWeight }, { t, v -> t.copy(noveltyWeight = v) }, 0f..1f),
            Knob("Diversity weight", { t -> t.diversityWeight }, { t, v -> t.copy(diversityWeight = v) }, 0f..1f),
            Knob("New-to-you track bonus", { t -> t.upstreamTrackBonus }, { t, v -> t.copy(upstreamTrackBonus = v) }, 0f..1f),
            Knob("Album already-played penalty", { t -> t.albumAlreadyPlayedPenalty }, { t, v -> t.copy(albumAlreadyPlayedPenalty = v) }, 0f..1f),
            Knob("New-to-you album bonus", { t -> t.albumUpstreamBonus }, { t, v -> t.copy(albumUpstreamBonus = v) }, 0f..1f),
            Knob("Library share", { t -> t.libraryShare }, { t, v -> t.copy(libraryShare = v) }, 0f..1f),
            Knob("Flow", { t -> t.flow }, { t, v -> t.copy(flow = v) }, 0f..1f)
        )
    }
}

/** One named way of listening: a full set of engine settings under a name. */
data class ShelfTemplate(
    val name: String,
    /** A sentence on what this template does, shown beside the name. */
    val note: String = "",
    val tuning: Tuning = Tuning()
)

/**
 * The templates a fresh copy starts with, so "switch between a few and try them
 * out" is possible the moment the app opens. All three are ordinary templates:
 * editing, deleting or overwriting them loses nothing special.
 */
fun starterTemplates(): List<ShelfTemplate> = listOf(
    ShelfTemplate(
        name = "Balanced",
        note = "the defaults — half of each batch is a stretch, albums only, a new " +
            "discovery on the track shelf offered as its whole release",
        tuning = Tuning()
    ),
    ShelfTemplate(
        name = "Adventurous",
        note = "most of each batch from outside your profile, a heavier new-to-you " +
            "bonus, EPs allowed on the album shelf",
        tuning = Tuning(
            explorationShare = 0.85f,
            noveltyWeight = 0.50f,
            alreadyPlayedPenalty = 0.65f,
            upstreamTrackBonus = 0.85f,
            albumUpstreamBonus = 0.85f,
            albumLevelNewDiscoveries = true,
            includeEpsInAlbums = true
        )
    ),
    ShelfTemplate(
        name = "Comfortable",
        note = "mostly what you already like, a lighter new-to-you bonus, single " +
            "tracks kept single on the track shelf",
        tuning = Tuning(
            explorationShare = 0.15f,
            noveltyWeight = 0.20f,
            alreadyPlayedPenalty = 0.40f,
            upstreamTrackBonus = 0.40f,
            albumUpstreamBonus = 0.40f,
            albumLevelNewDiscoveries = false,
            includeEpsInAlbums = false
        )
    )
)

/**
 * What the For you screen offers, in the order it offers them.
 *
 * The wheel comes first on purpose: the picker is one gesture from music and it
 * is the feature the person asked for, then asked for back after it stopped
 * being drawn. This list is what the screen draws its section labels from, so
 * the order is stated once — and `ShelfAndSettingsTest` pins it.
 */
val FOR_YOU_SECTIONS = listOf(
    "Quick pick",
    "Albums for you",
    "Picks",
    "Stations",
    "Made for you"
)

/** One line a screen can show for a template. */
fun summarize(t: ShelfTemplate): String {
    val set = t.tuning
    return buildString {
        append("stretch ${(set.share() * 100).toInt()}%, ")
        append(if (set.includeEpsInAlbums) "EPs on the album shelf, " else "albums only, ")
        append(if (set.albumLevelNewDiscoveries) "new discoveries as whole releases" else "new discoveries as single tracks")
        append(", at most ${set.maxPerArtist} tracks / ${set.maxAlbumsPerArtist} release per artist")
    }
}
