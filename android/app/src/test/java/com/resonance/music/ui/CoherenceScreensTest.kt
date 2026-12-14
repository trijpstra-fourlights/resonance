package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelectable
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextLayoutResult
import com.resonance.music.model.Kind
import com.resonance.music.play.PlaybackService
import com.resonance.music.taste.Tuning
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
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
 * The screens on the shared pieces: the queue's title as big as every other
 * screen's, Search's kind chips covering every kind of result it lists, a
 * held-down row's menu reachable from a visible button too, the settings
 * sliders named, and the menu's scrim speaking. Drawn on the sample library.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class CoherenceScreensTest {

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
        if (::model.isInitialized) model.playback.release()
        runCatching { service?.destroy() }
    }

    private val isHeading = SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)

    private fun show(content: @androidx.compose.runtime.Composable () -> Unit) {
        compose.setContent { ResonanceTheme { content() } }
        compose.waitForIdle()
    }

    private fun fontSizeOf(text: String): Float {
        val node = compose.onNodeWithText(text).fetchSemanticsNode()
        val results = mutableListOf<TextLayoutResult>()
        node.config[SemanticsActions.GetTextLayoutResult].action!!.invoke(results)
        return results.first().layoutInput.style.fontSize.value
    }

    @Test
    fun theQueuesTitleIsAsBigAsTheOtherScreensTitles() {
        var queue by androidx.compose.runtime.mutableStateOf(true)
        show {
            if (queue) QueueScreen(model, onBack = {})
            else LibraryScreen(model, onOpenArtist = {}, onOpenAlbum = {})
        }
        compose.onNodeWithText("Queue").assert(isHeading)
        val size = fontSizeOf("Queue")
        // the count of what is queued stays beside it, and the way back above it
        compose.onNodeWithText("0 items").assertIsDisplayed()
        compose.onNodeWithContentDescription("Back").assertHasClickAction()

        compose.runOnUiThread { queue = false }
        compose.waitForIdle()
        assertEquals(fontSizeOf("Your library"), size)
    }

    @Test
    fun theAccountsTitleIsAHeading() {
        show { AccountScreen(model) }
        compose.onNodeWithText("Account").assert(isHeading)
    }

    @Test
    fun theSettingsTitleIsAHeading() {
        ScreenshotHarness.holdUpdaterChecks(RuntimeEnvironment.getApplication())
        show { SettingsScreen(model, onBack = {}) }
        compose.onNodeWithText("Suggestions").assert(isHeading)
    }

    @Test
    fun searchHasAChipForEveryKindItLists() {
        show { SearchScreen(model, onOpenArtist = {}, onOpenAlbum = {}) }

        compose.onNode(hasText("Playlists") and isSelectable())
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        assertEquals(Kind.PLAYLIST, model.kindFilter)
        compose.onNode(hasText("Playlists") and isSelectable()).assertIsSelected()
        // the other kinds keep working
        compose.onNode(hasText("All") and isSelectable()).performClick()
        assertNull(model.kindFilter)
        compose.onNode(hasText("Albums") and isSelectable()).performClick()
        assertEquals(Kind.ALBUM, model.kindFilter)
    }

    @Test
    fun aForYouPickOpensItsMenuFromAVisibleButtonToo() {
        show { ForYouScreen(model, onOpenArtist = {}, onOpenAlbum = {}) }
        compose.onNodeWithTag(FOR_YOU_LIST_TAG).performScrollToNode(hasContentDescription("More options"))

        val more = compose.onAllNodes(hasContentDescription("More options")).onFirst()
        more.assertWidthIsAtLeast(MinTouchTarget)
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        assertNotNull("the row's own menu opened", model.menu)
    }

    @Test
    fun theMenusScrimSaysItClosesTheMenu() {
        val song = model.repo.library.songs.first()
        compose.runOnUiThread { model.openMenu(MenuTarget.Track(song.id), song.title) }
        show { RowMenuSheet(model) }

        compose.onNodeWithContentDescription("Close menu")
            .assertHasClickAction()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
            .performClick()
        compose.waitForIdle()
        assertNull(model.menu)
    }

    @Test
    fun everySettingsSliderIsNamed() {
        ScreenshotHarness.holdUpdaterChecks(RuntimeEnvironment.getApplication())
        show { SettingsScreen(model, onBack = {}) }

        for (knob in Tuning.KNOBS) {
            val slider = hasContentDescription(knob.label) and
                SemanticsMatcher.keyIsDefined(SemanticsActions.SetProgress)
            compose.onAllNodes(hasScrollAction()).onFirst().performScrollToNode(slider)
            compose.onNode(slider).assertExists()
        }
    }
}
