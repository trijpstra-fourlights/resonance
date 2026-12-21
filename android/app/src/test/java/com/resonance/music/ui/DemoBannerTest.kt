package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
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
 * The sample-library banner above every tab while the app holds the invented
 * demo catalogue (UX audit of 2026-12-21: its three lines topped every screen,
 * Now playing included). It is one line now — "Sample library · invented
 * examples" and its "Sign in" — and the full explanation, word for word, is
 * one press away. Nothing is taken out: the long text and the sign-in stay.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class DemoBannerTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private var made: AppModel? = null
    private var service: ServiceController<PlaybackService>? = null

    @After
    fun tearDown() {
        made?.playback?.release()
        runCatching { service?.destroy() }
    }

    private val full = "These artists and records are invented examples, not Qobuz records. " +
        "Sign in to replace them with your own music."
    private val summary = "Sample library · invented examples"

    private fun hasRole(role: Role) = SemanticsMatcher.expectValue(SemanticsProperties.Role, role)
    private fun hasState(state: String) = SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, state)

    @Test
    fun theBannerIsOneLineUntilItIsOpened() {
        var signIns = 0
        compose.setContent { ResonanceTheme { DemoBanner(onSignIn = { signIns++ }) } }

        // collapsed by default: the summary line, no long text, and a banner
        // no taller than one row of thumb-sized controls
        compose.onNodeWithText(summary).assertIsDisplayed()
        compose.onAllNodesWithText(full).assertCountEquals(0)
        val closed = compose.onNodeWithTag(DEMO_BANNER_TAG).getBoundsInRoot()
        assertTrue("collapsed banner is ${closed.bottom - closed.top} tall", closed.bottom - closed.top <= 56.dp)

        // the summary is a button that says it is collapsed
        compose.onNodeWithTag(DEMO_BANNER_TOGGLE_TAG)
            .assert(hasRole(Role.Button))
            .assert(hasState("Collapsed"))
            .assertHasClickAction()
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        compose.waitForIdle()

        // one press shows the old words exactly and says it is open
        compose.onNodeWithText(full).assertIsDisplayed()
        compose.onNodeWithTag(DEMO_BANNER_TOGGLE_TAG).assert(hasState("Expanded"))

        // and another closes it again
        compose.onNodeWithTag(DEMO_BANNER_TOGGLE_TAG).performClick()
        compose.waitForIdle()
        compose.onAllNodesWithText(full).assertCountEquals(0)
        compose.onNodeWithTag(DEMO_BANNER_TOGGLE_TAG).assert(hasState("Collapsed"))
        assertEquals("opening and closing is not a sign-in", 0, signIns)
    }

    @Test
    fun signInWorksCollapsedAndExpanded() {
        var signIns = 0
        compose.setContent { ResonanceTheme { DemoBanner(onSignIn = { signIns++ }) } }

        compose.onNodeWithText("Sign in").assert(hasRole(Role.Button)).assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        assertEquals(1, signIns)

        compose.onNodeWithTag(DEMO_BANNER_TOGGLE_TAG).performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Sign in").assertIsDisplayed().performClick()
        assertEquals(2, signIns)
    }

    @Test
    fun theAppShowsTheBannerClosedAndItsSignInOpensAccount() {
        val app: Application = RuntimeEnvironment.getApplication()
        ScreenshotHarness.resetSingletons()
        service = ScreenshotHarness.bindPlaybackService(app)
        val model = ScreenshotHarness.newModel(app).also { made = it }
        compose.runOnUiThread { model.route = Route.Player }
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.waitForIdle()

        compose.onNodeWithText(summary).assertIsDisplayed()
        compose.onAllNodesWithText(full).assertCountEquals(0)
        compose.onNodeWithText("Sign in").performClick()
        compose.waitForIdle()
        assertEquals(Tab.ACCOUNT, model.tab)
        assertEquals(Route.Main, model.route)
    }
}
