package com.resonance.music.ui

import android.annotation.SuppressLint
import android.os.Build
import android.view.HapticFeedbackConstants
import androidx.compose.animation.Crossfade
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
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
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
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.resonance.music.taste.ALBUM_DIAL_SIZE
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

/** The gestures the wheel answers to, in full. Since the dial UX round of
 *  2026-12-15 it sits behind Details under the wheel ([DIAL_HINT_TOPIC]), with
 *  [DIAL_SHORT_HINT] as the one line always shown: the three-line hint pushed
 *  the stepper about 290dp below the wheel it turns. No word of it was lost. */
internal const val DIAL_HINT =
    "Press anywhere on the wheel \u2014 the middle too \u2014 and move to bring each suggestion " +
        "to the middle \u00b7 tap the middle to play it \u00b7 Replace suggestion asks for another"

/** The one short hint line under the wheel's buttons: one line on a 360dp
 *  phone (the plan's longer "Hold anywhere on the wheel and move to pick" wrapped
 *  to two even at 393dp). "Anywhere, the middle too" is said in full in
 *  [DIAL_HINT], behind Details right under it. */
internal const val DIAL_SHORT_HINT = "Hold and move to pick \u00b7 tap the middle to play"

/** What the Details toggle that holds [DIAL_HINT] is about, for a screen reader
 *  (`detailsToggleDescription`). */
internal const val DIAL_HINT_TOPIC = "how the wheel works"

/**
 * The caption over the wheel on For you, for a wheel holding [count] records.
 *
 * The dial UX round of 2026-12-15 moved the gestures out of this caption (they
 * are the wheel's own [DIAL_SHORT_HINT] now) and wrote "the dial · five releases
 * picked for you" in their place — which For you then showed over "Nothing on
 * the wheel yet", and over a wheel of three whose stepper said "n of 3". The
 * caption counts what is on the wheel now; an empty wheel says what it is for,
 * "up to five", and its empty state below says why it is empty.
 */
internal fun dialCaption(count: Int): String {
    val words = listOf("one", "two", "three", "four", "five")
    return when {
        count <= 0 ->
            "the dial \u00b7 up to ${words.getOrNull(ALBUM_DIAL_SIZE - 1) ?: ALBUM_DIAL_SIZE} releases picked for you"
        count == 1 -> "the dial \u00b7 one release picked for you"
        else -> "the dial \u00b7 ${words.getOrNull(count - 1) ?: count.toString()} releases picked for you"
    }
}

/** How long the middle takes to cross from one record to the next when the pick
 *  moves: short enough that a thumb running round the ring is never waiting on
 *  it, long enough that the middle reads as turning rather than flickering. */
private const val CENTRE_CROSSFADE_MS = 120

/** What just happened on the wheel, for [dialHaptic]. */
enum class DialHaptic {
    /** A finger on the disc moved past touch slop and the wheel took hold. */
    GRAB,
    /** The pick moved one record (a drag, a tap on a sleeve, the stepper). */
    STEP,
    /** The picked record starts playing (the middle, or Play album). */
    PLAY,
    /** Open album. */
    OPEN,
    /** Replace suggestion. */
    REPLACE
}

/**
 * The haptic constant for [event] on Android [sdkInt].
 *
 * Until the dial UX round of 2026-12-15 a grab and a step were both
 * `CLOCK_TICK` and playing was `VIRTUAL_KEY`, the same as opening, so the hand
 * could not tell taking hold of the wheel from it moving one, nor "it plays"
 * from "it opens" (audit 3 of that round). The constants Android added for
 * exactly these are used where the phone has them — `GESTURE_START` and
 * `CONFIRM` from API 30, `SEGMENT_FREQUENT_TICK` from API 34 — and the older
 * constant that felt closest elsewhere. Open album and Replace suggestion keep
 * what they had. `View.performHapticFeedback` still honours the system's own
 * haptics setting for every one. A pure function so `DialHapticTest` can pin it:
 * a JVM test cannot feel a buzz.
 */
