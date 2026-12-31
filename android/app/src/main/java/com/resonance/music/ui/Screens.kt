package com.resonance.music.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.automirrored.filled.Login
import androidx.compose.material.icons.automirrored.filled.PlaylistPlay
import androidx.compose.material.icons.automirrored.filled.QueueMusic
import androidx.compose.material.icons.filled.AddToQueue
import androidx.compose.material.icons.filled.Album
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Clear
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.filled.FavoriteBorder
import androidx.compose.material.icons.filled.HeartBroken
import androidx.compose.material.icons.filled.LibraryMusic
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.PlayCircle
import androidx.compose.material.icons.filled.QueuePlayNext
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.SkipNext
import androidx.compose.material.icons.filled.SkipPrevious
import androidx.compose.material.icons.filled.Sync
import androidx.compose.material.icons.outlined.DeleteSweep
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.resonance.music.model.Kind
import com.resonance.music.model.Song
import com.resonance.music.search.SearchResults
import com.resonance.music.taste.ALBUM_DIAL_SIZE
import com.resonance.music.taste.AUTOPLAY_LIMIT
import com.resonance.music.taste.EXCLUDE_QUEUED_TRACKS
import com.resonance.music.taste.FOR_YOU_SECTIONS
import com.resonance.music.taste.ShelfEntry
import com.resonance.music.taste.MIX_TRACKS_PER_ARTIST
import com.resonance.music.taste.RADIO_SEEDS_PER_KIND
import com.resonance.music.taste.SUGGESTION_BATCH
import com.resonance.music.taste.TASTE_WEIGHTS
import kotlin.math.roundToInt

// ── small pieces ─────────────────────────────────────────────────────────────

/** A section's small capitals heading. It is marked as a heading, so a screen
 *  reader can jump from section to section. */
@Composable
fun SectionLabel(text: String, modifier: Modifier = Modifier) {
    Text(
        text.uppercase(),
        modifier = modifier.semantics { heading() },
        color = Palette.textDim,
        fontSize = 11.sp,
        letterSpacing = 1.2.sp,
        fontWeight = FontWeight.Medium
    )
}

@Composable
fun CardBlock(modifier: Modifier = Modifier, content: @Composable ColumnScopeAlias.() -> Unit) {
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(16.dp))
            .background(Palette.surface)
            .border(1.dp, Palette.line, RoundedCornerShape(16.dp))
            .padding(16.dp),
        content = content
    )
}

/** Alias so the card's slot reads like a normal column body without exporting
 *  Compose's receiver in every call site. */
typealias ColumnScopeAlias = androidx.compose.foundation.layout.ColumnScope

fun fmtDuration(seconds: Int): String {
    if (seconds <= 0) return "—"
    val m = seconds / 60
    val s = seconds % 60
    return "%d:%02d".format(m, s)
}

