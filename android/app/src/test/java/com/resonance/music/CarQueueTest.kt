package com.resonance.music

import com.resonance.music.play.CarQueue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * A track pressed in the car plays with the rest of its list, so the dashboard
 * has a next and a previous track to offer (the person's report of
 * 2026-12-15: only play/pause and ±10 s were there). See `play/CarQueue.kt`.
 */
class CarQueueTest {

    private fun queue() = CarQueue<String>()
    private val id: (String) -> String = { it }

    @Test
    fun aLoneTrackPressedInAListIsQueuedWithThatListFromWhereItWasPressed() {
        val q = queue()
        q.remember("album:7", listOf("track:a", "track:b", "track:c"), id)

        val out = q.expand(listOf("track:b"), 0, id)

        assertEquals(listOf("track:a", "track:b", "track:c"), out.rows)
        assertEquals("starts on the pressed track", 1, out.startIndex)
        assertEquals("album:7", out.fromParent)
    }

    @Test
    fun aRequestThatAlreadyNamesAQueueIsLeftAsAsked() {
        // the phone's own screens, or a car pressing play on a whole folder
        val q = queue()
        q.remember("album:7", listOf("track:a", "track:b", "track:c"), id)

        val out = q.expand(listOf("track:c", "track:a"), 1, id)

        assertEquals(listOf("track:c", "track:a"), out.rows)
        assertEquals(1, out.startIndex)
        assertNull(out.fromParent)
    }

    @Test
    fun aTrackFromNoKnownListIsLeftAsAsked() {
        val out = queue().expand(listOf("track:z"), 0, id)
        assertEquals(listOf("track:z"), out.rows)
        assertNull(out.fromParent)
    }

    @Test
    fun aListOfOneIsNotWidened() {
        val q = queue()
        q.remember("radio:1", listOf("track:a"), id)
        assertNull(q.expand(listOf("track:a"), 0, id).fromParent)
    }

    @Test
    fun theListReadLastWinsForATrackInTwoLists() {
        val q = queue()
        q.remember("album:7", listOf("track:a", "track:b"), id)
        q.remember("recent", listOf("track:x", "track:b", "track:y"), id)

        val out = q.expand(listOf("track:b"), 0, id)

        assertEquals("recent", out.fromParent)
        assertEquals(listOf("track:x", "track:b", "track:y"), out.rows)
        assertEquals(1, out.startIndex)
    }

    @Test
    fun theOldestRememberedRowsGoFirstPastTheCapacity() {
        val q = CarQueue<String>(capacity = 3)
        q.remember("one", listOf("track:a", "track:b"), id)
        q.remember("two", listOf("track:c", "track:d"), id)

        // four rows remembered, capacity three: track:a (the oldest) is gone
        assertNull(q.expand(listOf("track:a"), 0, id).fromParent)
        assertEquals("two", q.expand(listOf("track:d"), 0, id).fromParent)
    }
}
