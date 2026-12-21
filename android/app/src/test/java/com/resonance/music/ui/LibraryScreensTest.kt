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
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import com.resonance.music.data.Repository
import com.resonance.music.model.Catalog
import com.resonance.music.model.Song
import com.resonance.music.net.RemotePlaylist
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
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

    /**
     * The track rows of a release's page, an artist's page and the library's
     * Tracks view carry the same row menu as a For you pick and a queue row
     * (UX audit of 2026-12-21: a single track could not be queued from a
     * release's page): a thumb-sized "More options" button on every row, and a
     * long press on the row itself, both opening that track's menu. A plain
     * tap on the row still plays, and opens no menu.
     */
    private fun assertTrackRowsCarryTheRowMenu(songs: List<Song>) {
        check(songs.size > 1) { "the scene needs at least two tracks" }
        val first = songs[0]
        val second = songs[1]

        // a lazy list composes only the rows that fit, so the count is of those
        val buttons = compose.onAllNodesWithContentDescription("More options")
        val rows = compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.OnLongClick))
            .fetchSemanticsNodes().size
        check(rows > 1) { "at least two track rows are showing, each with a long press" }
        assertEquals("one menu button per track row", rows, buttons.fetchSemanticsNodes().size)
        buttons.onFirst()
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        compose.waitForIdle()
        assertEquals(RowMenu(MenuTarget.Track(first.id), first.title), model.menu)

        compose.runOnUiThread { model.closeMenu() }
        val secondRow = hasText(second.title) and SemanticsMatcher.keyIsDefined(SemanticsActions.OnLongClick)
        compose.onAllNodes(hasScrollAction() and SemanticsMatcher.keyIsDefined(SemanticsProperties.VerticalScrollAxisRange))
            .onFirst().performScrollToNode(secondRow)
        compose.onNode(secondRow).performTouchInput { longClick() }
        compose.waitForIdle()
        assertEquals(RowMenu(MenuTarget.Track(second.id), second.title), model.menu)

        compose.runOnUiThread { model.closeMenu(); model.notice = null }
        compose.onNode(secondRow).performClick()
        assertAPlayWasAsked()
        assertNull("a tap plays; it opens no menu", model.menu)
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

    @Test
    fun aReleasesTrackRowsOpenTheirMenuFromAButtonAndALongPress() {
        val key = sampleAlbumKey()
        show { AlbumScreen(model, key, onBack = {}) }
        assertTrackRowsCarryTheRowMenu(model.albumSongs(key))
    }

    /** A release opened in full from Qobuz files its other tracks into the
     *  session catalogue only (`Repository.merged`, not `catalog`), and the
     *  release's page lists them from there: the menu of such a row must reach
     *  the same record, or its entries would quietly do nothing. */
    @Test
    fun theMenuOfATrackOnlyTheSessionCatalogueHoldsStillWorks() {
        val repo = model.repo
        val held = repo.library.songs.first()
        val merged = Catalog().apply {
            addAll(repo.merged)
            put(
                qid = "qobuz-only-1", title = "Only Opened From Qobuz", artist = "Session Artist",
                album = "Session Release", label = "", genre = "Jazz", year = 2020,
                durationS = 200, plays = 0, hires = false, cover = null, inLibrary = false
            )
        }
        Repository::class.java.getDeclaredField("merged").apply { isAccessible = true }
            .set(repo, merged)
        val extra = merged.songs.last()
        check(extra.id >= repo.catalog.songs.size) { "the scene's track is outside the catalogue" }

        compose.runOnUiThread {
            model.route = Route.Main
            model.openMenu(MenuTarget.Track(extra.id), extra.title)
            model.menuSeeRelease(MenuTarget.Track(extra.id))
        }
        assertEquals(Route.Album(extra.albumKey), model.route)
        compose.runOnUiThread { model.menuGoArtist(MenuTarget.Track(extra.id)) }
        assertEquals(Route.Artist(extra.artistKey), model.route)
        // a track the catalogue does hold still resolves as before
        compose.runOnUiThread { model.menuSeeRelease(MenuTarget.Track(held.id)) }
        assertEquals(Route.Album(held.albumKey), model.route)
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

    @Test
    fun anArtistsTrackRowsOpenTheirMenuFromAButtonAndALongPress() {
        val artist = model.repo.library.songs.groupBy { it.artistKey }.values.first { it.size > 1 }
            .first().artistKey
        show { ArtistScreen(model, artist, onBack = {}) }
        assertTrackRowsCarryTheRowMenu(model.artistSongs(artist))
    }

    // ── the library ──────────────────────────────────────────────────────────

    @Test
    fun libraryTrackRowsOpenTheirMenuFromAButtonAndALongPress() {
        show { LibraryScreen(model, onOpenArtist = {}, onOpenAlbum = {}) }
        assertTrackRowsCarryTheRowMenu(model.repo.library.songs)
    }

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
