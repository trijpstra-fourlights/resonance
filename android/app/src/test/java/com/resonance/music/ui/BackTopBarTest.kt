package com.resonance.music.ui

import androidx.activity.ComponentActivity
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The detail screens' shared top bar: a labelled, thumb-sized way back, the
 *  screen's title as a heading, and room for the screen's own actions. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class BackTopBarTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    @Test
    fun backIsLabelledThumbSizedAndCallsOnBack() {
        var backs = 0
        compose.setContent { ResonanceTheme { BackTopBar("Queue", onBack = { backs++ }) } }

        compose.onNodeWithContentDescription("Back")
            .assertIsDisplayed()
            .assertHasClickAction()
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()

        assertEquals(1, backs)
    }

    @Test
    fun titleIsShownAsAHeading() {
        compose.setContent { ResonanceTheme { BackTopBar("Now playing", onBack = {}) } }

        compose.onNodeWithText("Now playing")
            .assertIsDisplayed()
            .assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
    }

    @Test
    fun actionsSitAfterTheTitle() {
        compose.setContent {
            ResonanceTheme {
                BackTopBar("Album", onBack = {}) {
                    IconButton(onClick = {}) { Icon(Icons.Filled.MoreVert, "More") }
                }
            }
        }

        val title = compose.onNodeWithText("Album").getBoundsInRoot()
        val action = compose.onNodeWithContentDescription("More").assertIsDisplayed().getBoundsInRoot()
        assertTrue("the action is drawn to the right of the title", action.left >= title.right)
    }
}
