package com.resonance.music.ui.screenshots

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.AppModel
import com.resonance.music.ui.AppRoot
import com.resonance.music.ui.DEMO_BANNER_TOGGLE_TAG
import com.resonance.music.ui.ResonanceTheme
import com.resonance.music.ui.Route
import com.resonance.music.ui.Tab
import com.resonance.music.ui.screenshots.ScreenshotHarness.shoot
import org.junit.After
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
 * The phone screens with their technical notes opened: each "Details" toggle
 * pressed once, the way a person would, and the revealed text scrolled into
 * view. [PhoneScreenshotTest] draws the same screens as they open (closed).
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class DetailsScreenshotTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private lateinit var model: AppModel
    private var service: ServiceController<PlaybackService>? = null

    @Before
    fun setUp() {
        val app: Application = RuntimeEnvironment.getApplication()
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

    private fun show(tab: Tab = Tab.FOR_YOU, route: Route = Route.Main) {
        compose.runOnUiThread {
            model.tab = tab
            model.route = route
        }
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.waitForIdle()
    }

    private val collapsed = SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Collapsed")

    /** Scroll to [anchor], press the first closed "Details" toggle at or below
     *  it, and bring the text it reveals ([revealed], a fragment) into view. */
    private fun open(anchor: String, revealed: String) {
        compose.onAllNodes(hasScrollAction()).onFirst().performScrollToNode(hasText(anchor))
        compose.waitForIdle()
        val top = compose.onNodeWithText(anchor).fetchSemanticsNode().positionInRoot.y
        val toggles = compose.onAllNodes(hasText("Details") and hasClickAction() and collapsed)
        val nodes = toggles.fetchSemanticsNodes()
        val index = nodes.indices
            .filter { nodes[it].positionInRoot.y + nodes[it].size.height > top }
            .minBy { nodes[it].positionInRoot.y }
        toggles[index].performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithText(revealed, substring = true).performScrollTo()
        compose.waitForIdle()
    }

    @Test
    fun forYouOpened() {
        show(Tab.FOR_YOU)
        open("FOR YOU PLAYLIST", "the size the original asks")
        compose.shoot("15_details_for_you_playlist_open")
        open("HOW IT SCORES", "Rarity weighting (idf)")
        open("How much of the list comes from outside your taste", "(Lfr4;->a)")
        compose.shoot("15_details_for_you_scores_open")
    }

    @Test
    fun accountOpened() {
        show(Tab.ACCOUNT)
        open("STREAMING QUALITY", "The format id is")
        open("DISCOVERY", "How a pick is scored")
        compose.shoot("15_details_account_open")
        open("STORAGE & CACHE", "defaultMaxSpace")
        open("Clear all cached data", "The live Qobuz search waits")
        compose.shoot("15_details_account_2_storage_open")
    }

    /** On its own scene: with the Storage & cache toggles also open and in
     *  view, their press highlight was caught in some runs and not others. */
    @Test
    fun accountBuildOpened() {
        show(Tab.ACCOUNT)
        open("THIS BUILD", "Meilisearch-style index")
        compose.shoot("15_details_account_3_build_open")
    }

    @Test
    fun playerOpened() {
        // the same queue PhoneScreenshotTest's player shot shows
        val album = model.repo.library.songs.groupBy { it.albumKey }.values.first { it.size > 1 }
        val songs = (album + model.repo.library.songs).distinctBy { it.qid }.take(7)
        compose.runOnUiThread { model.playback.enqueue(songs) }
        ScreenshotHarness.idleUntil("the queue to reach the screen") {
            model.playback.queue.isNotEmpty() && model.playback.currentTitle != null
        }
        show(route = Route.Player)
        open("Volume", "The volume rule")
        compose.shoot("15_details_player_open")
    }

    /** The one-line sample-library banner opened to its full explanation, and
     *  the Library's own sample note opened under its "Details". */
    @Test
    fun sampleLibraryNotesOpened() {
        compose.runOnUiThread { model.tab = Tab.LIBRARY }
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.waitForIdle()
        compose.onNodeWithTag(DEMO_BANNER_TOGGLE_TAG).performClick()
        compose.waitForIdle()
        open("Your library", "small sample library")
        compose.onNodeWithText("Your library").performScrollTo()
        compose.waitForIdle()
        compose.shoot("15_details_sample_library_open")
    }

    @Test
    fun settingsOpened() {
        ScreenshotHarness.holdUpdaterChecks(RuntimeEnvironment.getApplication())
        show(route = Route.Settings)
        open("Whole releases for new discoveries", "Fatigue subtracts")
        compose.shoot("15_details_settings_open")
    }
}
