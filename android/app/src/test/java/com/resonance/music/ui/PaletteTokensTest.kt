package com.resonance.music.ui

import androidx.compose.ui.graphics.Color
import org.junit.Assert.assertEquals
import org.junit.Test

/** The named colours are the very values the screens still write out as
 *  literals, so moving a screen onto a token cannot change a pixel. */
class PaletteTokensTest {

    @Test
    fun tokensMatchTheLiteralsTheScreensUse() {
        assertEquals(Color(0xFFE0A458), Palette.warning)
        assertEquals(Color(0xFFE0716B), Palette.danger)
        assertEquals(Color(0xFF3A2A16), Palette.demoBanner)
        assertEquals(Color(0xFFD8C3A5), Palette.onDemoBanner)
    }
}
