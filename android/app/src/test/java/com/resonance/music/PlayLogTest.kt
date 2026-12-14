package com.resonance.music

import com.resonance.music.data.PlayLog
import com.resonance.music.model.PlaySource
import com.resonance.music.taste.classifyListen
import com.resonance.music.taste.ffi.ListenOutcome
import com.resonance.music.taste.key
import com.resonance.music.taste.localHourOf
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.TimeZone

/**
 * The phone's play log learns what a play turned out to be (2026-12-14).
 *
 * The person's report: "the goal is to get as few skips etc. from the user as
 * possible, and to have the taste playlists played as often as possible". The
 * phone used to read the position of the track it had just moved *to*, so a
 * skip was never seen; now `PlaybackService` keeps what was heard of the track
 * it left, `classifyListen` (the shared engine's rule) decides, and these rows
 * carry the answer. No device, no network: plain JSON rows.
 */
class PlayLogTest {

    private val utc: TimeZone = TimeZone.getTimeZone("UTC")

    /** 2026-12-14 08:30:00 UTC. */
    private val now = 1_797_237_000_000L

    @Test
    fun the_phone_classifies_a_listen_with_the_engines_rule() {
        assertEquals(ListenOutcome.SKIPPED, classifyListen(10, 300))
        assertEquals(ListenOutcome.SKIPPED, classifyListen(149, 300))
        assertEquals(ListenOutcome.PARTIAL, classifyListen(150, 300))
        assertEquals(ListenOutcome.COMPLETED, classifyListen(255, 300))
        assertEquals(ListenOutcome.COMPLETED, classifyListen(290, 300))
        // a 40-second interlude heard to its end is not a 30-second skip
        assertEquals(ListenOutcome.COMPLETED, classifyListen(31, 40))
        // with no duration: four minutes is completed, under thirty a skip
        assertEquals(ListenOutcome.COMPLETED, classifyListen(240, 0))
        assertEquals(ListenOutcome.PARTIAL, classifyListen(60, 0))
        assertEquals(ListenOutcome.SKIPPED, classifyListen(5, 0))
        assertEquals("skipped", ListenOutcome.SKIPPED.key())
        assertEquals("completed", ListenOutcome.COMPLETED.key())
        assertEquals("partial", ListenOutcome.PARTIAL.key())
    }

    @Test
    fun a_skip_lands_on_the_row_the_screen_wrote_when_the_play_began() {
        // the For you page wrote a SUGGESTION start row twenty seconds ago
        val rows = mutableListOf(
            PlayLog.row("older", now - 3_600_000, true, PlaySource.LIBRARY),
            PlayLog.row("q1", now - 20_000, false, PlaySource.SUGGESTION)
        )
        val outcome = PlayLog.recordOutcome(rows, "q1", 20, 300, now, PlaySource.LIBRARY)
        assertEquals(ListenOutcome.SKIPPED, outcome)
        assertEquals("one play is one row", 2, rows.size)
        val row = rows[1]
        assertTrue(row.getBoolean("skipped"))
        assertFalse(row.getBoolean("completed"))
        assertEquals("skipped", row.getString("outcome"))
        assertEquals("the start row keeps its taste source", "SUGGESTION", row.getString("source"))
    }

    @Test
    fun a_play_with_no_start_row_gets_a_row_of_its_own_dated_when_it_began() {
        val rows = mutableListOf(PlayLog.row("q1", now - 3_600_000, true, PlaySource.LIBRARY))
        // q1 played again, the next track of a taste queue: no fresh start row
        val outcome = PlayLog.recordOutcome(rows, "q1", 290, 300, now, PlaySource.SUGGESTION)
        assertEquals(ListenOutcome.COMPLETED, outcome)
        assertEquals(2, rows.size)
        val row = rows[1]
        assertEquals("q1", row.getString("qid"))
        assertEquals(now - 290_000, row.getLong("at"))
        assertTrue(row.getBoolean("completed"))
        assertFalse(row.has("skipped"))
        assertEquals("SUGGESTION", row.getString("source"))
        assertEquals("completed", row.getString("outcome"))
        // the old row, an hour older than the play, was not touched
        assertFalse(rows[0].has("outcome"))
    }

    @Test
    fun an_outcome_is_written_once_and_a_seed_is_never_a_start_row() {
        val rows = mutableListOf(
            PlayLog.row("seed", now - 60_000, false, PlaySource.LIBRARY_SEED),
            PlayLog.row("q1", now - 200_000, false, PlaySource.LIBRARY)
        )
        PlayLog.recordOutcome(rows, "seed", 10, 200, now, PlaySource.LIBRARY)
        assertEquals("a seed row is not this play", 3, rows.size)
        assertFalse(rows[0].has("outcome"))

        PlayLog.recordOutcome(rows, "q1", 180, 200, now, PlaySource.LIBRARY)
        assertEquals(3, rows.size)
        assertEquals("completed", rows[1].getString("outcome"))
        // a second outcome for the same track is a second play
        PlayLog.recordOutcome(rows, "q1", 5, 200, now + 10_000, PlaySource.LIBRARY)
        assertEquals(4, rows.size)
        assertEquals("completed", rows[1].getString("outcome"))
        assertEquals("skipped", rows[3].getString("outcome"))
    }

    @Test
    fun a_row_reads_back_with_its_skip_and_the_hour_it_was_played() {
        val skipped = PlayLog.row("q1", now - 60_000, true, PlaySource.SUGGESTION, skipped = true)
        assertFalse("a skipped row is never completed", skipped.getBoolean("completed"))
        val e = PlayLog.toEvent(skipped, 7, now, utc)
        assertEquals(7, e.songId)
        assertEquals(60L, e.ageS)
        assertTrue(e.skipped)
        assertFalse(e.completed)
        assertEquals(PlaySource.SUGGESTION, e.source)
        assertEquals(8, e.localHour)
        assertEquals(localHourOf(now - 60_000, utc), e.localHour)

        // a row written before 2026-12-14: completed by default, never skipped
        val old = JSONObject().put("qid", "q2").put("at", now - 7_200_000).put("source", "LIBRARY")
        val o = PlayLog.toEvent(old, 3, now, utc)
        assertTrue(o.completed)
        assertFalse(o.skipped)
        assertEquals(6, o.localHour)

        // a library seed's time is made up: no hour
        val seed = PlayLog.row("q3", now - 3_600_000, false, PlaySource.LIBRARY_SEED)
        assertNull(PlayLog.toEvent(seed, 4, now, utc).localHour)
    }
}
