package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.assertWidthIsEqualTo
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.test.espresso.Espresso
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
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

/**
 * The player and the queue for someone who cannot see the screen or has a
 * large thumb: every control says what it does, is at least
 * [MinTouchTarget] square, and does what it says; and the player still fits a
 * short screen.
 *
 * The screens are drawn from a real [AppModel] on the sample library with the
 * real [PlaybackService] behind it (as the screenshot scenes are); seven sample
 * tracks are queued and never played.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w393dp-h851dp-xxhdpi")
class PlayerQueueA11yTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private lateinit var app: Application
    private lateinit var model: AppModel
    private var service: ServiceController<PlaybackService>? = null

    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
        ScreenshotHarness.resetSingletons()
        service = ScreenshotHarness.bindPlaybackService(app)
        model = ScreenshotHarness.newModel(app)
        ScreenshotHarness.idleUntil("the player to connect") { model.playback.connected }
        val songs = model.repo.library.songs.take(7)
        compose.runOnUiThread { model.playback.enqueue(songs) }
        ScreenshotHarness.idleUntil("the queue to fill") {
            model.playback.queue.size == 7 && model.playback.currentTitle != null
        }
    }

    @After
    fun tearDown() {
        model.playback.release()
        runCatching { service?.destroy() }
    }

    private fun SemanticsNodeInteraction.isThumbSized() = this
        .assertHasClickAction()
        .assertWidthIsAtLeast(MinTouchTarget)
        .assertHeightIsAtLeast(MinTouchTarget)

    private fun title(i: Int) = model.playback.rowAt(i)!!.title

    private companion object {
        /** `player_queue_clear_title`. */
        const val CLEAR_TITLE = "Clear queue?"
        /** `player_queue_clear_desc`, with what it empties counted. */
        const val CLEAR_BODY_7 =
            "This will empty your queue — all 7 tracks, the playing one too — stop playback, and close the player."
    }

    // ── the player ───────────────────────────────────────────────────────────

    @Test
    fun playerTransportIsLabelledThumbSizedAndWired() {
        var backs = 0
        var queues = 0
        compose.setContent {
            ResonanceTheme { PlayerScreen(model, onBack = { backs++ }, onOpenQueue = { queues++ }) }
        }

        for (label in listOf("Back", "Queue", "Previous", "Play", "Next")) {
            compose.onNodeWithContentDescription(label).assertIsDisplayed().isThumbSized()
        }
        compose.onNodeWithText("Now playing").assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))

        compose.onNodeWithContentDescription("Back").performClick()
        compose.onNodeWithContentDescription("Queue").performClick()
        assertEquals(1, backs)
        assertEquals(1, queues)
    }

    @Test
    fun favouriteHeartSaysWhatItDoesAndIsThumbSized() {
        compose.setContent {
            ResonanceTheme { PlayerScreen(model, onBack = {}, onOpenQueue = {}) }
        }
        val qid = model.playback.currentQid
        assertNotNull(qid)
        // the sample library is the account's own saved music, so what plays is saved
        val saved = model.isFavourite(qid)
        val label = if (saved) "Remove from favorites" else "Add to favorites"
        compose.onNodeWithTag(FAVOURITE_BUTTON_TAG).assertIsDisplayed().isThumbSized()
            .assert(SemanticsMatcher.expectValue(
                SemanticsProperties.StateDescription,
                if (saved) "In your favorites" else "Not in your favorites"
            ))
        compose.onNodeWithContentDescription(label).assertIsDisplayed()
    }

    @Test
    fun favouriteHeartWithoutAnAccountSaysSoAndChangesNothing() {
        compose.setContent {
            ResonanceTheme { PlayerScreen(model, onBack = {}, onOpenQueue = {}) }
        }
        val qid = model.playback.currentQid
        val before = model.isFavourite(qid)
        compose.onNodeWithTag(FAVOURITE_BUTTON_TAG).performClick()
        compose.waitForIdle()
        assertEquals(before, model.isFavourite(qid))
        assertEquals("Sign in to Qobuz to save tracks to your favorites.", model.notice)
    }

    @Test
    fun seekAndVolumeSlidersAreNamedAndSayWhereTheyStand() {
        compose.setContent { ResonanceTheme { PlayerScreen(model, onBack = {}, onOpenQueue = {}) } }

        // nothing has been played, so the track's length is not known yet
        compose.onNodeWithContentDescription("Playback position")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "0:00 of an unknown length"))
        compose.onNodeWithContentDescription("Volume")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "100%"))
    }

    @Test
    fun positionIsReadAsTimeOfLength() {
        assertEquals("1:02 of 3:45", positionStateText(62_000, 225_000))
        assertEquals("0:00 of 3:45", positionStateText(0, 225_000))
        assertEquals("0:07 of an unknown length", positionStateText(7_400, 0))
    }

    @Test
    fun coverKeepsItsSizeOnAnOrdinaryPhone() {
        compose.setContent { ResonanceTheme { PlayerScreen(model, onBack = {}, onOpenQueue = {}) } }
        compose.onNodeWithTag(PLAYER_COVER_TAG).assertWidthIsEqualTo(260.dp)
    }

    @Test
    @Config(qualifiers = "w360dp-h640dp-mdpi")
    fun onAShortPhoneTheCoverShrinksSoTheControlsStayOnTheFirstScreen() {
        compose.setContent { ResonanceTheme { PlayerScreen(model, onBack = {}, onOpenQueue = {}) } }

        val cover = compose.onNodeWithTag(PLAYER_COVER_TAG).getUnclippedBoundsInRoot()
        val height = cover.bottom - cover.top
        assertTrue("cover is $height on a 640dp screen", height < 260.dp)
        // the play button is whole on the first screen, under the smaller cover
        val play = compose.onNodeWithContentDescription("Play").assertIsDisplayed().getUnclippedBoundsInRoot()
        val root = compose.onRoot().getUnclippedBoundsInRoot()
        assertTrue("play ends at ${play.bottom}, the screen at ${root.bottom}", play.bottom <= root.bottom)
        // and the volume and its provenance line (behind Details) are a scroll
        // away, not cut off
        compose.onNodeWithText("Details").performScrollTo().performClick()
        compose.onNodeWithText("The volume rule", substring = true).performScrollTo().assertIsDisplayed()
        compose.onNodeWithContentDescription("Volume").assertIsDisplayed()
    }

    @Test
    @Config(qualifiers = "w320dp-h480dp-mdpi")
    fun onATinyScreenEverythingScrollsIntoReach() {
        compose.setContent { ResonanceTheme { PlayerScreen(model, onBack = {}, onOpenQueue = {}) } }

        compose.onNodeWithTag(PLAYER_COVER_TAG).assertWidthIsEqualTo(120.dp)
        for (label in listOf("Play", "Next", "Volume")) {
            compose.onNodeWithContentDescription(label).performScrollTo().assertIsDisplayed()
        }
        compose.onNodeWithText("Details").performScrollTo().performClick()
        compose.onNodeWithText("The volume rule", substring = true).performScrollTo().assertIsDisplayed()
    }

    // ── the queue ────────────────────────────────────────────────────────────

    @Test
    fun queueHeaderIsAHeadingWithAThumbSizedBack() {
        var backs = 0
        compose.setContent { ResonanceTheme { QueueScreen(model, onBack = { backs++ }) } }

        compose.onNodeWithText("Queue").assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
        compose.onNodeWithContentDescription("Back").isThumbSized().performClick()
        assertEquals(1, backs)
    }

    @Test
    fun queueRowButtonsAreNamedIconsNotGlyphs() {
        compose.setContent { ResonanceTheme { QueueScreen(model, onBack = {}) } }

        for (label in listOf("Move up", "Move down", "Remove from queue", "More options")) {
            compose.onAllNodesWithContentDescription(label).onFirst().assertIsDisplayed().isThumbSized()
        }
        for (glyph in listOf("▲", "▼", "✕", "⋯")) {
            assertEquals("glyph $glyph still drawn", 0, compose.onAllNodesWithText(glyph).fetchSemanticsNodes().size)
        }
    }

    /** The widest [text] may be drawn where it stands, from the constraints
     *  its own layout was given. (Read from the layout input rather than an
     *  ellipsis: this test measures text without the native graphics the
     *  screenshot scenes use, so the glyph widths are not the device's.) */
    private fun roomFor(text: String): Dp {
        // several rows can share an artist and album; every queue row is laid out alike
        val node = compose.onAllNodesWithText(text, useUnmergedTree = true).onFirst().fetchSemanticsNode()
        val layouts = mutableListOf<TextLayoutResult>()
        node.config[SemanticsActions.GetTextLayoutResult].action!!.invoke(layouts)
        return with(node.layoutInfo.density) { layouts.single().layoutInput.constraints.maxWidth.toDp() }
    }

    @Test
    fun queueRowsGiveTheirTitleAndArtistAndAlbumTheWidth() {
        // The UX audit of 2026-12-21: with ▶, up, down, remove and ⋮ on the
        // same line as the words, the words had about 120dp of a 393dp phone
        // and every "Artist — Album" line was cut ("Ada Larkin — Sl…"). The
        // buttons now sit on a line of their own under the words, which get
        // the row's width apart from its number and ▶.
        compose.setContent { ResonanceTheme { QueueScreen(model, onBack = {}) } }
        compose.waitForIdle()

        for (i in 1 until 4) {
            val row = model.playback.rowAt(i)!!
            val sub = listOf(row.artist, row.album).filter { it.isNotBlank() }.joinToString(" — ")
            assertTrue("title of row ${i + 1} has only ${roomFor(row.title)}", roomFor(row.title) >= 240.dp)
            assertTrue("artist and album of row ${i + 1} have only ${roomFor(sub)}", roomFor(sub) >= 240.dp)
        }
    }

    @Test
    fun queueRowButtonsDoWhatTheySay() {
        compose.setContent { ResonanceTheme { QueueScreen(model, onBack = {}) } }
        // the first row of "Upcoming" is queue index 1
        val second = title(1)
        val third = title(2)

        compose.onAllNodesWithContentDescription("Move down").onFirst().performClick()
        ScreenshotHarness.idleUntil("the move") { title(2) == second }
        assertEquals(third, title(1))

        // the moved row is now the second of "Upcoming"
        compose.onAllNodesWithContentDescription("Move up")[1].performClick()
        ScreenshotHarness.idleUntil("the move back") { title(1) == second }
        assertEquals(third, title(2))

        compose.onAllNodesWithContentDescription("More options").onFirst().performClick()
        compose.waitForIdle()
        assertNotNull(model.menu)
        assertEquals(MenuTarget.Queued(1), model.menu!!.target)

        compose.onAllNodesWithContentDescription("Remove from queue").onFirst().performClick()
        ScreenshotHarness.idleUntil("the removal") { model.playback.queue.size == 6 }
    }

    @Test
    fun clearQueueIsAThumbSizedButtonThatEmptiesTheQueue() {
        compose.setContent { ResonanceTheme { QueueScreen(model, onBack = {}) } }

        compose.onNodeWithText("Clear play queue")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
            .assertHasClickAction()
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        // It asks first, in the original's words, and clears nothing yet.
        compose.onNodeWithText(CLEAR_TITLE).assertIsDisplayed()
        compose.onNodeWithText(CLEAR_BODY_7).assertIsDisplayed()
        assertEquals(7, model.playback.queue.size)

        compose.onNodeWithText("Clear queue")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        ScreenshotHarness.idleUntil("the queue to empty") { model.playback.queue.isEmpty() }
        // What the question says happens: the playing track goes too, so the
        // player has nothing left to show.
        ScreenshotHarness.idleUntil("the player to close") { model.playback.currentTitle == null }
        compose.onNodeWithText(CLEAR_TITLE).assertDoesNotExist()
    }

    @Test
    fun cancelOnTheClearQuestionKeepsTheQueue() {
        compose.setContent { ResonanceTheme { QueueScreen(model, onBack = {}) } }
        val playing = model.playback.currentTitle

        compose.onNodeWithText("Clear play queue").performClick()
        compose.onNodeWithText("Cancel")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        compose.waitForIdle()
        compose.onNodeWithText(CLEAR_TITLE).assertDoesNotExist()
        assertEquals(7, model.playback.queue.size)
        assertEquals(playing, model.playback.currentTitle)
    }

    @Test
    fun backOnTheClearQuestionCancelsIt() {
        compose.setContent { ResonanceTheme { QueueScreen(model, onBack = {}) } }

        compose.onNodeWithText("Clear play queue").performClick()
        compose.onNodeWithText(CLEAR_TITLE).assertIsDisplayed()
        Espresso.pressBack()
        compose.waitForIdle()
        compose.onNodeWithText(CLEAR_TITLE).assertDoesNotExist()
        assertEquals(7, model.playback.queue.size)

        // Asked again, it opens again: a dismissal is not remembered.
        compose.onNodeWithText("Clear play queue").performClick()
        compose.onNodeWithText(CLEAR_TITLE).assertIsDisplayed()
    }

    @Test
    fun anEmptyQueueKeepsItsClearButtonButItIsDisabledAndAsksNothing() {
        compose.runOnUiThread { model.playback.clearQueue() }
        ScreenshotHarness.idleUntil("the queue to empty") { model.playback.queue.isEmpty() }
        compose.setContent { ResonanceTheme { QueueScreen(model, onBack = {}) } }

        compose.onNodeWithText("Clear play queue")
            .assertIsDisplayed()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
            .assertIsNotEnabled()
            .performClick()
        compose.waitForIdle()
        compose.onNodeWithText(CLEAR_TITLE).assertDoesNotExist()
    }

    @Test
    fun queueingTheForYouPlaylistDoesNotAsk() {
        compose.setContent { ResonanceTheme { QueueScreen(model, onBack = {}) } }

        compose.onNodeWithText("Queue the For you playlist", substring = true).performClick()
        ScreenshotHarness.idleUntil("the page to be queued") { model.playback.queue.size > 7 }
        compose.onNodeWithText(CLEAR_TITLE).assertDoesNotExist()
    }

    @Test
    fun aPlayedRowIsAThumbSizedPlaceToJumpBackTo() {
        compose.runOnUiThread { model.playback.controller!!.seekTo(3, 0L) }
        ScreenshotHarness.idleUntil("the queue to move on") { model.playback.queuePosition() == 3 }
        val played = title(0)
        compose.setContent { ResonanceTheme { QueueScreen(model, onBack = {}) } }

        compose.onAllNodes(hasScrollAction()).onFirst().performScrollToNode(hasText(played))
        compose.onNodeWithText(played).assertIsDisplayed()
            .assertHasClickAction()
            .assertHeightIsAtLeast(MinTouchTarget)
    }
}
