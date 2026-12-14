package com.resonance.music.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/** The desktop build's palette, carried to the phone: near-black navy, one
 *  blue accent (#0070EF, the original app's `widget_accent`), serif display
 *  headings and a plain sans body. */
object Palette {
    val background = Color(0xFF0B0E14)
    val surface = Color(0xFF131A24)
    val surfaceHigh = Color(0xFF1A222E)
    val accent = Color(0xFF0070EF)
    val accentSoft = Color(0xFF2B8CFF)
    val text = Color(0xFFE7ECF3)
    val textDim = Color(0xFF8D97A8)
    val line = Color(0xFF222B38)
    val good = Color(0xFF4CC38A)

    // The colours the screens still write out as literals, named once so the
    // UI pass can move them here screen by screen without changing a pixel.

    /** Amber for a reason something did not happen: a playback fault, a
     *  sign-in error, the sample-library note, the demo banner's heading. */
    val warning = Color(0xFFE0A458)
    /** Red for an action that throws something away ("Clear play queue"). */
    val danger = Color(0xFFE0716B)
    /** The sample-library banner's brown band behind its text. */
    val demoBanner = Color(0xFF3A2A16)
    /** The sample-library banner's body text on [demoBanner]. */
    val onDemoBanner = Color(0xFFD8C3A5)

    /** The fill of a selected chip, the lit For you index name and a small
     *  accent tag ("in library", "STRETCH"): the accent at 18% over the page,
     *  as one solid colour, so it is the same inside a card as on the page and
     *  [accentSoft] text on it reads at 4.9:1 wherever it is drawn
     *  (`PaletteContrastTest`). */
    val accentFill = Color(0xFF09203B)

    /** A slider's unfilled track: 3:1 or more on the page, a card and a
     *  raised strip, the contrast a control's own parts need (WCAG 1.4.11).
     *  [line] is a divider's colour and too faint for a control. */
    val track = Color(0xFF626E83)
}

/** WCAG 2.1's relative luminance of an opaque colour (sRGB, 0..1). */
private fun luminance(c: Color): Double {
    fun channel(v: Float): Double {
        val d = v.toDouble()
        return if (d <= 0.03928) d / 12.92 else Math.pow((d + 0.055) / 1.055, 2.4)
    }
    return 0.2126 * channel(c.red) + 0.7152 * channel(c.green) + 0.0722 * channel(c.blue)
}

/** [fg] as it is drawn over [bg]: a see-through colour mixed with what is under it. */
internal fun Color.over(bg: Color): Color {
    val a = alpha
    return Color(
        red = red * a + bg.red * (1 - a),
        green = green * a + bg.green * (1 - a),
        blue = blue * a + bg.blue * (1 - a),
        alpha = 1f
    )
}

/** The WCAG contrast ratio (1..21) of [fg] drawn over [bg]; text needs 4.5:1,
 *  a control's own parts 3:1. */
internal fun contrastRatio(fg: Color, bg: Color): Double {
    val a = luminance(fg.over(bg))
    val b = luminance(bg.copy(alpha = 1f))
    return (maxOf(a, b) + 0.05) / (minOf(a, b) + 0.05)
}

private val scheme = darkColorScheme(
    primary = Palette.accent,
    onPrimary = Color.White,
    secondary = Palette.accentSoft,
    background = Palette.background,
    onBackground = Palette.text,
    surface = Palette.surface,
    onSurface = Palette.text,
    surfaceVariant = Palette.surfaceHigh,
    onSurfaceVariant = Palette.textDim,
    outline = Palette.line
)

private val typography = Typography(
    displaySmall = TextStyle(
        fontFamily = FontFamily.Serif, fontWeight = FontWeight.Bold,
        fontSize = 34.sp, letterSpacing = (-0.5).sp
    ),
    headlineMedium = TextStyle(
        fontFamily = FontFamily.Serif, fontWeight = FontWeight.Bold,
        fontSize = 26.sp
    ),
    headlineSmall = TextStyle(
        fontFamily = FontFamily.Serif, fontWeight = FontWeight.SemiBold, fontSize = 20.sp
    ),
    titleMedium = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 16.sp),
    titleSmall = TextStyle(fontWeight = FontWeight.Medium, fontSize = 14.sp),
    bodyMedium = TextStyle(fontSize = 14.sp, lineHeight = 20.sp),
    bodySmall = TextStyle(fontSize = 12.sp, lineHeight = 16.sp),
    labelSmall = TextStyle(fontSize = 11.sp, letterSpacing = 0.6.sp)
)

@Composable
fun ResonanceTheme(content: @Composable () -> Unit) {
    @Suppress("UNUSED_EXPRESSION")
    isSystemInDarkTheme()
    MaterialTheme(colorScheme = scheme, typography = typography, content = content)
}
