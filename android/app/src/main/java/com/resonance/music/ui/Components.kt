package com.resonance.music.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SliderColors
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// Shared building blocks for the phone screens: one top bar, one screen title,
// one section header, one chip, one empty state, one error line, one scrim and
// the spacing between them, so every screen reads as part of the same app and a
// screen reader hears the same kind of control the same way everywhere.

/** The smallest a thing to press may be: Android's 48dp touch target. */
val MinTouchTarget = 48.dp

/** The spaces every screen is laid out with. */
object Spacing {
    /** Between a screen's edge and its content. */
    val screen = 16.dp
    /** Above each section of a long screen, so it reads as a run of sections. */
    val section = 28.dp
    /** Between blocks inside a section (a title and its chips, two cards). */
    val block = 12.dp
    /** Between neighbouring controls in a row (chips, buttons). */
    val gap = 8.dp
}

/** A scrolling screen's padding: [Spacing.screen] on every side. */
val ScreenPadding = PaddingValues(Spacing.screen)

/** Lets an element inside a padded list or column reach [horizontal] further
 *  out on both sides, to the screen's edges: how a [BackTopBar] sits in the same
 *  place on a screen whose list is padded as on one whose bar is outside it. */
fun Modifier.bleed(horizontal: Dp): Modifier = layout { measurable, constraints ->
    val extra = (horizontal * 2).roundToPx()
    val placeable = measurable.measure(
        constraints.copy(
            minWidth = (constraints.minWidth + extra).coerceAtLeast(0),
            maxWidth = if (constraints.hasBoundedWidth) constraints.maxWidth + extra else constraints.maxWidth
        )
    )
    layout((placeable.width - extra).coerceAtLeast(0), placeable.height) {
        placeable.place(-extra / 2, 0)
    }
}

/**
 * The top bar of a screen reached from somewhere else (a release, an artist,
 * the player, the queue, settings, sign-in): a way back, the screen's title,
 * and the screen's own actions at the far end. It sits at the very top of the
 * screen, edge to edge, so the arrow lines up with the content's left edge on
 * every screen ([bleed] inside a padded list).
 *
 * The back button is a full [MinTouchTarget] and is announced as "Back"; the
 * title is marked as a heading, so a screen reader can jump to it. A screen
 * that shows its own big [ScreenTitle] under the bar passes no [title].
 */
@Composable
fun BackTopBar(
    title: String?,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    actions: @Composable RowScope.() -> Unit = {}
) {
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        IconButton(onClick = onBack, modifier = Modifier.size(MinTouchTarget)) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back", tint = Palette.text)
        }
        if (title != null) {
            Text(
                title,
                style = MaterialTheme.typography.titleMedium,
                color = Palette.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier
                    .weight(1f)
                    .padding(start = 4.dp)
                    .semantics { heading() }
            )
        } else {
            Spacer(Modifier.weight(1f))
        }
        actions()
    }
}

/**
 * A screen's own name, the way every main screen starts (For you, Your library,
 * Playlists, Account, Suggestions, Queue): the serif display style, marked as a
 * heading. [count] is the small accent figure beside it ("28", "item 1 of 7");
 * [countDescription] is what a screen reader says for it when the bare figure
 * would not be clear.
 */
@Composable
fun ScreenTitle(
    text: String,
    modifier: Modifier = Modifier,
    count: String? = null,
    countDescription: String? = null
) {
    Row(modifier, verticalAlignment = Alignment.Bottom) {
        Text(
            text,
            style = MaterialTheme.typography.displaySmall,
            color = Palette.text,
            modifier = Modifier.semantics { heading() }
        )
        if (count != null) {
            Spacer(Modifier.width(10.dp))
            Text(
                count,
                color = Palette.accentSoft,
                fontSize = 14.sp,
                modifier = Modifier
                    .padding(bottom = 6.dp)
                    .then(
                        if (countDescription != null) Modifier.semantics { contentDescription = countDescription }
                        else Modifier
                    )
            )
        }
    }
}

/**
 * A section's header: its [SectionLabel] (a heading), how many things are in
 * it right after, and the section's own action or note at the far end
 * ("Show all", "page 1 of 3", "using Balanced").
 */
@Composable
fun SectionHeader(
    title: String,
    modifier: Modifier = Modifier,
    count: String? = null,
    trailing: @Composable RowScope.() -> Unit = {}
) {
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        SectionLabel(title)
        if (count != null) {
            Spacer(Modifier.width(6.dp))
            Text(count, color = Palette.textDim, fontSize = 11.sp)
        }
        Spacer(Modifier.weight(1f))
        trailing()
    }
}

// ── chips ────────────────────────────────────────────────────────────────────

/** The pill every chip draws: the accent fill and text when selected, the
 *  raised grey and the secondary text when not. */
