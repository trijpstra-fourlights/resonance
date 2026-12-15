package com.resonance.music.ui

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.taste.ALBUM_DIAL_SIZE
import com.resonance.music.taste.AlbumSuggestion
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * How the quick-pick wheel (`AlbumDial`) behaves in the hand, pinned on the
 * JVM: what it holds, which record stays picked when the list under it moves,
 * where on the wheel a finger turns it and where it scrolls the page instead,
 * how its controls are laid out, and what a screen reader is told and can do.
 *
 * The person's own rules for the wheel (FEATURES.md rows 39, 40 and 66) stand
 * over every test here: a finger may go down anywhere **on the wheel**, the
 * middle included, and moving brings each suggestion to the middle; lifting
 * does nothing; there is no swipe-off; Replace suggestion is a plain button;
 * a tap on the middle plays; the wheel holds five releases. What this round
 * changed (the dial UX round of 2026-12-15, after Thomas asked for the picker's
 * UX to be improved) is everything around those rules, never the rules.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class DialWheelTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    /** The wheel's own node: the square the gestures and the semantics sit on. */
    private val wheel = hasContentDescription("Suggested albums dial", substring = true)

    // ── item 2: the wheel holds five ─────────────────────────────────────────

    /** The For you screen hands the wheel `albumPicks.take(ALBUM_DIAL_SIZE)`,
     *  but the composable itself drew whatever it was given (the shot fixture
     *  passed six). The desktop's wheel caps itself (`src/dial.rs`); so does
     *  the phone's now, so no caller can draw a wheel the person never sees. */
    @Test
    fun theWheelHoldsFiveEvenWhenHandedMore() {
        compose.setContent { ResonanceTheme { AlbumDial(albums = albums(7), onPlay = {}, onOpen = {}) } }

        compose.onNodeWithText("1 of $ALBUM_DIAL_SIZE").assertExists()
    }

    // ── item 3: the pick is a record, not a position ─────────────────────────

    /** For you is a LazyColumn: scrolling down to "Albums for you" and back
     *  disposes the wheel and builds it again. The pick used to be a plain
     *  `remember`ed index and fell back to the first record every time. */
    @Test
    fun thePickSurvivesTheWheelBeingRebuilt() {
        val restore = StateRestorationTester(compose)
        restore.setContent { ResonanceTheme { AlbumDial(albums = albums(5), onPlay = {}, onOpen = {}) } }
        compose.onNodeWithContentDescription("Next album").performClick()
        compose.onNodeWithContentDescription("Next album").performClick()
        compose.onNodeWithText("3 of 5").assertExists()

        restore.emulateSavedInstanceStateRestore()

        compose.onNodeWithText("3 of 5").assertExists()
        compose.onNodeWithText("Record 3").assertExists()
    }

    /** Replace suggestion re-ranks the whole shelf (`Repository.dismissAlbum`),
     *  so the record that lands in the replaced one's position is usually not
     *  the new one. The highlight follows the record that came in. */
    @Test
    fun afterReplaceThePickIsTheRecordThatTookItsPlace() {
        var shelf by mutableStateOf(albums(5))
        compose.setContent { ResonanceTheme { AlbumDial(albums = shelf, onPlay = {}, onOpen = {}) } }
        compose.onNodeWithContentDescription("Next album").performClick()
        compose.onNodeWithContentDescription("Next album").performClick()
        compose.onNodeWithText("Record 3").assertExists()

        // Record 3 replaced: the shelf ranks again and Record 6 comes in last
        shelf = listOf(1, 2, 4, 5, 6).map(::album)
        compose.waitForIdle()

        compose.onNodeWithText("Record 6").assertExists()
        compose.onNodeWithText("5 of 5").assertExists()
    }

    /** A shelf that only moves (a discovery run, a play) keeps the picked
     *  record picked wherever it went, rather than whatever is now in its slot. */
    @Test
    fun thePickFollowsItsRecordWhenTheShelfReorders() {
        var shelf by mutableStateOf(albums(5))
        compose.setContent { ResonanceTheme { AlbumDial(albums = shelf, onPlay = {}, onOpen = {}) } }
        compose.onNodeWithContentDescription("Next album").performClick()
        compose.onNodeWithContentDescription("Next album").performClick()

        shelf = listOf(3, 1, 2, 4, 5).map(::album)
        compose.waitForIdle()

        compose.onNodeWithText("Record 3").assertExists()
        compose.onNodeWithText("1 of 5").assertExists()
    }

    // ── item 5: the corners outside the disc scroll the page ─────────────────

    private lateinit var list: LazyListState

    private fun wheelInAList(onPlay: (AlbumSuggestion) -> Unit = {}) {
        compose.setContent {
            list = androidx.compose.foundation.lazy.rememberLazyListState()
            ResonanceTheme {
                LazyColumn(state = list) {
                    item { AlbumDial(albums = albums(5), onPlay = onPlay, onOpen = {}) }
                    items(12) { Spacer(Modifier.height(240.dp)) }
                }
            }
        }
    }

    private fun scrolled(): Boolean = compose.runOnIdle {
        list.firstVisibleItemIndex > 0 || list.firstVisibleItemScrollOffset > 0
    }

    /** The wheel is a disc in a square; the square's corners are not the wheel.
     *  A thumb that lands there to scroll For you scrolls it. */
    @Test
    fun aSwipeFromACornerScrollsThePage() {
        wheelInAList()

        compose.onNode(wheel).performTouchInput {
            val corner = Offset(6f, height - 6f)
            swipe(corner, corner - Offset(0f, height * 0.6f), durationMillis = 300)
        }

        assertTrue("a swipe up from the wheel's corner scrolls For you", scrolled())
        compose.onNodeWithText("1 of 5").assertExists()
    }

    /** A tap in a corner is not a tap on a sleeve. */
    @Test
    fun aTapInACornerPicksNothing() {
        wheelInAList()

        compose.onNode(wheel).performTouchInput { click(Offset(width - 6f, height - 6f)) }

        compose.onNodeWithText("1 of 5").assertExists()
    }

    /** Inside the disc nothing changed: a finger down in the middle that moves
     *  turns the wheel (and keeps turning it once held, past the rim), and the
     *  page stays where it is. */
    @Test
    fun aSwipeFromTheMiddleTurnsTheWheelNotThePage() {
        wheelInAList()

        compose.onNode(wheel).performTouchInput {
            swipe(center, Offset(width + 40f, centerY), durationMillis = 300)
        }

        compose.onNodeWithText("2 of 5").assertExists()
        assertTrue("the page did not scroll", !scrolled())
    }

    /** A tap on the middle plays the highlighted record, once. */
    @Test
    fun aTapOnTheMiddlePlaysOnce() {
        val played = mutableListOf<AlbumSuggestion>()
        wheelInAList(onPlay = { played += it })

        compose.onNode(wheel).performTouchInput { click(center) }

        assertEquals(listOf("Record 1"), played.map { it.title })
    }

    // ── item 6: the stepper beside the wheel, Replace on its own ─────────────

    /** The stepper is the one-handed control; it used to sit under the hint,
     *  about 290dp below the wheel it turns. */
    @Test
    fun theStepperSitsRightUnderTheWheelAbovePlay() {
        compose.setContent {
            ResonanceTheme { Box(Modifier.width(393.dp)) { AlbumDial(albums(5), onPlay = {}, onOpen = {}) } }
        }

        val stepper = compose.onNodeWithContentDescription("Next album").getUnclippedBoundsInRoot()
        val play = compose.onNodeWithText("Play album").getUnclippedBoundsInRoot()
        assertTrue("the stepper (${stepper.top}) sits above Play album (${play.top})", stepper.top < play.top)
    }

    /** Replace suggestion is never Play's neighbour, on any phone width: it
     *  used to share Play's row at 411dp and wrap under it at 393dp. */
    @Test
    fun replaceSitsOnItsOwnRowBelowPlay() {
        compose.setContent {
            ResonanceTheme { Box(Modifier.width(411.dp)) { AlbumDial(albums(5), onPlay = {}, onOpen = {}) } }
        }

        val play = compose.onNodeWithText("Play album").getUnclippedBoundsInRoot()
        val replace = compose.onNodeWithText("Replace suggestion").getUnclippedBoundsInRoot()
        assertTrue("Replace (${replace.top}) is below Play (${play.bottom})", replace.top >= play.bottom)
    }

    /** One short hint line; the whole explanation is still there, behind
     *  Details, so no word of it is lost. */
    @Test
    fun theHintIsOneLineWithTheFullTextBehindDetails() {
        compose.setContent {
            ResonanceTheme { Box(Modifier.width(393.dp)) { AlbumDial(albums(5), onPlay = {}, onOpen = {}) } }
        }

        compose.onNodeWithText(DIAL_SHORT_HINT).assertExists()
        compose.onNodeWithText(DIAL_HINT).assertDoesNotExist()
        compose.onNodeWithContentDescription(detailsToggleDescription(false, DIAL_HINT_TOPIC)).performClick()
        compose.onNodeWithText(DIAL_HINT).assertExists()
    }

    /** The exploratory pick says so in words, not only in the reason's colour. */
    @Test
    fun anExploratoryPickSaysStretch() {
        compose.setContent {
            ResonanceTheme {
                AlbumDial(albums = listOf(album(1, exploratory = true), album(2)), onPlay = {}, onOpen = {})
            }
        }

        compose.onNodeWithText("Stretch · Because you play Artist 1").assertExists()
    }

    // ── item 7: TalkBack can use the wheel ───────────────────────────────────

    @Test
    fun aScreenReaderHearsWhichRecordIsPicked() {
        compose.setContent { ResonanceTheme { AlbumDial(albums(5), onPlay = {}, onOpen = {}) } }

        compose.onNode(wheel).assert(
            SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "1 of 5: Record 1 by Artist 1")
        )
        val description = compose.onNode(wheel).fetchSemanticsNode()
            .config[SemanticsProperties.ContentDescription].joinToString()
        assertTrue("no held finger demanded: $description", !description.contains("held down"))
    }

    @Test
    fun aDoubleTapPlaysAndSaysSo() {
        val played = mutableListOf<String>()
        compose.setContent {
            ResonanceTheme { AlbumDial(albums(5), onPlay = { played += it.title }, onOpen = {}) }
        }

        val click = compose.onNode(wheel).fetchSemanticsNode().config[SemanticsActions.OnClick]
        assertEquals("Play Record 1", click.label)
        compose.onNode(wheel).performSemanticsAction(SemanticsActions.OnClick)
        assertEquals(listOf("Record 1"), played)
    }

    @Test
    fun theWheelsActionsStepOpenAndReplace() {
        val opened = mutableListOf<String>()
        val replaced = mutableListOf<String>()
        compose.setContent {
            ResonanceTheme {
                AlbumDial(
                    albums(5), onPlay = {}, onOpen = { opened += it.title },
                    onWaveAway = { replaced += it.title }
                )
            }
        }

        val labels = customActions().map { it.label }
        assertEquals(
            listOf("Next suggestion", "Previous suggestion", "Open album", "Replace suggestion"),
            labels
        )

        runAction("Next suggestion")
        compose.onNodeWithText("2 of 5").assertExists()
        runAction("Previous suggestion")
        runAction("Previous suggestion")
        compose.onNodeWithText("5 of 5").assertExists()
        runAction("Open album")
        assertEquals(listOf("Record 5"), opened)
        runAction("Replace suggestion")
        compose.waitForIdle()
        assertEquals(listOf("Record 5"), replaced)
    }

    /** Title, artist, what it is and why it was picked are one node, read out
     *  when the pick changes. */
    @Test
    fun theRecordUnderTheWheelIsOneLiveNode() {
        compose.setContent { ResonanceTheme { AlbumDial(albums(5), onPlay = {}, onOpen = {}) } }

        val info = compose.onNode(hasText("Record 1") and hasText("Artist 1"))
        info.assert(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite))
        val texts = info.fetchSemanticsNode().config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text }
        assertTrue("the reason is read with it: $texts", texts.any { it.startsWith("Because you play") })
    }

    private fun customActions() =
        compose.onNode(wheel).fetchSemanticsNode().config[SemanticsActions.CustomActions]

    private fun runAction(label: String) {
        val action = customActions().first { it.label == label }
        compose.runOnIdle { action.action() }
        compose.waitForIdle()
    }

    private fun albums(n: Int) = (1..n).map { album(it) }

    private fun album(n: Int, exploratory: Boolean = false) = AlbumSuggestion(
        albumKey = n,
        title = "Record $n",
        artist = "Artist $n",
        cover = null,
        genre = "Ambient",
        label = "Label",
        year = 2001,
        trackCount = 9,
        inLibrary = n % 2 == 0,
        score = 1f,
        reasons = listOf("Because you play Artist $n"),
        exploratory = exploratory
    )
}