@SuppressLint("InlinedApi") // each newer constant is only returned on an SDK that has it
internal fun dialHaptic(event: DialHaptic, sdkInt: Int): Int = when (event) {
    DialHaptic.GRAB ->
        if (sdkInt >= 30) HapticFeedbackConstants.GESTURE_START else HapticFeedbackConstants.KEYBOARD_TAP
    DialHaptic.STEP ->
        if (sdkInt >= 34) HapticFeedbackConstants.SEGMENT_FREQUENT_TICK else HapticFeedbackConstants.CLOCK_TICK
    DialHaptic.PLAY ->
        if (sdkInt >= 30) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.LONG_PRESS
    DialHaptic.OPEN -> HapticFeedbackConstants.VIRTUAL_KEY
    DialHaptic.REPLACE -> HapticFeedbackConstants.LONG_PRESS
}

/**
 * Which position on the wheel is picked, now that it holds [keys], when it last
 * held [shown] and the record picked was [pickedKey] at [pickedIndex].
 *
 * The pick is a **record**, not a position (dial UX round of 2026-12-15, item 3):
 *  - while the picked record is still on the wheel, it stays picked wherever the
 *    shelf moved it;
 *  - when it has left (Replace suggestion re-ranks the whole shelf,
 *    `Repository.dismissAlbum`, so whatever lands in its old position is
 *    usually some other record), the record that came in is picked — the one the
 *    person just asked for;
 *  - otherwise the old position, kept inside a wheel that shrank.
 *
 * It used to be a bare `remember`ed index: it went back to the first record
 * whenever For you scrolled the wheel away and back, and after a replace it
 * lit whichever record moved into the slot.
 */
internal fun dialPick(shown: List<Int>, keys: List<Int>, pickedKey: Int?, pickedIndex: Int): Int {
    if (keys.isEmpty()) return 0
    if (pickedKey != null) {
        val stayed = keys.indexOf(pickedKey)
        if (stayed >= 0) return stayed
        val cameIn = keys.indexOfFirst { it !in shown }
        if (cameIn >= 0) return cameIn
    }
    return pickedIndex.coerceIn(0, keys.lastIndex)
}

/** The keys the wheel drew last time, read by [dialPick] on the next
 *  composition. A plain holder, not state: nothing is drawn from it. */
private class ShownKeys(var keys: List<Int>)

/** The hue-gradient stand-in for a release without a cover, the same for a
 *  sleeve on the ring and for the middle (which used to be a flat grey disc
 *  for such a release, so the middle showed nothing of the record picked). */
