package com.resonance.music.ui.screenshots

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.model.Song
import com.resonance.music.play.PlaybackService
import com.resonance.music.taste.FOR_YOU_SECTIONS
import com.resonance.music.ui.AppModel
import com.resonance.music.ui.AppRoot
import com.resonance.music.ui.MenuTarget
import com.resonance.music.ui.ResonanceTheme
import com.resonance.music.ui.Route
import com.resonance.music.ui.Tab
import com.resonance.music.ui.screenshots.ScreenshotHarness.shoot
import com.resonance.music.ui.screenshots.ScreenshotHarness.shootScreen
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.android.controller.ServiceController
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.util.TimeZone

/**
 * Every phone screen, drawn by the real composables ([AppRoot] inside
 * [ResonanceTheme]) on a Pixel 5-sized screen, from the built-in sample library.
 *
 * Without Roborazzi's record/verify switches (a plain `testDebugUnitTest`) the
 * captures are skipped and each test is a check that its screen composes and
 * lays out without throwing. `android/screenshots.sh record` writes the PNGs;
 * `verify` compares against them (AGENTS.md, "Phone screenshots").
 *
 * The scenes reach each screen the way the app does — the tab or route the
 * bottom bar or a row would set — and only press what a person would press
 * (the library's view chips). Nothing here changes how a screen looks.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class PhoneScreenshotTest {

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
        if (service != null) ScreenshotHarness.idleUntil("the player to connect") { model.playback.connected }
    }

    @After
    fun tearDown() {
        model.playback.release()
        runCatching { service?.destroy() }
    }

    private fun show(tab: Tab = Tab.FOR_YOU, route: Route = Route.Main) {
        compose.runOnUiThread {
            model.tab = tab
            model.route = route
        }
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.waitForIdle()
    }

    /** Scroll the screen's list until the node showing exactly [text] is in
     *  view, as a thumb would. */
    private fun scrollTo(text: String) {
        compose.onAllNodes(hasScrollAction()).onFirst().performScrollToNode(hasText(text))
        compose.waitForIdle()
    }

    private fun slug(name: String) = name.lowercase().replace(Regex("[^a-z0-9]+"), "_").trim('_')

    /** The first release of the sample library with more than one track. */
    private fun sampleAlbum(): List<Song> =
        model.repo.library.songs.groupBy { it.albumKey }.values.first { it.size > 1 }

    /** Puts a few sample tracks into the real player's queue without starting
     *  them (the sample library carries no audio), so the mini player, the
     *  player and the queue have something to show. */
    private fun queueSampleTracks() {
        check(service != null) { "the player did not connect under Robolectric" }
        val songs = (sampleAlbum() + model.repo.library.songs).distinctBy { it.qid }.take(7)
        compose.runOnUiThread { model.playback.enqueue(songs) }
        ScreenshotHarness.idleUntil("the queue to reach the screen") {
            model.playback.queue.isNotEmpty() && model.playback.currentTitle != null
        }
    }

    // ── For you ──────────────────────────────────────────────────────────────

    @Test
    fun forYou() {
        show(Tab.FOR_YOU)
        compose.shoot("01_for_you_top")
        // the For you playlist's own buttons (page arrows, Play playlist,
        // Queue it, New batch, Autoplay)
        scrollTo("Autoplay")
        compose.shoot("01_for_you_1_playlist_buttons")
        // further down the page, section by section (the first two are on the
        // first screen already). The labels are matched as drawn (SectionLabel
        // upper-cases them), which leaves out the sticky header's own
        // mixed-case names.
        val sections = FOR_YOU_SECTIONS.drop(2) + "Your taste"
        for ((n, name) in sections.withIndex()) {
            scrollTo(name.uppercase())
            compose.shoot("01_for_you_${n + 2}_${slug(name)}")
        }
    }

    // ── Search ───────────────────────────────────────────────────────────────

    @Test
    fun searchEmpty() {
        show(Tab.SEARCH)
        compose.shoot("02_search_empty")
    }

    @Test
    fun searchWithQuery() {
        show(Tab.SEARCH)
        // an artist of the sample catalogue: local hits only (not signed in, so
        // nothing is asked of Qobuz)
        compose.runOnUiThread { model.onQueryChange("Ada") }
        compose.shoot("02_search_query")
    }

    // ── Library ──────────────────────────────────────────────────────────────

    @Test
    fun libraryTracks() {
        show(Tab.LIBRARY)
        compose.shoot("03_library_tracks")
    }

    @Test
    fun libraryAlbums() {
        show(Tab.LIBRARY)
        compose.onNodeWithText("Albums").performClick()
        compose.shoot("03_library_albums")
    }

    @Test
    fun libraryArtists() {
        show(Tab.LIBRARY)
        compose.onNodeWithText("Artists").performClick()
        compose.shoot("03_library_artists")
    }

    // ── Playlists, Account, Sign-in, Settings ────────────────────────────────

    @Test
    fun playlists() {
        show(Tab.PLAYLISTS)
        compose.shoot("04_playlists")
    }

    @Test
    fun account() {
        show(Tab.ACCOUNT)
        compose.shoot("05_account")
        // down to the storage card's buttons
        scrollTo("Clear cache")
        compose.shoot("05_account_2_middle")
        // the last card, "This build", whole
        scrollTo("THIS BUILD")
        compose.onAllNodes(hasScrollAction()).onFirst()
            .performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, 10_000f) }
        compose.shoot("05_account_3_end")
    }

    @Test
    fun signIn() {
        show(route = Route.SignIn)
        compose.shoot("06_sign_in")
    }

    /**
     * Settings, down to the updates card. The card prints the time of the next
     * automatic check, worked out from the clock; here that clock is
     * Robolectric's own, which stands still at the start of 1 January 1970 (UTC
     * for the test), so the line always reads "Not checked yet · next automatic
     * check after 08:00". Only the card's file is put on that clock
     * (`instrumentedPackages`); the updater is held from asking GitHub.
     */
    @Test
    @Config(instrumentedPackages = ["com.resonance.music.ui.UpdatesCard"])
    fun settings() {
        val zone = TimeZone.getDefault()
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"))
        try {
            ScreenshotHarness.holdUpdaterChecks(app)
            ScreenshotHarness.signWithReleaseKey(app)
            show(route = Route.Settings)
            compose.shoot("07_settings")
            for ((n, label) in listOf("The knobs", "Hand a setting to somebody else", "App updates").withIndex()) {
                scrollTo(label.uppercase())
                compose.shoot("07_settings_${n + 2}_${slug(label)}")
            }
            compose.onNodeWithText("Not checked yet · next automatic check after 08:00").assertExists()
            compose.onNodeWithText(
                "Signed with the release key 1154C12C…DBB51D5E: updates install over this copy."
            ).assertExists()
        } finally {
            TimeZone.setDefault(zone)
        }
    }

    /**
     * Settings with a template's "Delete" pressed: its "Delete template?"
     * question open over the Templates card, asked before anything is removed
     * (as "Clear play queue" asks, `11_queue_clear_ask`). The template asked
     * about is the sample's second starter, not the one in use.
     */
    @Test
    fun settingsTemplateDeleteQuestion() {
        ScreenshotHarness.holdUpdaterChecks(app)
        show(route = Route.Settings)
        compose.onNodeWithContentDescription("Delete template Adventurous").performClick()
        compose.shootScreen("07_settings_template_delete_ask")
    }

    // ── Detail pages ─────────────────────────────────────────────────────────

    @Test
    fun albumDetail() {
        show(route = Route.Album(sampleAlbum().first().albumKey))
        compose.shoot("08_album")
    }

    /** A release's page with one of its tracks' row menu open, pressed open
     *  from the row's own ⋮ button as a thumb would. */
    @Test
    fun albumDetailRowMenu() {
        show(route = Route.Album(sampleAlbum().first().albumKey))
        compose.onAllNodes(hasContentDescription("More options")).onFirst().performClick()
        compose.waitForIdle()
        compose.shoot("08_album_row_menu")
    }

    @Test
    fun artistDetail() {
        show(route = Route.Artist(sampleAlbum().first().artistKey))
        compose.shoot("09_artist")
    }

    // ── Player and queue ─────────────────────────────────────────────────────

    @Test
    fun queueEmpty() {
        show(route = Route.Queue)
        compose.shoot("11_queue_empty")
    }

    @Test
    fun playerAndQueueWithTracks() {
        queueSampleTracks()
        show(route = Route.Player)
        compose.shoot("10_player")
        compose.runOnUiThread { model.route = Route.Queue }
        compose.shoot("11_queue_items")
    }

    @Test
    fun queueClearQuestion() {
        queueSampleTracks()
        show(route = Route.Queue)
        compose.onNodeWithText("Clear play queue").performClick()
        compose.shootScreen("11_queue_clear_ask")
    }

    @Test
    fun miniPlayerAndBottomNav() {
        queueSampleTracks()
        show(Tab.LIBRARY)
        compose.shoot("12_mini_player_library")
    }

    // ── The long-press row menu ──────────────────────────────────────────────

    @Test
    fun rowMenuOnATrack() {
        show(Tab.LIBRARY)
        val song = model.repo.library.songs.first()
        // what a long press on a track row opens (TrackRow's onLongClick)
        compose.runOnUiThread { model.openMenu(MenuTarget.Track(song.id), song.title) }
        compose.shoot("13_row_menu_track")
    }

    @Test
    fun rowMenuOnARelease() {
        show(Tab.LIBRARY)
        val song = sampleAlbum().first()
        compose.runOnUiThread { model.openMenu(MenuTarget.Album(song.albumKey), song.album) }
        compose.shoot("13_row_menu_release")
    }
}
