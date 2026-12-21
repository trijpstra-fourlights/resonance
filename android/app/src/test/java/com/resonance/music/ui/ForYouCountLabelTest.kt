package com.resonance.music.ui

import org.junit.Assert.assertEquals
import org.junit.Test

/** The words beside the For you title: a count with its unit, one or many. */
class ForYouCountLabelTest {
    @Test
    fun theCountCarriesItsUnit() {
        assertEquals("0 tracks", forYouCountLabel(0))
        assertEquals("1 track", forYouCountLabel(1))
        assertEquals("28 tracks", forYouCountLabel(28))
    }

    @Test
    fun aScreenReaderHearsWhatTheTracksAre() {
        assertEquals("1 track picked for you", forYouCountDescription(1))
        assertEquals("28 tracks picked for you", forYouCountDescription(28))
    }
}
