package com.resonance.music.ui

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.LibraryMusic
import androidx.compose.material3.Text
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import com.resonance.music.taste.FOR_YOU_SECTIONS
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * The shared pieces every phone screen is now built from (Components.kt): one
 * selection chip, one screen title, one section header, one empty state, one
 * error line, one top bar and one scrim — what each gives a thumb and a screen
 * reader, whichever screen draws it.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35])
class CoherenceComponentsTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private val isHeading = SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)
    private fun hasRole(role: Role) = SemanticsMatcher.expectValue(SemanticsProperties.Role, role)

    // ── chips ────────────────────────────────────────────────────────────────

    @Test
    fun aSelectChipSaysWhatItIsWhetherItIsChosenAndIsThumbSized() {
        var chosen = "Tracks"
        compose.setContent {
            ResonanceTheme {
                ChipRow {
                    for (name in listOf("Tracks", "Albums")) {
                        SelectChip(name, selected = chosen == name, role = Role.Tab) { chosen = name }
                    }
                }
            }
        }

        compose.onNodeWithText("Tracks")
            .assert(hasRole(Role.Tab))
            .assertIsSelected()
            .assertHeightIsAtLeast(MinTouchTarget)
            .assertWidthIsAtLeast(MinTouchTarget)
        compose.onNodeWithText("Albums")
            .assert(hasRole(Role.Tab))
            .assertIsNotSelected()
            .assertHasClickAction()
            .performClick()
        assertEquals("Albums", chosen)
    }

    @Test
    fun aRowOfChoicesIsOneGroupAndWrapsRatherThanCuttingALabelOff() {
        val names = listOf("All", "Tracks", "Albums", "Artists", "Playlists", "Magazine", "Labels")
        compose.setContent {
            ResonanceTheme {
                Box(Modifier.width(240.dp)) {
                    ChipRow(Modifier.testTag("row")) {
                        for (n in names) SelectChip(n, selected = n == "All", role = Role.RadioButton) {}
                    }
                }
            }
        }

        compose.onNodeWithTag("row").assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.SelectableGroup))
        val row = compose.onNodeWithTag("row").fetchSemanticsNode().boundsInRoot
        for (n in names) {
            val chip = compose.onNodeWithText(n).fetchSemanticsNode().boundsInRoot
            assertTrue("$n ($chip) lies inside the row ($row)", chip.left >= row.left - 1 && chip.right <= row.right + 1)
        }
    }

    @Test
    fun anActionChipIsAButtonNotAChoice() {
        var presses = 0
        compose.setContent { ResonanceTheme { Chip("Sync", icon = Icons.Filled.LibraryMusic) { presses++ } } }

        compose.onNodeWithText("Sync")
            .assert(hasRole(Role.Button))
            .assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.Selected))
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        assertEquals(1, presses)
    }

    // ── titles and headers ───────────────────────────────────────────────────

    private fun fontSizeOf(text: String): Float {
        val node = compose.onNodeWithText(text).fetchSemanticsNode()
        val results = mutableListOf<TextLayoutResult>()
        node.config[SemanticsActions.GetTextLayoutResult].action!!.invoke(results)
        return results.first().layoutInput.style.fontSize.value
    }

    @Test
    fun aScreenTitleIsAHeadingInTheDisplayStyleWithItsCountSpokenInWords() {
        compose.setContent {
            ResonanceTheme {
                androidx.compose.foundation.layout.Column {
                    ScreenTitle("Queue", count = "item 1 of 7")
                    ScreenTitle("For you", count = "28 tracks", countDescription = "28 tracks picked for you")
                }
            }
        }

        compose.onNodeWithText("Queue").assert(isHeading)
        compose.onNodeWithText("item 1 of 7").assertIsDisplayed()
        compose.onNodeWithContentDescription("28 tracks picked for you").assertIsDisplayed()
        assertEquals(fontSizeOf("For you"), fontSizeOf("Queue"))
        assertTrue("a screen title is display-sized", fontSizeOf("Queue") >= 30f)
    }

    @Test
    fun aSectionHeaderIsAHeadingWithItsCountAndItsOwnAction() {
        var shown = false
        compose.setContent {
            ResonanceTheme {
                SectionHeader("Tracks", count = "6") {
                    androidx.compose.material3.TextButton(onClick = { shown = true }) { Text("Show all") }
                }
            }
        }

        compose.onNodeWithText("TRACKS").assert(isHeading)
        compose.onNodeWithText("6").assertIsDisplayed()
        compose.onNodeWithText("Show all").performClick()
        assertTrue(shown)
    }

    // ── empty and error states ───────────────────────────────────────────────

    @Test
    fun anEmptyStateKeepsItsWordsAndItsWayOn() {
        var pressed = false
        compose.setContent {
            ResonanceTheme {
                EmptyState(
                    icon = Icons.Filled.LibraryMusic,
                    title = "Nothing here yet.",
                    body = "Nothing else is queued up.",
                    note = "Try adding new tracks to your queue."
                ) {
                    PrimaryButton("Sign in") { pressed = true }
                }
            }
        }

        compose.onNodeWithText("Nothing here yet.").assert(isHeading)
        compose.onNodeWithText("Nothing else is queued up.").assertIsDisplayed()
        compose.onNodeWithText("Try adding new tracks to your queue.").assertIsDisplayed()
        compose.onNodeWithText("Sign in").assertHeightIsAtLeast(MinTouchTarget).performClick()
        assertTrue(pressed)
    }

    @Test
    fun anErrorIsReadOutAndOffersItsRetry() {
        var retried = 0
        compose.setContent {
            ResonanceTheme { ErrorNotice("Qobuz search failed: timeout", actionLabel = "Retry") { retried++ } }
        }

        compose.onNodeWithText("Qobuz search failed: timeout")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite))
        compose.onNodeWithText("Retry").performClick()
        assertEquals(1, retried)
    }

    @Test
    fun anErrorWithNothingToRetryHasNoButton() {
        compose.setContent { ResonanceTheme { ErrorNotice("Sign-in failed.") } }

        compose.onNodeWithText("Sign-in failed.")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite))
        compose.onNode(hasText("Retry")).assertDoesNotExist()
    }

    // ── top bar and scrim ────────────────────────────────────────────────────

    @Test
    fun aTopBarWhoseScreenHasItsOwnTitleIsJustTheWayBack() {
        var backs = 0
        compose.setContent { ResonanceTheme { BackTopBar(title = null, onBack = { backs++ }) } }

        compose.onNodeWithContentDescription("Back")
            .assertWidthIsAtLeast(MinTouchTarget)
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        assertEquals(1, backs)
    }

    @Test
    fun theScrimBehindASheetSaysWhatAPressOnItDoes() {
        var closed = 0
        compose.setContent { ResonanceTheme { Scrim(label = "Close menu") { closed++ } } }

        compose.onNodeWithContentDescription("Close menu")
            .assertHasClickAction()
            .assert(hasRole(Role.Button))
            .performClick()
        assertEquals(1, closed)
    }

    // ── the For you index ────────────────────────────────────────────────────

    /**
     * The index used to be one sideways-scrolling row: on a 393dp phone (361dp
     * inside the screen padding) it showed about four of the five names, with
     * "Made for you" cut to "M" under a fade and arrow, and people did not find
     * it (UX audit of 2026-12-21). It now carries on onto a second line, so at
     * phone width every name is drawn in full with no scrolling and no hint.
     */
    @Test
    fun theForYouIndexShowsEveryNameInFullAtPhoneWidth() {
        compose.setContent {
            ResonanceTheme {
                Box(Modifier.width(361.dp)) {
                    ForYouSectionIndex(current = -1, present = { true }, onJump = {})
                }
            }
        }

        val index = compose.onNodeWithTag(FOR_YOU_INDEX_TAG).getBoundsInRoot()
        for (name in FOR_YOU_SECTIONS) {
            val b = compose.onNodeWithText(name).assertIsDisplayed().getBoundsInRoot()
            assertTrue(
                "$name (${b.left}..${b.right}) is drawn in full inside the index (${index.left}..${index.right})",
                b.left >= index.left - 1.dp && b.right <= index.right + 1.dp
            )
        }
    }
}
