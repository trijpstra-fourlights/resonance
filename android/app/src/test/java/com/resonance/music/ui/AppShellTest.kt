package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.TextUnit
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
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
 * The frame around every screen ([AppRoot]): the bottom bar, the mini player,
 * the busy and notice toasts and a held-down row's menu, drawn from a real
 * [AppModel] on the sample library and the real [PlaybackService].
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w393dp-h851dp-xxhdpi")
class AppShellTest {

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
        if (service != null) ScreenshotHarness.idleUntil("the player to connect") { model.playback.connected }
    }

    @After
    fun tearDown() {
        model.playback.release()
        runCatching { service?.destroy() }
    }

    private fun show(tab: Tab) {
        compose.runOnUiThread { model.tab = tab }
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.waitForIdle()
    }

    private fun queueATrack(): String {
        checkNotNull(service) { "the player did not connect under Robolectric" }
        val songs = model.repo.library.songs.take(3)
        compose.runOnUiThread { model.playback.enqueue(songs) }
        ScreenshotHarness.idleUntil("the queue to reach the mini player") { model.playback.currentTitle != null }
        return model.playback.currentTitle!!
    }

    private fun fontSizeOf(text: String): TextUnit {
        val layouts = mutableListOf<TextLayoutResult>()
        val node = compose.onNodeWithText(text, useUnmergedTree = true).fetchSemanticsNode()
        node.config[SemanticsActions.GetTextLayoutResult].action!!.invoke(layouts)
        return layouts.single().layoutInput.style.fontSize
    }

    // ── bottom bar ───────────────────────────────────────────────────────────

    @Test
    fun bottomBarLabelsAreReadableAndSaidOnce() {
        show(Tab.FOR_YOU)

        for (label in listOf("Search", "Library", "Playlists")) {
            assertTrue("$label is at least 12sp", fontSizeOf(label).value >= 12f)
            // the label is the tab's name; the icon must not say it a second time
            compose.onNode(hasText(label) and hasClickAction())
                .assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.ContentDescription))
        }
    }

    // ── mini player ──────────────────────────────────────────────────────────

    @Test
    fun miniPlayerControlsAreLabelledAndThumbSized() {
        val title = queueATrack()
        show(Tab.LIBRARY)

        compose.onNodeWithContentDescription("Play")
            .assertIsDisplayed()
            .assertHasClickAction()
            .assertWidthIsAtLeast(MinTouchTarget)
            .assertHeightIsAtLeast(MinTouchTarget)
        compose.onNodeWithContentDescription("Next track")
            .assertIsDisplayed()
            .assertHasClickAction()
            .assertWidthIsAtLeast(MinTouchTarget)
            .assertHeightIsAtLeast(MinTouchTarget)

        // the bar itself says where a press takes you, and still goes there
        compose.onNode(SemanticsMatcher("press is labelled \"Open player\"") {
            it.config.getOrNull(SemanticsActions.OnClick)?.label == "Open player"
        })
            .assert(hasText(title))
            .performClick()
        compose.waitForIdle()
        assertTrue(model.route == Route.Player)
    }

    @Test
    fun miniPlayerArtistLineIsAtLeast12sp() {
        queueATrack()
        show(Tab.LIBRARY)
        val artist = model.playback.currentArtist
        assertTrue("the artist line is at least 12sp", fontSizeOf(artist).value >= 12f)
    }

    // ── toasts ───────────────────────────────────────────────────────────────

    @Test
    fun aNoticeIsAnnouncedDismissableAndClearOfTheBottomBar() {
        queueATrack()
        show(Tab.LIBRARY)
        compose.runOnUiThread { model.notice = "Added to queue." }
        compose.waitForIdle()

        val notice = compose.onNode(hasText("Added to queue.") and hasClickAction())
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite))
            .assert(SemanticsMatcher("press is labelled \"Dismiss\"") {
                it.config.getOrNull(SemanticsActions.OnClick)?.label == "Dismiss"
            })
        val toast = notice.getBoundsInRoot()
        val miniPlayerNext = compose.onNodeWithContentDescription("Next track").getBoundsInRoot()
        assertTrue("the notice sits above the mini player", toast.bottom <= miniPlayerNext.top)

        compose.onNodeWithContentDescription("Dismiss notice")
            .assertWidthIsAtLeast(MinTouchTarget)
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        compose.waitForIdle()
        assertNull(model.notice)
    }

    @Test
    fun aBusyLineIsAnnounced() {
        show(Tab.LIBRARY)
        compose.runOnUiThread { model.busy = "Syncing your library…" }
        compose.waitForIdle()

        compose.onNodeWithText("Syncing your library…")
            .assertIsDisplayed()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite))
    }

    // ── a held-down row's menu ───────────────────────────────────────────────

    private fun openTrackMenu(): String {
        val song = model.repo.library.songs.first()
        compose.runOnUiThread { model.openMenu(MenuTarget.Track(song.id), song.title) }
        compose.waitForIdle()
        return song.title
    }

    @Test
    fun menuEntriesAreThumbSizedAndTheTitleIsAHeading() {
        show(Tab.LIBRARY)
        val title = openTrackMenu()

        for (entry in listOf("Play", "Play next", "Add to play queue", "See Release", "Go to artist page",
            "Add to favorites", "Remove from favorites", "Close")) {
            compose.onNode(hasText(entry) and hasClickAction())
                .assertHeightIsAtLeast(MinTouchTarget)
        }
        compose.onNode(hasText(title) and SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
            .assertIsDisplayed()
    }

    @Test
    fun aLongMenuTitleIsShownWhole() {
        show(Tab.LIBRARY)
        // a classical work's name runs long; the menu shows all of it, as it
        // did before the sheet was restyled
        val title = "Symphony No. 9 in D minor, Op. 125 \"Choral\": IV. Presto — Allegro assai — " +
            "Allegro assai vivace (alla marcia) — Andante maestoso — Allegro energico, sempre ben marcato"
        val song = model.repo.library.songs.first()
        compose.runOnUiThread { model.openMenu(MenuTarget.Track(song.id), title) }
        compose.waitForIdle()

        val layouts = mutableListOf<TextLayoutResult>()
        compose.onNodeWithText(title, useUnmergedTree = true).fetchSemanticsNode()
            .config[SemanticsActions.GetTextLayoutResult].action!!.invoke(layouts)
        val layout = layouts.single()
        assertTrue("the title wraps instead of being cut", layout.lineCount > 2)
        assertTrue("no part of the title is cut off", !layout.hasVisualOverflow)
    }

    @Test
    fun aPressOnTheSheetItselfKeepsTheMenuOpen() {
        show(Tab.LIBRARY)
        openTrackMenu()

        compose.onNodeWithText("Track options").performClick()
        compose.waitForIdle()

        assertNotNull("a press on the sheet's heading is not a press outside it", model.menu)
    }

    @Test
    fun aSwipeDownOnTheSheetPutsItAway() {
        show(Tab.LIBRARY)
        openTrackMenu()

        compose.onNodeWithText("Track options").performTouchInput { swipeDown(startY = centerY, endY = centerY + 600f) }
        compose.waitForIdle()

        assertNull(model.menu)
    }

    @Test
    fun theCloseEntryStillPutsTheMenuAway() {
        show(Tab.LIBRARY)
        openTrackMenu()
        compose.onNode(hasText("Close") and hasClickAction()).performClick()
        compose.waitForIdle()
        assertNull(model.menu)
    }
}
