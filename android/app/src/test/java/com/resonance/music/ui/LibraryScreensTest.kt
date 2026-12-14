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
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import com.resonance.music.data.Repository
import com.resonance.music.net.RemotePlaylist
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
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
 * What the library, a release's page, an artist's page and the playlists say
 * to a screen reader and offer a thumb: labelled, thumb-sized ways back and to
 * play, the view chips' selected state, and an empty playlists list that says
 * how to fill it. Drawn on the built-in sample library (not signed in), so a
 * press on "play" ends in the sample library's own "sign in to play" notice —
 * which is how these tests see that the press reached the model.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class LibraryScreensTest {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    private lateinit var app: Application
    private lateinit var model: AppModel
    private var service: ServiceController<PlaybackService>? = null

    // The same set-up as the screenshot scenes: the model's player connects to
    // the real PlaybackService, bound in-process.
    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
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
    private val isButton = SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button)
    private fun clickLabelIs(label: String) = SemanticsMatcher("click label is \"$label\"") {
        it.config.getOrElseNullable(SemanticsActions.OnClick) { null }?.label == label
    }

    /** The first release of the sample library with more than one track. */
    private fun sampleAlbumKey(): Int =
        model.repo.library.songs.groupBy { it.albumKey }.values.first { it.size > 1 }.first().albumKey

    private fun show(content: @androidx.compose.runtime.Composable () -> Unit) {
        compose.setContent { ResonanceTheme { content() } }
        compose.waitForIdle()
    }

    private fun assertAPlayWasAsked() {
        compose.waitForIdle()
        assertNotNull("the press reached the model (the sample library answers with a notice)", model.notice)
    }

    // ── a release's page ─────────────────────────────────────────────────────

    @Test
    fun albumPageHasALabelledThumbSizedWayBackAndAHeading() {
        var backs = 0
        show { AlbumScreen(model, sampleAlbumKey(), onBack = { backs++ }) }

        compose.onNodeWithContentDescription("Back")
            .assertIsDisplayed()
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertEquals(1, backs)

        compose.onNodeWithText("Album").assert(isHeading)
        compose.onNodeWithText(model.albumTitle(sampleAlbumKey())).assert(isHeading)
    }

    @Test
    fun playAlbumIsAThumbSizedPrimaryButton() {
        show { AlbumScreen(model, sampleAlbumKey(), onBack = {}) }

        compose.onNodeWithText("Play album")
            .assert(isButton)
            .assertIsEnabled()
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertAPlayWasAsked()
    }

    // ── an artist's page ─────────────────────────────────────────────────────

    @Test
    fun artistPageHasALabelledWayBackAndAThumbSizedPlayAll() {
        val artist = model.repo.library.songs.first().artistKey
        var backs = 0
        show { ArtistScreen(model, artist, onBack = { backs++ }) }

        compose.onNodeWithContentDescription("Back")
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertEquals(1, backs)
        compose.onNodeWithText("Artist").assert(isHeading)
        compose.onNodeWithText(model.artistName(artist)).assert(isHeading)

        compose.onNodeWithText("Play all")
            .assert(isButton)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertAPlayWasAsked()
    }

    // ── the library ──────────────────────────────────────────────────────────

    @Test
    fun libraryViewChipsSayWhichViewIsShowing() {
        show { LibraryScreen(model, onOpenArtist = {}, onOpenAlbum = {}) }

        compose.onNodeWithText("Your library").assert(isHeading)
        compose.onNodeWithText("Tracks").assertIsSelected()
        compose.onNodeWithText("Albums").assertIsNotSelected().performClick()
        compose.onNodeWithText("Albums").assertIsSelected()
        compose.onNodeWithText("Tracks").assertIsNotSelected()
    }

    @Test
    fun aLibraryReleaseOpensOnATapAndPlaysFromItsPlayButton() {
        val opened = mutableListOf<Int>()
        show { LibraryScreen(model, onOpenArtist = {}, onOpenAlbum = { opened += it }) }
        compose.onNodeWithText("Albums").performClick()

        val key = sampleAlbumKey()
        val title = model.albumTitle(key)
        compose.onNodeWithContentDescription("Play $title")
            .assertHasClickAction()
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertAPlayWasAsked()
        assertEquals("the play button plays; it does not open the page", emptyList<Int>(), opened)

        compose.onNodeWithText(title).assert(clickLabelIs("Open album")).performClick()
        assertEquals(listOf(key), opened)
    }

    @Test
    fun aLibraryArtistRowSaysItOpensTheArtist() {
        val opened = mutableListOf<Int>()
        show { LibraryScreen(model, onOpenArtist = { opened += it }, onOpenAlbum = {}) }
        compose.onNodeWithText("Artists").performClick()

        val first = model.repo.library.songs.first()
        compose.onNodeWithText(first.artist).assert(clickLabelIs("Open artist")).performClick()
        assertEquals(listOf(first.artistKey), opened)
    }

    // ── playlists ────────────────────────────────────────────────────────────

    @Test
    fun emptyPlaylistsOfferAWayToFillThem() {
        show { PlaylistsScreen(model) }

        compose.onNodeWithText("Playlists").assert(isHeading)
        compose.onNodeWithText("Sign in")
            .assert(isButton)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertEquals(Tab.ACCOUNT, model.tab)
    }

    @Test
    fun aPlaylistPlaysFromItsRowAndFromItsThumbSizedPlayButton() {
        Repository::class.java.getDeclaredField("playlists").apply { isAccessible = true }
            .set(model.repo, listOf(RemotePlaylist("p1", "Late Trains", 12, "Thomas", null)))
        show { PlaylistsScreen(model) }

        compose.onNodeWithContentDescription("Play Late Trains")
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        assertAPlayWasAsked()

        model.notice = null
        compose.onNodeWithText("Late Trains").assert(clickLabelIs("Play")).performClick()
        assertAPlayWasAsked()
    }
}