fun fmtMs(ms: Long): String {
    val total = (ms / 1000).coerceAtLeast(0)
    return "%d:%02d".format(total / 60, total % 60)
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun TrackRow(
    song: Song,
    subtitle: String? = null,
    badge: String? = null,
    trailing: String? = null,
    /** True while this very track is being fetched: the row shows a turning arc
     *  instead of a play icon, so a press that is doing something says so. */
    buffering: Boolean = false,
    onLongClick: (() -> Unit)? = null,
    onClick: () -> Unit
) {
    Row(
        Modifier
            .fillMaxWidth()
            .combinedClickable(
                onClick = onClick,
                onLongClick = onLongClick,
                onLongClickLabel = if (onLongClick != null) "Row options" else null
            )
            .padding(horizontal = 4.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Box {
            CoverArt(song.album.ifBlank { song.title }, 48.dp, cover = song.cover)
            if (buffering) {
                Box(
                    Modifier
                        .matchParentSize()
                        .background(Color.Black.copy(alpha = 0.45f)),
                    contentAlignment = Alignment.Center
                ) {
                    BufferingArc(20.dp)
                }
            }
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(
                song.title,
                color = Palette.text,
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            Spacer(Modifier.height(2.dp))
            val line = subtitle ?: "${song.artist} — ${song.album}"
            Text(
                if (buffering) "buffering…" else line,
                color = if (buffering) Palette.accentSoft else Palette.textDim,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            if (badge != null) {
                Spacer(Modifier.height(4.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(
                        Modifier
                            .clip(RoundedCornerShape(4.dp))
                            .background(Palette.accentFill)
                            .padding(horizontal = 6.dp, vertical = 2.dp)
                    ) {
                        Text(badge, color = Palette.accentSoft, fontSize = 11.sp)
                    }
                    if (trailing != null) {
                        Spacer(Modifier.width(8.dp))
                        Text(trailing, color = Palette.textDim, fontSize = 11.sp)
                    }
                }
            }
        }
        if (buffering) {
            BufferingArc(16.dp)
            Spacer(Modifier.width(6.dp))
        }
        // tabular figures, so the times of a list line up under each other
        Text(
            fmtDuration(song.durationS),
            color = Palette.textDim,
            style = TextStyle(fontSize = 12.sp, fontFeatureSettings = "tnum")
        )
        // a row that has a menu (the long press) shows it as a button too
        if (onLongClick != null) RowMenuButton(onLongClick)
    }
}

/**
 * The turning arc a row and the player bar draw while a track is being fetched.
 *
 * The original's own state for this is `isBuffering`
 * (`tracking_player_issue_player_status_buffering`, read out of the package's
 * string resources), and its own player logs stall on it ("Player stuck
 * buffering and not loading for …"). The desktop copy draws the same thing with
 * its own `Mark::Buffering`; a phone has a spinner, which is what this is.
 */
@Composable
fun BufferingArc(size: Dp) {
    CircularProgressIndicator(
        modifier = Modifier.size(size),
        color = Palette.accentSoft,
        strokeWidth = 2.dp
    )
}

/**
 * One row of the For-you shelf that is a **whole release** rather than a track:
 * a new-discovery pick, offered as the record it came from. This is the
 * album-level treatment the "Albums for you" shelf has always had, applied to
 * the track shelf.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ReleasePickRow(
    entry: ShelfEntry.Release,
    onPlay: () -> Unit,
    onOpen: () -> Unit,
    onLongClick: (() -> Unit)? = null
) {
    Row(
        Modifier
            .fillMaxWidth()
            .combinedClickable(
                onClick = onPlay,
                onLongClick = onLongClick,
                onLongClickLabel = if (onLongClick != null) "Release options" else null
            )
            .padding(horizontal = 4.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        CoverArt(entry.title, 48.dp, cover = entry.cover)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(
                entry.title,
                color = Palette.text,
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            Spacer(Modifier.height(2.dp))
            Text(
                listOfNotNull(
                    entry.artist,
                    "${entry.trackCount} track${if (entry.trackCount == 1) "" else "s"}",
                    if (entry.held < entry.trackCount) "${entry.held} here" else null
                ).joinToString(" · "),
                color = Palette.textDim,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            Spacer(Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    Modifier
                        .clip(RoundedCornerShape(4.dp))
                        .background(Palette.accentFill)
                        .padding(horizontal = 6.dp, vertical = 2.dp)
                ) {
                    Text("WHOLE RELEASE", color = Palette.accentSoft, fontSize = 10.sp, letterSpacing = 0.4.sp)
                }
                Spacer(Modifier.width(8.dp))
                Text(
                    entry.reason, color = Palette.textDim, fontSize = 11.sp, maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
        TextButton(onClick = onOpen) {
            Text("Open", color = Palette.accentSoft, fontSize = 12.sp)
        }
        Icon(Icons.Filled.PlayArrow, null, tint = Palette.accentSoft, modifier = Modifier.size(20.dp))
        if (onLongClick != null) RowMenuButton(onLongClick)
    }
}

// ── For You ──────────────────────────────────────────────────────────────────

@OptIn(ExperimentalFoundationApi::class, ExperimentalLayoutApi::class)
@Composable
fun ForYouScreen(model: AppModel, onOpenArtist: (Int) -> Unit, onOpenAlbum: (Int) -> Unit) {
    // read the version so a rebuild of the engines repaints the list
    val v = model.version
    val picks = remember(v) { model.repo.suggestionSongs() }
    // the same batch, with a new-discovery pick offered as the whole release it
    // came from when the settings ask for that (the default)
    val shelf = remember(v) { model.repo.shelfEntries }
    val albumPicks = remember(v) { model.repo.albumShelf() }
    val stations = remember(v) { model.repo.stations() }
    val mixes = remember(v) { model.repo.mixes() }
    val profile = model.repo.profile
    val topGenres = remember(v) { profile.topGenres(5) }
    var showHow by remember { mutableStateOf(false) }

    // The sticky index jumps to each section: where each one starts in the list
    // below, which one is being read, and the scroll that brings one under the
    // index (ForYouParts.kt).
    val shelfRows = shelf.take(SUGGESTION_BATCH).size
    val sectionRows = remember(shelfRows, stations.size, mixes.size) {
        forYouSectionRows(shelfRows, stations.size, mixes.size)
    }
    val listState = androidx.compose.foundation.lazy.rememberLazyListState()
    val currentSection by rememberCurrentForYouSection(listState, sectionRows)
    val jump = rememberForYouJump(listState)

    LazyColumn(
        Modifier.fillMaxSize().forYouTag(FOR_YOU_LIST_TAG),
        state = listState,
        contentPadding = ScreenPadding
    ) {
        item {
            FlowRow(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                ScreenTitle(
                    "For you",
                    modifier = Modifier.align(Alignment.CenterVertically),
                    count = forYouCountLabel(picks.size),
                    countDescription = forYouCountDescription(picks.size)
                )
                Button(
                    onClick = { model.refreshAll() },
                    colors = ButtonDefaults.buttonColors(
                        containerColor = Palette.accent,
                        contentColor = Color.White
                    ),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                    modifier = Modifier
                        .align(Alignment.CenterVertically)
                        .heightIn(min = MinTouchTarget)
                        .testTag(FOR_YOU_REFRESH_ALL_TAG)
                ) {
                    Icon(
                        Icons.Filled.Refresh,
                        contentDescription = null,
                        modifier = Modifier.size(16.dp)
                    )
                    Spacer(Modifier.width(6.dp))
                    Text(
                        "Refresh all",
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1
                    )
                }
            }
            Spacer(Modifier.height(6.dp))
            Text(
                "Picked from your own plays across genre, artist, label and era — then re-ranked for " +
                    "rarity, with a deliberate slice of things you have never played.",
                color = Palette.textDim,
                fontSize = 14.sp,
                lineHeight = 20.sp
            )
            if (model.topUpBanner.isNotBlank()) {
                Spacer(Modifier.height(6.dp))
                Text(
                    model.topUpBanner,
                    color = Palette.accentSoft,
                    fontSize = 12.sp,
                    lineHeight = 16.sp
                )
            }
            Spacer(Modifier.height(10.dp))
        }

        // Every section name is a tab-sized target that brings its section up
        // under the index; the section being read is lit.
        stickyHeader {
            ForYouSectionIndex(
                current = currentSection,
                present = { sectionRows[it] >= 0 },
                onJump = { jump(sectionRows[it]) }
            )
        }

        // The wheel first, always drawn: the picker is the point, and it does
        // not wait for the shelf behind it to fill up. When there is nothing to
        // put on it yet the screen says so rather than silently dropping it.
        //
        // First in the list too, right under the sticky index, with the For you
        // playlist card below it: the card used to come first, which put the
        // middle of a filled wheel (its play target) at or behind the tab bar
        // on first open — against Tuning.kt's "the wheel comes first on purpose"
        // and FEATURES.md row 39's "at the top of For you". Thomas confirmed
        // the move when asked (dial-at-the-top round); forYouSectionRows
        // follows it, so the index still jumps to every section.
        item {
            Spacer(Modifier.height(12.dp))
            SectionLabel(FOR_YOU_SECTIONS[0], Modifier.asHeading())
            Spacer(Modifier.height(4.dp))
            // What the wheel is, not how to work it: the gestures are the
            // wheel's own one-line hint now (AlbumDial's DIAL_SHORT_HINT, with
            // the full text behind its Details), so this caption no longer
            // says them a second time above it (dial UX round of 2026-12-15).
            // It counts what is really on the wheel (dialCaption): its first
            // wording said "five" over an empty wheel too.
            val onWheel = albumPicks.take(ALBUM_DIAL_SIZE)
            Text(
                dialCaption(onWheel.size),
                color = Palette.textDim, fontSize = 12.sp, lineHeight = 16.sp
            )
            Spacer(Modifier.height(10.dp))
            if (onWheel.isEmpty()) {
                EmptyState(
                    icon = Icons.Filled.Album,
                    title = null,
                    body = "Nothing on the wheel yet — follow a few artists, play something, or tap " +
                        "“Refresh all”, and the wheel fills in."
                ) {
                    TextButton(onClick = { model.refreshAll() }) {
                        Icon(Icons.Filled.Refresh, null, tint = Palette.accentSoft, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("Refresh all", color = Palette.accentSoft, fontSize = 13.sp)
                    }
                }
            } else {
                AlbumDial(
                    albums = onWheel,
                    onPlay = { model.playAlbum(it) },
                    onOpen = { onOpenAlbum(it.albumKey) },
                    onWaveAway = { model.waveAway(it) }
                )
            }
        }

        // ── The For you playlist, and the pages behind it ────────────────────
        // The batch on screen is a numbered playlist that can be played or queued
        // whole, and the batches already built are pages to step back and forth
        // between — instead of losing the one that was being looked at.
        item {
            Spacer(Modifier.height(ForYouSectionGap))
            CardBlock {
                SectionHeader("For you playlist") {
                    Text(
                        "page ${model.repo.pageIndex + 1} of ${model.repo.pageCount.coerceAtLeast(1)}",
                        color = Palette.textDim, fontSize = 12.sp
                    )
                }
                Spacer(Modifier.height(6.dp))
                // the two sizes stay on screen; where each comes from is the
                // note behind Details, in the same order
                Text(
                    "Each page is ${SUGGESTION_BATCH} tracks",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                )
                Text(
                    "Autoplay queues the first $AUTOPLAY_LIMIT of a page",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                )
                TechnicalDetails(topic = "page size") {
                    Text(
                        "— the size the original asks its own suggestion service for when it builds " +
                            "the mix behind this screen.",
                        color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                    )
                    Text(
                        ", the size of its other request.",
                        color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                    )
                }
                Spacer(Modifier.height(8.dp))
                // The arrows still answer at either end (the model says why
                // there is no page there); a screen reader hears that state
                // too, not only the dimmer colour.
                val hasEarlier = model.repo.pageIndex > 0
                val hasLater = model.repo.pageIndex < model.repo.pageCount - 1
                // wraps "Queue it" onto a line of its own on a narrow phone
                // (360dp) rather than squeezing it into two lines (ForYouParts.kt)
                ForYouWrappingRow {
                    IconButton(
                        onClick = { model.stepPage(-1) },
                        modifier = Modifier
                            .size(MinTouchTarget)
                            .stateDescribedAs(if (hasEarlier) null else "No earlier page")
                    ) {
                        Icon(
                            Icons.AutoMirrored.Filled.ArrowBack, "Earlier page",
                            tint = if (hasEarlier) Palette.accentSoft else Palette.line
                        )
                    }
                    IconButton(
                        onClick = { model.stepPage(1) },
                        modifier = Modifier
                            .size(MinTouchTarget)
                            .stateDescribedAs(if (hasLater) null else "No later page")
                    ) {
                        Icon(
                            Icons.AutoMirrored.Filled.ArrowForward, "Later page",
                            tint = if (hasLater) Palette.accentSoft else Palette.line
                        )
                    }
                    Spacer(Modifier.width(4.dp))
                    PillAction("Play playlist", filled = true) { model.playPage() }
                    Spacer(Modifier.width(8.dp))
                    PillAction("Queue it") { model.queuePage() }
                }
                Spacer(Modifier.height(4.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    PillAction("Autoplay") { model.autoplay() }
                    Spacer(Modifier.width(10.dp))
                    Text(
                        "Continue playing similar content at the end of the queue.",
                        color = Palette.textDim, fontSize = 12.sp, lineHeight = 16.sp
                    )
                }
            }
        }

        item {
            Spacer(Modifier.height(ForYouSectionGap))
            SectionHeader(FOR_YOU_SECTIONS[1]) {
                Text(
                    "${albumPicks.size} releases",
                    color = Palette.textDim, fontSize = 12.sp
                )
            }
            Spacer(Modifier.height(4.dp))
            Text(
                "Whole releases, not single tracks: each is scored on its strongest track, " +
                    "kept to one per artist, and a record you do not already hold comes first.",
                color = Palette.textDim, fontSize = 13.sp, lineHeight = 18.sp
            )
            val held = remember(v) { model.repo.undescribedReleases() }
            if (held > 0) {
                Spacer(Modifier.height(4.dp))
                Text(
                    "$held release${if (held == 1) "" else "s"} Qobuz has not described are " +
                        "held back rather than guessed to be albums.",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 16.sp
                )
            }
            Spacer(Modifier.height(10.dp))
        }
        item {
            if (albumPicks.isEmpty()) {
                EmptyState(
                    icon = Icons.Filled.Album,
                    title = null,
                    body = "No whole-release suggestions yet. The shelf fills from your own plays — " +
                        "and from Qobuz's own “more like this” and artist radio, re-ranked by " +
                        "your listening."
                )
            } else {
                LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(albumPicks) { a ->
                        AlbumCard(
                            suggestion = a,
                            onPlay = { model.playAlbum(a) },
                            onOpen = { onOpenAlbum(a.albumKey) },
                            onWaveAway = { model.waveAway(a) },
                            onLongClick = { model.openMenu(MenuTarget.Album(a.albumKey), a.title) }
                        )
                    }
                }
            }
        }

        item {
            Spacer(Modifier.height(ForYouSectionGap))
            SectionHeader(FOR_YOU_SECTIONS[2]) {
                Text(
                    "${shelf.count { it is ShelfEntry.Release }} whole releases",
                    color = Palette.textDim, fontSize = 12.sp
                )
            }
            Spacer(Modifier.height(4.dp))
        }

        itemsIndexed(shelf.take(SUGGESTION_BATCH)) { i, entry ->
            val busyHere = entry.let { e ->
                val qid = when (e) {
                    is ShelfEntry.Track -> e.song.qid
                    is ShelfEntry.Release -> e.firstQid
                }
                model.playback.buffering && model.playback.currentQid == qid
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "${i + 1}",
                    color = Palette.textDim,
                    fontSize = 12.sp,
                    modifier = Modifier.width(24.dp)
                )
                Box(Modifier.weight(1f)) {
                    when (entry) {
                        is ShelfEntry.Track -> TrackRow(
                            entry.song,
                            subtitle = "${entry.song.artist} — ${entry.song.album}",
                            badge = if (entry.suggestion.exploratory) "STRETCH" else null,
                            trailing = entry.suggestion.reasons.firstOrNull(),
                            buffering = busyHere,
                            onLongClick = {
                                model.openMenu(
                                    MenuTarget.Track(entry.song.id),
                                    entry.song.title
                                )
                            },
                            onClick = { model.playSuggestions(entry.song.qid) }
                        )
                        is ShelfEntry.Release -> ReleasePickRow(
                            entry,
                            onPlay = { model.playSuggestions(entry.firstQid) },
                            onOpen = { onOpenAlbum(entry.albumKey) },
                            onLongClick = {
                                model.openMenu(MenuTarget.Album(entry.albumKey), entry.title)
                            }
                        )
                    }
                }
            }
        }

        if (stations.isNotEmpty()) {
            item {
                Spacer(Modifier.height(ForYouSectionGap))
                SectionLabel(FOR_YOU_SECTIONS[3], Modifier.asHeading())
                Spacer(Modifier.height(4.dp))
                Text(
                    "A station around each artist you play — a run of tracks, not a list of " +
                        "other similar artists.",
                    color = Palette.textDim, fontSize = 13.sp, lineHeight = 18.sp
                )
                Spacer(Modifier.height(6.dp))
            }
            items(stations) { st ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable(onClickLabel = "Play station") { model.playList(st.songs) }
                        .padding(vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    CoverArt(st.name, 44.dp, cover = st.songs.firstOrNull()?.cover)
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            st.name, color = Palette.text, fontSize = 14.sp,
                            maxLines = 1, overflow = TextOverflow.Ellipsis
                        )
                        Text("Radio · ${st.songs.size} tracks", color = Palette.textDim, fontSize = 12.sp)
                    }
                    Icon(Icons.Filled.PlayArrow, null, tint = Palette.accentSoft, modifier = Modifier.size(22.dp))
                }
            }
        }

        if (mixes.isNotEmpty()) {
            item {
                Spacer(Modifier.height(ForYouSectionGap))
                SectionLabel(FOR_YOU_SECTIONS[4], Modifier.asHeading())
                Spacer(Modifier.height(6.dp))
            }
            items(mixes) { (name, songs) ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable(onClickLabel = "Play mix") { model.playList(songs) }
                        .padding(vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    CoverArt(name, 44.dp, cover = songs.firstOrNull()?.cover)
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            name, color = Palette.text, fontSize = 14.sp,
                            maxLines = 1, overflow = TextOverflow.Ellipsis
                        )
                        Text("${songs.size} tracks from your own plays", color = Palette.textDim, fontSize = 12.sp)
                    }
                    Icon(Icons.Filled.PlayArrow, null, tint = Palette.accentSoft, modifier = Modifier.size(22.dp))
                }
            }
        }

        item {
            Spacer(Modifier.height(ForYouSectionGap))
            CardBlock {
                SectionHeader("How it scores") {
                    DetailsToggle(
                        expanded = showHow,
                        onToggle = { showHow = !showHow },
                        topic = "scoring",
                        hideLabel = "Hide",
                        contentPadding = ButtonDefaults.TextButtonContentPadding
                    )
                }
                Text(
                    TASTE_WEIGHTS.joinToString("  ·  ") { "${it.first} ${(it.second * 100).toInt()}%" },
                    color = Palette.text,
                    fontSize = 13.sp,
                    lineHeight = 19.sp
                )
                if (showHow) {
                    Spacer(Modifier.height(10.dp))
                    Text(
                        "Rarity weighting (idf) means a taste few records share counts more than a common one. " +
                            "Fatigue subtracts the original app's own item rating — 4×recency + 2×launches/5 + " +
                            "3×plays/30, out of 900 — so a track played to death today drops hard. A diversity pass " +
                            "removes near-duplicates and caps one artist at $MIX_TRACKS_PER_ARTIST tracks per batch.",
                        color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                    )
                }
            }
            Spacer(Modifier.height(12.dp))
        }

        item {
            CardBlock {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        SectionLabel("Stretch", Modifier.asHeading())
                        Spacer(Modifier.height(4.dp))
                        Text(
                            "How much of the list comes from outside your taste",
                            color = Palette.textDim, fontSize = 13.sp, lineHeight = 18.sp
                        )
                    }
                    Spacer(Modifier.width(12.dp))
                    Text(
                        "%.0f%%".format(model.exploration * 100),
                        color = Palette.accentSoft,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
                Slider(
                    value = model.exploration,
                    onValueChange = { model.updateStretch(it) },
                    valueRange = 0f..1f,
                    modifier = Modifier.describedAs("Stretch"),
                    colors = sliderColors()
                )
                // the engine's numbers on their own line, and the action under
                // them at the far end, so neither has to wrap into the other
                Text(
                    "Batch ${SUGGESTION_BATCH} · Autoplay ${AUTOPLAY_LIMIT} · seeds ${RADIO_SEEDS_PER_KIND}/kind",
                    color = Palette.textDim, fontSize = 12.sp
                )
                Spacer(Modifier.height(6.dp))
                if (EXCLUDE_QUEUED_TRACKS) {
                    Text(
                        "A track already in the play queue, or playing, is never offered back as a suggestion",
                        color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                    )
                    TechnicalDetails(topic = "queued tracks") {
                        Text(
                            "— the original's own filter on the list it gets back (Lfr4;->a).",
                            color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                        )
                    }
                    Spacer(Modifier.height(6.dp))
                }
                Text(
                    model.repo.status,
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                )
                if (model.repo.upstreamNote.isNotBlank()) {
                    Text(model.repo.upstreamNote, color = Palette.warning, fontSize = 12.sp, lineHeight = 17.sp)
                }
            }
        }

        if (topGenres.isNotEmpty()) {
            item {
                Spacer(Modifier.height(ForYouSectionGap))
                SectionLabel("Your taste", Modifier.asHeading())
                Spacer(Modifier.height(8.dp))
                CardBlock {
                    Row {
                        if (profile.plays > 0) {
                            Text("${profile.plays} plays", color = Palette.text, fontSize = 14.sp)
                            Spacer(Modifier.width(8.dp))
                            Text(
                                "${profile.windowPlays} in the last 7 days",
                                color = Palette.textDim, fontSize = 14.sp
                            )
                        } else {
                            Text(
                                "shaped by your saved library — play something and it sharpens",
                                color = Palette.textDim, fontSize = 13.sp
                            )
                        }
                    }
                    Spacer(Modifier.height(12.dp))
                    for ((genre, weight) in topGenres) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(genre, color = Palette.text, fontSize = 13.sp, modifier = Modifier.width(104.dp))
                            Box(
                                Modifier
                                    .weight(1f)
                                    .height(5.dp)
                                    .clip(RoundedCornerShape(3.dp))
                                    .background(Palette.line)
                            ) {
                                Box(
                                    Modifier
                                        .fillMaxWidth(weight.coerceIn(0.05f, 1f))
                                        .height(5.dp)
                                        .clip(RoundedCornerShape(3.dp))
                                        .background(Palette.accent)
                                )
                            }
                            Spacer(Modifier.width(8.dp))
                            Text("%.2f".format(weight), color = Palette.textDim, fontSize = 12.sp)
                        }
                        Spacer(Modifier.height(8.dp))
                    }
                    Spacer(Modifier.height(2.dp))
                    val artists = remember(v) { profile.topArtists(model.repo.catalog, 4) }
                    if (artists.isNotEmpty()) {
                        Text(
                            "Artists: " + artists.joinToString(", ") { it.first },
                            color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                        )
                    }
                }
            }
        }

        item {
            Spacer(Modifier.height(ForYouSectionGap))
            Text(
                if (model.repo.demo) {
                    "Sample library. Sign in on the Account tab to build this list from your own music."
                } else {
                    "Every pick carries a reason. Play one and the list re-ranks around what you did."
                },
                color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
            )
            Spacer(Modifier.height(60.dp))
        }
    }
}

// ── Search ───────────────────────────────────────────────────────────────────

@Composable
fun SearchScreen(model: AppModel, onOpenArtist: (Int) -> Unit, onOpenAlbum: (Int) -> Unit) {
    @Suppress("UNUSED_EXPRESSION") model.version
    Column(Modifier.fillMaxSize().padding(horizontal = Spacing.screen)) {
        Spacer(Modifier.height(Spacing.block))
        OutlinedTextField(
            value = model.query,
            onValueChange = { model.onQueryChange(it) },
            modifier = Modifier.fillMaxWidth(),
            placeholder = {
                Text(
                    "Albums, artists, articles…",
                    color = Palette.textDim,
                    fontSize = 14.sp
                )
            },
            leadingIcon = { Icon(Icons.Filled.Search, null, tint = Palette.textDim) },
            trailingIcon = {
                if (model.query.isNotEmpty()) {
                    IconButton(
                        onClick = { model.onQueryChange("") },
                        modifier = Modifier.size(MinTouchTarget)
                    ) {
                        Icon(Icons.Filled.Clear, "Clear search", tint = Palette.textDim)
                    }
                }
            },
            singleLine = true,
            shape = RoundedCornerShape(14.dp),
            colors = OutlinedTextFieldDefaults.colors(
                focusedBorderColor = Palette.accent,
                unfocusedBorderColor = Palette.line,
                focusedContainerColor = Palette.surface,
                unfocusedContainerColor = Palette.surface,
                focusedTextColor = Palette.text,
                unfocusedTextColor = Palette.text
            ),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { model.submitSearch() })
        )
        Row(Modifier.padding(top = 6.dp, bottom = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                "${model.results.hits.size} in your library",
                color = Palette.textDim, fontSize = 12.sp
            )
            if (model.remoteSearching) {
                Spacer(Modifier.width(8.dp))
                Text("asking Qobuz…", color = Palette.accentSoft, fontSize = 12.sp)
            }
        }
        // A failed Qobuz call, in full and in the warning colour, with the
        // keyboard's search key beside it as "Retry".
        model.remoteError?.let {
            ErrorNotice(it, actionLabel = "Retry", onAction = { model.submitSearch() })
        }
        // one chip per kind of result the page lists, Playlists included (the
        // desktop copy's kind filter has the same five)
        ChipRow {
            SelectChip("All", model.kindFilter == null) { model.chooseKind(null) }
            for ((label, kind) in SEARCH_KIND_CHIPS) {
                SelectChip(label, model.kindFilter == kind) { model.chooseKind(kind) }
            }
        }

        if (model.query.isBlank()) {
            if (model.recent.isNotEmpty()) {
                Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    SectionLabel("Recent searches", Modifier.searchHeading())
                    Spacer(Modifier.weight(1f))
                    TextButton(
                        onClick = { model.clearRecent() },
                        modifier = Modifier.searchSpoken("Clear recent searches")
                    ) {
                        Text("Clear", color = Palette.accentSoft, fontSize = 13.sp)
                    }
                }
                LazyColumn(Modifier.weight(1f)) {
                    items(model.recent) { q ->
                        Row(
                            Modifier.searchResultRow(onClickLabel = "Search again", minHeight = MinTouchTarget) {
                                model.useRecent(q)
                            }.padding(vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Icon(
                                SearchIcons.recent, null, tint = Palette.textDim,
                                modifier = Modifier.size(20.dp)
                            )
                            Spacer(Modifier.width(14.dp))
                            Text(q, color = Palette.text, fontSize = 15.sp)
                        }
                    }
                }
            } else {
                EmptyState(
                    icon = SearchIcons.start,
                    title = "Search your library and Qobuz",
                    body = "One results page: your library and Qobuz's whole catalogue, merged and " +
                        "de-duplicated by the same engine the desktop runs. Typos and prefixes " +
                        "are matched: try “o/i”, “i/o” or “peter gabriel”.",
                    modifier = Modifier.padding(top = Spacing.block)
                )
            }
            return
        }

        val page = model.page
        if (page == null || page.isEmpty) {
            if (model.remoteSearching) {
                SearchWaiting("Searching Qobuz…", Modifier.padding(top = 24.dp))
            } else {
                val filter = model.kindFilter
                EmptyState(
                    icon = SearchIcons.nothingFound,
                    title = "Unable to find «${model.query}»",
                    body = "Check spelling or use other key words.",
                    modifier = Modifier.padding(top = Spacing.block),
                    // a filter can hide what the other kinds would find
                    action = if (filter == null) null else {
                        {
                            TextButton(onClick = { model.chooseKind(null) }) {
                                Text(
                                    "Search all kinds", color = Palette.accentSoft,
                                    fontSize = 14.sp, fontWeight = FontWeight.Medium
                                )
                            }
                        }
                    }
                )
            }
            return
        }

        val show = model.kindFilter
        LazyColumn(Modifier.weight(1f)) {
            page.top?.let { top ->
                item(key = "top-${top.kind}-${top.id}") {
                    Spacer(Modifier.height(6.dp))
                    TopResultCard(model, top, onOpenAlbum, onOpenArtist)
                }
            }
            if (show == null || show == Kind.TRACK) {
                searchSection(
                    "Tracks", Kind.TRACK, page.tracks.take(if (show == null) 5 else Int.MAX_VALUE),
                    page.tracks.size, show == null, model
                ) { row, header ->
                    ResultRow(model, row, header, onOpenAlbum, onOpenArtist)
                }
            }
            if (show == null || show == Kind.ALBUM) {
                searchSection(
                    "Albums", Kind.ALBUM, page.albums.take(if (show == null) 8 else Int.MAX_VALUE),
                    page.albums.size, show == null, model
                ) { row, header ->
                    ResultRow(model, row, header, onOpenAlbum, onOpenArtist)
                }
            }
            if (show == null || show == Kind.ARTIST) {
                searchSection(
                    "Artists", Kind.ARTIST, page.artists.take(if (show == null) 6 else Int.MAX_VALUE),
                    page.artists.size, show == null, model
                ) { row, header ->
                    ResultRow(model, row, header, onOpenAlbum, onOpenArtist)
                }
            }
            if (show == null || show == Kind.PLAYLIST) {
                searchSection(
                    "Playlists", Kind.PLAYLIST, page.playlists.take(if (show == null) 6 else Int.MAX_VALUE),
                    page.playlists.size, show == null, model
                ) { row, header ->
                    ResultRow(model, row, header, onOpenAlbum, onOpenArtist)
                }
            }
            if (page.stories.isNotEmpty()) {
                item(key = "stories-header") {
                    SectionLabel("Magazine", Modifier.padding(top = 12.dp, bottom = 4.dp).searchHeading())
                }
                items(page.stories) { story ->
                    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
                        CoverArt(story.title, 40.dp, radius = 4.dp, cover = story.image)
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Text(story.title, color = Palette.text, fontSize = 14.sp, maxLines = 2)
                            val by = listOf(story.authors, story.displayDate)
                                .filter { it.isNotBlank() }.joinToString(" · ")
                            if (by.isNotBlank()) {
                                Text(by, color = Palette.textDim, fontSize = 12.sp, maxLines = 1)
                            }
                        }
                    }
                }
            }
            item { Spacer(Modifier.height(24.dp)) }
        }
    }
}

private fun androidx.compose.foundation.lazy.LazyListScope.searchSection(
    title: String,
    kind: Kind,
    rows: List<com.resonance.music.search.PageRow>,
    total: Int,
    capped: Boolean,
    model: AppModel,
    row: @Composable (com.resonance.music.search.PageRow, Kind) -> Unit
) {
    if (rows.isEmpty()) return
    item(key = "header-$kind") {
        SectionHeader(title, Modifier.padding(top = 12.dp, bottom = 4.dp), count = "$total") {
            if (capped && total > rows.size) {
                TextButton(
                    onClick = { model.chooseKind(kind) },
                    modifier = Modifier.searchSpoken("Show all ${title.lowercase()}")
                ) {
                    Text("Show all", color = Palette.accentSoft, fontSize = 13.sp)
                }
            }
        }
    }
    // each row is told the header it sits under, so it need not say its kind again
    items(rows.size) { i -> row(rows[i], kind) }
}

@Composable
private fun TopResultCard(
    model: AppModel,
    row: com.resonance.music.search.PageRow,
    onOpenAlbum: (Int) -> Unit,
    onOpenArtist: (Int) -> Unit
) {
    // The click sits inside the clip and before the padding, so the whole
    // card (corners included) ripples and answers a press.
    Column(
        Modifier.fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(Palette.surface)
            .clickable(onClickLabel = searchOpenLabel(row.kind)) {
                openRow(model, row, onOpenAlbum, onOpenArtist)
            }
            .padding(12.dp)
    ) {
        Text(
            "TOP RESULT", color = Palette.accentSoft, fontSize = 11.sp,
            letterSpacing = 1.2.sp, fontWeight = FontWeight.Medium
        )
        Spacer(Modifier.height(8.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            CoverArt(
                row.title, 76.dp,
                radius = if (row.kind == Kind.ARTIST) 38.dp else 8.dp,
                cover = row.cover
            )
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    row.title, color = Palette.text, fontSize = 20.sp,
                    fontWeight = FontWeight.SemiBold, maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
                val sub = when (row.kind) {
                    Kind.TRACK -> "${row.artist} · ${row.album}"
                    Kind.ALBUM -> "${row.artist} · ${row.genre}"
                    Kind.ARTIST -> "Artist · ${row.genre}"
                    Kind.PLAYLIST -> "Playlist · ${row.artist}"
                }
                Text(sub, color = Palette.textDim, fontSize = 13.sp, maxLines = 2)
                Spacer(Modifier.height(6.dp))
                Row(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    // no kind header above the Top result: it keeps its tag
                    searchKindChip(row.kind, headerKind = null)?.let { SearchKindBadge(it) }
                    if (row.inLibrary) SearchTag("in library")
                    if (row.hires) SearchTag("Hi-Res")
                }
            }
        }
    }
}

@Composable
private fun ResultRow(
    model: AppModel,
    row: com.resonance.music.search.PageRow,
    headerKind: Kind?,
    onOpenAlbum: (Int) -> Unit,
    onOpenArtist: (Int) -> Unit
) {
    Row(
        Modifier.searchResultRow(onClickLabel = searchOpenLabel(row.kind)) {
            openRow(model, row, onOpenAlbum, onOpenArtist)
        }.padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        CoverArt(
            row.title, 44.dp,
            radius = if (row.kind == Kind.ARTIST) 22.dp else 5.dp,
            cover = row.cover
        )
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    row.title, color = Palette.text, fontSize = 15.sp,
                    fontWeight = FontWeight.Medium, maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false)
                )
                if (row.inLibrary) {
                    Spacer(Modifier.width(6.dp))
                    SearchTag("in library")
                }
                if (row.hires) {
                    Spacer(Modifier.width(6.dp))
                    SearchTag("Hi-Res")
                }
            }
            val sub = when {
                row.artist.isBlank() -> row.genre
                row.kind == Kind.TRACK && row.album.isNotBlank() -> "${row.artist} · ${row.album}"
                else -> row.artist
            }
            if (sub.isNotBlank()) {
                Text(
                    sub, color = Palette.textDim, fontSize = 12.sp, maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
        if (row.kind == Kind.TRACK) {
            SearchPlayButton(row.title) {
                val local = row.libraryId
                if (local != null) {
                    model.playSongById(local)
                } else if (row.albumId.isNotBlank()) {
                    model.openAlbumQid(row.albumId, row.album, row.artist)
                    model.notice = "Opened the release — press play there to start this track."
                }
            }
        } else {
            Spacer(Modifier.width(8.dp))
        }
        // The kind tag only where no header above says it (see searchKindChip);
        // otherwise the kind is spoken, not drawn, and the title gets the room.
        val chip = searchKindChip(row.kind, headerKind)
        if (chip != null) SearchKindBadge(chip) else SearchKindSpoken(row.kind)
    }
}

private fun openRow(
    model: AppModel,
    row: com.resonance.music.search.PageRow,
    onOpenAlbum: (Int) -> Unit,
    onOpenArtist: (Int) -> Unit
) {
    when (row.kind) {
        Kind.TRACK -> {
            val local = row.libraryId
            val key = model.repo.merged.songs.getOrNull(local ?: -1)?.albumKey
            if (key != null) onOpenAlbum(key)
            else if (row.albumId.isNotBlank()) model.openAlbumQid(row.albumId, row.album, row.artist)
        }
        Kind.ALBUM -> {
            val local = row.libraryId
            if (local != null) onOpenAlbum(local)
            else model.openAlbumQid(row.id, row.title, row.artist)
        }
        Kind.ARTIST -> {
            val local = row.libraryId
            if (local != null) onOpenArtist(local)
            else model.openArtistQid(row.id, row.title, row.genre, row.cover)
        }
        Kind.PLAYLIST -> {
            model.notice = "Playlist results open on Qobuz; this build keeps the account's own lists in Playlists."
        }
    }
}

// ── Library ──────────────────────────────────────────────────────────────────

/** What the library is showing: tracks, whole releases, or artists — the same
 *  three ways in the desktop build's Library screen offers. */
private enum class LibraryView { TRACKS, ALBUMS, ARTISTS }

@Composable
fun LibraryScreen(model: AppModel, onOpenArtist: (Int) -> Unit, onOpenAlbum: (Int) -> Unit) {
    @Suppress("UNUSED_EXPRESSION") model.version
    var view by remember { mutableStateOf(LibraryView.TRACKS) }
    // the artists with at least one saved track, by their key in artistNames
    val artists = model.repo.library.artistNames.withIndex()
        .map { (key, name) -> Triple(key, name, model.repo.library.songs.count { it.artistKey == key }) }
        .filter { it.third > 0 }
    // the releases the account actually holds, grouped the way the rest of
    // the app groups them, with their real sleeves
    val albums = model.repo.merged.songs
        .filter { it.inLibrary }
        .groupBy { it.albumKey }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = ScreenPadding
    ) {
        item {
            ScreenTitle("Your library")
            Spacer(Modifier.height(4.dp))
            Text(
                "${model.repo.library.size} recordings · ${model.repo.library.artistNames.size} artists",
                color = Palette.textDim, fontSize = 13.sp
            )
            Spacer(Modifier.height(Spacing.block))
            // the three views are one choice; syncing (or signing in to sync)
            // is an action, so it sits apart at the row's end with its icon
            Row(verticalAlignment = Alignment.CenterVertically) {
                ChipRow(Modifier.weight(1f)) {
                    SelectChip("Tracks", view == LibraryView.TRACKS) { view = LibraryView.TRACKS }
                    SelectChip("Albums", view == LibraryView.ALBUMS) { view = LibraryView.ALBUMS }
                    SelectChip("Artists", view == LibraryView.ARTISTS) { view = LibraryView.ARTISTS }
                }
                Spacer(Modifier.width(Spacing.gap))
                if (model.repo.isSignedIn) {
                    Chip("Sync", icon = Icons.Filled.Sync) { model.syncLibrary() }
                } else {
                    Chip("Sign in", icon = Icons.AutoMirrored.Filled.Login) { model.tab = Tab.ACCOUNT }
                }
            }
            if (model.repo.demo) {
                // the banner above every tab already says this is a sample
                // library and offers the sign-in, so the screen's own note
                // waits behind "Details" (closed when the screen opens, word
                // for word once opened; UX audit of 2026-12-21). The "Sign in"
                // chip above stays on screen.
                Spacer(Modifier.height(4.dp))
                TechnicalDetails(topic = "sample library") {
                    SampleLibraryNote(
                        "This is a small sample library so the app is usable before signing in. " +
                            "Your own saved music replaces it on the Account tab."
                    )
                }
            }
            Spacer(Modifier.height(12.dp))
        }

        when (view) {
            LibraryView.ARTISTS -> items(artists) { (key, name, count) ->
                Row(
                    Modifier.fillMaxWidth()
                        .clickable(onClickLabel = "Open artist") { onOpenArtist(key) }
                        .padding(vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    CoverArt(
                        name, 44.dp, radius = 22.dp,
                        cover = model.repo.library.songs.firstOrNull { it.artistKey == key }?.cover
                    )
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            name, color = Palette.text, fontSize = 15.sp,
                            maxLines = 1, overflow = TextOverflow.Ellipsis
                        )
                        Text(
                            "$count track${if (count == 1) "" else "s"}",
                            color = Palette.textDim, fontSize = 12.sp
                        )
                    }
                }
            }

            LibraryView.ALBUMS -> {
                items(albums.keys.toList()) { key ->
                    val songs = albums[key] ?: return@items
                    val first = songs.firstOrNull()
                    val title = model.albumTitle(key)
                    Row(
                        Modifier.fillMaxWidth()
                            .clickable(onClickLabel = "Open album") { onOpenAlbum(key) }
                            .padding(vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        CoverArt(title, 56.dp, cover = first?.cover)
                        Spacer(Modifier.width(12.dp))
                        Column(Modifier.weight(1f)) {
                            Text(
                                title, color = Palette.text, fontSize = 15.sp,
                                fontWeight = FontWeight.Medium, maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                listOfNotNull(
                                    first?.artist?.takeIf { it.isNotBlank() },
                                    first?.year?.takeIf { it > 0 }?.toString(),
                                    // the release's own size, not how many of its
                                    // tracks are saved here; and Qobuz's word for
                                    // what kind of release it is
                                    "${model.repo.merged.albumTracksCount(key)} track" +
                                        if (model.repo.merged.albumTracksCount(key) == 1) "" else "s",
                                    model.repo.merged.albumKindLabel(key)
                                        .takeIf { it != "album" }
                                ).joinToString(" · "),
                                color = Palette.textDim, fontSize = 12.sp,
                                maxLines = 1, overflow = TextOverflow.Ellipsis
                            )
                        }
                        // the play arrow plays the release, as the release
                        // page's own "Play album" does; the rest of the row
                        // opens the page
                        IconButton(
                            onClick = { model.playList(model.albumSongs(key), 0) },
                            modifier = Modifier.size(MinTouchTarget)
                        ) {
                            Icon(
                                Icons.Filled.PlayArrow, "Play $title", tint = Palette.accentSoft,
                                modifier = Modifier.size(24.dp)
                            )
                        }
                    }
                }
            }

            // every track row carries the same row menu (⋮ and a long press) as
            // a For you pick and a queue row, so one track can be queued or
            // played next from here (UX audit of 2026-12-21); a tap still plays
            LibraryView.TRACKS -> items(model.repo.library.songs) { song ->
                TrackRow(
                    song,
                    onLongClick = { model.openMenu(MenuTarget.Track(song.id), song.title) },
                    onClick = { model.playSong(song) }
                )
            }
        }
        val empty = when (view) {
            LibraryView.TRACKS -> model.repo.library.songs.isEmpty()
            LibraryView.ALBUMS -> albums.isEmpty()
            LibraryView.ARTISTS -> artists.isEmpty()
        }
        if (empty) {
            item {
                EmptyState(
                    icon = Icons.Filled.LibraryMusic,
                    title = when (view) {
                        LibraryView.TRACKS -> "No saved tracks yet"
                        LibraryView.ALBUMS -> "No saved albums yet"
                        LibraryView.ARTISTS -> "No artists yet"
                    },
                    body = if (model.repo.isSignedIn) {
                        "Music saved to your Qobuz account appears here after the next sync."
                    } else {
                        "Sign in on the Account tab to see the music saved to your Qobuz account."
                    }
                )
            }
        }
        item { Spacer(Modifier.height(60.dp)) }
    }
}

// ── Album & artist detail ────────────────────────────────────────────────────

@Composable
fun AlbumScreen(model: AppModel, key: Int, onBack: () -> Unit) {
    // The release's own page reads the release in full: an album a suggestion
    // only carried a track or two of opens with every track it has, not the
    // part that happened to be filed. The picker already states the real size;
    // this makes the page agree with it.
    LaunchedEffect(key) { model.loadAlbum(key) }
    val songs = remember(key, model.version) { model.albumSongs(key) }
    val first = songs.firstOrNull()
    val real = model.repo.merged.albumTracksCount(key)
    Column(Modifier.fillMaxSize()) {
        // the way back stays at the top while the track list scrolls
        BackTopBar("Album", onBack = onBack)
        LazyColumn(
            Modifier.fillMaxSize(),
            contentPadding = androidx.compose.foundation.layout.PaddingValues(
                start = Spacing.screen, end = Spacing.screen, top = 4.dp, bottom = Spacing.screen
            )
        ) {
            item {
                Row {
                    CoverArt(model.albumTitle(key), 108.dp, radius = 14.dp, cover = first?.cover)
                    Spacer(Modifier.width(14.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            model.albumTitle(key),
                            style = androidx.compose.material3.MaterialTheme.typography.headlineSmall,
                            color = Palette.text,
                            modifier = Modifier.screenHeading()
                        )
                        // who made it, a step below the title; then the
                        // release's facts, a step below that
                        val artist = first?.artist.orEmpty()
                        if (artist.isNotBlank()) {
                            Spacer(Modifier.height(4.dp))
                            Text(
                                artist, color = Palette.text, fontSize = 15.sp,
                                fontWeight = FontWeight.Medium
                            )
                        }
                        Spacer(Modifier.height(6.dp))
                        Text(
                            listOfNotNull(
                                first?.genre,
                                first?.label,
                                first?.year?.takeIf { it > 0 }?.toString()
                            ).joinToString(" · "),
                            color = Palette.textDim, fontSize = 12.sp, lineHeight = 16.sp
                        )
                        Spacer(Modifier.height(2.dp))
                        val loaded = songs.size
                        Text(
                            listOfNotNull(
                                model.repo.merged.albumKindLabel(key),
                                // the release's own size, then how much of it is here
                                "$real track${if (real == 1) "" else "s"} on the release",
                                if (loaded < real) "$loaded loaded here" else null
                            ).joinToString(" · "),
                            color = Palette.textDim, fontSize = 12.sp, lineHeight = 16.sp
                        )
                        if (model.albumLoading) {
                            Spacer(Modifier.height(4.dp))
                            Text(
                                "reading the whole release\u2026",
                                color = Palette.accentSoft, fontSize = 12.sp
                            )
                        } else if (loaded < real && loaded > 0) {
                            Spacer(Modifier.height(4.dp))
                            Text(
                                if (model.repo.isSignedIn) {
                                    "the rest of the release could not be read just now"
                                } else {
                                    "sign in on the Account tab to open the whole release"
                                },
                                color = Palette.textDim, fontSize = 12.sp, lineHeight = 16.sp
                            )
                        }
                    }
                }
                Spacer(Modifier.height(16.dp))
                PrimaryPlayButton("Play album", enabled = songs.isNotEmpty()) {
                    model.playList(songs, 0)
                }
                Spacer(Modifier.height(12.dp))
            }
            // the release's own track rows carry the row menu too, so a single
            // track of it can be played next or added to the queue (UX audit of
            // 2026-12-21: before, only the whole release could); a tap still
            // plays the release from that track
            items(songs) { song ->
                TrackRow(
                    song,
                    onLongClick = { model.openMenu(MenuTarget.Track(song.id), song.title) },
                    onClick = { model.playList(songs, songs.indexOf(song).coerceAtLeast(0)) }
                )
            }
            if (songs.isEmpty() && !model.albumLoading) {
                item {
                    EmptyState(
                        icon = Icons.Filled.LibraryMusic,
                        title = "No tracks of this release here yet",
                        body = if (model.repo.isSignedIn) {
                            "The release could not be read just now."
                        } else {
                            "Sign in on the Account tab to open the whole release."
                        }
                    )
                }
            }
        }
    }
}

@Composable
fun ArtistScreen(model: AppModel, key: Int, onBack: () -> Unit) {
    val songs = remember(key, model.version) { model.artistSongs(key) }
    val name = model.artistName(key)
    val releases = remember(songs) { songs.map { it.albumKey }.distinct().size }
    Column(Modifier.fillMaxSize()) {
        // the way back stays at the top while the track list scrolls
        BackTopBar("Artist", onBack = onBack)
        LazyColumn(
            Modifier.fillMaxSize(),
            contentPadding = androidx.compose.foundation.layout.PaddingValues(
                start = Spacing.screen, end = Spacing.screen, top = 4.dp, bottom = Spacing.screen
            )
        ) {
            item {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    CoverArt(name, 88.dp, radius = 44.dp, cover = songs.firstOrNull()?.cover)
                    Spacer(Modifier.width(14.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            name,
                            style = androidx.compose.material3.MaterialTheme.typography.headlineSmall,
                            color = Palette.text,
                            modifier = Modifier.screenHeading()
                        )
                        Spacer(Modifier.height(4.dp))
                        Text(
                            listOfNotNull(
                                "${songs.size} track${if (songs.size == 1) "" else "s"}",
                                if (releases > 0) "$releases release${if (releases == 1) "" else "s"}" else null
                            ).joinToString(" · "),
                            color = Palette.textDim, fontSize = 13.sp
                        )
                    }
                }
                Spacer(Modifier.height(16.dp))
                PrimaryPlayButton("Play all", enabled = songs.isNotEmpty()) {
                    model.playList(songs, 0)
                }
                Spacer(Modifier.height(12.dp))
            }
            // as on a release's page: the row menu on every track, a tap plays
            items(songs) { song ->
                TrackRow(
                    song,
                    subtitle = song.album,
                    onLongClick = { model.openMenu(MenuTarget.Track(song.id), song.title) },
                    onClick = { model.playSong(song) }
                )
            }
            if (songs.isEmpty()) {
                item {
                    EmptyState(
                        icon = Icons.Filled.LibraryMusic,
                        title = "Nothing by this artist here yet",
                        body = "Tracks by this artist appear here once they are in your library."
                    )
                }
            }
        }
    }
}

// ── full player ──────────────────────────────────────────────────────────────

/** The player's sleeve, found by tests that check it fits the screen. */
internal const val PLAYER_COVER_TAG = "player-cover"

/** What a screen reader says the seek bar stands at: "1:02 of 3:45". Before a
 *  track has loaded its length is not known (Media3 reports none), and the bar
 *  says so rather than "of 0:00". */
internal fun positionStateText(positionMs: Long, durationMs: Long): String =
    if (durationMs > 0) "${fmtMs(positionMs)} of ${fmtMs(durationMs)}"
    else "${fmtMs(positionMs)} of an unknown length"

/** The height the player needs besides its sleeve to show everything down to
 *  the play button: the top bar, the title on two lines, the artist, the seek
 *  bar with its times, the controls, and the spaces and padding between them. */
private val PLAYER_ABOVE_THE_FOLD = 440.dp

/** The sleeve's side: 260dp on an ordinary phone, smaller on a narrow or short
 *  one so the title and the controls still share the first screen with it,
 *  but never under 120dp (a very short screen scrolls instead). */
internal fun playerCoverSize(maxWidth: Dp, maxHeight: Dp): Dp =
    minOf(260.dp, maxWidth - 40.dp, maxOf(maxHeight - PLAYER_ABOVE_THE_FOLD, 120.dp))
        .coerceAtLeast(0.dp)

/**
 * What is playing, with its controls. Every control is announced by what it
 * does ("Previous", "Play"/"Pause", "Next", "Queue", "Back") and is at least
 * [MinTouchTarget] square; the seek bar reads as "1:02 of 3:45". On a short
 * screen the sleeve shrinks and the page scrolls, so the volume and the line
 * under it are never cut off.
 */
@Composable
fun PlayerScreen(model: AppModel, onBack: () -> Unit, onOpenQueue: () -> Unit) {
    val p = model.playback
    val title = p.currentTitle ?: "Nothing playing"
    val sliderColors = sliderColors()
    BoxWithConstraints(
        Modifier
            .fillMaxSize()
            .background(
                Brush.verticalGradient(
                    listOf(Palette.surfaceHigh, Palette.background)
                )
            )
    ) {
        val coverSize = playerCoverSize(maxWidth, maxHeight)
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(start = 20.dp, end = 20.dp, bottom = 20.dp),
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
            // at the top edge, its arrow in line with the other screens' arrows
            BackTopBar("Now playing", onBack = onBack, modifier = Modifier.bleed(20.dp)) {
                NowPlayingFavouriteButton(model)
                // The queue is one press away from what is playing, the way the
                // original's own player reaches it.
                IconButton(onClick = onOpenQueue, modifier = Modifier.size(MinTouchTarget)) {
                    Icon(Icons.AutoMirrored.Filled.PlaylistPlay, "Queue", tint = Palette.text)
                }
            }
            Spacer(Modifier.height(20.dp))
            CoverArt(
                currentAlbumSeed(p.currentAlbum, title), coverSize, radius = 20.dp,
                modifier = Modifier.testTag(PLAYER_COVER_TAG),
                cover = p.currentCover
            )
            Spacer(Modifier.height(28.dp))
            Text(
                title,
                style = androidx.compose.material3.MaterialTheme.typography.headlineMedium,
                color = Palette.text,
                textAlign = TextAlign.Center,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
            Spacer(Modifier.height(6.dp))
            Text(
                listOf(p.currentArtist, p.currentAlbum).filter { it.isNotBlank() }.joinToString(" — "),
                color = Palette.textDim, fontSize = 14.sp,
                textAlign = TextAlign.Center,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
            Spacer(Modifier.height(26.dp))
            val position = positionStateText(p.positionMs, p.durationMs)
            Slider(
                value = if (p.durationMs > 0) (p.positionMs.toFloat() / p.durationMs).coerceIn(0f, 1f) else 0f,
                onValueChange = { frac -> p.seekTo((frac * p.durationMs).toLong()) },
                modifier = Modifier.semantics {
                    contentDescription = "Playback position"
                    stateDescription = position
                },
                colors = sliderColors
            )
            // the two times say what the bar's own description already says
            Row(
                Modifier
                    .fillMaxWidth()
                    .clearAndSetSemantics { },
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                Text(fmtMs(p.positionMs), color = Palette.textDim, fontSize = 12.sp)
                Text(fmtMs(p.durationMs), color = Palette.textDim, fontSize = 12.sp)
            }
            Spacer(Modifier.height(18.dp))
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically
            ) {
                IconButton(onClick = { p.previous() }, modifier = Modifier.size(56.dp)) {
                    Icon(Icons.Filled.SkipPrevious, "Previous", tint = Palette.text, modifier = Modifier.size(32.dp))
                }
                Spacer(Modifier.width(26.dp))
                Box(
                    Modifier
                        .size(76.dp)
                        .clip(RoundedCornerShape(50))
                        .background(Palette.accent)
                        .clickable(role = Role.Button) { p.toggle() }
                        .semantics {
                            contentDescription = if (p.isPlaying) "Pause" else "Play"
                            if (p.buffering) stateDescription = "Buffering"
                        },
                    contentAlignment = Alignment.Center
                ) {
                    if (p.buffering) {
                        BufferingArc(34.dp)
                    } else {
                        Icon(
                            if (p.isPlaying) Icons.Filled.Pause else Icons.Filled.PlayArrow,
                            null, tint = Color.White, modifier = Modifier.size(38.dp)
                        )
                    }
                }
                Spacer(Modifier.width(26.dp))
                IconButton(onClick = { p.next() }, modifier = Modifier.size(56.dp)) {
                    Icon(Icons.Filled.SkipNext, "Next", tint = Palette.text, modifier = Modifier.size(32.dp))
                }
            }
            if (p.buffering) {
                Spacer(Modifier.height(8.dp))
                Text("buffering…", color = Palette.accentSoft, fontSize = 12.sp)
            }
            // The reason a track did not play: Qobuz's own words when it would not
            // sign an address, or the original's stalled line when the output
            // stopped making progress. Shown on the player, not swallowed.
            if (p.fault != null) {
                Spacer(Modifier.height(8.dp))
                Text(
                    p.fault!!, color = Palette.warning, fontSize = 12.sp, lineHeight = 16.sp,
                    textAlign = TextAlign.Center
                )
            }
            Spacer(Modifier.height(10.dp))
            val volume = "%.0f%%".format(p.gain * 100)
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("Volume", color = Palette.textDim, fontSize = 12.sp)
                Spacer(Modifier.width(10.dp))
                Slider(
                    value = p.gain,
                    onValueChange = { p.setVolume(it) },
                    valueRange = 0f..1f,
                    modifier = Modifier
                        .weight(1f)
                        .semantics {
                            contentDescription = "Volume"
                            stateDescription = volume
                        },
                    colors = sliderColors
                )
                Spacer(Modifier.width(8.dp))
                Text(volume, color = Palette.text, fontSize = 12.sp)
            }
            Spacer(Modifier.height(4.dp))
            TechnicalDetails(topic = "volume rule", horizontalAlignment = Alignment.CenterHorizontally) {
                Text(
                    "The volume rule is the original's own: capped at 1.0, floored at 0.0, and a " +
                        "gain that is not a number lands on 0 (libusbaudio.so nativeSetGain @ 0x60f4).",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 16.sp
                )
            }
            if (p.error != null) {
                Spacer(Modifier.height(18.dp))
                Text(p.error!!, color = Palette.warning, fontSize = 12.sp, lineHeight = 16.sp)
            }
        }
    }
}

/** Test tag of the heart that saves the playing track to Qobuz favourites. */
const val FAVOURITE_BUTTON_TAG = "now-playing-favourite"

/**
 * The heart beside what is playing: one press saves the track to the account's
 * Qobuz favourites, the next takes it out again. Filled and in the accent
 * colour while the track is saved; a screen reader hears what a press will do
 * ("Add to favorites" / "Remove from favorites") and whether it is saved.
 * Not drawn while nothing plays.
 */
@Composable
internal fun NowPlayingFavouriteButton(model: AppModel, modifier: Modifier = Modifier) {
    val qid = model.playback.currentQid?.takeIf { it.isNotBlank() } ?: return
    @Suppress("UNUSED_EXPRESSION") model.version
    val saved = model.isFavourite(qid)
    IconButton(
        onClick = { model.toggleNowPlayingFavourite() },
        modifier = modifier
            .size(MinTouchTarget)
            .testTag(FAVOURITE_BUTTON_TAG)
            .semantics { stateDescription = if (saved) "In your favorites" else "Not in your favorites" }
    ) {
        Icon(
            if (saved) Icons.Filled.Favorite else Icons.Filled.FavoriteBorder,
            contentDescription = if (saved) "Remove from favorites" else "Add to favorites",
            tint = if (saved) Palette.accentSoft else Palette.text
        )
    }
}

private fun currentAlbumSeed(album: String, title: String): String =
    album.ifBlank { title }

// ── Playlists ────────────────────────────────────────────────────────────────

/**
 * The account's playlists, listed and playable — the same list the desktop
 * copy's Playlists screen shows, read from the same
 * `playlist/getUserPlaylists` call. It is a tab of its own here: the person
 * said the phone's navigation read oddly and that features kept going missing,
 * so what every copy carries is written down in `app/FEATURES.md` and checked
 * on every build.
 */
@Composable
fun PlaylistsScreen(model: AppModel) {
    val v = model.version
    val lists = remember(v) { model.repo.playlists }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = ScreenPadding
    ) {
        item {
            ScreenTitle("Playlists")
            Spacer(Modifier.height(4.dp))
            Text(
                if (lists.isEmpty()) {
                    "No playlists on this account yet."
                } else {
                    "${lists.size} on your Qobuz account \u00b7 tap one to play it"
                },
                color = Palette.textDim, fontSize = 13.sp
            )
            if (model.repo.demo) {
                Spacer(Modifier.height(6.dp))
                Text(
                    "The playlists on a Qobuz account are read when the library syncs.",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                )
            }
            Spacer(Modifier.height(16.dp))
        }

        if (lists.isEmpty()) {
            item {
                // the way to fill the list, right where it says it is empty:
                // a sync when signed in, the Account tab when not
                EmptyState(
                    icon = Icons.AutoMirrored.Filled.PlaylistPlay,
                    title = null,
                    body = "A playlist made in Qobuz appears here after the next sync \u2014 press " +
                        "\u201cSync\u201d on the Library tab."
                ) {
                    if (model.repo.isSignedIn) {
                        PrimaryButton("Sync now") { model.syncLibrary() }
                    } else {
                        PrimaryButton("Sign in") { model.tab = Tab.ACCOUNT }
                    }
                }
            }
        } else {
            items(lists) { p ->
                // the whole row plays the playlist, as the line above promises
                // ("tap one to play it"); the arrow at its end does the same
                Row(
                    Modifier.fillMaxWidth()
                        .clickable(onClickLabel = "Play") { model.playPlaylist(p.id, p.title) }
                        .padding(vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    CoverArt(p.title, 52.dp, radius = 10.dp, cover = p.cover)
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            p.title, color = Palette.text, fontSize = 15.sp,
                            fontWeight = FontWeight.Medium, maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        Text(
                            listOfNotNull(
                                p.owner.takeIf { it.isNotBlank() },
                                "${p.tracksCount} track${if (p.tracksCount == 1) "" else "s"}"
                            ).joinToString(" \u00b7 "),
                            color = Palette.textDim, fontSize = 12.sp, maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                    IconButton(
                        onClick = { model.playPlaylist(p.id, p.title) },
                        modifier = Modifier.size(MinTouchTarget)
                    ) {
                        Icon(
                            Icons.Filled.PlayArrow,
                            "Play ${p.title}",
                            tint = Palette.accentSoft,
                            modifier = Modifier.size(24.dp)
                        )
                    }
                }
            }
        }
    }
}

// ── sample-library banner ────────────────────────────────────────────────────

/** Test tags of the [DemoBanner] and of its open/close control. */
const val DEMO_BANNER_TAG = "demo-banner"
const val DEMO_BANNER_TOGGLE_TAG = "demo-banner-toggle"

/** Shown above every tab while the invented demo catalogue is what the app
 *  holds. Those names are examples, not Qobuz records.
 *
 *  It stood at three lines (heading, then the two-line explanation) at the
 *  top of every screen, Now playing included, and the Library added its own
 *  amber note saying nearly the same (UX audit of 2026-12-21). It is one line
 *  now: "Sample library · invented examples" with its chevron, which is one
 *  button (announced "Collapsed" / "Expanded") that opens the old explanation
 *  word for word under it, and the "Sign in" action, which stays on the line
 *  whether the explanation is open or not. Closed whenever the app opens, like
 *  every "Details" note ([TechnicalDetails], the person's decision of
 *  2026-12-14); nothing of the old banner's words or its sign-in was taken
 *  out. */
@Composable
fun DemoBanner(onSignIn: () -> Unit) {
    var expanded by rememberSaveable { mutableStateOf(false) }
    Column(
        Modifier
            .fillMaxWidth()
            .testTag(DEMO_BANNER_TAG)
            .background(Palette.demoBanner)
            .padding(start = 6.dp, end = 4.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier
                    .weight(1f)
                    .heightIn(min = MinTouchTarget)
                    .clip(RoundedCornerShape(8.dp))
                    .testTag(DEMO_BANNER_TOGGLE_TAG)
                    .clickable(
                        role = Role.Button,
                        onClickLabel = if (expanded) "Hide sample library note" else "Show sample library note"
                    ) { expanded = !expanded }
                    .semantics(mergeDescendants = true) {
                        stateDescription = if (expanded) "Expanded" else "Collapsed"
                    }
                    .padding(horizontal = 8.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                // one text, so it reads (and is found) as the one line it is
                Text(
                    buildAnnotatedString {
                        withStyle(SpanStyle(color = Palette.warning, fontWeight = FontWeight.SemiBold)) {
                            append("Sample library")
                        }
                        append(" \u00b7 invented examples")
                    },
                    color = Palette.onDemoBanner, fontSize = 12.sp,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false)
                )
                Spacer(Modifier.width(2.dp))
                Icon(
                    if (expanded) Icons.Filled.ExpandLess else Icons.Filled.ExpandMore,
                    contentDescription = null,
                    tint = Palette.warning,
                    modifier = Modifier.size(18.dp)
                )
            }
            TextButton(onClick = onSignIn, modifier = Modifier.heightIn(min = MinTouchTarget)) {
                Text("Sign in", color = Palette.warning, fontSize = 12.sp)
            }
        }
        if (expanded) {
            Text(
                "These artists and records are invented examples, not Qobuz records. " +
                    "Sign in to replace them with your own music.",
                color = Palette.onDemoBanner, fontSize = 10.sp, lineHeight = 14.sp,
                modifier = Modifier.padding(start = 8.dp, end = 10.dp, bottom = 9.dp)
            )
        }
    }
}

// ── the queue, in the open ───────────────────────────────────────────────────

/**
 * The original's own question before the queue is emptied:
 * `player_queue_clear_title` = "Clear queue?", `player_queue_clear_desc` =
 * "This will empty your queue, stop playback, and close the player.", and
 * `player_queue_clear_positive_button` = "Clear queue". The warning is the
 * original's, with what it empties counted in: [Playback.clearQueue] stops the
 * player and takes every item out, the playing one too, so the player really
 * closes. Cancel, Back and a tap outside all leave the queue as it was.
 */
@Composable
fun ClearQueueDialog(count: Int, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    val what = if (count == 1) "its one track" else "all $count tracks"
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = Palette.surface,
        titleContentColor = Palette.text,
        textContentColor = Palette.textDim,
        title = { Text("Clear queue?") },
        text = {
            Text(
                "This will empty your queue — $what, the playing one too — stop playback, " +
                    "and close the player.",
                fontSize = 14.sp, lineHeight = 20.sp
            )
        },
        confirmButton = {
            TextButton(onClick = onConfirm, modifier = Modifier.heightIn(min = MinTouchTarget)) {
                Text("Clear queue", color = Palette.danger, fontWeight = FontWeight.Medium)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss, modifier = Modifier.heightIn(min = MinTouchTarget)) {
                Text("Cancel", color = Palette.text)
            }
        }
    )
}

/**
 * The queue, open and navigable: what is playing, what is coming, and what has
 * already been played — the original's own three groups
 * (`player_queue_next_items` = "Upcoming", `player_queue_current_item` =
 * "Current", `player_queue_previous_items` = "Previous", under
 * `player_queue_tab_title` = "Queue"). A row can be jumped into, moved up or
 * down, or taken out, and the whole queue can be emptied in one go
 * ("Clear queue?", whose own warning reads "This will empty your queue, stop
 * playback, and close the player."). As in the original, "Clear play queue"
 * asks that question first ([ClearQueueDialog]); with nothing queued it is
 * drawn disabled and does nothing.
 *
 * The original drags a row to reorder it (`player_content_desc_drag` = "Drag
 * queue item"); this is the same move with two buttons on the row, like the
 * desktop copy's, so it works one-handed and for anyone who cannot drag.
 *
 * A play from For you queues its whole page here, so something always follows.
 */
@Composable
fun QueueScreen(model: AppModel, onBack: () -> Unit) {
    val p = model.playback
    val rows = p.queue
    val current = p.queuePosition()
    val upcoming = if (current != null) (current + 1 until rows.size).toList()
        else (0 until rows.size).toList()
    val before = if (current != null) (0 until current).toList() else emptyList()
    // "Clear queue?" is open. Put away when the queue empties some other way,
    // so it never reopens by itself over a queue filled again later.
    var askClear by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(rows.isEmpty()) { if (rows.isEmpty()) askClear = false }
    if (askClear && rows.isNotEmpty()) {
        ClearQueueDialog(
            count = rows.size,
            onConfirm = {
                askClear = false
                model.queueClear()
            },
            onDismiss = { askClear = false }
        )
    }

    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(
            start = Spacing.screen, end = Spacing.screen, bottom = Spacing.screen
        )
    ) {
        item {
            // the way back at the top edge, as on every screen, and the queue's
            // own name as big as every other screen's, with its count beside it
            BackTopBar(title = null, onBack = onBack, modifier = Modifier.bleed(Spacing.screen))
            ScreenTitle(
                "Queue",
                count = if (current != null) "item ${current + 1} of ${rows.size}"
                else "${rows.size} item${if (rows.size == 1) "" else "s"}"
            )
            Spacer(Modifier.height(6.dp))
            Text(
                "These actions apply to all tracks in your queue: previous, current, and upcoming. " +
                    "A row can be jumped into, moved, or taken out; a play from For you queues its " +
                    "whole page here, so something always follows.",
                color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
            )
            Spacer(Modifier.height(10.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                PillAction(if (p.buffering) "buffering…" else if (p.isPlaying) "Pause" else "Play", filled = true) {
                    p.toggle()
                }
                Spacer(Modifier.width(8.dp))
                PillAction("Previous") { p.previous() }
                Spacer(Modifier.width(8.dp))
                PillAction("Next") { p.next() }
            }
            Spacer(Modifier.height(8.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                PillAction("Queue the For you playlist (${model.repo.pageSongs().size})") {
                    model.queuePage()
                }
            }
            Spacer(Modifier.height(10.dp))
            // Throws the whole queue away, so it is drawn apart from the pills
            // above: outlined in red, with a bin, and its warning beside it. It
            // asks "Clear queue?" before anything goes; an empty queue has
            // nothing to clear, so there it stays in place but faded and inert.
            val canClear = rows.isNotEmpty()
            Row(verticalAlignment = Alignment.CenterVertically) {
                Row(
                    Modifier
                        .heightIn(min = MinTouchTarget)
                        .alpha(if (canClear) 1f else 0.38f)
                        .clip(RoundedCornerShape(50))
                        .border(1.dp, Palette.danger.copy(alpha = 0.6f), RoundedCornerShape(50))
                        .clickable(enabled = canClear, role = Role.Button) { askClear = true }
                        .padding(horizontal = 14.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Icon(
                        Icons.Outlined.DeleteSweep, null,
                        tint = Palette.danger, modifier = Modifier.size(18.dp)
                    )
                    Spacer(Modifier.width(6.dp))
                    Text(
                        "Clear play queue",
                        color = Palette.danger, fontSize = 13.sp, fontWeight = FontWeight.Medium
                    )
                }
                Spacer(Modifier.width(12.dp))
                Text(
                    "Clear queue? This will empty your queue and stop playback.",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 16.sp
                )
            }
            Spacer(Modifier.height(12.dp))
        }

        if (rows.isEmpty()) {
            item {
                EmptyState(
                    icon = Icons.AutoMirrored.Filled.QueueMusic,
                    title = "Nothing here yet.",
                    body = "Nothing else is queued up — play something from a shelf, or use a row's own " +
                        "menu to add it here.",
                    note = "Try adding new tracks to your queue."
                )
            }
            return@LazyColumn
        }

        item { SectionHeader("Upcoming", count = "${upcoming.size}") }
        if (upcoming.isEmpty()) {
            item {
                Text("Nothing else is queued up", color = Palette.textDim, fontSize = 12.sp)
                Spacer(Modifier.height(10.dp))
            }
        }
        items(upcoming) { i ->
            val row = p.rowAt(i) ?: return@items
            val busy = p.buffering && p.currentQid == row.qid
            QueueRowCard(
                position = i + 1,
                row = row,
                busy = busy,
                playing = false,
                onJump = { model.queueJump(i) },
                onUp = { model.queueMove(i, -1) },
                onDown = { model.queueMove(i, 1) },
                onRemove = { model.queueRemove(i) },
                onMenu = { model.openMenu(MenuTarget.Queued(i), row.title) }
            )
        }

        item {
            Spacer(Modifier.height(12.dp))
            SectionHeader("Current")
            Spacer(Modifier.height(6.dp))
        }
        item {
            if (current == null) {
                Text("Nothing is playing.", color = Palette.textDim, fontSize = 12.sp)
            } else {
                val row = p.rowAt(current)
                if (row != null) {
                    QueueRowCard(
                        position = current + 1,
                        row = row,
                        busy = p.buffering,
                        playing = p.isPlaying,
                        onJump = { },
                        onUp = { model.queueMove(current, -1) },
                        onDown = { model.queueMove(current, 1) },
                        onRemove = { model.queueRemove(current) },
                        onMenu = { model.openMenu(MenuTarget.Queued(current), row.title) }
                    )
                }
            }
        }

        item {
            Spacer(Modifier.height(12.dp))
            SectionHeader("Previous", count = "${before.size}")
            Spacer(Modifier.height(6.dp))
        }
        if (before.isEmpty()) {
            item {
                Text(
                    "Nothing played from this queue yet.",
                    color = Palette.textDim, fontSize = 12.sp
                )
            }
        }
        // A played row can be jumped back into from anywhere along it.
        items(before) { i ->
            val row = p.rowAt(i) ?: return@items
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = MinTouchTarget)
                    .clip(RoundedCornerShape(6.dp))
                    .clickable { model.queueJump(i) }
                    .padding(horizontal = 8.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    "%3d".format(i + 1), color = Palette.textDim,
                    fontSize = 11.sp, fontFamily = FontFamily.Monospace
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    row.title, color = Palette.textDim, fontSize = 13.sp,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                Spacer(Modifier.width(8.dp))
                Text(row.artist, color = Palette.textDim, fontSize = 12.sp, maxLines = 1)
            }
        }
        item { Spacer(Modifier.height(80.dp)) }
    }
}

/** One queue row: its place, what it is, and the four things that can be done
 *  to it — jump in, up, down, out — plus its own menu.
 *
 *  The words have the first line to themselves and the buttons a line of
 *  their own under them, at the row's end where the thumb is. With the
 *  number, ▶, up, down, remove and ⋮ all on the words' line (as until the UX
 *  audit of 2026-12-21), the words had about 120dp of a 393dp phone and every
 *  "Artist — Album" line was cut ("Ada Larkin — Sl…"). Nothing went: every
 *  button is still here, in the same order (up, down, remove, ⋮), each named
 *  and a full [MinTouchTarget]; they stay buttons rather than a drag for the
 *  reasons given on [QueueScreen]. A title or an artist and album too long
 *  for the whole width wraps to a second line before it is cut. */
@Composable
private fun QueueRowCard(
    position: Int,
    row: Playback.QueueRow,
    busy: Boolean,
    playing: Boolean,
    onJump: () -> Unit,
    onUp: () -> Unit,
    onDown: () -> Unit,
    onRemove: () -> Unit,
    onMenu: () -> Unit
) {
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(6.dp))
            .background(Palette.surface)
            .padding(start = 8.dp, end = 8.dp, top = 8.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "%3d".format(position), color = Palette.textDim,
                fontSize = 11.sp, fontFamily = FontFamily.Monospace
            )
            Spacer(Modifier.width(6.dp))
            if (busy) {
                BufferingArc(18.dp)
            } else {
                Icon(
                    if (playing) Icons.Filled.Pause else Icons.Filled.PlayArrow,
                    null, tint = Palette.accentSoft, modifier = Modifier.size(18.dp)
                )
            }
            Spacer(Modifier.width(8.dp))
            Column(
                Modifier
                    .weight(1f)
                    .clickable { onJump() }
            ) {
                Text(
                    row.title, color = Palette.text, fontSize = 13.sp, maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    listOf(row.artist, row.album).filter { it.isNotBlank() }.joinToString(" — "),
                    color = if (busy) Palette.accentSoft else Palette.textDim,
                    fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis
                )
            }
        }
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.End,
            verticalAlignment = Alignment.CenterVertically
        ) {
            QueueRowButton(Icons.Filled.KeyboardArrowUp, "Move up", onUp)
            QueueRowButton(Icons.Filled.KeyboardArrowDown, "Move down", onDown)
            QueueRowButton(Icons.Filled.Close, "Remove from queue", onRemove)
            RowMenuButton(onMenu)
        }
    }
}

