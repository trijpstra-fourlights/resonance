package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertAll
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.BUILD_SUMMARY
import com.resonance.music.BUILD_VERSION
import com.resonance.music.data.Brakes
import com.resonance.music.play.PlaybackService
import com.resonance.music.play.SongCache
import com.resonance.music.taste.ALREADY_PLAYED_PENALTY
import com.resonance.music.taste.AUTOPLAY_LIMIT
import com.resonance.music.taste.DIVERSITY_WEIGHT
import com.resonance.music.taste.MAX_EXPLORATION
import com.resonance.music.taste.MIX_TRACKS_PER_ARTIST
import com.resonance.music.taste.NOVELTY_WEIGHT
import com.resonance.music.taste.RATING_CEILING
import com.resonance.music.taste.SUGGESTION_BATCH
import com.resonance.music.taste.UPSTREAM_NOVELTY_WEIGHT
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
 * The technical and provenance explanations stay in the app, word for word,
 * behind one "Details" toggle that is closed when a screen opens.
 *
 * For each such text on each screen: it is not on screen at first, the toggle
 * under the card's [Case.anchor] says it is a collapsed button a thumb can
 * press and names its topic, and one press shows the exact text and says it
 * is expanded. Where one sentence told the person something plain and then
 * where it came from, the plain part stays on screen and only the provenance
 * is behind the toggle; the two parts together are the old words exactly.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class TechnicalDetailsTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private var made: AppModel? = null
    private var service: ServiceController<PlaybackService>? = null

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

    private fun hasRole(role: Role) = SemanticsMatcher.expectValue(SemanticsProperties.Role, role)
    private fun hasState(state: String) = SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, state)

    /** One piece of a note: [text] as drawn, and whether it sits behind the
     *  card's "Details" toggle ([technical]) or stays on screen. */
    private class Part(val text: String, val technical: Boolean)

    private fun shown(text: String) = Part(text, technical = false)
    private fun technical(text: String) = Part(text, technical = true)

    /** One note: [anchor] is a text drawn just above (or beside) its toggle in
     *  the same card, [parts] the note in reading order, [topic] what the
     *  toggle names for a screen reader, [hideLabel] what the open toggle
     *  reads. A note that used to be one string carries it as [was]: its
     *  parts, put back together, must give exactly those words. */
    private class Case(
        val anchor: String,
        val topic: String,
        val parts: List<Part>,
        val hideLabel: String = "Hide details",
        val was: String? = null
    )

    /** The pieces put back together the way they were written as one string:
     *  a space between two pieces, none before a piece that starts with a
     *  comma. */
    private fun rejoin(parts: List<Part>): String =
        parts.map { it.text }.reduce { acc, next -> if (next.startsWith(",")) acc + next else "$acc $next" }

    /** The toggle that belongs to [anchor]: the first collapsed "Details"
     *  button that does not end above it (unclipped positions, so a toggle
     *  just below the visible part of a list still counts). */
    private fun toggleFor(anchor: String): SemanticsNodeInteraction {
        val top = compose.onNodeWithText(anchor).fetchSemanticsNode().positionInRoot.y
        val toggles = compose.onAllNodes(hasText("Details") and hasClickAction() and hasState("Collapsed"))
        val nodes = toggles.fetchSemanticsNodes()
        val index = nodes.indices
            .filter { nodes[it].positionInRoot.y + nodes[it].size.height > top }
            .minByOrNull { nodes[it].positionInRoot.y }
        assertTrue("no Details toggle at or below “$anchor”", index != null)
        return toggles[index!!]
    }

    /** The red-green check for every [cases] note on a screen drawn by [screen]. */
    private fun checkScreen(scrolls: Boolean, cases: List<Case>, screen: @Composable () -> Unit) {
        compose.setContent { ResonanceTheme { screen() } }
        compose.waitForIdle()
        for ((opened, case) in cases.withIndex()) {
            case.was?.let { assertEquals("the split changed the words", it, rejoin(case.parts)) }
            if (scrolls) {
                compose.onAllNodes(hasScrollAction()).onFirst().performScrollToNode(hasText(case.anchor))
                compose.waitForIdle()
            }
            // (a) closed by default: the technical words are not drawn at all,
            // the plain ones are on screen
            for (part in case.parts) {
                if (part.technical) {
                    compose.onAllNodesWithText(part.text).assertCountEquals(0)
                } else {
                    compose.onNodeWithText(part.text).performScrollTo().assertIsDisplayed()
                }
            }
            case.was?.let { compose.onAllNodesWithText(it).assertCountEquals(0) }

            // (c) a collapsed button, thumb-sized, that says so and names its topic
            toggleFor(case.anchor)
                .performScrollTo()
                .assert(hasRole(Role.Button))
                .assert(hasState("Collapsed"))
                .assert(hasContentDescription("Details: ${case.topic}"))
                .assertHasClickAction()
                .assertHeightIsAtLeast(MinTouchTarget)
                .performClick()
            compose.waitForIdle()

            // (b) one press shows the exact technical text, keeps the plain
            // text, and the toggle says it is open
            for (part in case.parts) {
                compose.onNodeWithText(part.text).performScrollTo().assertIsDisplayed()
            }
            // only toggles pressed so far are open (a lazy list may have let
            // the earlier ones scroll out of the tree)
            val open = compose.onAllNodes(hasClickAction() and hasState("Expanded")).fetchSemanticsNodes().size
            assertTrue("$open toggles open after ${opened + 1} presses", open in 1..opened + 1)
            compose.onAllNodes(hasText(case.hideLabel) and hasState("Expanded"))
                .assertAll(hasRole(Role.Button))
            compose.onNodeWithContentDescription("Hide details: ${case.topic}")
                .assert(hasState("Expanded"))
                .assert(hasText(case.hideLabel))
        }
    }

    // ── the shared toggle on its own ─────────────────────────────────────────

    @Test
    fun detailsToggleIsClosedByDefaultAndOpensOnOneTap() {
        compose.setContent {
            ResonanceTheme {
                TechnicalDetails(topic = "reply filter") { Text("Lfr4;->a filters the reply.") }
            }
        }

        compose.onAllNodesWithText("Lfr4;->a filters the reply.").assertCountEquals(0)
        compose.onNodeWithText("Details")
            .assert(hasRole(Role.Button))
            .assert(hasState("Collapsed"))
            .assert(hasContentDescription("Details: reply filter"))
            .assertHasClickAction()
            .assertHeightIsAtLeast(48.dp)
            .performClick()

        compose.onNodeWithText("Lfr4;->a filters the reply.").assertIsDisplayed()
        compose.onNodeWithText("Hide details")
            .assert(hasRole(Role.Button))
            .assert(hasState("Expanded"))
            .assert(hasContentDescription("Hide details: reply filter"))
            .performClick()
        compose.onAllNodesWithText("Lfr4;->a filters the reply.").assertCountEquals(0)
        compose.onNodeWithText("Details").assert(hasState("Collapsed"))
    }

    // ── each screen that carries such a text ─────────────────────────────────

    @Test
    fun accountKeepsItsTechnicalNotesBehindDetails() {
        val model = model()
        val brakes = "The live Qobuz search waits ${"%.1f".format(Brakes.SEARCH_DEBOUNCE_S)}s " +
            "after the typing stops, asks at most once per query, keeps the last " +
            "${Brakes.REMOTE_CACHE_QUERIES} replies " +
            "(using ${model.repo.remoteCacheSize}) and will not pull new music twice inside " +
            "${Brakes.UPSTREAM_MIN_GAP_S}s."
        checkScreen(
            scrolls = true,
            cases = listOf(
                Case(
                    "STREAMING QUALITY", "format id",
                    listOf(technical("The format id is the one the original asks for: 5, 6 and 7."))
                ),
                Case(
                    "DISCOVERY", "pick scoring",
                    listOf(
                        technical(
                            ("How a pick is scored: genre/artist/label/era affinity × rarity, minus " +
                                "%.2f × the original's item rating (out of %.0f), plus %.2f novelty and %.2f for " +
                                "a record Qobuz suggested that you do not hold. Similar picks are then separated " +
                                "by %.2f × their cosine.").format(
                                ALREADY_PLAYED_PENALTY, RATING_CEILING, NOVELTY_WEIGHT,
                                UPSTREAM_NOVELTY_WEIGHT, DIVERSITY_WEIGHT
                            )
                        )
                    )
                ),
                Case(
                    "STORAGE & CACHE", "cache size",
                    listOf(
                        shown(
                            "Max cache size ${SongCache.humanBytes(SongCache.CACHE_BYTES)} — " +
                                "we'll automatically clear older files when you reach this limit."
                        ),
                        technical(
                            "It is the player's own figure from the original package (defaultMaxSpace=5000000000)."
                        )
                    ),
                    was = "Max cache size ${SongCache.humanBytes(SongCache.CACHE_BYTES)} — " +
                        "we'll automatically clear older files when you reach this limit. It is the player's own " +
                        "figure from the original package (defaultMaxSpace=5000000000)."
                ),
                Case("Clear all cached data", "search limits", listOf(technical(brakes))),
                Case(
                    "THIS BUILD", "this build",
                    listOf(
                        shown("Resonance $BUILD_VERSION for Android"),
                        technical("— $BUILD_SUMMARY")
                    ),
                    was = "Resonance $BUILD_VERSION for Android — $BUILD_SUMMARY"
                )
            )
        ) { AccountScreen(model) }
    }

    @Test
    fun forYouKeepsItsTechnicalNotesBehindDetails() {
        val model = model()
        checkScreen(
            scrolls = true,
            cases = listOf(
                Case(
                    "FOR YOU PLAYLIST", "page size",
                    listOf(
                        shown("Each page is ${SUGGESTION_BATCH} tracks"),
                        technical(
                            "— the size the original asks its own suggestion service for when it builds " +
                                "the mix behind this screen."
                        ),
                        shown("Autoplay queues the first $AUTOPLAY_LIMIT of a page"),
                        technical(", the size of its other request.")
                    ),
                    was = "Each page is ${SUGGESTION_BATCH} tracks — the size the original asks its own suggestion " +
                        "service for when it builds the mix behind this screen. Autoplay queues the first " +
                        "$AUTOPLAY_LIMIT of a page, the size of its other request."
                ),
                // the card's own Details/Hide, kept as it was
                Case(
                    "HOW IT SCORES", "scoring",
                    listOf(
                        technical(
                            "Rarity weighting (idf) means a taste few records share counts more than a common one. " +
                                "Fatigue subtracts the original app's own item rating — 4×recency + 2×launches/5 + " +
                                "3×plays/30, out of 900 — so a track played to death today drops hard. A diversity pass " +
                                "removes near-duplicates and caps one artist at $MIX_TRACKS_PER_ARTIST tracks per batch."
                        )
                    ),
                    hideLabel = "Hide"
                ),
                Case(
                    "How much of the list comes from outside your taste", "queued tracks",
                    listOf(
                        shown("A track already in the play queue, or playing, is never offered back as a suggestion"),
                        technical("— the original's own filter on the list it gets back (Lfr4;->a).")
                    ),
                    was = "A track already in the play queue, or playing, is never offered back as a " +
                        "suggestion — the original's own filter on the list it gets back (Lfr4;->a)."
                )
            )
        ) { ForYouScreen(model, onOpenArtist = {}, onOpenAlbum = {}) }
    }

    @Test
    fun playerKeepsItsVolumeRuleBehindDetails() {
        val model = model()
        checkScreen(
            scrolls = true,
            cases = listOf(
                Case(
                    "Volume", "volume rule",
                    listOf(
                        technical(
                            "The volume rule is the original's own: capped at 1.0, floored at 0.0, and a " +
                                "gain that is not a number lands on 0 (libusbaudio.so nativeSetGain @ 0x60f4)."
                        )
                    )
                )
            )
        ) { PlayerScreen(model, onBack = {}, onOpenQueue = {}) }
    }

    /** The Library's own sample-library note said nearly what the banner above
     *  every tab says (UX audit of 2026-12-21); it stays, word for word, behind
     *  the screen's "Details", and the screen's "Sign in" stays on screen. */
    @Test
    fun libraryKeepsItsSampleNoteBehindDetails() {
        val model = model()
        checkScreen(
            scrolls = true,
            cases = listOf(
                Case(
                    "Your library", "sample library",
                    listOf(
                        technical(
                            "This is a small sample library so the app is usable before signing in. " +
                                "Your own saved music replaces it on the Account tab."
                        )
                    )
                )
            )
        ) { LibraryScreen(model, onOpenArtist = {}, onOpenAlbum = {}) }
        compose.onNodeWithText("Sign in").assertIsDisplayed()
    }

    @Test
    fun settingsKeepsItsRatingNoteBehindDetails() {
        val model = model()
        checkScreen(
            scrolls = true,
            cases = listOf(
                Case(
                    "Whole releases for new discoveries", "rarity and fatigue",
                    listOf(
                        shown(
                            "Rarity weighting cannot be turned off: a taste few records share always " +
                                "counts more than a common one."
                        ),
                        technical(
                            ("Fatigue subtracts the original app's own item rating (out of %.0f) and the " +
                                "stretch share caps at %.0f%%.").format(RATING_CEILING, MAX_EXPLORATION * 100)
                        )
                    ),
                    was = ("Rarity weighting cannot be turned off: a taste few records share always " +
                        "counts more than a common one. Fatigue subtracts the original app's own " +
                        "item rating (out of %.0f) and the stretch share caps at %.0f%%.").format(
                        RATING_CEILING, MAX_EXPLORATION * 100
                    )
                )
            )
        ) { SettingsScreen(model) {} }
    }

    @Test
    fun nothingTechnicalIsOpenWhenTheAccountScreenOpens() {
        val model = model()
        compose.setContent { ResonanceTheme { AccountScreen(model) } }
        // every toggle on the screen starts closed
        val open = compose.onAllNodes(hasState("Expanded")).fetchSemanticsNodes().size
        assertEquals(0, open)
    }

    @Test
    fun everyDetailsToggleNamesItsOwnTopic() {
        val model = model()
        compose.setContent { ResonanceTheme { AccountScreen(model) } }
        compose.waitForIdle()
        val names = compose.onAllNodes(hasText("Details") and hasClickAction(), useUnmergedTree = false)
            .fetchSemanticsNodes()
            .map { it.config.getOrElse(SemanticsProperties.ContentDescription) { emptyList() }.joinToString() }
        assertTrue("no toggles found", names.isNotEmpty())
        assertTrue("a toggle without a topic: $names", names.all { it.startsWith("Details: ") && it.length > 9 })
        assertEquals("two toggles share a topic: $names", names.size, names.toSet().size)
    }
}
