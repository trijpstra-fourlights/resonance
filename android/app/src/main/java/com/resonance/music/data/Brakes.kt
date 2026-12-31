package com.resonance.music.data

/**
 * The brakes on the Qobuz API and the unified "Refresh all" action, matching
 * the desktop copy in `src/app.rs` with the exact same numbers.
 *
 * The person asked for this in as many words on 2026-11-12: "make sure you dont
 * hammer the qobuz api too much, use debounce everywhere and cache results".
 * These are this rebuild's own design (marked `estimated` in `mechanics.json`).
 */
object Brakes {
    /** The shared `DEFAULT_DEBOUNCE_MS` (300 ms): the same wait as the desktop. */
    const val SEARCH_DEBOUNCE_MS = 300L

    /** The desktop's `SEARCH_DEBOUNCE_S`, as the seconds it is written in there. */
    const val SEARCH_DEBOUNCE_S = 0.3

    /** The desktop's `MIN_REMOTE_QUERY`. */
    const val MIN_REMOTE_QUERY = 2

    /** The desktop's `REMOTE_CACHE_QUERIES`: how many replies are kept. */
    const val REMOTE_CACHE_QUERIES = 32

    /** The desktop's `UPSTREAM_MIN_GAP_S`: the least gap between two pulls (45 s). */
    const val UPSTREAM_MIN_GAP_S = 45L

    /** Minimum wait between two consecutive "Refresh all" taps (500 ms). */
    const val REFRESH_DEBOUNCE_MS = 500L

    /** Minimum unshown fresh upstream tracks before background top-up triggers. */
    const val UNSHOWN_TRACK_FLOOR = 250

    /** Minimum unshown fresh upstream albums before background top-up triggers. */
    const val UNSHOWN_ALBUM_FLOOR = 60

    /** Maximum age (6 hours) of the last upstream pull before background top-up triggers. */
    const val UPSTREAM_TOPUP_MAX_AGE_S = 6L * 3_600L

    /** Pure, clock-injected decision for whether a budgeted background top-up should run. */
    fun shouldBackgroundTopUp(
        unshownTracks: Int,
        unshownAlbums: Int,
        lastPullAgeS: Long?,
        sinceLastAttemptS: Long?,
        inFlight: Boolean
    ): Boolean {
        if (inFlight) return false
        if (sinceLastAttemptS != null && sinceLastAttemptS < UPSTREAM_MIN_GAP_S) return false
        return unshownTracks < UNSHOWN_TRACK_FLOOR ||
            unshownAlbums < UNSHOWN_ALBUM_FLOOR ||
            lastPullAgeS == null ||
            lastPullAgeS > UPSTREAM_TOPUP_MAX_AGE_S
    }

    /** Quiet non-yanking status line shown when background discoveries land. */
    fun formatTopUpReady(count: Int): String = when {
        count <= 0 -> ""
        count == 1 -> "1 new discovery ready for your next Refresh all"
        else -> "$count new discoveries ready for your next Refresh all"
    }
}