/** One of a queue row's buttons: a real icon, named for a screen reader, on a
 *  full [MinTouchTarget]. */
@Composable
private fun QueueRowButton(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    label: String,
    onClick: () -> Unit,
    tint: Color = Palette.textDim
) {
    IconButton(onClick = onClick, modifier = Modifier.size(MinTouchTarget)) {
        Icon(icon, contentDescription = label, tint = tint, modifier = Modifier.size(22.dp))
    }
}

// ── a row's own menu ─────────────────────────────────────────────────────────

/**
 * The menu a held-down row opens, drawn over everything else.
 *
 * The entries are the original's own, in its own words: "Play", "Play next"
 * (`options_action_readAfter`), "Add to play queue" (`options_action_addToQueue`),
 * then "See Release" (`track_option_seeAlbum`) and "Go to artist page"
 * (`library_go_to_artist_page`) for a track, "See Artist"
 * (`album_view_artist_button`) for a release — plus its favourite toggle
 * ("Add to favorites" / "Remove from favorites"). Nothing here is this
 * rebuild's invention; what is this rebuild's own is doing it with a finger
 * held on the row, which is the original's own gesture.
 */
@Composable
fun RowMenuSheet(model: AppModel) {
    val menu = model.menu ?: return
    val target = menu.target
    val density = LocalDensity.current
    // how far the sheet has been pulled down by its handle; past the threshold
    // on release it is put away, short of it it springs back
    var pulled by remember(menu) { mutableStateOf(0f) }
    val dismissAt = with(density) { 96.dp.toPx() }
    Box(Modifier.fillMaxSize()) {
        // a scrim: a press anywhere else puts the menu away, as a menu does,
        // and a screen reader hears it as "Close menu"
        Scrim(label = "Close menu") { model.closeMenu() }
        Column(
            Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .offset { IntOffset(0, pulled.roundToInt()) }
                .clip(RoundedCornerShape(topStart = 18.dp, topEnd = 18.dp))
                .background(Palette.surfaceHigh)
                // a press on the sheet itself is not a press outside it
                .pointerInput(Unit) { detectTapGestures { } }
                .padding(bottom = 8.dp)
        ) {
            // the handle and the heading: pull down here to put the sheet away
            Column(
                Modifier
                    .fillMaxWidth()
                    .draggable(
                        orientation = Orientation.Vertical,
                        state = rememberDraggableState { by -> pulled = (pulled + by).coerceAtLeast(0f) },
                        onDragStopped = {
                            if (pulled > dismissAt) model.closeMenu() else pulled = 0f
                        }
                    )
                    .padding(start = 20.dp, end = 20.dp, top = 10.dp, bottom = 8.dp)
            ) {
                Box(
                    Modifier
                        .align(Alignment.CenterHorizontally)
                        .size(width = 32.dp, height = 4.dp)
                        .clip(RoundedCornerShape(50))
                        .background(Palette.textDim.copy(alpha = 0.4f))
                )
                Spacer(Modifier.height(14.dp))
                Text(
                    menu.title,
                    color = Palette.text,
                    style = MaterialTheme.typography.titleMedium,
                    // never cut short: the whole name of the held-down row is
                    // shown, however long, as it was before (the entries below
                    // scroll if it leaves them too little room)
                    modifier = Modifier.semantics { heading() }
                )
                Spacer(Modifier.height(2.dp))
                Text(
                    when (target) {
                        is MenuTarget.Track -> "Track options"
                        is MenuTarget.Album -> "Release options"
                        is MenuTarget.Artist -> "Artist options"
                        is MenuTarget.Queued -> "Queue options"
                    },
                    color = Palette.textDim, fontSize = 12.sp
                )
            }
            HorizontalDivider(color = Palette.line)

            // the entries scroll if a large font or a small screen needs it
            Column(
                Modifier
                    .weight(1f, fill = false)
                    .verticalScroll(rememberScrollState())
                    .padding(vertical = 4.dp)
            ) {
                MenuEntry("Play", Icons.Filled.PlayArrow) { model.menuPlay(target) }
                MenuEntry("Play next", Icons.Filled.QueuePlayNext) { model.menuPlayNext(target) }
                MenuEntry("Add to play queue", Icons.Filled.AddToQueue) { model.menuEnqueue(target) }

                MenuGroupDivider()
                when (target) {
                    is MenuTarget.Track -> {
                        MenuEntry("See Release", Icons.Filled.Album) { model.menuSeeRelease(target) }
                        MenuEntry("Go to artist page", Icons.Filled.Person) { model.menuGoArtist(target) }
                        MenuGroupDivider()
                        MenuEntry("Add to favorites", Icons.Filled.FavoriteBorder) { model.menuFavourite(target, true) }
                        MenuEntry("Remove from favorites", Icons.Filled.HeartBroken, destructive = true) {
                            model.menuFavourite(target, false)
                        }
                    }
                    is MenuTarget.Album -> {
                        MenuEntry("Open the release", Icons.Filled.Album) { model.menuSeeRelease(target) }
                        MenuEntry("See Artist", Icons.Filled.Person) { model.menuGoArtist(target) }
                    }
                    is MenuTarget.Artist -> {
                        MenuEntry("See the artist's first release", Icons.Filled.Album) { model.menuSeeRelease(target) }
                    }
                    is MenuTarget.Queued -> {
                        MenuEntry("Play this queue item now", Icons.Filled.PlayCircle) { model.menuPlay(target) }
                        MenuEntry("See Release", Icons.Filled.Album) { model.menuSeeRelease(target) }
                        MenuEntry("Go to artist page", Icons.Filled.Person) { model.menuGoArtist(target) }
                    }
                }
                MenuGroupDivider()
                MenuEntry("Close", Icons.Filled.Close) { model.closeMenu() }
            }
        }
    }
}

