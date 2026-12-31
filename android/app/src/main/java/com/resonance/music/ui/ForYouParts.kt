package com.resonance.music.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.resonance.music.taste.FOR_YOU_SECTIONS
import kotlinx.coroutines.launch

// The For you screen's own building blocks: the sticky index of its sections,
// where each section starts in the list, and the box an empty section shows.
// The screen itself is `ForYouScreen` in Screens.kt.

/** Test tags of the For you screen's list, sticky section index, and Refresh all button. */
const val FOR_YOU_LIST_TAG = "forYouList"
const val FOR_YOU_INDEX_TAG = "forYouSectionIndex"
const val FOR_YOU_REFRESH_ALL_TAG = "forYouRefreshAll"

/** The list item that is the sticky section index: after the title (item 0). */
internal const val FOR_YOU_INDEX_ITEM = 1

/** The breathing room above each of the For you screen's sections, so a long
 *  screen reads as a run of sections rather than one column of text. */
internal val ForYouSectionGap = Spacing.section

/**
 * Where the heading of each For you section sits among the screen's list
 * items, in [FOR_YOU_SECTIONS] order, or -1 for a section the screen leaves out
 * because it has nothing in it (Stations, Made for you).
 *
 * Item 0 is the title, 1 the sticky index, 2 the wheel (Quick pick), 3 the For
 * you playlist card, 4 the album shelf's heading and 5 its row, 6 the Picks
 * heading and the picks after it; then Stations' heading and its rows; then
 * Made for you's heading. `ForYouScreenTest` jumps to every section through
 * the index, so a change to the list that leaves this behind fails there.
 *
 * The wheel and the card swapped places in the dial-at-the-top round (the card
 * was item 2 and the wheel item 3). The card has no name in the index; while it
 * is being read the index lights Quick pick, the section it now follows.
 */
internal fun forYouSectionRows(picks: Int, stations: Int, mixes: Int): IntArray {
    val stationsAt = 7 + picks
    val mixesAt = stationsAt + if (stations > 0) stations + 1 else 0
    return intArrayOf(
        FOR_YOU_INDEX_ITEM + 1,
        4,
        6,
        if (stations > 0) stationsAt else -1,
        if (mixes > 0) mixesAt else -1
    )
}

/**
 * The section being read: the last one whose heading has scrolled up to the
 * sticky index or past it. -1 while the screen is still at its top, above the
 * first section.
 */
internal fun currentForYouSection(list: LazyListState, rows: IntArray): Int {
    val info = list.layoutInfo
    val index = info.visibleItemsInfo.firstOrNull { it.index == FOR_YOU_INDEX_ITEM } ?: return -1
    val indexBottom = index.offset + index.size
    // the first item that shows below the index rather than behind it
    val reading = info.visibleItemsInfo
        .firstOrNull { it.index > FOR_YOU_INDEX_ITEM && it.offset + it.size > indexBottom + 1 }
        ?.index ?: return -1
    var current = -1
    for ((i, row) in rows.withIndex()) if (row in 0..reading) current = i
    return current
}

/** [currentForYouSection], kept up to date as the list scrolls. */
@Composable
internal fun rememberCurrentForYouSection(list: LazyListState, rows: IntArray): State<Int> =
    remember(list, rows) { derivedStateOf { currentForYouSection(list, rows) } }

/**
 * Scrolls the list so the item at a section's row sits just under the sticky
 * index rather than behind it: the index is pinned over the top content
 * padding, so the row lands at the index's height less that padding. Does
 * nothing for a section that is not shown (-1).
 */
@Composable
internal fun rememberForYouJump(list: LazyListState): (Int) -> Unit {
    val scope = rememberCoroutineScope()
    return remember(list, scope) {
        { row ->
            if (row >= 0) scope.launch {
                val info = list.layoutInfo
                val indexHeight = info.visibleItemsInfo.firstOrNull { it.index == FOR_YOU_INDEX_ITEM }?.size ?: 0
                list.animateScrollToItem(row, info.beforeContentPadding - indexHeight)
            }
        }
    }
}

