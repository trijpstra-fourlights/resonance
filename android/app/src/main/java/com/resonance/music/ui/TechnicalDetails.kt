package com.resonance.music.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** What a closed [DetailsToggle] reads. */
const val DETAILS_LABEL = "Details"

/** What an open [DetailsToggle] reads unless its card has its own word. */
const val HIDE_DETAILS_LABEL = "Hide details"

/**
 * The one way the phone shows or hides a technical note: a text button with
 * an expand/collapse arrow, at least [MinTouchTarget] tall, announced as a
 * button whose state is "Collapsed" or "Expanded".
 *
 * The button reads "Details" on screen; a screen reader hears it with its
 * [topic] ("Details: cache size", "Hide details: cache size"), so a screen
 * with several of them says which note each one opens.
 *
 * [hideLabel] lets a card that already said "Hide" keep its word.
 */
@Composable
fun DetailsToggle(
    expanded: Boolean,
    onToggle: () -> Unit,
    topic: String,
    modifier: Modifier = Modifier,
    hideLabel: String = HIDE_DETAILS_LABEL,
    contentPadding: PaddingValues = PaddingValues(start = 0.dp, end = 8.dp)
) {
    TextButton(
        onClick = onToggle,
        contentPadding = contentPadding,
        modifier = modifier
            .heightIn(min = MinTouchTarget)
            .semantics {
                stateDescription = if (expanded) "Expanded" else "Collapsed"
                contentDescription = detailsToggleDescription(expanded, topic)
            }
    ) {
        Text(if (expanded) hideLabel else DETAILS_LABEL, color = Palette.accentSoft, fontSize = 13.sp)
        Spacer(Modifier.width(2.dp))
        Icon(
            if (expanded) Icons.Filled.ExpandLess else Icons.Filled.ExpandMore,
            contentDescription = null,
            tint = Palette.accentSoft,
            modifier = Modifier.size(18.dp)
        )
    }
}

/** What a screen reader hears for a [DetailsToggle] about [topic]. */
fun detailsToggleDescription(expanded: Boolean, topic: String): String =
    "${if (expanded) HIDE_DETAILS_LABEL else DETAILS_LABEL}: $topic"

/**
 * A technical or provenance note kept behind a [DetailsToggle] that is
 * closed whenever the screen opens. [content] is drawn, unchanged, under the
 * toggle once it is opened; [topic] names the note for a screen reader.
 */
@Composable
fun TechnicalDetails(
    topic: String,
    modifier: Modifier = Modifier,
    horizontalAlignment: Alignment.Horizontal = Alignment.Start,
    content: @Composable ColumnScope.() -> Unit
) {
    var expanded by rememberSaveable { mutableStateOf(false) }
    Column(modifier, horizontalAlignment = horizontalAlignment) {
        DetailsToggle(expanded, onToggle = { expanded = !expanded }, topic = topic)
        if (expanded) content()
    }
}