/** A thin rule between the menu's groups: what to play, where to go, what to
 *  keep, and closing. */
@Composable
private fun MenuGroupDivider() {
    HorizontalDivider(Modifier.padding(vertical = 4.dp, horizontal = 20.dp), color = Palette.line)
}

/** One line of the row menu: a full-width, [MinTouchTarget]-tall press with its
 *  icon. A [destructive] entry (one that takes something away) is drawn in
 *  [Palette.danger] so it is not pressed by habit. */
@Composable
private fun MenuEntry(
    label: String,
    icon: ImageVector,
    destructive: Boolean = false,
    onClick: () -> Unit
) {
    val tint = if (destructive) Palette.danger else Palette.text
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = MinTouchTarget)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 20.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Icon(
            icon,
            contentDescription = null,
            tint = if (destructive) Palette.danger else Palette.textDim,
            modifier = Modifier.size(20.dp)
        )
        Spacer(Modifier.width(16.dp))
        Text(label, color = tint, fontSize = 14.sp)
    }
}

/**
 * An artist Qobuz knows but the account does not hold: one `artist/get` with its
 * releases, then the normal release pages. It exists because a search result can
 * name a person the local catalogue has never seen.
 */
@Composable
fun ArtistQScreen(model: AppModel, route: Route.ArtistQ, onBack: () -> Unit) {
    LaunchedEffect(route.qid) { model.loadRemoteArtist(route.qid) }
    val name = route.name.ifBlank { model.remoteArtist?.name ?: "Artist" }
    Column(Modifier.fillMaxSize()) {
        BackTopBar("Artist", onBack = onBack)
        Column(Modifier.weight(1f).padding(horizontal = Spacing.screen)) {
            // the same head as a library artist's page: picture, name, one line
            Row(verticalAlignment = Alignment.CenterVertically) {
                CoverArt(name, 88.dp, radius = 44.dp, cover = model.remoteArtist?.cover ?: route.cover)
                Spacer(Modifier.width(14.dp))
                Column(Modifier.weight(1f)) {
                    Text(
                        name,
                        style = androidx.compose.material3.MaterialTheme.typography.headlineSmall,
                        color = Palette.text,
                        maxLines = 2, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.searchHeading()
                    )
                    val genre = model.remoteArtist?.genre?.ifBlank { route.genre } ?: route.genre
                    Text(
                        listOf(genre, "not in your library yet").filter { it.isNotBlank() }.joinToString(" · "),
                        color = Palette.textDim, fontSize = 13.sp
                    )
                }
            }
            if (model.remoteArtistLoading) {
                SearchWaiting("Asking Qobuz for this artist's releases…", Modifier.padding(top = 24.dp))
                return
            }
            val page = model.remoteArtist
            if (page == null) {
                // the reason itself arrives as the "artist/get failed: …" notice
                ErrorNotice(
                    "No artist came back.",
                    actionLabel = "Try again",
                    onAction = { model.loadRemoteArtist(route.qid) },
                    modifier = Modifier.padding(top = 16.dp)
                )
                return
            }
            SectionHeader(
                "Releases",
                Modifier.padding(top = 20.dp, bottom = 4.dp),
                count = "${page.albums.size}"
            )
            if (page.albums.isEmpty()) {
                Text(
                    "Qobuz lists no releases for this artist.",
                    color = Palette.textDim, fontSize = 13.sp,
                    modifier = Modifier.padding(top = 8.dp)
                )
            }
            LazyColumn(Modifier.weight(1f)) {
                items(page.albums) { a ->
                    Row(
                        Modifier.searchResultRow(onClickLabel = searchOpenLabel(Kind.ALBUM)) {
                            model.openAlbumQid(a.id, a.title, a.artist)
                        }.padding(vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        CoverArt(a.title, 48.dp, radius = 5.dp, cover = a.cover)
                        Spacer(Modifier.width(12.dp))
                        Column(Modifier.weight(1f)) {
                            Text(
                                a.title, color = Palette.text, fontSize = 15.sp,
                                fontWeight = FontWeight.Medium, maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            val tracks = if (a.tracksCount == 1) "1 track" else "${a.tracksCount} tracks"
                            Text(
                                "${a.artist} · ${a.year} · $tracks",
                                color = Palette.textDim, fontSize = 13.sp, maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        Spacer(Modifier.width(8.dp))
                        SearchKindBadge(a.kindLabel.uppercase())
                    }
                }
                item { Spacer(Modifier.height(24.dp)) }
            }
        }
    }
}
