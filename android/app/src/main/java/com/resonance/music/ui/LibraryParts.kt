package com.resonance.music.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// Pieces the library, a release's page, an artist's page and the playlists
// share. They sit in their own file so those screens read the same way without
// each one spelling the same button or note out again.

/** Marks a screen's big title as a heading, so a screen reader can jump to it. */
internal fun Modifier.screenHeading(): Modifier = semantics { heading() }

/**
 * The one thing a release's or an artist's page is for: playing it. A filled
 * accent button, a full [MinTouchTarget] tall, so it reads as the page's main
 * action rather than as one more line of text. It is greyed out while there is
 * nothing on the page to play.
 */
@Composable
internal fun PrimaryPlayButton(label: String, enabled: Boolean, onClick: () -> Unit) =
    PrimaryButton(label, icon = Icons.Filled.PlayArrow, enabled = enabled, onClick = onClick)

/** A screen's main action: filled in the accent, a full [MinTouchTarget] tall. */
@Composable
internal fun PrimaryButton(
    label: String,
    icon: ImageVector? = null,
    enabled: Boolean = true,
    onClick: () -> Unit
) {
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = Modifier.heightIn(min = MinTouchTarget),
        colors = ButtonDefaults.buttonColors(
            containerColor = Palette.accent,
            contentColor = Color.White,
            disabledContainerColor = Palette.surfaceHigh,
            disabledContentColor = Palette.textDim
        ),
        contentPadding = PaddingValues(start = if (icon != null) 16.dp else 22.dp, end = 22.dp)
    ) {
        if (icon != null) {
            Icon(icon, contentDescription = null, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
        }
        Text(label, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
    }
}

/**
 * A note about the sample library, set apart from the list as an amber-edged
 * panel in the same amber as the sample-library banner's heading.
 */
@Composable
internal fun SampleLibraryNote(text: String) {
    Text(
        text,
        color = Palette.warning,
        fontSize = 12.sp,
        lineHeight = 17.sp,
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(Palette.warning.copy(alpha = 0.08f))
            .border(1.dp, Palette.warning.copy(alpha = 0.28f), RoundedCornerShape(10.dp))
            .padding(horizontal = 12.dp, vertical = 10.dp)
    )
}

