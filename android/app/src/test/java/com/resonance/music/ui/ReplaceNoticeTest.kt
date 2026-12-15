package com.resonance.music.ui

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * What the notice says after Replace suggestion, pinned without a device. It
 * used to say "waved away — another suggestion takes its place" every time:
 * the wave-off gesture went on 2026-11-13, and when the shelf had nothing left
 * to offer, nothing took the record's place. [replacedNotice] says "replaced"
 * (the button's own word) and tells the two cases apart where the record was
 * shown: on the wheel (the top [com.resonance.music.taste.ALBUM_DIAL_SIZE]) or
 * further down the album shelf.
 */
class ReplaceNoticeTest {

    private val takes = "“Night Shift” replaced — another suggestion takes its place"
    private val none = "“Night Shift” replaced — no other suggestion yet"

    @Test
    fun aFullWheelStaysFullFromTheShelfBehindIt() {
        // the 6th release moves up onto the wheel: something took its place
        assertEquals(takes, replacedNotice("Night Shift", 2, listOf(1, 2, 3, 4, 5, 6, 7, 8), listOf(1, 3, 4, 5, 6, 7, 8)))
    }

    @Test
    fun aNewReleaseComingInTakesItsPlace() {
        assertEquals(takes, replacedNotice("Night Shift", 2, listOf(1, 2, 3, 4, 5), listOf(1, 3, 9, 4, 5)))
    }

    @Test
    fun aWheelWithNothingBehindItSaysSo() {
        assertEquals(none, replacedNotice("Night Shift", 2, listOf(1, 2, 3, 4, 5), listOf(1, 3, 4, 5)))
    }

    @Test
    fun aCardFurtherDownTheShelfCountsTheWholeShelf() {
        assertEquals(none, replacedNotice("Night Shift", 7, listOf(1, 2, 3, 4, 5, 6, 7, 8), listOf(1, 2, 3, 4, 5, 6, 8)))
        assertEquals(takes, replacedNotice("Night Shift", 7, listOf(1, 2, 3, 4, 5, 6, 7, 8), listOf(1, 2, 3, 4, 5, 6, 8, 9)))
    }

    /** The sample library ranks no whole release at all: nothing was on the
     *  shelf and nothing is, so nothing took the record's place. */
    @Test
    fun anEmptyShelfHasNothingToOffer() {
        assertEquals(none, replacedNotice("Night Shift", 2, emptyList(), emptyList()))
    }
}
