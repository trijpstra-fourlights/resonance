package com.resonance.music.data

import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.taste.classifyListen
import com.resonance.music.taste.ffi.ListenOutcome
import com.resonance.music.taste.key
import com.resonance.music.taste.localHourOf
import org.json.JSONObject
import java.util.TimeZone

/**
 * The play log's rows, as plain JSON: how one is written, how a finished play's
 * **outcome** lands on it, and how it is read back into a [PlayEvent].
 *
 * Kept apart from [Store] and [Repository] (which need an Android `Context`) so
 * the rules run on the JVM in `PlayLogTest`. Added 2026-12-14 for the person's
 * report (translated from Dutch): *"the goal is to get as few skips etc. from
 * the user as possible, and to have the taste playlists played as often as
 * possible."* Before it, the phone could not tell a skip at all:
 * `PlaybackService.onMediaItemTransition` read the position of the item it had
 * just *moved to*, so almost every row said `completed = false`, and a skip
 * counted as a lighter liking.
 *
 * A row is `{qid, at, completed, source}` as it has always been, plus
 *
 *  * `skipped: true` — only when the play was a skip, so an old row and a
 *    never-skipped new row read the same;
 *  * `outcome` — `completed` / `partial` / `skipped` (the desktop play log's own
 *    words), written when the play **ended**. A row without it is a play whose
 *    end was never seen (a start row the app wrote, or a row written before
 *    2026-12-14); it reads as before.
 *
 * The local hour of a play is never stored: it is derived from `at` (wall-clock
 * epoch ms) in this phone's time zone when the log is read.
 */
object PlayLog {

    /** How much older than the play itself a start row may be and still be
     *  "this play's" row: the position the player reports leaves out the time
     *  the track sat paused, so the start row can be older than `now − heard`.
     *  Half an hour of pause is allowed; a start row older than that is
     *  another play, and the outcome is written as a row of its own. This
     *  rebuild's own choice, estimated. */
    const val START_ROW_SLACK_MS = 30 * 60_000L

    /** One row: `{qid, at, completed, source}`, plus `skipped` only when true.
     *  A skipped row is never also completed. */
    fun row(
        qid: String,
        at: Long,
        completed: Boolean,
        source: PlaySource,
        skipped: Boolean = false
    ): JSONObject = JSONObject()
        .put("qid", qid)
        .put("at", at)
        .put("completed", completed && !skipped)
        .put("source", source.name)
        .apply { if (skipped) put("skipped", true) }

    /**
     * A play of [qid] ended after [listenedS] seconds of a [durationS]-second
     * track (0 = unknown): classify it with the shared engine's rule
     * ([classifyListen]) and write the outcome into [rows].
     *
     * When the screen started this play it already wrote a **start row** (the
     * For you page's `SUGGESTION` row, a library album's `LIBRARY` row): the
     * newest row of this track, with no outcome yet, not a library seed, and no
     * older than the play plus [START_ROW_SLACK_MS]. The outcome lands on that
     * row, so one play is one row and keeps the source it was started from.
     * Otherwise (the next track of a queue, a play started from the car) a row
     * of its own is appended, dated when the play began, with [source].
     *
     * Returns the outcome.
     */
    fun recordOutcome(
        rows: MutableList<JSONObject>,
        qid: String,
        listenedS: Int,
        durationS: Int,
        nowMs: Long,
        source: PlaySource
    ): ListenOutcome {
        val outcome = classifyListen(listenedS.coerceAtLeast(0), durationS.coerceAtLeast(0))
        val completed = outcome == ListenOutcome.COMPLETED
        val skipped = outcome == ListenOutcome.SKIPPED
        val heardMs = listenedS.coerceAtLeast(0) * 1000L
        val since = nowMs - heardMs - START_ROW_SLACK_MS
        val start = rows.lastOrNull { it.optString("qid") == qid }?.takeIf {
            !it.has("outcome") &&
                it.optString("source") != PlaySource.LIBRARY_SEED.name &&
                it.optLong("at", 0L) >= since
        }
        if (start != null) {
            start.put("completed", completed)
            if (skipped) start.put("skipped", true) else start.remove("skipped")
            start.put("outcome", outcome.key())
        } else {
            rows.add(row(qid, nowMs - heardMs, completed, source, skipped).put("outcome", outcome.key()))
        }
        return outcome
    }

    /** One stored row as the engine reads it, for the catalogue record
     *  [songId]. A row without `completed` is a completed play (the log's
     *  oldest rows); `skipped` defaults to false; the local hour comes from
     *  `at` in [zone], and a library seed (whose `at` is made up) has none. */
    fun toEvent(o: JSONObject, songId: Int, nowMs: Long, zone: TimeZone = TimeZone.getDefault()): PlayEvent {
        val at = o.optLong("at", nowMs)
        val source = runCatching { PlaySource.valueOf(o.optString("source")) }
            .getOrDefault(PlaySource.LIBRARY)
        val skipped = o.optBoolean("skipped", false)
        return PlayEvent(
            songId = songId,
            ageS = ((nowMs - at) / 1000).coerceAtLeast(0),
            completed = o.optBoolean("completed", true) && !skipped,
            source = source,
            skipped = skipped,
            localHour = if (source == PlaySource.LIBRARY_SEED || !o.has("at")) null else localHourOf(at, zone)
        )
    }
}
