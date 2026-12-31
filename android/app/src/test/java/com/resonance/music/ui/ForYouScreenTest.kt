package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.play.PlaybackService
import com.resonance.music.taste.FOR_YOU_SECTIONS
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.android.controller.ServiceController
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * The For you screen on the built-in sample library: its sticky section index
 * jumps to each section, its headings are headings, the playlist's page arrows
 * say when there is no page to go to, and the empty wheel offers the action its
 * own text points at.
 */
@RunWith(RobolectricTestRunner::class)
// real text measurement, so the index's names are as wide as on a phone
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class ForYouScreenTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private lateinit var model: AppModel
    private var service: ServiceController<PlaybackService>? = null

    @Before
    fun setUp() {
        val app: Application = RuntimeEnvironment.getApplication()
        ScreenshotHarness.resetSingletons()
        // the model's player connects on creation; without the real service
        // bound, Media3's connection fails on Robolectric
        service = ScreenshotHarness.bindPlaybackService(app)
        model = ScreenshotHarness.newModel(app)
        compose.setContent { ResonanceTheme { ForYouScreen(model, onOpenArtist = {}, onOpenAlbum = {}) } }
        compose.waitForIdle()
    }

    @After
    fun tearDown() {
        model.playback.release()
        runCatching { service?.destroy() }
    }

    private fun indexEntry(name: String) = compose.onNode(
        hasText(name) and hasClickAction() and hasAnyAncestor(hasTestTag(FOR_YOU_INDEX_TAG))
    )

    @Test
    fun everySectionNameInTheIndexJumpsToItsSection() {
        // the sample library fills every section but the wheel and the album
        // shelf, which still have their headings and empty states
        assertTrue(model.repo.stations().isNotEmpty() && model.repo.mixes().isNotEmpty())

        for (name in FOR_YOU_SECTIONS) {
            indexEntry(name).assertHasClickAction().performClick()
            compose.waitForIdle()

            val index = compose.onNodeWithTag(FOR_YOU_INDEX_TAG).getBoundsInRoot()
            val heading = compose.onNodeWithText(name.uppercase()).assertIsDisplayed().getBoundsInRoot()
            assertTrue(
                "$name: its heading ($heading) is below the sticky index ($index), not under it",
                heading.top >= index.bottom - 1.dp
            )
            indexEntry(name).assertIsSelected()
            // the lit name is in full view, not cut off at the index's edge
            assertNameInFullView(name)
            for (other in FOR_YOU_SECTIONS - name) indexEntry(other).assertIsNotSelected()
        }
    }

    @Test
    fun scrollingByHandLightsTheSectionBeingReadAndShowsItsName() {
        val rows = forYouSectionRows(
            model.repo.shelfEntries.take(com.resonance.music.taste.SUGGESTION_BATCH).size,
            model.repo.stations().size,
            model.repo.mixes().size
        )
        // the first mix, as a thumb would leave it: Made for you is being read
        compose.onNodeWithTag(FOR_YOU_LIST_TAG).performScrollToIndex(rows[4] + 1)
        compose.waitForIdle()

        val name = FOR_YOU_SECTIONS[4]
        indexEntry(name).assertIsSelected()
        assertNameInFullView(name)
    }

    /**
     * All five names are on screen in full the moment For you opens, with no
     * sideways scrolling: the one-row index cut "Made for you" to "M" at the
     * phone's edge and people did not find that section (UX audit of
     * 2026-12-21).
     */
    @Test
    fun everySectionNameIsInFullViewWhenTheScreenOpens() {
        for (name in FOR_YOU_SECTIONS) {
            indexEntry(name).assertIsDisplayed()
            assertNameInFullView(name)
        }
    }

    /**
     * The number beside the title says what it counts: it was a bare "28" that
     * nobody could read (UX audit of 2026-12-21). It counts the tracks of the
     * For you playlist page being shown (`suggestionSongs`), the numbered
     * list under Picks.
     */
    @Test
    fun theTitleCountSaysItCountsTracks() {
        val n = model.repo.suggestionSongs().size
        assertTrue(n > 1)
        compose.onNodeWithText("$n tracks", useUnmergedTree = true).assertIsDisplayed()
        compose.onNodeWithContentDescription("$n tracks picked for you").assertIsDisplayed()
    }

    private fun assertNameInFullView(name: String) {
        val index = compose.onNodeWithTag(FOR_YOU_INDEX_TAG).getBoundsInRoot()
        val entry = indexEntry(name).fetchSemanticsNode()
        val left = with(compose.density) { entry.positionInRoot.x.toDp() }
        val right = left + with(compose.density) { entry.size.width.toDp() }
        assertTrue(
            "$name ($left..$right) is in full view in the index (${index.left}..${index.right})",
            left >= index.left - 1.dp && right <= index.right + 1.dp
        )
    }

    /**
     * The wheel is the first thing on For you, above the For you playlist card,
     * which stays right below it. Thomas, asked on 2026-12-15 whether the dial
     * should sit at the top of For you above the playlist card: "yes, I think
     * so". The card used to come first, which left the middle of a filled wheel
     * (its play target) at or behind the tab bar on first open, against
     * `Tuning.kt` ("The wheel comes first on purpose") and FEATURES.md row 39
     * ("at the top of For you").
     */
    @Test
    fun theWheelComesFirstWithThePlaylistCardRightBelowIt() {
        val wheel = compose.onNodeWithText("QUICK PICK").getBoundsInRoot()
        val card = compose.onNodeWithText("FOR YOU PLAYLIST").getBoundsInRoot()
        assertTrue("Quick pick (${wheel.top}) is above the playlist card (${card.top})", wheel.top < card.top)
        // the card is still there, as the one item between the wheel and the
        // album shelf's heading
        val rows = forYouSectionRows(0, 0, 0)
        assertEquals("Quick pick is the item right after the sticky index", FOR_YOU_INDEX_ITEM + 1, rows[0])
        assertEquals("the playlist card is the one item between it and Albums for you", rows[0] + 2, rows[1])
    }

    @Test
    fun indexEntriesAreThumbSized() {
        for (name in FOR_YOU_SECTIONS) {
            val b = indexEntry(name).getBoundsInRoot()
            assertTrue("$name is ${b.bottom - b.top} tall", b.bottom - b.top >= MinTouchTarget - 0.5.dp)
        }
    }

    @Test
    fun titleAndSectionLabelsAreHeadings() {
        val heading = SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)
        for (text in listOf("For you", "FOR YOU PLAYLIST", "QUICK PICK", "ALBUMS FOR YOU")) {
            compose.onNode(hasText(text) and heading).assertExists()
        }
    }

    @Test
    fun pageArrowsSayWhenThereIsNoOtherPageAndStillAnswer() {
        assertEquals(1, model.repo.pageCount)
        val noOtherPage = mapOf("Earlier page" to "No earlier page", "Later page" to "No later page")
        for ((label, state) in noOtherPage) {
            compose.onNodeWithContentDescription(label)
                .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, state))
                .assertHasClickAction()
                .assertHeightIsAtLeastTarget()
        }
        // pressing one still explains itself, as it did before
        compose.onNodeWithContentDescription("Earlier page").performClick()
        assertEquals("This is the first For you page built.", model.notice)
    }

    @Test
    fun emptyWheelOffersRefreshAllRightThereAndTopHeaderHasRefreshAll() {
        compose.onNodeWithTag(FOR_YOU_REFRESH_ALL_TAG).assertIsDisplayed().assertHasClickAction()
        compose.onNodeWithText("Nothing on the wheel yet", substring = true).assertIsDisplayed()
        compose.onNodeWithTag(FOR_YOU_REFRESH_ALL_TAG).performClick()
        ScreenshotHarness.idleUntil("Refresh all updates notice") {
            model.notice?.contains("Refreshed:") == true
        }
        assertTrue(
            "Refresh all rotates sample picks and mentions signing in for Qobuz discoveries: ${model.notice}",
            model.notice?.contains("sign in to pull new releases from Qobuz") == true
        )
    }

    /** The caption over an empty wheel claims no five (DialCaptionTest has the
     *  counts): the dial UX round of 2026-12-15 said "five releases picked for
     *  you" right above "Nothing on the wheel yet". */
    @Test
    fun theEmptyWheelsCaptionClaimsNoFive() {
        compose.onNodeWithText("the dial · up to five releases picked for you").assertIsDisplayed()
        compose.onNodeWithText("five releases picked for you", substring = true, useUnmergedTree = true)
            .assertTextEquals("the dial · up to five releases picked for you")
    }

    @Test
    fun stationAndMixRowsNameWhatATapDoes() {
        val list = compose.onNodeWithTag(FOR_YOU_LIST_TAG)
        list.performScrollToNode(hasClickLabel("Play station"))
        compose.onAllNodes(hasClickLabel("Play station")).onFirst().assertExists()
        list.performScrollToNode(hasClickLabel("Play mix"))
        compose.onAllNodes(hasClickLabel("Play mix")).onFirst().assertExists()
        list.performScrollToNode(hasText("STRETCH"))
        compose.onNodeWithContentDescription("Stretch").assertExists()
    }

    private fun hasClickLabel(label: String) = SemanticsMatcher("click label is \"$label\"") {
        it.config.getOrNull(SemanticsActions.OnClick)?.label == label
    }

    private fun androidx.compose.ui.test.SemanticsNodeInteraction.assertHeightIsAtLeastTarget() = apply {
        val b = getBoundsInRoot()
        assertTrue("${b.bottom - b.top} tall", b.bottom - b.top >= MinTouchTarget - 0.5.dp)
    }

    // a 360dp phone (a common width, narrower than the Pixel 5 above): the
    // playlist's arrows and two pills do not fit on one line there, and the
    // last pill must move to a line of its own rather than break its label
    @Test
    @Config(qualifiers = "w360dp-h780dp-xxhdpi")
    fun playlistPillsKeepTheirLabelsOnOneLineOnANarrowPhone() {
        val play = compose.onNodeWithText("Play playlist", useUnmergedTree = true).assertIsDisplayed().getBoundsInRoot()
        val queue = compose.onNodeWithText("Queue it", useUnmergedTree = true).assertIsDisplayed().getBoundsInRoot()
        assertEquals(
            "\"Queue it\" is drawn on one line, as tall as \"Play playlist\"",
            (play.bottom - play.top).value, (queue.bottom - queue.top).value, 0.5f
        )
    }
}
