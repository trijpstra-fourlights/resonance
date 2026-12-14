package com.resonance.music.ui

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import androidx.compose.ui.test.performClick
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The small pieces every screen is built from ([Chip], [SectionLabel]): what
 *  a thumb and a screen reader get from them. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35])
class SharedComponentsTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    @Test
    fun aPressableChipIsAFullTouchTargetAndSaysItIsSelected() {
        var presses = 0
        compose.setContent {
            ResonanceTheme {
                Column {
                    Chip("Tracks", selected = true) { presses++ }
                    Chip("Albums") { presses++ }
                }
            }
        }

        compose.onNodeWithText("Tracks")
            .assertHasClickAction()
            .assertHeightIsAtLeast(MinTouchTarget)
            .assertWidthIsAtLeast(MinTouchTarget)
            .assertIsSelected()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
        compose.onNodeWithText("Albums")
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()

        assertEquals(1, presses)
    }

    @Test
    fun aChipWithNothingToDoIsNotAButton() {
        compose.setContent { ResonanceTheme { Chip("Hi-res") } }

        compose.onNodeWithText("Hi-res")
            .assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.Role))
            .assert(SemanticsMatcher.keyNotDefined(androidx.compose.ui.semantics.SemanticsActions.OnClick))
    }

    @Test
    fun aDrawnCoverIsNamedLikeARealOneNotSpelledOut() {
        compose.setContent { ResonanceTheme { PlaceholderCover("Slow Light", 48.dp) } }

        // the same name the loaded sleeve gives (CoverArt), not the initials "SL"
        compose.onNodeWithContentDescription("Slow Light").assertExists()
        compose.onNodeWithText("SL").assertDoesNotExist()
    }

    @Test
    fun aSectionLabelIsAHeading() {
        compose.setContent { ResonanceTheme { SectionLabel("Streaming quality") } }

        compose.onNodeWithText("STREAMING QUALITY")
            .assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
    }
}
