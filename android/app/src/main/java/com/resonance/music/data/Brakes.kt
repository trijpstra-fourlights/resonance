package com.resonance.music.data

/**
 * The brakes on the Qobuz API, so the app does not hammer it — the same four the
 * desktop copy carries in `src/app.rs`, with the same numbers.
 *
 * The person asked for this in as many words on 2026-11-12: "make sure you dont
 * hammer the qobuz api too much, use debounce everywhere and cache results".
 * Three of the four are this rebuild's own design (the original is a client of
 * its own service and has no such brakes to read); they are marked as such in
 * `mechanics.json`. The fourth, the query cache, mirrors the desktop's
 * `REMOTE_CACHE_QUERIES`.
 *
 * * [SEARCH_DEBOUNCE_S] — the live catalogue search waits for the typing to
 *   stop before it asks. One keystroke is not one request.
 * * [MIN_REMOTE_QUERY] — a query shorter than this is answered locally only;
 *   two characters is where a prefix starts meaning something.
 * * [REMOTE_CACHE_QUERIES] — a query already fetched is answered from what is
 *   already here, and the kept replies are capped so a long session cannot grow
 *   without end.
 * * [UPSTREAM_MIN_GAP_S] — the "new music from Qobuz" pull is not repeated
 *   inside this many seconds, however many times the button is pressed.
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

    /** The desktop's `UPSTREAM_MIN_GAP_S`: the least gap between two pulls. */
    const val UPSTREAM_MIN_GAP_S = 30L
}
