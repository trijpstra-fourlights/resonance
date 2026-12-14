package com.resonance.music.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.SearchOff
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.resonance.music.model.Kind

// The search page's own small pieces (SearchScreen and ArtistQScreen in
// Screens.kt): one look for a result's kind and flags, one way to make a whole
// row pressable, and one shape for the page's empty, waiting and failed states.

/** A result row: as tall as a thumb, pressable over its whole height. The
 *  click goes before any padding, so the ripple and the touch area cover the
 *  row's padding too, not only its content. */
internal fun Modifier.searchResultRow(
    onClickLabel: String?,
    minHeight: Dp = 56.dp,
    onClick: () -> Unit
): Modifier =
    fillMaxWidth()
        .heightIn(min = minHeight)
        .clickable(onClickLabel = onClickLabel, onClick = onClick)

/** The page's icons, named for what they stand for. */
internal object SearchIcons {
    val start: ImageVector get() = Icons.Filled.Search
    val recent: ImageVector get() = Icons.Filled.History
    val nothingFound: ImageVector get() = Icons.Filled.SearchOff
}

/** Marks a section title, so a screen reader can jump between sections. */
internal fun Modifier.searchHeading(): Modifier = semantics { heading() }

/** What a screen reader says for a control whose visible word is short
 *  ("Clear", "Show all"), so it is clear what the word acts on. */
internal fun Modifier.searchSpoken(description: String): Modifier =
    semantics { contentDescription = description }

/** What pressing a result does, as a screen reader says it ("double-tap to
 *  open release"). Mirrors `openRow`: a track opens its release. A playlist
 *  result only explains itself, so it gets no verb. */
internal fun searchOpenLabel(kind: Kind): String? = when (kind) {
    Kind.TRACK, Kind.ALBUM -> "Open release"
    Kind.ARTIST -> "Open artist"
    Kind.PLAYLIST -> null
}

/** One of the page's kind filters (All, Tracks, …): Material's filter chip,
 *  so it is announced as selected or not and is pressable over 48dp, drawn in
 *  the app's pill colours. */
@Composable
internal fun SearchFilterChip(label: String, selected: Boolean, onClick: () -> Unit) {
    FilterChip(
        selected = selected,
        onClick = onClick,
        label = { Text(label, fontSize = 13.sp, fontWeight = FontWeight.Medium) },
        shape = RoundedCornerShape(50),
        border = null,
        colors = FilterChipDefaults.filterChipColors(
            containerColor = Palette.surfaceHigh,
            labelColor = Palette.textDim,
            selectedContainerColor = Palette.accent.copy(alpha = 0.18f),
            selectedLabelColor = Palette.accentSoft
        )
    )
}

/** What a result is (TRACK, ALBUM, ARTIST, EP, …), as a small outlined tag. */
@Composable
internal fun SearchKindBadge(text: String, modifier: Modifier = Modifier) {
    Box(
        modifier
            .border(1.dp, Palette.line, RoundedCornerShape(4.dp))
            .padding(horizontal = 6.dp, vertical = 2.dp)
    ) {
        Text(text, color = Palette.textDim, fontSize = 10.sp, letterSpacing = 0.6.sp, fontWeight = FontWeight.Medium)
    }
}

/** A flag on a result ("in library", "Hi-Res"): a filled tag in the lighter
 *  accent, which stays readable on the page and on a card. */
@Composable
internal fun SearchTag(text: String, modifier: Modifier = Modifier) {
    Box(
        modifier
            .background(Palette.accent.copy(alpha = 0.16f), RoundedCornerShape(4.dp))
            .padding(horizontal = 5.dp, vertical = 1.dp)
    ) {
        Text(text, color = Palette.accentSoft, fontSize = 10.sp, fontWeight = FontWeight.Medium)
    }
}

/** A track result's own play button, named after the track. */
@Composable
internal fun SearchPlayButton(title: String, onClick: () -> Unit) {
    IconButton(onClick = onClick, modifier = Modifier.size(MinTouchTarget)) {
        Icon(Icons.Filled.PlayArrow, contentDescription = "Play $title", tint = Palette.accentSoft)
    }
}

/** Something is on its way: a small spinner and what is being waited for,
 *  read out when it appears. */
@Composable
internal fun SearchWaiting(text: String, modifier: Modifier = Modifier) {
    Row(
        modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically
    ) {
        CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp, color = Palette.accent)
        Spacer(Modifier.width(10.dp))
        Text(text, color = Palette.textDim, fontSize = 13.sp)
    }
}

/** Something did not work: the message in full, in the warning colour, and
 *  the way to try again beside it. */
@Composable
internal fun SearchFailed(
    message: String,
    actionLabel: String,
    onAction: () -> Unit,
    modifier: Modifier = Modifier
) {
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Icon(
            Icons.Outlined.ErrorOutline, contentDescription = null, tint = Palette.warning,
            modifier = Modifier.size(16.dp)
        )
        Spacer(Modifier.width(8.dp))
        Text(
            message, color = Palette.warning, fontSize = 12.sp, lineHeight = 16.sp,
            modifier = Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }
        )
        TextButton(onClick = onAction) {
            Text(actionLabel, color = Palette.accentSoft, fontSize = 13.sp)
        }
    }
}

/** A page with nothing to list yet: an icon in a soft disc, a short title
 *  (a heading), the page's own words below it, and an optional way on. */
@Composable
internal fun SearchEmptyState(
    icon: ImageVector,
    title: String,
    modifier: Modifier = Modifier,
    body: @Composable () -> Unit = {},
    actionLabel: String? = null,
    onAction: () -> Unit = {}
) {
    Column(modifier.fillMaxWidth().padding(top = 28.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(
            Modifier.size(56.dp).background(Palette.surfaceHigh, CircleShape),
            contentAlignment = Alignment.Center
        ) {
            Icon(icon, contentDescription = null, tint = Palette.textDim, modifier = Modifier.size(28.dp))
        }
        Text(
            title,
            style = MaterialTheme.typography.titleMedium,
            color = Palette.text,
            modifier = Modifier.searchHeading()
        )
        body()
        if (actionLabel != null) {
            // flush with the text above; the button keeps its 48dp height
            TextButton(onClick = onAction, contentPadding = PaddingValues(horizontal = 0.dp, vertical = 8.dp)) {
                Text(actionLabel, color = Palette.accentSoft, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            }
        }
    }
}
