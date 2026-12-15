package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.android.controller.ServiceController
import org.robolectric.annotation.Config

/**
 * What the Account, sign-in and Settings screens promise a thumb and a screen
 * reader: every control is at least [MinTouchTarget] tall and says what it is,
 * a switch can be flipped from its own words, a secret can be checked before
 * it is saved, and a sign-in error is read out the moment it appears.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class AccountSettingsA11yTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private val isPassword = SemanticsMatcher.keyIsDefined(SemanticsProperties.Password)
    private val isLiveRegion = SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion)
    private fun hasRole(role: Role) = SemanticsMatcher.expectValue(SemanticsProperties.Role, role)

    private var made: AppModel? = null
    private var service: ServiceController<PlaybackService>? = null

    /** A model on the sample library, with the real player bound in-process
     *  (the model's player connects as soon as it is made). */
    private fun model(): AppModel {
        val app: Application = RuntimeEnvironment.getApplication()
        ScreenshotHarness.resetSingletons()
        service = ScreenshotHarness.bindPlaybackService(app)
        return ScreenshotHarness.newModel(app).also { made = it }
    }

    @After
    fun tearDown() {
        made?.playback?.release()
        runCatching { service?.destroy() }
    }

    // ── controls shared by the screens ───────────────────────────────────────

    @Test
    fun secretFieldIsMaskedUntilShownAndBack() {
        compose.setContent {
            ResonanceTheme {
                var text by remember { mutableStateOf("qobuz_secret") }
                SecretField(value = text, onValueChange = { text = it }, label = "Qobuz token")
            }
        }

        val field = compose.onNode(hasSetTextAction())
        field.assert(isPassword)

        compose.onNodeWithContentDescription("Show token")
            .assertIsDisplayed()
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        field.assert(!isPassword)

        compose.onNodeWithContentDescription("Hide token").performClick()
        field.assert(isPassword)
    }

    @Test
    fun switchRowFlipsFromItsLabel() {
        var checked = false
        compose.setContent {
            ResonanceTheme {
                SwitchRow(
                    label = "Dev builds",
                    hint = "On: the rolling dev build counts as an update.",
                    checked = checked,
                    onChecked = { checked = it }
                )
            }
        }

        compose.onNodeWithText("Dev builds")
            .assert(hasRole(Role.Switch))
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ToggleableState, ToggleableState.Off))
            .assertHeightIsAtLeast(48.dp)
            .performClick()

        assertEquals(true, checked)
    }

    @Test
    fun stepperButtonsSayWhatTheyChangeAndAreThumbSized() {
        var value = 2
        compose.setContent {
            ResonanceTheme {
                Stepper(
                    label = "Tracks per artist at most",
                    value = "$value",
                    onMinus = { value-- },
                    onPlus = { value++ }
                )
            }
        }

        compose.onNodeWithContentDescription("Fewer: Tracks per artist at most")
            .assertHasClickAction()
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertEquals(1, value)

        compose.onNodeWithContentDescription("More: Tracks per artist at most")
            .assertHasClickAction()
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertEquals(2, value)
    }

    // ── Account ──────────────────────────────────────────────────────────────

    @Test
    fun streamingQualityIsOneChoiceOfThreeAndShowsTheTap() {
        val model = model()
        compose.setContent { ResonanceTheme { AccountScreen(model) } }

        // the store's default is FLAC 16/44 (format id 6)
        compose.onNodeWithText("FLAC 16/44").assert(hasRole(Role.RadioButton)).assertIsSelected()
        compose.onNodeWithText("Hi-res")
            .assert(hasRole(Role.RadioButton))
            .assertIsNotSelected()
            .assertHeightIsAtLeast(48.dp)
            .performClick()

        compose.onNodeWithText("Hi-res").assertIsSelected()
        compose.onNodeWithText("FLAC 16/44").assertIsNotSelected()
        assertEquals(7, model.repo.store.formatId)
    }

    @Test
    fun accountTokenCanBeCheckedBeforeItIsUsed() {
        val model = model()
        compose.setContent { ResonanceTheme { AccountScreen(model) } }

        compose.onNodeWithText("Use a token").performClick()
        compose.onNode(hasSetTextAction()).assert(isPassword)
        compose.onNodeWithContentDescription("Show token").performClick()
        compose.onNode(hasSetTextAction()).assert(!isPassword)
    }

    @Test
    fun accountSignInErrorIsReadOutWhenItAppears() {
        val model = model()
        compose.runOnUiThread { model.signInError = "That does not look like a Qobuz token." }
        compose.setContent { ResonanceTheme { AccountScreen(model) } }

        compose.onNodeWithText("That does not look like a Qobuz token.").assert(isLiveRegion)
    }

    // ── Sign-in ──────────────────────────────────────────────────────────────

    @Test
    fun signInHasALabelledWayBackAndAHeading() {
        val model = model()
        compose.runOnUiThread { model.route = Route.SignIn }
        compose.setContent { ResonanceTheme { SignInScreen(model) } }

        compose.onNodeWithText("Sign in to Qobuz")
            .assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
        compose.onNodeWithContentDescription("Back")
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertEquals(Route.Main, model.route)
    }

    @Test
    fun signInErrorIsReadOutWhenItAppears() {
        val model = model()
        compose.runOnUiThread { model.signInError = "Qobuz sent no code back." }
        compose.setContent { ResonanceTheme { SignInScreen(model) } }

        compose.onNodeWithText("Qobuz sent no code back.").assert(isLiveRegion)
    }

    // ── Settings ─────────────────────────────────────────────────────────────

    @Test
    fun settingsHasALabelledWayBackAndAHeading() {
        val model = model()
        ScreenshotHarness.holdUpdaterChecks(RuntimeEnvironment.getApplication())
        var backs = 0
        compose.setContent { ResonanceTheme { SettingsScreen(model) { backs++ } } }

        compose.onNodeWithText("Settings")
            .assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
        compose.onNodeWithContentDescription("Back")
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertEquals(1, backs)
    }
}
