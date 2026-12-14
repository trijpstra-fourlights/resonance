package com.resonance.music.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// Pieces of the Account and sign-in screens (App.kt) that carry their own
// behaviour for a screen reader, kept here so the screens read as layout.

/** Why a sign-in did not go through: the app's one [ErrorNotice], in the
 *  amber every "why this did not happen" line uses. It is a polite live
 *  region: a screen reader reads it out as soon as it appears, without the
 *  person having to find it. */
@Composable
internal fun SignInErrorLine(text: String, modifier: Modifier = Modifier) {
    ErrorNotice(text, modifier)
}

/** The Qobuz format ids the streaming-quality choice offers, with the label
 *  each chip shows: 5 = MP3 320, 6 = FLAC 16/44.1, 7 = FLAC 24/96 (`Store.formatId`). */
internal val STREAMING_QUALITIES = listOf(5 to "MP3 320", 6 to "FLAC 16/44", 7 to "Hi-res")

/**
 * The streaming-quality chips as what they are: one choice of three. Each chip
 * is announced as a radio button with its selected state, and the place to
 * press around it is a full [MinTouchTarget] tall although the chip itself is
 * drawn as before.
 */
@Composable
internal fun QualityChoices(selected: Int, onSelect: (Int) -> Unit) {
    ChipRow {
        for ((formatId, label) in STREAMING_QUALITIES) {
            SelectChip(label, selected == formatId, role = Role.RadioButton) { onSelect(formatId) }
        }
    }
}