@Composable
private fun ChipPill(text: String, selected: Boolean, icon: ImageVector?, modifier: Modifier) {
    Row(
        Modifier
            .clip(RoundedCornerShape(50))
            .background(if (selected) Palette.accentFill else Palette.surfaceHigh)
            .then(modifier)
            .padding(start = if (icon != null) 10.dp else 12.dp, end = 12.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        if (icon != null) {
            Icon(icon, contentDescription = null, tint = Palette.accentSoft, modifier = Modifier.size(14.dp))
            Spacer(Modifier.width(6.dp))
        }
        Text(
            text,
            color = if (selected) Palette.accentSoft else Palette.textDim,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium
        )
    }
}

/**
 * A small rounded label or action: a static value ("Hi-res" with no
 * [onClick]), or something to do ("Sync", with an [icon] that says it acts
 * rather than chooses).
 *
 * The pill keeps its size; a chip that does something answers a press anywhere
 * in a [MinTouchTarget]-tall box around it and says it is a button. The ripple
 * stays inside the pill. A choice among several is a [SelectChip] instead.
 */
@Composable
fun Chip(
    text: String,
    selected: Boolean = false,
    icon: ImageVector? = null,
    onClick: (() -> Unit)? = null
) {
    if (onClick == null) {
        ChipPill(text, selected, icon, Modifier)
        return
    }
    val presses = remember { MutableInteractionSource() }
    Box(
        Modifier
            .heightIn(min = MinTouchTarget)
            .widthIn(min = MinTouchTarget)
            .clickable(
                interactionSource = presses,
                indication = null,
                role = Role.Button,
                onClick = onClick
            )
            .semantics { if (selected) this.selected = true },
        contentAlignment = Alignment.Center
    ) {
        ChipPill(text, selected, icon, Modifier.indication(presses, ripple()))
    }
}

/**
 * One choice of a [ChipRow]: the library's views, Search's kinds, the
 * streaming quality. The same pill as [Chip]; a screen reader hears it with
 * its [role] (a tab for a view of the page, a radio button for a setting) and
 * whether it is the one selected, and a thumb can press anywhere in a
 * [MinTouchTarget] box around it.
 */
@Composable
fun SelectChip(
    text: String,
    selected: Boolean,
    role: Role = Role.Tab,
    onClick: () -> Unit
) {
    val presses = remember { MutableInteractionSource() }
    Box(
        Modifier
            .heightIn(min = MinTouchTarget)
            .widthIn(min = MinTouchTarget)
            .selectable(
                selected = selected,
                interactionSource = presses,
                indication = null,
                role = role,
                onClick = onClick
            ),
        contentAlignment = Alignment.Center
    ) {
        ChipPill(text, selected, icon = null, modifier = Modifier.indication(presses, ripple()))
    }
}

/** A row of [SelectChip]s that are one choice: announced as one group, and
 *  carried on onto a second line on a narrow phone rather than cutting the last
 *  label off. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ChipRow(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    FlowRow(
        modifier.selectableGroup(),
        horizontalArrangement = Arrangement.spacedBy(Spacing.gap),
        verticalArrangement = Arrangement.Center
    ) { content() }
}

// ── states ───────────────────────────────────────────────────────────────────

/**
 * What a list or a section says when it has nothing in it, on every screen:
 * an icon, (optionally) one line saying so — a heading — then how it fills, an
 * optional [note] under that, and (optionally) the action that fills it.
 */
@Composable
fun EmptyState(
    icon: ImageVector?,
    title: String?,
    body: String,
    modifier: Modifier = Modifier,
    note: String? = null,
    action: (@Composable () -> Unit)? = null
) {
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(16.dp))
            .background(Palette.surface)
            .border(1.dp, Palette.line, RoundedCornerShape(16.dp))
            .padding(horizontal = 20.dp, vertical = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        if (icon != null) {
            Icon(icon, contentDescription = null, tint = Palette.textDim, modifier = Modifier.size(36.dp))
            Spacer(Modifier.height(12.dp))
        }
        if (title != null) {
            Text(
                title,
                color = Palette.text,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
                textAlign = TextAlign.Center,
                modifier = Modifier.semantics { heading() }
            )
            Spacer(Modifier.height(6.dp))
        }
        Text(body, color = Palette.textDim, fontSize = 13.sp, lineHeight = 19.sp, textAlign = TextAlign.Center)
        if (note != null) {
            Spacer(Modifier.height(8.dp))
            Text(note, color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp, textAlign = TextAlign.Center)
        }
        if (action != null) {
            Spacer(Modifier.height(16.dp))
            action()
        }
    }
}

/**
 * Something did not work, on every screen: the message in full, in the
 * warning colour with its icon, read out as soon as it appears, and the way to
 * try again beside it when there is one.
 */
@Composable
fun ErrorNotice(
    message: String,
    modifier: Modifier = Modifier,
    actionLabel: String? = null,
    onAction: () -> Unit = {}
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
        if (actionLabel != null) {
            TextButton(onClick = onAction) {
                Text(actionLabel, color = Palette.accentSoft, fontSize = 13.sp)
            }
        }
    }
}

// ── rows, sliders, sheets ────────────────────────────────────────────────────

/** A row's own menu (the same one a long press on the row opens), as a
 *  visible [MinTouchTarget] button at the row's end. */
@Composable
fun RowMenuButton(onClick: () -> Unit) {
    IconButton(onClick = onClick, modifier = Modifier.size(MinTouchTarget)) {
        Icon(
            Icons.Filled.MoreVert, contentDescription = "More options",
            tint = Palette.accentSoft, modifier = Modifier.size(22.dp)
        )
    }
}

/** The one look of every slider: the accent thumb and filled part, and an
 *  unfilled [Palette.track] that can be seen on a card as on the page. */
@Composable
fun sliderColors(): SliderColors = SliderDefaults.colors(
    thumbColor = Palette.accent,
    activeTrackColor = Palette.accent,
    inactiveTrackColor = Palette.track
)

/** The dimmed screen behind a sheet: a press on it puts the sheet away, and a
 *  screen reader hears it as a button that does just that ([label]). */
@Composable
fun Scrim(label: String, modifier: Modifier = Modifier, onDismiss: () -> Unit) {
    Box(
        modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.55f))
            .clickable(onClickLabel = label, role = Role.Button, onClick = onDismiss)
            .semantics { contentDescription = label }
    )
}
