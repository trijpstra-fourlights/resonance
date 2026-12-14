package com.resonance.music.ui

import android.view.HapticFeedbackConstants
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.resonance.music.taste.AlbumSuggestion
import kotlinx.coroutines.launch
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

/**
 * How far out from the middle a held-down thumb has to be before it is over a
 * sleeve rather than over the middle button — the desktop copy's own
 * `dial::DIAL_SCRUB_MIN`, the same 0.30 of the radius.
 *
 * The finger may go **down anywhere**, the middle included, and while it is held
 * down, moving through the suggestions makes each one in turn the selected one,
 * shown in the middle. Those are the person's own words of 2026-11-13 — "finger
 * down in the middle, and with finger down you go to each of the suggestions and
 * they are the 'selected' one, e.g. in the center" — and the gesture they asked
 * for on 2026-11-12 ("the quick selection should work with thumb down, like a
 * wheel selection mechanism").
 *
 * Lifting the finger means nothing any more: the swipe-it-off-the-wheel wave-off
 * went on 2026-11-13 ("the swipe to wave off should be removed, because it's
 * fucking annoying"), and replacing a suggestion is the button under the wheel.
 */
private const val DIAL_SCRUB_MIN = 0.30f

/** Where the middle button ends and the ring begins, for a *tap*: inside this
 *  share of the radius is the centre screen, which plays the highlighted
 *  release. A tap never waves anything away. */
private const val CENTRE_TAP_SHARE = 0.60f

/** The gestures the wheel answers to, in the words the hint line uses. */
private const val DIAL_HINT =
    "Press anywhere on the wheel \u2014 the middle too \u2014 and move to bring each suggestion " +
        "to the middle \u00b7 tap the middle to play it \u00b7 Replace suggestion asks for another"

