package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.espresso.Espresso
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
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

/**
 * Settings › Templates: "Delete" asks before a template goes, the way "Clear
 * play queue" asks before the queue goes ([ClearQueueDialog]). Before this, a
 * slip of the thumb next to "Share" threw a hand-made set of knobs away at
 * once, with nothing to bring it back. Only the question's own "Delete"
 * removes it; Cancel, Back and a tap outside leave every template as it was.
 *
 * Drawn from a real [AppModel] on the sample library, whose settings hold the
 * three starter templates (Balanced, Adventurous, Comfortable).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w393dp-h851dp-xxhdpi")
class TemplateDeleteTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private lateinit var model: AppModel
    private var service: ServiceController<PlaybackService>? = null

    private val title = "Delete template \"Adventurous\"?"
    private val inDialog = hasAnyAncestor(isDialog())

    @Before
    fun setUp() {
        val app: Application = RuntimeEnvironment.getApplication()
        ScreenshotHarness.resetSingletons()
        service = ScreenshotHarness.bindPlaybackService(app)
        model = ScreenshotHarness.newModel(app)
        ScreenshotHarness.holdUpdaterChecks(app)
        compose.setContent { ResonanceTheme { SettingsScreen(model) {} } }
        compose.waitForIdle()
    }

    @After
    fun tearDown() {
        model.playback.release()
        runCatching { service?.destroy() }
    }

    private fun names() = model.settings.templates.map { it.name }

    private fun pressDelete() {
        compose.onNodeWithContentDescription("Delete template Adventurous")
            .performScrollTo()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
            .performClick()
        compose.waitForIdle()
    }

    @Test
    fun deleteAsksFirstAndRemovesNothingUntilAnswered() {
        val before = names()
        assertTrue(before.contains("Adventurous"))

        pressDelete()
        compose.onNodeWithText(title).assertIsDisplayed()
        compose.onNode(hasText("Cancel") and inDialog).assertIsDisplayed()
        assertEquals("pressing Delete alone removes nothing", before, names())

        compose.onNode(hasText("Delete") and inDialog)
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        compose.waitForIdle()
        compose.onNodeWithText(title).assertDoesNotExist()
        assertEquals(before - "Adventurous", names())
        assertNull(model.settings.template("Adventurous"))
    }

    @Test
    fun cancelKeepsTheTemplate() {
        val before = names()
        pressDelete()
        compose.onNode(hasText("Cancel") and inDialog).performClick()
        compose.waitForIdle()
        compose.onNodeWithText(title).assertDoesNotExist()
        assertEquals(before, names())
        assertNotNull(model.settings.template("Adventurous"))
    }

    @Test
    fun backCancelsTheQuestion() {
        val before = names()
        pressDelete()
        compose.onNodeWithText(title).assertIsDisplayed()
        Espresso.pressBack()
        compose.waitForIdle()
        compose.onNodeWithText(title).assertDoesNotExist()
        assertEquals(before, names())
    }
}
