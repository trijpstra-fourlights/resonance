package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelectable
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.model.Kind
import com.resonance.music.net.RemoteAlbum
import com.resonance.music.net.RemoteArtistPage
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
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
 * What the search page and the Qobuz-only artist page promise a thumb and a
 * screen reader: every control is named and at least [MinTouchTarget] tall, a
 * result answers a press anywhere on its row, the filters say which one is on,
 * and an empty, failed or loading state offers the way on. Runs on the sample
 * library, so nothing asks Qobuz.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class SearchScreenTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private lateinit var app: Application
    private lateinit var model: AppModel
    private var service: ServiceController<PlaybackService>? = null

    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
        ScreenshotHarness.resetSingletons()
        service = ScreenshotHarness.bindPlaybackService(app)
        model = ScreenshotHarness.newModel(app)
    }

    @After
    fun tearDown() {
        model.playback.release()
        runCatching { service?.destroy() }
    }

    private fun search(query: String = "", kind: Kind? = null) {
        compose.runOnUiThread {
            model.onQueryChange(query)
            if (kind != null) model.chooseKind(kind)
        }
        compose.setContent { ResonanceTheme { SearchScreen(model, onOpenArtist = {}, onOpenAlbum = {}) } }
        compose.waitForIdle()
    }

    private fun clickLabel(label: String) = SemanticsMatcher("click label is \"$label\"") {
        it.config.getOrNull(SemanticsActions.OnClick)?.label == label
    }

    private val isHeading = SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)

    /** The height the control holds in the layout. Material draws a chip 32dp
     *  and a text button 40dp tall inside a 48dp slot of its own
     *  (minimumInteractiveComponentSize); its semantics bounds are the drawn
     *  part, so the slot is read from the layout node instead. */
    private fun SemanticsNodeInteraction.assertTargetHeightIsAtLeast(min: Dp): SemanticsNodeInteraction {
        val node = fetchSemanticsNode()
        val held = with(node.layoutInfo.density) { node.layoutInfo.height.toDp() }
        assertTrue("held height $held, expected at least $min", held >= min - 0.5.dp)
        return this
    }

    // ── the search field ─────────────────────────────────────────────────────

    @Test
    fun clearButtonIsNamedThumbSizedAndEmptiesTheField() {
        search("Ada")

        compose.onNodeWithContentDescription("Clear search")
            .assertIsDisplayed()
            .assertWidthIsAtLeast(MinTouchTarget)
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()

        assertEquals("", model.query)
    }

    // ── filters ──────────────────────────────────────────────────────────────

    @Test
    fun filtersAreSelectableThumbSizedAndSayWhichIsOn() {
        search()

        compose.onNode(hasText("All") and isSelectable()).assertIsSelected()
        compose.onNode(hasText("Tracks") and isSelectable())
            .assertIsNotSelected()
            .assertTargetHeightIsAtLeast(MinTouchTarget)
            .performClick()

        assertEquals(Kind.TRACK, model.kindFilter)
        compose.onNode(hasText("Tracks") and isSelectable()).assertIsSelected()
        compose.onNode(hasText("All") and isSelectable()).assertIsNotSelected()
    }

    // ── results ──────────────────────────────────────────────────────────────

    @Test
    fun aResultRowAnswersAPressOnItsWholeHeightAndSaysWhereItGoes() {
        search("Ada")

        compose.onNode(hasClickAction() and hasText("Bright Rain"))
            .assertHeightIsAtLeast(56.dp)
            .assert(clickLabel("Open release"))
    }

    @Test
    fun theKindTagIsDrawnOnlyWhereNoHeaderNamesTheKind() {
        // a row under a header of its own kind: the header says it
        assertNull(searchKindChip(Kind.TRACK, headerKind = Kind.TRACK))
        assertNull(searchKindChip(Kind.ARTIST, headerKind = Kind.ARTIST))
        // the Top result card, or a list that mixes kinds without headers
        assertEquals("ARTIST", searchKindChip(Kind.ARTIST, headerKind = null))
        assertEquals("ALBUM", searchKindChip(Kind.ALBUM, headerKind = Kind.TRACK))
        assertEquals("Track", searchKindSpoken(Kind.TRACK))
    }

    @Test
    fun rowsUnderAKindHeaderDropTheTagButStillSayTheirKind() {
        // The UX audit of 2026-12-21: under "TRACKS 6" every row also carried
        // a "TRACK" tag, which cut the titles short.
        search("Ada")

        assertEquals(
            "no TRACK tag drawn under the Tracks header", 0,
            compose.onAllNodesWithText("TRACK", useUnmergedTree = true).fetchSemanticsNodes().size
        )
        // the Top result has no kind header above it: it keeps its tag
        compose.onNodeWithText("ARTIST", useUnmergedTree = true).assertIsDisplayed()
        // a screen reader still hears the kind on the row itself
        compose.onNode(hasClickAction() and hasText("Bright Rain") and hasText("Track")).assertExists()
    }

    @Test
    fun theTopResultCardIsPressableToItsEdges() {
        search("Ada")

        val field = compose.onNode(hasSetTextAction()).getBoundsInRoot()
        val card = compose.onNode(hasClickAction() and hasText("TOP RESULT")).getBoundsInRoot()
        assertEquals("the card's press area is as wide as the card", field.right - field.left, card.right - card.left)
    }

    @Test
    fun aTrackResultHasANamedPlayButton() {
        search("Ada")

        compose.onNodeWithContentDescription("Play Bright Rain")
            .assertHasClickAction()
            .assertWidthIsAtLeast(MinTouchTarget)
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()

        // the sample library carries no audio: playSongById ran and said so
        assertTrue(model.notice.orEmpty().startsWith("Sign in"))
    }

    @Test
    fun sectionTitlesAreHeadings() {
        search("Ada")

        compose.onNodeWithText("TRACKS").assert(isHeading)
    }

    // ── empty, failed and loading states ─────────────────────────────────────

    @Test
    fun recentSearchesAreThumbSizedAndClearIsNamed() {
        compose.runOnUiThread { model.recent = listOf("slow light") }
        search()

        compose.onNode(hasClickAction() and hasText("slow light")).assertHeightIsAtLeast(MinTouchTarget)
        compose.onNodeWithContentDescription("Clear recent searches").assertHasClickAction()
    }

    @Test
    fun noResultsUnderAFilterOffersEveryKind() {
        search("zzqx", Kind.ALBUM)

        compose.onNodeWithText("Unable to find «zzqx»").assertIsDisplayed()
        compose.onNodeWithText("Search all kinds").performClick()

        assertNull(model.kindFilter)
    }

    @Test
    fun aFailedQobuzSearchIsShownWholeWithRetry() {
        search("Ada")
        compose.runOnUiThread { model.remoteError = "Unable to resolve host \"www.qobuz.com\": No address associated with hostname" }
        compose.waitForIdle()

        compose.onNodeWithText("Unable to resolve host \"www.qobuz.com\": No address associated with hostname")
            .assertIsDisplayed()
        compose.onNodeWithText("Retry").assertTargetHeightIsAtLeast(MinTouchTarget).performClick()

        // Retry is the keyboard's search key: it files the query as a recent search
        assertTrue(model.recent.contains("Ada"))
    }

    // ── an artist only Qobuz knows ───────────────────────────────────────────

    private val route = Route.ArtistQ("4242", "Mira Okafor", "Jazz")

    private fun artistQ(onBack: () -> Unit = {}) {
        compose.setContent { ResonanceTheme { ArtistQScreen(model, route, onBack) } }
        compose.waitForIdle()
    }

    private fun withReleases() = compose.runOnUiThread {
        model.remoteArtist = RemoteArtistPage(
            "4242", "Mira Okafor", "Jazz", null,
            listOf(
                RemoteAlbum("a1", "Northern Lines", "Mira Okafor", "4242", "Jazz", "", 2023, null, 9, "album"),
                RemoteAlbum("a3", "Harbour", "Mira Okafor", "4242", "Jazz", "", 2020, null, 1, "single")
            )
        )
    }

    @Test
    fun artistQHasANamedBackButtonAndTheArtistAsAHeading() {
        withReleases()
        var backs = 0
        artistQ { backs++ }

        compose.onNodeWithContentDescription("Back")
            .assertWidthIsAtLeast(MinTouchTarget)
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()
        assertEquals(1, backs)
        compose.onNodeWithText("Mira Okafor").assert(isHeading)
    }

    @Test
    fun artistQCountsASingleTrackInTheSingular() {
        withReleases()
        artistQ()

        compose.onNodeWithText("Mira Okafor · 2020 · 1 track").assertIsDisplayed()
    }

    @Test
    fun artistQOffersTryAgainWhenNothingCameBack() {
        artistQ()
        // not signed in, so `artist/get` fails at once
        ScreenshotHarness.idleUntil("the artist read to fail") {
            !model.remoteArtistLoading && model.notice != null
        }
        compose.runOnUiThread { model.notice = null }
        compose.waitForIdle()

        compose.onNodeWithText("No artist came back.").assertIsDisplayed()
        compose.onNodeWithText("Try again").assertTargetHeightIsAtLeast(MinTouchTarget).performClick()

        ScreenshotHarness.idleUntil("a second artist/get") { model.notice != null }
    }
}