/**
 * The listening dial: the top suggested releases arranged round a wheel, one in
 * the middle screen, with the centre button playing whatever is highlighted.
 *
 * It is one gesture away from music — tap a sleeve to bring it into the centre,
 * tap the centre to play the whole release — which is the point: the phone
 * should hand you a record, not a list to work through. Picking a sleeve also
 * works by dragging round the wheel, like a click wheel.
 *
 * A suggestion can be **replaced**: the record flies off with a short animation,
 * the engine is told the person passed on it (its artist and genre fall with it —
 * see `Recommender.suggestAlbums`), and another suggestion takes its place. That
 * is the **Replace suggestion** button and nothing else: the swipe that used to
 * do it was removed on 2026-11-13, because it is far too easy to throw a record
 * away by accident with a thumb. Every step of a gesture answers with a tap of
 * haptics, so the wheel feels like something in the hand rather than a picture.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AlbumDial(
    albums: List<AlbumSuggestion>,
    onPlay: (AlbumSuggestion) -> Unit,
    onOpen: (AlbumSuggestion) -> Unit,
    onWaveAway: (AlbumSuggestion) -> Unit = {},
    modifier: Modifier = Modifier
) {
    if (albums.isEmpty()) return
    val keys = albums.map { it.albumKey }
    var selected by remember { mutableIntStateOf(0) }
    // keep the highlight inside a shelf that shrank, without jumping to the top
    LaunchedEffect(albums.size) {
        if (selected > albums.lastIndex) selected = albums.lastIndex.coerceAtLeast(0)
    }
    val index = selected.coerceIn(0, albums.lastIndex)
    val chosen = albums[index]

    val view = LocalView.current
    val scope = rememberCoroutineScope()

    val covers = remember { mutableStateMapOf<String, ImageBitmap>() }
    LaunchedEffect(keys) {
        for (a in albums) {
            val url = a.cover ?: continue
            if (covers.containsKey(url)) continue
            val b = CoverCache.load(url)
            if (b != null) covers[url] = b.asImageBitmap()
        }
    }

    // A short pop when the highlight moves: the chosen sleeve breathes once, as
    // if the wheel had clicked into place. A spring rather than an ease, so it
    // settles with a touch of overshoot — the quick, physical feel of turning a
    // click wheel one detent.
    val pop = remember { Animatable(1f) }
    LaunchedEffect(index) {
        pop.snapTo(1.09f)
        pop.animateTo(
            1f,
            spring(
                dampingRatio = Spring.DampingRatioMediumBouncy,
                stiffness = Spring.StiffnessMedium
            )
        )
    }

    // The sleeve mid-replacement: which record, where it sat on the ring, and how
    // far its flight from the wheel has got. Raised by the Replace suggestion
    // button and by nothing else — the swipe that used to raise it is gone.
    var waving by remember { mutableStateOf<WavingSleeve?>(null) }

    fun tick() {
        view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
    }

    fun buzz() {
        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
    }

    fun press() {
        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
    }

    /** Where a ring slot sits, as a share of the wheel, shared by the drawing and
     *  the gesture so a waving sleeve leaves from exactly where it was. */
    fun slotOffset(slot: Int, count: Int, radius: Float): Offset {
        val angle = Math.toRadians(-90.0 + slot * (360.0 / count))
        return Offset((cos(angle) * radius).toFloat(), (sin(angle) * radius).toFloat())
    }

    /** Which sleeve a point on the wheel belongs to. The sleeves sit at
     *  -90° + i·(360/n), so the inverse is a plain angle division. */
    fun indexAt(dx: Float, dy: Float): Int {
        val deg = Math.toDegrees(atan2(dy, dx).toDouble())
        val step = 360.0 / albums.size
        var i = ((deg + 90.0) / step).roundToInt()
        i = ((i % albums.size) + albums.size) % albums.size
        return i
    }

    fun waveOff(slot: Int, album: AlbumSuggestion, count: Int, radius: Float) {
        if (waving != null) return
        buzz()
        val flight = WavingSleeve(
            album = album,
            slot = slot,
            count = count,
            radius = radius,
            progress = Animatable(0f)
        )
        waving = flight
        scope.launch {
            // quick: the sleeve is off the wheel fast, so the suggestion that
            // takes its place appears while the flick still reads as a flick
            flight.progress.animateTo(
                1f,
                tween(durationMillis = 200, easing = FastOutSlowInEasing)
            )
            onWaveAway(album)
            if (waving === flight) waving = null
        }
    }

    Column(
        modifier.fillMaxWidth(),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Box(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 8.dp)
                .aspectRatio(1f)
                .semantics {
                    contentDescription =
                        "Suggested albums dial. Highlighted: ${chosen.title} by ${chosen.artist}. " +
                            "Move with a finger held down to bring each suggestion to the middle. " +
                            "Use Replace suggestion to ask for another."
                }
                .pointerInput(keys) {
                    detectTapGestures { offset ->
                        val cx = size.width / 2f
                        val cy = size.height / 2f
                        val dx = offset.x - cx
                        val dy = offset.y - cy
                        val radius = min(size.width, size.height) / 2f
                        if (hypot(dx, dy) <= radius * CENTRE_TAP_SHARE) {
                            press()
                            onPlay(albums[selected.coerceIn(0, albums.lastIndex)])
                        } else {
                            tick()
                            selected = indexAt(dx, dy)
                        }
                    }
                }
                .pointerInput(keys) {
                    detectDragGestures(
                        onDragStart = { offset ->
                            val cx = size.width / 2f
                            val cy = size.height / 2f
                            val dx = offset.x - cx
                            val dy = offset.y - cy
                            val radius = min(size.width, size.height) / 2f
                            // The finger may land **anywhere** — on a sleeve, or
                            // right in the middle, which is where a thumb goes.
                            // A landing on the ring picks that sleeve at once;
                            // from the middle it is the moving that picks.
                            if (hypot(dx, dy) >= radius * DIAL_SCRUB_MIN) {
                                val slot = indexAt(dx, dy)
                                if (slot != selected) {
                                    tick()
                                    selected = slot
                                }
                            }
                        },
                        onDrag = { change, _ ->
                            change.consume()
                            val cx = size.width / 2f
                            val cy = size.height / 2f
                            val radius = min(size.width, size.height) / 2f
                            val dx = change.position.x - cx
                            val dy = change.position.y - cy
                            // With the finger held down, going to a suggestion
                            // makes it the selected one — the sleeve the middle is
                            // showing. That is the whole gesture: you go to each of
                            // the suggestions and each becomes the selected one.
                            if (hypot(dx, dy) >= radius * DIAL_SCRUB_MIN) {
                                val slot = indexAt(dx, dy)
                                if (slot != selected) {
                                    tick()
                                    selected = slot
                                }
                            }
                        }
                    )
                }
        ) {
            Canvas(Modifier.fillMaxWidth().aspectRatio(1f)) {
                val w = size.width
                val h = size.height
                val cx = w / 2f
                val cy = h / 2f
                val r = min(w, h) / 2f
                val centre = Offset(cx, cy)

                // the wheel itself: a dark disc with a lit rim
                drawCircle(
                    brush = Brush.radialGradient(
                        colors = listOf(Palette.surfaceHigh, Palette.background),
                        center = Offset(cx, cy - r * 0.25f),
                        radius = r * 1.25f
                    ),
                    radius = r * 0.995f,
                    center = centre
                )
                drawCircle(
                    color = Palette.line,
                    radius = r * 0.995f,
                    center = centre,
                    style = Stroke(width = 1.5.dp.toPx())
                )

                val ringR = r * 0.755f
                val coverSide = r * 0.40f
                val halfCover = coverSide / 2f
                val popScale = pop.value

                for ((i, a) in albums.withIndex()) {
                    val pos = centre + slotOffset(i, albums.size, ringR)
                    val isSelected = i == index

                    // soft shadow under every sleeve
                    drawCircle(
                        color = Color.Black.copy(alpha = 0.35f),
                        radius = halfCover * 1.06f,
                        center = Offset(pos.x, pos.y + 2.dp.toPx())
                    )

                    if (isSelected) {
                        drawCircle(
                            color = Palette.accent.copy(alpha = 0.22f),
                            radius = (halfCover + 10.dp.toPx()) * popScale,
                            center = pos
                        )
                    }

                    // the sleeves that are not highlighted sit a touch smaller
                    // and dimmer, so the wheel reads as a ring with one face
                    // brought forward rather than a flat set of tiles
                    val depth = if (isSelected) 1f else 0.93f
                    val faceAlpha = if (isSelected) 1f else 0.9f
                    val side = if (isSelected) coverSide * popScale else coverSide * depth
                    val half = side / 2f
                    val bitmap = a.cover?.let { covers[it] }
                    if (bitmap != null) {
                        val path = Path().apply {
                            addRoundRect(
                                RoundRect(
                                    rect = Rect(
                                        left = pos.x - half,
                                        top = pos.y - half,
                                        right = pos.x + half,
                                        bottom = pos.y + half
                                    ),
                                    cornerRadius = CornerRadius(side * 0.16f)
                                )
                            )
                        }
                        clipPath(path) {
                            drawImage(
                                image = bitmap,
                                dstOffset = IntOffset((pos.x - half).roundToInt(), (pos.y - half).roundToInt()),
                                dstSize = IntSize(side.roundToInt(), side.roundToInt()),
                                alpha = faceAlpha
                            )
                        }
                    } else {
                        val hue = ((a.title.hashCode() and 0x7fffffff) % 360).toFloat()
                        drawRoundRect(
                            brush = Brush.linearGradient(
                                listOf(
                                    Color.hsv(hue, 0.42f, 0.42f),
                                    Color.hsv((hue + 38f) % 360f, 0.55f, 0.20f)
                                ),
                                start = Offset(pos.x - half, pos.y - half),
                                end = Offset(pos.x + half, pos.y + half)
                            ),
                            topLeft = Offset(pos.x - half, pos.y - half),
                            size = Size(side, side),
                            cornerRadius = CornerRadius(side * 0.16f),
                            alpha = faceAlpha
                        )
                    }

                    if (isSelected) {
                        // the accent ring on the sleeve the middle is showing
                        drawRoundRect(
                            color = Palette.accent,
                            topLeft = Offset(pos.x - half, pos.y - half),
                            size = Size(side, side),
                            cornerRadius = CornerRadius(side * 0.16f),
                            style = Stroke(width = 2.5.dp.toPx())
                        )
                    }
                }

                // the centre screen: the highlighted sleeve, dimmed, with a play
                // button over it
                val screenR = r * 0.575f
                drawCircle(color = Palette.surface, radius = screenR + 4.dp.toPx(), center = centre)
                val centreBmp = chosen.cover?.let { covers[it] }
                if (centreBmp != null) {
                    val side = screenR * 2f
                    val path = Path().apply {
                        addOval(
                            Rect(
                                left = cx - screenR,
                                top = cy - screenR,
                                right = cx + screenR,
                                bottom = cy + screenR
                            )
                        )
                    }
                    clipPath(path) {
                        drawImage(
                            image = centreBmp,
                            dstOffset = IntOffset((cx - screenR).roundToInt(), (cy - screenR).roundToInt()),
                            dstSize = IntSize(side.roundToInt(), side.roundToInt())
                        )
                        drawRect(
                            color = Color.Black.copy(alpha = 0.42f),
                            topLeft = Offset(cx - screenR, cy - screenR),
                            size = Size(side, side)
                        )
                    }
                } else {
                    drawCircle(color = Palette.surfaceHigh, radius = screenR, center = centre)
                }
                drawCircle(
                    color = Palette.accent.copy(alpha = 0.55f),
                    radius = screenR * popScale,
                    center = centre,
                    style = Stroke(width = 1.5.dp.toPx())
                )

                val t = r * 0.115f * popScale
                val triangle = Path().apply {
                    moveTo(cx - t * 0.75f, cy - t)
                    lineTo(cx + t * 0.95f, cy)
                    lineTo(cx - t * 0.75f, cy + t)
                    close()
                }
                drawPath(triangle, color = Color.White)

                // the sleeve that was waved away, still flying off the wheel
                waving?.let { flyAway(it, centre, ringR, coverSide, covers) }
            }
        }

        Spacer(Modifier.height(12.dp))
        Text(
            chosen.title,
            color = Palette.text,
            fontSize = 19.sp,
            fontWeight = FontWeight.SemiBold,
            textAlign = TextAlign.Center,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis
        )
        Spacer(Modifier.height(2.dp))
        Text(
            chosen.artist,
            color = Palette.textDim,
            fontSize = 14.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        Text(
            listOfNotNull(
                chosen.year.takeIf { it > 0 }?.toString(),
                chosen.genre.takeIf { it.isNotBlank() },
                "${chosen.trackCount} track${if (chosen.trackCount == 1) "" else "s"}"
            ).joinToString(" · "),
            color = Palette.textDim,
            fontSize = 12.sp,
            maxLines = 1
        )
        Spacer(Modifier.height(6.dp))
        Text(
            chosen.reasons.firstOrNull().orEmpty(),
            color = if (chosen.exploratory) Palette.accentSoft else Palette.textDim,
            fontSize = 12.sp,
            lineHeight = 16.sp,
            textAlign = TextAlign.Center,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis
        )
        Spacer(Modifier.height(6.dp))
        // wraps onto a second line on a narrow phone rather than squeezing the
        // last action into two lines of its own
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)
        ) {
            PillAction("Play album", filled = true) {
                press()
                onPlay(chosen)
            }
            PillAction("Open album") {
                press()
                onOpen(chosen)
            }
            // A plain button, not a gesture: the person's own ask of 2026-11-13
            // ("we still need a 'replace this suggestion'-action though, but it
            // should just be a button").
            PillAction("Replace suggestion") { waveOff(index, chosen, albums.size, 1f) }
        }
        Spacer(Modifier.height(4.dp))
        Text(
            DIAL_HINT,
            color = Palette.textDim,
            fontSize = 12.sp,
            lineHeight = 16.sp,
            textAlign = TextAlign.Center
        )
        Spacer(Modifier.height(4.dp))
        // Step round the ring without a swipe: the same selection the sleeves
        // give, for one-handed use and for anyone who cannot hit a sleeve.
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            StepButton("‹", "Previous album") {
                tick()
                selected = ((index - 1) % albums.size + albums.size) % albums.size
            }
            Text(
                "${index + 1} of ${albums.size}",
                color = Palette.textDim, fontSize = 12.sp
            )
            StepButton("›", "Next album") {
                tick()
                selected = (index + 1) % albums.size
            }
        }
    }
}