private fun sleeveBrush(album: AlbumSuggestion, topLeft: Offset, bottomRight: Offset): Brush {
    val hue = ((album.title.hashCode() and 0x7fffffff) % 360).toFloat()
    return Brush.linearGradient(
        listOf(
            Color.hsv(hue, 0.42f, 0.42f),
            Color.hsv((hue + 38f) % 360f, 0.55f, 0.20f)
        ),
        start = topLeft,
        end = bottomRight
    )
}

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
 *
 * The dial UX round of 2026-12-15 (Thomas, 2026-12-15: "I'd also like to use the
 * iPod-style picker there (and improve it as such; its UX is not very good at the
 * moment)"; the plan and its three audits are in that round's PR) changed what is
 * around those rules and none of the rules:
 *  1. the middle always shows the picked record — a gradient when it has no
 *     cover, a small scrim behind the play triangle only — and crosses over in
 *     [CENTRE_CROSSFADE_MS]; the sleeves are drawn over the middle, so the
 *     picked sleeve's halo and accent frame are never hidden; the others are
 *     dimmed further, and the picked cover is loaded first;
 *  2. the wheel holds at most [ALBUM_DIAL_SIZE] releases, whoever calls it;
 *  3. the pick is a record and survives the list scrolling it away ([dialPick]);
 *  5. a finger that goes down in the corners of the wheel's square — outside
 *     the disc — is the page's: it scrolls For you and a tap there picks
 *     nothing; on the disc everything is as it was;
 *  6. the stepper sits right under the wheel; Replace suggestion has a row of
 *     its own, never Play's neighbour; one short hint line, the full text behind
 *     Details; an exploratory pick says "Stretch";
 *  7. a screen reader hears "n of 5: Title by Artist", double-tap plays and
 *     says so, and the wheel's actions step, open and replace;
 *  8. the haptics tell taking hold, a step and playing apart ([dialHaptic]).
 * (Item 4, Undo after a replace, is the notice's: `AppModel.waveAway`.)
 */
@Composable
fun AlbumDial(
    albums: List<AlbumSuggestion>,
    onPlay: (AlbumSuggestion) -> Unit,
    onOpen: (AlbumSuggestion) -> Unit,
    onWaveAway: (AlbumSuggestion) -> Unit = {},
    modifier: Modifier = Modifier
) {
    // the wheel holds five, as the desktop's does (`src/dial.rs`, `.take(ALBUM_DIAL_SIZE)`)
    val wheel = albums.take(ALBUM_DIAL_SIZE)
    if (wheel.isEmpty()) return
    val keys = wheel.map { it.albumKey }

    // The pick, kept as the record's key (and its last position, for a wheel
    // that shrank) in saveable state, so it outlives the LazyColumn disposing
    // the wheel when For you scrolls past it. See [dialPick].
    var pickedKey by rememberSaveable { mutableStateOf<Int?>(null) }
    var pickedIndex by rememberSaveable { mutableIntStateOf(0) }
    val shown = remember { ShownKeys(keys) }
    val index = dialPick(shown.keys, keys, pickedKey, pickedIndex)
    val chosen = wheel[index]

    val view = LocalView.current
    val scope = rememberCoroutineScope()

    fun haptic(event: DialHaptic) {
        view.performHapticFeedback(dialHaptic(event, Build.VERSION.SDK_INT))
    }

    /** The position picked right now, for the gestures and the actions, which
     *  run between compositions: it reads the state the last [pick] wrote. */
    fun livePick(): Int = dialPick(shown.keys, keys, pickedKey, pickedIndex)

    fun pick(i: Int) {
        pickedKey = keys[i]
        pickedIndex = i
    }

    fun step(by: Int) {
        haptic(DialHaptic.STEP)
        pick(((livePick() + by) % wheel.size + wheel.size) % wheel.size)
    }

    // The record this wheel's own Replace suggestion sent away, until it has
    // left the wheel. Only that departure clicks: the shelf also ranks again by
    // itself (a play, a discovery run), and the wheel is rebuilt from saved
    // state when For you scrolls back to it — after which the old pick may be
    // gone without the hand having done anything. A plain holder, not state:
    // it is read and cleared in the SideEffect below and drives no drawing.
    // (Verifier finding on the dial UX round, 2026-12-15: the step buzzed on
    // any departure of the picked record, for whatever reason.)
    val replaced = remember { arrayOfNulls<Int>(1) }

    SideEffect {
        // the record Replace suggestion sent away has left the wheel and another
        // was picked in its place: the hand feels the wheel click over to it
        val gone = replaced[0]
        if (gone != null && gone !in keys) {
            if (pickedKey == gone) haptic(DialHaptic.STEP)
            replaced[0] = null
        }
        shown.keys = keys
        pickedKey = chosen.albumKey
        pickedIndex = index
    }

    val covers = remember { mutableStateMapOf<String, ImageBitmap>() }
    LaunchedEffect(keys) {
        // the picked record's cover first: it is the one drawn largest, in the middle
        for (a in listOf(chosen) + wheel.filter { it.albumKey != chosen.albumKey }) {
            val url = a.cover ?: continue
            if (covers.containsKey(url)) continue
            val b = CoverCache.load(url)
            if (b != null) covers[url] = b.asImageBitmap()
        }
    }

    // A short pop when the highlight moves: the chosen sleeve breathes once, as
    // if the wheel had clicked into place. A spring rather than an ease, so it
    // settles with a touch of overshoot — the quick, physical feel of turning a
    // click wheel one detent. Keyed on the record, so a replace that leaves the
    // pick in the same position still clicks.
    val pop = remember { Animatable(1f) }
    LaunchedEffect(chosen.albumKey) {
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
        val step = 360.0 / wheel.size
        var i = ((deg + 90.0) / step).roundToInt()
        i = ((i % wheel.size) + wheel.size) % wheel.size
        return i
    }

    fun waveOff(slot: Int, album: AlbumSuggestion, count: Int, radius: Float) {
        if (waving != null) return
        haptic(DialHaptic.REPLACE)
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
            replaced[0] = album.albumKey
            onWaveAway(album)
            if (waving === flight) waving = null
        }
    }

    fun play() {
        haptic(DialHaptic.PLAY)
        onPlay(wheel[livePick()])
    }

    fun open() {
        haptic(DialHaptic.OPEN)
        onOpen(wheel[livePick()])
    }

    fun replace() {
        val at = livePick()
        waveOff(at, wheel[at], wheel.size, 1f)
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
                    // Nothing here asks for a held finger, which a screen reader
                    // cannot give: double-tap plays, the actions do the rest.
                    contentDescription =
                        "Suggested albums dial. Double-tap to play the record in the middle; " +
                            "use the actions for the next or previous suggestion, to open it " +
                            "or to replace it."
                    stateDescription = "${index + 1} of ${wheel.size}: ${chosen.title} by ${chosen.artist}"
                    onClick(label = "Play ${chosen.title}") { play(); true }
                    customActions = listOf(
                        CustomAccessibilityAction("Next suggestion") { step(1); true },
                        CustomAccessibilityAction("Previous suggestion") { step(-1); true },
                        CustomAccessibilityAction("Open album") { open(); true },
                        CustomAccessibilityAction("Replace suggestion") { replace(); true }
                    )
                }
                .pointerInput(keys) {
                    // One gesture loop for taps and drags, which decides by where
                    // the finger first went down (dial UX round of 2026-12-15,
                    // item 5). The wheel is a disc in a square; the square's four
                    // corners are not the wheel, and the old pair of detectors
                    // took every touch on all of it — a corner tap even picked a
                    // sleeve, and the whole 345dp square was a dead zone for
                    // scrolling For you. Now:
                    //  - down outside the disc: nothing is consumed, so the list
                    //    scrolls and a tap there picks nothing;
                    //  - down on the disc, the middle included: exactly as before.
                    //    Past touch slop the wheel takes hold (consuming the move,
                    //    so the page stays put) and, with the finger held, every
                    //    move that is DIAL_SCRUB_MIN out brings the sleeve under it
                    //    to the middle, with no outer bound — past the rim too.
                    //    Lifting after a move does nothing. A tap that never
                    //    moved plays inside CENTRE_TAP_SHARE and picks the sleeve
                    //    it was on outside it.
                    //  - a down something above already took is not a tap. A
                    //    flinging For you takes the down that stops it (its
                    //    drag detector consumes it in the Initial pass, before
                    //    the wheel sees it); detectTapGestures used to honour
                    //    that by waiting for an unconsumed down, and the single
                    //    loop did not, so the thumb that stopped a fling on the
                    //    middle played the record (verifier finding on the dial
                    //    UX round, 2026-12-15). The turn still starts from such
                    //    a down, as detectDragGestures' did.
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        val tapAllowed = !down.isConsumed
                        val cx = size.width / 2f
                        val cy = size.height / 2f
                        val radius = min(size.width, size.height) / 2f
                        if (hypot(down.position.x - cx, down.position.y - cy) > radius) {
                            return@awaitEachGesture
                        }
                        down.consume()

                        fun pickAt(p: Offset) {
                            val dx = p.x - cx
                            val dy = p.y - cy
                            // The finger may land **anywhere** — on a sleeve, or
                            // right in the middle, which is where a thumb goes.
                            // With the finger held down, going to a suggestion
                            // makes it the selected one — the sleeve the middle is
                            // showing. That is the whole gesture: you go to each of
                            // the suggestions and each becomes the selected one.
                            if (hypot(dx, dy) >= radius * DIAL_SCRUB_MIN) {
                                val slot = indexAt(dx, dy)
                                if (slot != livePick()) {
                                    haptic(DialHaptic.STEP)
                                    pick(slot)
                                }
                            }
                        }

                        val slop = viewConfiguration.touchSlop
                        var held = false
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if (change.changedToUpIgnoreConsumed()) {
                                if (tapAllowed && !held && !change.isConsumed) {
                                    val dx = change.position.x - cx
                                    val dy = change.position.y - cy
                                    if (hypot(dx, dy) <= radius * CENTRE_TAP_SHARE) {
                                        play()
                                    } else {
                                        haptic(DialHaptic.STEP)
                                        pick(indexAt(dx, dy))
                                    }
                                }
                                break
                            }
                            if (held) {
                                change.consume()
                                pickAt(change.position)
                            } else if (change.isConsumed) {
                                break // something above took this touch; neither a tap nor a turn
                            } else if ((change.position - down.position).getDistance() > slop) {
                                held = true
                                haptic(DialHaptic.GRAB)
                                change.consume()
                                pickAt(change.position)
                            }
                        }
                    }
                }
        ) {
            val wheelSize = Modifier.fillMaxWidth().aspectRatio(1f)

            // Layer 1: the wheel itself, a dark disc with a lit rim, and the
            // centre screen's backing.
            Canvas(wheelSize) {
                val w = size.width
                val h = size.height
                val cx = w / 2f
                val cy = h / 2f
                val r = min(w, h) / 2f
                val centre = Offset(cx, cy)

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

                // A soft shadow under every sleeve, drawn here, under the centre
                // screen, rather than with the sleeves: the screen covers the
                // part of it that would otherwise show as a dark arc on the
                // record in the middle, as it did when the screen was drawn last.
                val halfCover = r * 0.40f / 2f
                for (i in wheel.indices) {
                    val pos = centre + slotOffset(i, wheel.size, r * 0.755f)
                    drawCircle(
                        color = Color.Black.copy(alpha = 0.35f),
                        radius = halfCover * 1.06f,
                        center = Offset(pos.x, pos.y + 2.dp.toPx())
                    )
                }

                drawCircle(color = Palette.surface, radius = r * 0.575f + 4.dp.toPx(), center = centre)
            }

            // Layer 2: the centre screen's face — the picked record, whole, never
            // a blank grey disc — crossing over to the next record when the pick
            // moves.
            Crossfade(
                targetState = chosen,
                animationSpec = tween(CENTRE_CROSSFADE_MS),
                label = "dial centre"
            ) { shownRecord ->
                Canvas(wheelSize) {
                    val cx = size.width / 2f
                    val cy = size.height / 2f
                    val screenR = min(size.width, size.height) / 2f * 0.575f
                    val topLeft = Offset(cx - screenR, cy - screenR)
                    val face = shownRecord.cover?.let { covers[it] }
                    if (face != null) {
                        val side = screenR * 2f
                        clipPath(Path().apply { addOval(Rect(topLeft, Size(side, side))) }) {
                            drawImage(
                                image = face,
                                dstOffset = IntOffset(topLeft.x.roundToInt(), topLeft.y.roundToInt()),
                                dstSize = IntSize(side.roundToInt(), side.roundToInt())
                            )
                        }
                    } else {
                        drawCircle(
                            brush = sleeveBrush(shownRecord, topLeft, Offset(cx + screenR, cy + screenR)),
                            radius = screenR,
                            center = Offset(cx, cy)
                        )
                    }
                }
            }

            // Layer 3: the ring of sleeves, drawn over the centre screen so the
            // picked sleeve's halo and accent frame are never covered (they
            // were, as was the inner edge of every sleeve), then the play
            // button, then a sleeve mid-replacement.
            Canvas(wheelSize) {
                val w = size.width
                val h = size.height
                val cx = w / 2f
                val cy = h / 2f
                val r = min(w, h) / 2f
                val centre = Offset(cx, cy)

                val ringR = r * 0.755f
                val coverSide = r * 0.40f
                val halfCover = coverSide / 2f
                val popScale = pop.value
                val screenR = r * 0.575f

                drawCircle(
                    color = Palette.accent.copy(alpha = 0.55f),
                    radius = screenR * popScale,
                    center = centre,
                    style = Stroke(width = 1.5.dp.toPx())
                )

                for ((i, a) in wheel.withIndex()) {
                    val pos = centre + slotOffset(i, wheel.size, ringR)
                    val isSelected = i == index

                    if (isSelected) {
                        // inside the rim: it used to reach 0.973 of the radius
                        // plus 10dp, past the wheel's own edge
                        drawCircle(
                            color = Palette.accent.copy(alpha = 0.22f),
                            radius = halfCover * 1.18f * popScale,
                            center = pos
                        )
                    }

                    // the sleeves that are not highlighted sit a touch smaller
                    // and well dimmed, so the wheel reads as a ring with one
                    // face brought forward rather than a flat set of tiles
                    val depth = if (isSelected) 1f else 0.93f
                    val faceAlpha = if (isSelected) 1f else 0.6f
                    val side = if (isSelected) coverSide * popScale else coverSide * depth
                    val half = side / 2f
                    val topLeft = Offset(pos.x - half, pos.y - half)
                    val bitmap = a.cover?.let { covers[it] }
                    if (bitmap != null) {
                        val path = Path().apply {
                            addRoundRect(RoundRect(Rect(topLeft, Size(side, side)), CornerRadius(side * 0.16f)))
                        }
                        clipPath(path) {
                            // a dimmed cover is drawn over the dark disc, not
                            // over the centre screen it may overlap
                            if (!isSelected) {
                                drawRect(Palette.background, topLeft = topLeft, size = Size(side, side))
                            }
                            drawImage(
                                image = bitmap,
                                dstOffset = IntOffset(topLeft.x.roundToInt(), topLeft.y.roundToInt()),
                                dstSize = IntSize(side.roundToInt(), side.roundToInt()),
                                alpha = faceAlpha
                            )
                        }
                    } else {
                        if (!isSelected) {
                            drawRoundRect(
                                color = Palette.background,
                                topLeft = topLeft,
                                size = Size(side, side),
                                cornerRadius = CornerRadius(side * 0.16f)
                            )
                        }
                        drawRoundRect(
                            brush = sleeveBrush(a, topLeft, Offset(pos.x + half, pos.y + half)),
                            topLeft = topLeft,
                            size = Size(side, side),
                            cornerRadius = CornerRadius(side * 0.16f),
                            alpha = faceAlpha
                        )
                    }

                    if (isSelected) {
                        // the accent ring on the sleeve the middle is showing
                        drawRoundRect(
                            color = Palette.accent,
                            topLeft = topLeft,
                            size = Size(side, side),
                            cornerRadius = CornerRadius(side * 0.16f),
                            style = Stroke(width = 2.5.dp.toPx())
                        )
                    }
                }

                // The play button: a white triangle on a small round scrim of
                // its own, as the desktop draws it, instead of a 42% scrim over
                // the whole cover — the record in the middle stays visible.
                val t = r * 0.115f * popScale
                drawCircle(color = Color.Black.copy(alpha = 0.45f), radius = t * 1.9f, center = centre)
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

        // Step round the ring without a swipe: the same selection the sleeves
        // give, for one-handed use and for anyone who cannot hit a sleeve. It
        // sits right under the wheel it turns (it used to be the last thing,
        // under a three-line hint).
        Spacer(Modifier.height(8.dp))
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            StepButton("‹", "Previous album") { step(-1) }
            Text(
                "${index + 1} of ${wheel.size}",
                color = Palette.textDim, fontSize = 12.sp
            )
            StepButton("›", "Next album") { step(1) }
        }

        // What the picked record is and why, as one node a screen reader reads
        // out again whenever the pick changes.
        Spacer(Modifier.height(8.dp))
        Column(
            Modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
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
            // the exploratory pick says so in words, not only in the accent colour
            val reason = chosen.reasons.firstOrNull().orEmpty()
            Text(
                if (chosen.exploratory) listOf("Stretch", reason).filter { it.isNotBlank() }.joinToString(" · ")
                else reason,
                color = if (chosen.exploratory) Palette.accentSoft else Palette.textDim,
                fontSize = 12.sp,
                lineHeight = 16.sp,
                textAlign = TextAlign.Center,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
        }
        Spacer(Modifier.height(6.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
            PillAction("Play album", filled = true) { play() }
            PillAction("Open album") { open() }
        }
        // A plain button, not a gesture: the person's own ask of 2026-11-13
        // ("we still need a 'replace this suggestion'-action though, but it
        // should just be a button"). On a row of its own with a gap above it,
        // so it is never the neighbour a thumb reaching for Play hits; it used
        // to share Play's row on a 411dp phone and wrap under it on a 393dp one.
        Spacer(Modifier.height(10.dp))
        PillAction("Replace suggestion") { replace() }
        Spacer(Modifier.height(4.dp))
        Text(
            DIAL_SHORT_HINT,
            color = Palette.textDim,
            fontSize = 12.sp,
            lineHeight = 16.sp,
            textAlign = TextAlign.Center
        )
        TechnicalDetails(DIAL_HINT_TOPIC, horizontalAlignment = Alignment.CenterHorizontally) {
            Text(
                DIAL_HINT,
                color = Palette.textDim,
                fontSize = 12.sp,
                lineHeight = 16.sp,
                textAlign = TextAlign.Center
            )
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
            // a 1dp edge at 3:1 or more on the page (Palette.track), as a
            // control's own boundary needs (WCAG 1.4.11): the fill alone
            // measured 1.21:1 against the background
            .border(1.dp, Palette.track, RoundedCornerShape(50))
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
