package com.resonance.music.ui

import android.view.HapticFeedbackConstants
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * Which haptic the wheel asks for, by what just happened and on which Android.
 * A test cannot feel a buzz (Robolectric has no motor), so the choice is a pure
 * function, [dialHaptic], and this pins it.
 *
 * Before the dial UX round of 2026-12-15 every step and every grab was the same
 * `CLOCK_TICK`, and playing was the same `VIRTUAL_KEY` as opening; the hand
 * could not tell "I took hold of the wheel" from "it moved one" from "it is
 * playing". The constants newer Androids added for exactly these are used
 * where they exist, with the older constant that felt closest as the fallback.
 * All of them stay behind the system's own haptic setting
 * (`View.performHapticFeedback` honours it).
 */
class DialHapticTest {

    @Test
    fun takingHoldOfTheWheelIsAGestureStart() {
        assertEquals(HapticFeedbackConstants.GESTURE_START, dialHaptic(DialHaptic.GRAB, 30))
        assertEquals(HapticFeedbackConstants.GESTURE_START, dialHaptic(DialHaptic.GRAB, 35))
        assertEquals(HapticFeedbackConstants.KEYBOARD_TAP, dialHaptic(DialHaptic.GRAB, 29))
    }

    @Test
    fun eachStepIsAFineTick() {
        assertEquals(HapticFeedbackConstants.SEGMENT_FREQUENT_TICK, dialHaptic(DialHaptic.STEP, 34))
        assertEquals(HapticFeedbackConstants.CLOCK_TICK, dialHaptic(DialHaptic.STEP, 33))
        assertEquals(HapticFeedbackConstants.CLOCK_TICK, dialHaptic(DialHaptic.STEP, 23))
    }

    @Test
    fun playingIsAConfirm() {
        assertEquals(HapticFeedbackConstants.CONFIRM, dialHaptic(DialHaptic.PLAY, 30))
        assertEquals(HapticFeedbackConstants.LONG_PRESS, dialHaptic(DialHaptic.PLAY, 29))
    }

    @Test
    fun openAndReplaceFeelAsTheyDid() {
        for (sdk in listOf(23, 29, 30, 34, 35)) {
            assertEquals(HapticFeedbackConstants.VIRTUAL_KEY, dialHaptic(DialHaptic.OPEN, sdk))
            assertEquals(HapticFeedbackConstants.LONG_PRESS, dialHaptic(DialHaptic.REPLACE, sdk))
        }
    }
}