/** Marks a text as a heading, so a screen reader can move from one to the next. */
internal fun Modifier.asHeading(): Modifier = semantics { heading() }

/** What a screen reader says for this element instead of what it draws. */
internal fun Modifier.describedAs(label: String): Modifier = semantics { contentDescription = label }

/** The state a screen reader announces with this control, when there is one. */
internal fun Modifier.stateDescribedAs(state: String?): Modifier =
    if (state == null) this else semantics { stateDescription = state }

/** Tags an element for the For you screen's tests. */
internal fun Modifier.forYouTag(tag: String): Modifier = testTag(tag)

/**
 * The sticky index of the For you sections. Each name is a tab-sized target
 * that scrolls the screen to its section; the section being read is lit, and a
 * section the screen leaves out (nothing in it) is shown dimmed and does
 * nothing.
 *
 * The names carry on onto a second line when they do not fit on one, so every
 * name is in full view at once. Until the UX audit of 2026-12-21 this was one
 * row that scrolled sideways: a 393dp phone showed about four of the five, the
 * last one cut to "M" under a fade and an arrow (`FOR_YOU_INDEX_MORE_TAG`, now
 * gone with the scrolling), and that scrolled the lit name into view by
 * itself. People did not find "Made for you" behind the edge; wrapping costs
 * one more row of height in the pinned header and needs neither the hint nor
 * the scroll. Where the phone is wide enough the five still sit on one line.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ForYouSectionIndex(
    current: Int,
    present: (Int) -> Boolean,
    onJump: (Int) -> Unit,
    modifier: Modifier = Modifier
) {
    Box(
        modifier
            .fillMaxWidth()
            .background(Palette.background)
            .drawBehind {
                val y = size.height - 0.5.dp.toPx()
                drawLine(Palette.line, Offset(0f, y), Offset(size.width, y), strokeWidth = 1.dp.toPx())
            }
    ) {
        FlowRow(
            Modifier
                .fillMaxWidth()
                .testTag(FOR_YOU_INDEX_TAG)
                .selectableGroup()
        ) {
            FOR_YOU_SECTIONS.forEachIndexed { i, name ->
                val selected = i == current
                val enabled = present(i)
                Box(
                    Modifier
                        .heightIn(min = MinTouchTarget)
                        .selectable(selected = selected, enabled = enabled, role = Role.Tab) { onJump(i) },
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        name,
                        color = when {
                            selected -> Palette.accentSoft
                            enabled -> Palette.textDim
                            else -> Palette.textDim.copy(alpha = 0.45f)
                        },
                        fontSize = 13.sp,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                        modifier = Modifier
                            .clip(RoundedCornerShape(50))
                            .background(if (selected) Palette.accentFill else Color.Transparent)
                            .padding(horizontal = 10.dp, vertical = 6.dp)
                    )
                }
            }
        }
    }
}

/** A row of controls that carries on onto a second line when the phone is too
 *  narrow for all of them, instead of squeezing the last one (the For you
 *  playlist's arrows and pills: "Queue it" broke into two lines at 360dp). */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ForYouWrappingRow(content: @Composable () -> Unit) {
    FlowRow { content() }
}

/**
 * The words beside the For you title. It was a bare number ("28") that nobody
 * could read (UX audit of 2026-12-21); it counts the tracks of the For you
 * playlist page being shown (`Repository.suggestionSongs`, the numbered list
 * under Picks), so it now says so.
 */
internal fun forYouCountLabel(n: Int): String = if (n == 1) "1 track" else "$n tracks"

/** What a screen reader says for [forYouCountLabel]: the count and what the
 *  tracks are ("28 picks" before the label had its unit). */
internal fun forYouCountDescription(n: Int): String = "${forYouCountLabel(n)} picked for you"
