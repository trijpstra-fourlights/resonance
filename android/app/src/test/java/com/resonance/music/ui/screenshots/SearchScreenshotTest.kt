package com.resonance.music.ui.screenshots

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performScrollToNode
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.model.Kind
import com.resonance.music.net.RemoteAlbum
import com.resonance.music.net.RemoteArtistPage
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.AppModel
import com.resonance.music.ui.AppRoot
import com.resonance.music.ui.ResonanceTheme
import com.resonance.music.ui.Route
import com.resonance.music.ui.Tab
import com.resonance.music.ui.screenshots.ScreenshotHarness.shoot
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

/**
 * The search page's other states, and the page of an artist only Qobuz knows,
 * drawn the same way as [PhoneScreenshotTest] (the real [AppRoot] on the sample
 * library). The sample library is not signed in, so nothing here asks Qobuz:
 * the states a live reply would bring (a search in flight, a failed search, an
 * `artist/get` page) are set on the model directly, as the reply would set them.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class SearchScreenshotTest {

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

    private fun show(tab: Tab = Tab.SEARCH, route: Route = Route.Main) {
        compose.runOnUiThread {
            model.tab = tab
            model.route = route
        }
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.waitForIdle()
    }

    @Test
    fun recentSearches() {
        compose.runOnUiThread { model.recent = listOf("Ada Larkin", "slow light", "peter gabriel") }
        show()
        compose.shoot("02_search_recent")
    }

    @Test
    fun queryFurtherDown() {
        show()
        compose.runOnUiThread { model.onQueryChange("Ada") }
        compose.waitForIdle()
        compose.onAllNodes(hasScrollAction()).onFirst().performScrollToNode(hasText("ARTISTS"))
        compose.shoot("02_search_query_2_more")
    }

    @Test
    fun tracksOnly() {
        show()
        compose.runOnUiThread {
            model.onQueryChange("Ada")
            model.chooseKind(Kind.TRACK)
        }
        compose.shoot("02_search_tracks_only")
    }

    @Test
    fun noResults() {
        show()
        compose.runOnUiThread {
            model.onQueryChange("zzqx")
            model.chooseKind(Kind.ALBUM)
        }
        compose.shoot("02_search_no_results")
    }

    @Test
    fun askingQobuz() {
        show()
        compose.runOnUiThread {
            model.onQueryChange("zzqx")
            model.remoteSearching = true
        }
        compose.shoot("02_search_asking_qobuz")
    }

    @Test
    fun qobuzFailed() {
        show()
        compose.runOnUiThread {
            model.onQueryChange("Ada")
            model.remoteError = "Unable to resolve host \"www.qobuz.com\": No address associated with hostname"
        }
        compose.shoot("02_search_qobuz_failed")
    }

    // ── An artist only Qobuz knows (ArtistQScreen) ───────────────────────────

    private val qid = "4242"

    @Test
    fun artistOnlyQobuzKnows() {
        val albums = listOf(
            RemoteAlbum("a1", "Northern Lines", "Mira Okafor", qid, "Jazz", "Blue Field", 2023, null, 9, "album"),
            RemoteAlbum("a2", "Small Hours", "Mira Okafor", qid, "Jazz", "Blue Field", 2021, null, 4, "ep"),
            RemoteAlbum("a3", "Harbour", "Mira Okafor", qid, "Jazz", "Blue Field", 2020, null, 1, "single"),
            RemoteAlbum("a4", "Live at the Lantern", "Mira Okafor", qid, "Jazz", "Blue Field", 2019, null, 12, "live")
        )
        // what a finished `artist/get` leaves on the model; loadRemoteArtist
        // then has nothing left to fetch
        compose.runOnUiThread {
            model.remoteArtist = RemoteArtistPage(qid, "Mira Okafor", "Jazz", null, albums)
        }
        show(route = Route.ArtistQ(qid, "Mira Okafor", "Jazz"))
        compose.shoot("14_artist_qobuz")
    }

    @Test
    fun artistOnlyQobuzKnowsFailed() {
        show(route = Route.ArtistQ(qid, "Mira Okafor", "Jazz"))
        // not signed in, so `artist/get` fails at once, as it would offline
        ScreenshotHarness.idleUntil("the artist read to fail") {
            !model.remoteArtistLoading && model.notice != null
        }
        compose.runOnUiThread { model.notice = null }
        compose.shoot("14_artist_qobuz_failed")
    }
}
