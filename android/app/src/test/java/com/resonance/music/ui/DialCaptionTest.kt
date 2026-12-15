package com.resonance.music.ui

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The caption above the wheel on For you, pinned without a device. The dial UX
 * round of 2026-12-15 made it "the dial · five releases picked for you" — and
 * then showed it over "Nothing on the wheel yet" (its own after-shots, and every
 * sample-library For you shot), and over a wheel of three whose stepper said
 * "n of 3". The same kind of claim that round took out of the replace notice.
 * [dialCaption] counts what is on the wheel; with nothing on it, it says what
 * the wheel is for.
 */
class DialCaptionTest {

    @Test
    fun anEmptyWheelPromisesNoCount() {
        assertEquals("the dial · up to five releases picked for you", dialCaption(0))
    }

    @Test
    fun oneRecordIsOneRelease() {
        assertEquals("the dial · one release picked for you", dialCaption(1))
    }

    @Test
    fun aShortWheelSaysHowShort() {
        assertEquals("the dial · three releases picked for you", dialCaption(3))
    }

    @Test
    fun aFullWheelSaysFive() {
        assertEquals("the dial · five releases picked for you", dialCaption(5))
    }
}
