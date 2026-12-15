package com.resonance.music.ui

import androidx.compose.ui.platform.AccessibilityManager
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * How long the notice at the bottom of the app stays up, pinned without a
 * device. A plain notice stays [NOTICE_MILLIS], one with an action (Undo after
 * Replace suggestion) [NOTICE_WITH_ACTION_MILLIS] — and, since the wheel's
 * Replace became a TalkBack action (dial UX round of 2026-12-15), both now ask
 * Android's accessibility settings how long a person needs, as Material's
 * SnackbarHost does for its snackbars: someone who set a longer "time to take
 * action" gets it, and can still reach Undo.
 */
class NoticeTimeoutTest {

    /** Answers as Android does for a person who asked for [wanted] ms: never
     *  shorter than the app's own time. Records what it was asked. */
    private class Asked(private val wanted: Long) : AccessibilityManager {
        var icons: Boolean? = null
        var text: Boolean? = null
        var controls: Boolean? = null
        override fun calculateRecommendedTimeoutMillis(
            originalTimeoutMillis: Long,
            containsIcons: Boolean,
            containsText: Boolean,
            containsControls: Boolean
        ): Long {
            icons = containsIcons
            text = containsText
            controls = containsControls
            return maxOf(originalTimeoutMillis, wanted)
        }
    }

    @Test
    fun withoutAnAccessibilityServiceTheTimesAreTheAppsOwn() {
        assertEquals(5_000L, noticeTimeoutMillis(hasAction = false, accessibility = null))
        assertEquals(8_000L, noticeTimeoutMillis(hasAction = true, accessibility = null))
        assertEquals(NOTICE_MILLIS, noticeTimeoutMillis(hasAction = false, accessibility = Asked(0)))
        assertEquals(NOTICE_WITH_ACTION_MILLIS, noticeTimeoutMillis(hasAction = true, accessibility = Asked(0)))
    }

    @Test
    fun aPersonWhoNeedsLongerGetsLongerToReachUndo() {
        val asked = Asked(wanted = 60_000)
        assertEquals(60_000L, noticeTimeoutMillis(hasAction = true, accessibility = asked))
        assertEquals("the notice has text", true, asked.text)
        assertEquals("Undo is a control to reach", true, asked.controls)
    }

    @Test
    fun aPlainNoticeAsksAsAPlainNotice() {
        val asked = Asked(wanted = 20_000)
        assertEquals(20_000L, noticeTimeoutMillis(hasAction = false, accessibility = asked))
        assertEquals(true, asked.text)
        assertEquals("nothing on it has to be reached", false, asked.controls)
    }

    /** An answer shorter than the app's own time (Android never gives one) is
     *  not taken: the notice never goes sooner than it did. */
    @Test
    fun neverSoonerThanBefore() {
        val hurried = object : AccessibilityManager {
            override fun calculateRecommendedTimeoutMillis(
                originalTimeoutMillis: Long,
                containsIcons: Boolean,
                containsText: Boolean,
                containsControls: Boolean
            ): Long = 1_000
        }
        assertEquals(8_000L, noticeTimeoutMillis(hasAction = true, accessibility = hurried))
    }
}
