package com.resonance.music.play

/**
 * Where a track picked in the car came from, so that it plays **with the rest
 * of its list** instead of on its own.
 *
 * The person's report of 2026-12-15 (translated from Dutch): *"In Android Auto
 * I can only play/pause and go +10 / -10 seconds. Not to the next or previous
 * track."* The cause: a car hands the session the one row that was pressed
 * (`playFromMediaId`), Media3 turns that into a queue of one, and a queue of
 * one has no next item — so the dashboard has no skip button to draw. The
 * phone never had this problem: its own screens always queue the whole list
 * (`ui/Playback.kt` `play(songs, startIndex)`).
 *
 * The fix is the phone's own rule, applied in the car: a lone track pressed in
 * a list is queued with **the list it was pressed in**, starting on that
 * track. "The list" is the folder (or search answer) the car last read that
 * held the track — remembered here as the browse tree is served, because the
 * car's request names only the track.
 *
 * Kept free of Android so that the rule is tested on the JVM
 * (`CarQueueTest`); `PlaybackService` feeds it and reads it back.
 */
class CarQueue<T>(
    /** How many remembered rows are kept at most; the oldest folder read goes
     *  first. A car reads a few folders per drive, so this is generous. */
    private val capacity: Int = 2_000,
) {

    /** One list the car has read: where it came from and what it held. */
    data class Context<T>(val parentId: String, val rows: List<T>)

    private val pickedFrom = object : LinkedHashMap<String, Context<T>>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Context<T>>?): Boolean =
            size > capacity
    }

    /** The car has just read [parentId]: every playable row in it ([rows],
     *  in order, keyed by [idOf]) now remembers this list as its own. A later
     *  read of another list holding the same track wins — that is the list
     *  the person was looking at when they pressed it. */
    @Synchronized
    fun remember(parentId: String, rows: List<T>, idOf: (T) -> String) {
        if (rows.isEmpty()) return
        val context = Context(parentId, rows.toList())
        for (row in context.rows) pickedFrom[idOf(row)] = context
    }

    /** What to queue for [picked], started at [startIndex].
     *
     *  Only a request for **one** row is widened, and only when that row's
     *  list is known and holds more than it: a request that already names a
     *  queue (the phone's own screens, a car pressing play on a whole folder)
     *  is left exactly as it was asked. */
    @Synchronized
    fun expand(picked: List<T>, startIndex: Int, idOf: (T) -> String): Expanded<T> {
        val asked = Expanded(picked, startIndex, null)
        if (picked.size != 1) return asked
        val id = idOf(picked.first())
        val context = pickedFrom[id] ?: return asked
        if (context.rows.size < 2) return asked
        val at = context.rows.indexOfFirst { idOf(it) == id }
        if (at < 0) return asked
        return Expanded(context.rows, at, context.parentId)
    }

    /** The queue to play, the row to start on, and the folder it was widened
     *  to ([fromParent] is null when the request was left as asked). */
    data class Expanded<T>(val rows: List<T>, val startIndex: Int, val fromParent: String?)
}
