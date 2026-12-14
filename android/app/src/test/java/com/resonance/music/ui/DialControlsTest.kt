package com.resonance.music.ui

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.taste.AlbumSuggestion
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The For you screen's small controls — the action pills, the dial's stepper and
 * the album card's "Replace suggestion" — are buttons a thumb can hit: each is
 * announced as a button and is at least [MinTouchTarget] tall, and each still
 * does what it did.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class DialControlsTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private val isButton = SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button)

    @Test
    fun pillActionIsAThumbSizedButton() {
        var taps = 0
        compose.setContent { ResonanceTheme { PillAction("Queue it") { taps++ } } }

        compose.onNodeWithText("Queue it")
            .assert(isButton)
            .assertHasClickAction()
            .assertHeightIsAtLeast(MinTouchTarget)
            .assertWidthIsAtLeast(MinTouchTarget)
            .performClick()

        assertEquals(1, taps)
    }

    @Test
    fun dialStepperButtonsAreThumbSized() {
        compose.setContent {
            // narrow enough that the wheel and everything under it fit a
            // Pixel 5's window
            ResonanceTheme {
                Box(Modifier.width(300.dp)) {
                    AlbumDial(albums = listOf(album(1), album(2), album(3)), onPlay = {}, onOpen = {})
                }
            }
        }

        for (label in listOf("Previous album", "Next album")) {
            compose.onNodeWithContentDescription(label)
                .assert(isButton)
                .assertHasClickAction()
                .assertHeightIsAtLeast(MinTouchTarget)
                .assertWidthIsAtLeast(MinTouchTarget)
        }
        compose.onNodeWithContentDescription("Next album").performClick()
        compose.onNodeWithText("2 of 3").assertExists()
    }

    @Test
    fun albumCardReplaceSuggestionIsAThumbSizedButton() {
        var replaced = 0
        compose.setContent {
            ResonanceTheme { AlbumCard(album(1), onPlay = {}, onOpen = {}, onWaveAway = { replaced++ }) }
        }

        compose.onNodeWithText("Replace suggestion")
            .assert(isButton)
            .assertHasClickAction()
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()

        assertEquals(1, replaced)
    }

    @Test
    fun albumCardPillsAreThumbSized() {
        compose.setContent { ResonanceTheme { AlbumCard(album(1), onPlay = {}, onOpen = {}) } }

        for (label in listOf("Play", "Open")) {
            compose.onNodeWithText(label)
                .assert(isButton)
                .assertHeightIsAtLeast(48.dp)
        }
    }

    private fun album(n: Int) = AlbumSuggestion(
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
        exploratory = false
    )
}