/** A sleeve caught mid-flight off the wheel: which record, where it sat, and how
 *  far its flight has got — read while it is drawn, so the wheel never shows a
 *  gap where a sleeve used to be. */
private class WavingSleeve(
    val album: AlbumSuggestion,
    val slot: Int,
    val count: Int,
    val radius: Float,
    val progress: Animatable<Float, *>
)

/** Draws the waving sleeve: it leaves along its own spoke, shrinking and fading,
 *  so a waved-away record reads as thrown off the wheel rather than deleted. */
private fun DrawScope.flyAway(
    wave: WavingSleeve,
    centre: Offset,
    ringR: Float,
    coverSide: Float,
    covers: Map<String, ImageBitmap>
) {
    val p = wave.progress.value
    val angle = Math.toRadians(-90.0 + wave.slot * (360.0 / wave.count))
    val home = centre + Offset(
        (cos(angle) * ringR).toFloat(),
        (sin(angle) * ringR).toFloat()
    )
    val travel = ringR * 0.9f * p
    val pos = home + Offset((cos(angle) * travel).toFloat(), (sin(angle) * travel).toFloat())
    val side = coverSide * (1f - 0.45f * p)
    val half = side / 2f
    val alpha = (1f - p).coerceIn(0f, 1f)
    // a slight spin on the way off, one way or the other by where it sat, so a
    // waved-away sleeve reads as flicked rather than merely faded
    val spin = 18f * p * if (wave.slot % 2 == 0) 1f else -1f
    val bitmap = wave.album.cover?.let { covers[it] }
    rotate(degrees = spin, pivot = pos) {
        if (bitmap != null) {
            drawImage(
                image = bitmap,
                dstOffset = IntOffset((pos.x - half).roundToInt(), (pos.y - half).roundToInt()),
                dstSize = IntSize(side.roundToInt(), side.roundToInt()),
                alpha = alpha
            )
        } else {
            val hue = ((wave.album.title.hashCode() and 0x7fffffff) % 360).toFloat()
            drawRoundRect(
                color = Color.hsv(hue, 0.5f, 0.5f).copy(alpha = alpha),
                topLeft = Offset(pos.x - half, pos.y - half),
                size = Size(side, side),
                cornerRadius = CornerRadius(side * 0.16f)
            )
        }
    }
}

