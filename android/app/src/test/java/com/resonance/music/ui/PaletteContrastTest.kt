package com.resonance.music.ui

import androidx.compose.ui.graphics.Color
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The palette against WCAG 2.1 AA: every colour the screens write text in
 * reads at 4.5:1 or more on every surface it is drawn on (small text, 1.4.3),
 * and the parts of a control a person has to see to use it (a slider's track
 * and thumb) at 3:1 (non-text contrast, 1.4.11).
 */
class PaletteContrastTest {

    /** Every surface text sits on: the page, a card, a raised strip (the menu
     *  sheet, a toast), and the fill of a selected chip or tag. */
    private val surfaces = mapOf(
        "background" to Palette.background,
        "surface" to Palette.surface,
        "surfaceHigh" to Palette.surfaceHigh,
        "accentFill" to Palette.accentFill
    )

    /** The colours text is written in: plain, secondary, accent, and the two
     *  "something is wrong" colours. */
    private val textColours = mapOf(
        "text" to Palette.text,
        "textDim" to Palette.textDim,
        "accentSoft" to Palette.accentSoft,
        "warning" to Palette.warning,
        "danger" to Palette.danger
    )

    private fun assertAtLeast(min: Double, fg: Color, bg: Color, what: String) {
        val ratio = contrastRatio(fg, bg)
        assertTrue("$what is %.2f:1, needs %.1f:1".format(ratio, min), ratio >= min)
    }

    @Test
    fun theRatioIsWcagsOwn() {
        assertEquals(21.0, contrastRatio(Color.Black, Color.White), 0.01)
        assertEquals(21.0, contrastRatio(Color.White, Color.Black), 0.01)
        assertEquals(1.0, contrastRatio(Palette.accent, Palette.accent), 0.0001)
        // a see-through colour is measured as it is drawn: over its background
        assertEquals(1.0, contrastRatio(Color.White.copy(alpha = 0f), Palette.surface), 0.0001)
    }

    @Test
    fun everyTextColourReadsOnEverySurface() {
        for ((fgName, fg) in textColours) {
            for ((bgName, bg) in surfaces) {
                assertAtLeast(4.5, fg, bg, "$fgName on $bgName")
            }
        }
    }

    @Test
    fun aFilledButtonsLabelReads() {
        assertAtLeast(4.5, Color.White, Palette.accent, "white on accent (Play, Sign in)")
    }

    @Test
    fun theSampleLibraryBannerReads() {
        assertAtLeast(4.5, Palette.warning, Palette.demoBanner, "banner heading")
        assertAtLeast(4.5, Palette.onDemoBanner, Palette.demoBanner, "banner text")
    }

    @Test
    fun aSlidersTrackAndThumbCanBeSeen() {
        for ((bgName, bg) in surfaces - "accentFill") {
            assertAtLeast(3.0, Palette.track, bg, "slider track on $bgName")
            assertAtLeast(3.0, Palette.accent, bg, "slider thumb on $bgName")
        }
    }
}
