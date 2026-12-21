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
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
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

/** The kinds the page's chips filter to, after "All": one per kind of
 *  result the page lists. */
internal val SEARCH_KIND_CHIPS = listOf(
    "Tracks" to Kind.TRACK,
    "Albums" to Kind.ALBUM,
    "Artists" to Kind.ARTIST,
    "Playlists" to Kind.PLAYLIST
)

/** What pressing a result does, as a screen reader says it ("double-tap to
 *  open release"). Mirrors `openRow`: a track opens its release. A playlist
 *  result only explains itself, so it gets no verb. */
internal fun searchOpenLabel(kind: Kind): String? = when (kind) {
    Kind.TRACK, Kind.ALBUM -> "Open release"
    Kind.ARTIST -> "Open artist"
    Kind.PLAYLIST -> null
}

/** The outlined kind tag a result row draws, or null when the row sits under
 *  a section header that already names its kind.
 *
 *  The UX audit of 2026-12-21 found every row under "TRACKS 6" also carrying
 *  a "TRACK" tag beside its "in library" flag, which cut the titles short
 *  ("Blue Letter (with O…"). The header says it once for the whole group, so a
 *  row under a header of its own kind draws no tag; the Top result card
 *  (`headerKind` null: no kind header above it) and any list that mixes kinds
 *  without headers keep theirs. The kind is still spoken, see
 *  [SearchKindSpoken]. */
internal fun searchKindChip(rowKind: Kind, headerKind: Kind?): String? =
    if (headerKind == rowKind) null else rowKind.name

/** What a screen reader says for a result's kind ("Track"), where the tag
 *  itself is not drawn because the section header says it. */
internal fun searchKindSpoken(kind: Kind): String =
    kind.name.lowercase().replaceFirstChar { it.uppercase() }

/** The kind of a result in words for a screen reader only, for a row whose
 *  visible tag [searchKindChip] leaves out: it takes no room and draws
 *  nothing, but merges into the row's own reading ("Bright Rain, in library,
 *  Ada Larkin · Slow Light (Remixes), Track"), so a reader who lands on one
 *  row in the middle of a section loses nothing the tag used to tell them. */
@Composable
internal fun SearchKindSpoken(kind: Kind) {
    Box(Modifier.semantics { text = AnnotatedString(searchKindSpoken(kind)) })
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
            .background(Palette.accentFill, RoundedCornerShape(4.dp))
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