/** One chevron of the dial's stepper: a full [MinTouchTarget] round button,
 *  announced as a button with its label. */
@Composable
private fun StepButton(glyph: String, label: String, onClick: () -> Unit) {
    Box(
        Modifier
            .size(MinTouchTarget)
            .clip(RoundedCornerShape(50))
            .background(Palette.surfaceHigh)
            .clickable(role = Role.Button) { onClick() }
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center
    ) {
        Text(glyph, color = Palette.text, fontSize = 20.sp, fontWeight = FontWeight.Medium)
    }
}

/**
 * A compact filled/outline action, used by the dial and the shelf cards.
 *
 * The pill that is drawn stays compact, but what a thumb can press around it is
 * a full [MinTouchTarget] tall (Material's 48dp), and it is announced as a
 * button. The press ripple stays inside the pill's own shape.
 */
@Composable
fun PillAction(text: String, filled: Boolean = false, onClick: () -> Unit) {
    val press = remember { MutableInteractionSource() }
    Box(
        Modifier
            .heightIn(min = MinTouchTarget)
            .widthIn(min = MinTouchTarget)
            .clickable(interactionSource = press, indication = null, role = Role.Button) { onClick() },
        contentAlignment = Alignment.Center
    ) {
        Box(
            Modifier
                .clip(RoundedCornerShape(50))
                .background(if (filled) Palette.accent else Palette.surfaceHigh)
                .indication(press, ripple())
                .heightIn(min = 36.dp)
                .padding(horizontal = 16.dp, vertical = 8.dp),
            contentAlignment = Alignment.Center
        ) {
            Text(
                text,
                color = if (filled) Color.White else Palette.textDim,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium
            )
        }
    }
}

/**
 * One release on the "Albums for you" shelf: the real sleeve, what it is, why it
 * was picked, and the two things you can do with it.
 */
@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
fun AlbumCard(
    suggestion: AlbumSuggestion,
    onPlay: () -> Unit,
    onOpen: () -> Unit,
    onWaveAway: () -> Unit = {},
    onLongClick: (() -> Unit)? = null
) {
    Column(
        Modifier
            .width(162.dp)
            .combinedClickable(
                onClick = onOpen,
                onLongClick = onLongClick,
                onLongClickLabel = if (onLongClick != null) "Release options" else null
            )
    ) {
        Box {
            CoverArt(
                seed = suggestion.title,
                size = 162.dp,
                radius = 12.dp,
                cover = suggestion.cover
            )
            if (!suggestion.inLibrary) {
                Box(
                    Modifier
                        .padding(7.dp)
                        .clip(RoundedCornerShape(5.dp))
                        .background(Color.Black.copy(alpha = 0.62f))
                        .padding(horizontal = 6.dp, vertical = 2.dp)
                ) {
                    Text("NEW", color = Palette.accentSoft, fontSize = 10.sp, fontWeight = FontWeight.Bold)
                }
            }
        }
        Spacer(Modifier.height(8.dp))
        Text(
            suggestion.title,
            color = Palette.text,
            fontSize = 13.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            lineHeight = 17.sp
        )
        Text(
            suggestion.artist,
            color = Palette.textDim,
            fontSize = 12.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        Text(
            listOfNotNull(
                suggestion.year.takeIf { it > 0 }?.toString(),
                suggestion.genre.takeIf { it.isNotBlank() },
                "${suggestion.trackCount} track${if (suggestion.trackCount == 1) "" else "s"}"
            ).joinToString(" · "),
            color = Palette.textDim,
            fontSize = 10.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        Spacer(Modifier.height(4.dp))
        Text(
            suggestion.reasons.firstOrNull().orEmpty(),
            color = if (suggestion.exploratory) Palette.accentSoft else Palette.textDim,
            fontSize = 10.sp,
            lineHeight = 14.sp,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis
        )
        Spacer(Modifier.height(4.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            PillAction("Play", filled = true) { onPlay() }
            PillAction("Open") { onOpen() }
        }
        // a quiet text action, but a full-height target announced as a button
        Box(
            Modifier
                .heightIn(min = MinTouchTarget)
                .clip(RoundedCornerShape(50))
                .clickable(role = Role.Button) { onWaveAway() }
                .padding(horizontal = 6.dp),
            contentAlignment = Alignment.CenterStart
        ) {
            Text("Replace suggestion", color = Palette.textDim, fontSize = 12.sp)
        }
    }
}
