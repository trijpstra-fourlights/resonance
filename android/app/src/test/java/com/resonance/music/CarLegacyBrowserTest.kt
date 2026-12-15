package com.resonance.music

import android.app.Application
import android.content.ComponentName
import android.content.Intent
import android.media.browse.MediaBrowser
import android.os.Bundle
import android.service.media.MediaBrowserService
import androidx.media3.session.MediaConstants
import com.resonance.music.data.CoverFiles
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.AppModel
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ServiceController
import org.robolectric.annotation.Config

/**
 * The car's browse tree and presses, read the way **Android Auto** reads them:
 * through the platform's own `android.media.browse.MediaBrowser`, which talks
 * to the service's legacy `MediaBrowserService` face, and a platform
 * `MediaController` for the presses (`playFromMediaId`).
 *
 * `CarControlsTest` uses a Media3 `MediaBrowser`, which receives the service's
 * `MediaMetadata` whole. A car does not: Media3 turns every item into a
 * `MediaDescription` on the way out (`LegacyConversions
 * .convertToMediaDescriptionCompat`), and what survives that conversion is
 * what the dashboard can draw. Only this path can see what is lost there.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class CarLegacyBrowserTest {

    private lateinit var app: Application
    private lateinit var model: AppModel
    private var service: ServiceController<PlaybackService>? = null
    private val realCoverFetcher = CoverFiles.fetcher
    private val browsers = ArrayList<MediaBrowser>()

    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
        ScreenshotHarness.resetSingletons()
        // no cover is ever fetched from Qobuz here (`CoverBitmapLoader`,
        // `CoverCache`, `CoverProvider` all download through this)
        CoverFiles.resetForTest()
        CoverFiles.fetcher = { _, _ -> null }
        service = ScreenshotHarness.bindPlaybackService(app)
        model = ScreenshotHarness.newModel(app)
        ScreenshotHarness.idleUntil("the player to connect") { model.playback.connected }
        // The harness answers a bind with the Media3 binder; a platform
        // browser binds with the legacy action and needs the legacy binder.
        val component = ComponentName(app, PlaybackService::class.java)
        val legacy = Intent(MediaBrowserService.SERVICE_INTERFACE).setComponent(component)
        val binder = service!!.get().onBind(legacy)
        shadowOf(app).setComponentNameAndServiceForBindServiceForIntent(legacy, component, binder)
    }

    @After
    fun tearDown() {
        browsers.forEach { runCatching { it.disconnect() } }
        if (::model.isInitialized) model.playback.release()
        runCatching { service?.destroy() }
        CoverFiles.fetcher = realCoverFetcher
    }

    /** A dashboard connecting with [hints] as its root hints. */
    private fun car(hints: Bundle? = null): MediaBrowser {
        var connected = false
        var failed = false
        val browser = MediaBrowser(
            app, ComponentName(app, PlaybackService::class.java),
            object : MediaBrowser.ConnectionCallback() {
                override fun onConnected() { connected = true }
                override fun onConnectionFailed() { failed = true }
            },
            hints,
        )
        browser.connect()
        ScreenshotHarness.idleUntil("the car to connect") { connected || failed }
        check(connected) { "the car could not connect to the media service" }
        browsers += browser
        return browser
    }

    /** Android Auto's tab limit, as it sends it in the root hints. */
    private fun tabs(limit: Int) = Bundle().apply { putInt(MediaConstants.EXTRAS_KEY_ROOT_CHILDREN_LIMIT, limit) }

    private fun children(browser: MediaBrowser, parentId: String): List<MediaBrowser.MediaItem> {
        var got: List<MediaBrowser.MediaItem>? = null
        browser.subscribe(parentId, object : MediaBrowser.SubscriptionCallback() {
            override fun onChildrenLoaded(parentId: String, children: MutableList<MediaBrowser.MediaItem>) {
                got = children
            }
        })
        ScreenshotHarness.idleUntil("the children of $parentId") { got != null }
        browser.unsubscribe(parentId)
        return got!!
    }

    private fun MediaBrowser.MediaItem.title() = description.title?.toString()
    private fun MediaBrowser.MediaItem.subtitle() = description.subtitle?.toString()

    private fun phoneQueue(): List<String> {
        val phone = model.playback.controller!!
        return (0 until phone.mediaItemCount).map { phone.getMediaItemAt(it).mediaId }
    }

    private fun settle() = drainTheService(service!!.get())

    // ── what the dashboard can read ─────────────────────────────────────────

    @Test
    fun theCarShowsEveryShelfsSubtitle() {
        val car = car()
        val shelves = children(car, car.root).associateBy { it.mediaId }

        val forYou = shelves.getValue(PlaybackService.FOR_YOU)
        assertEquals("For You", forYou.title())
        assertEquals("picked by your taste profile", forYou.subtitle())
        assertEquals("stations around artists you play", shelves.getValue(PlaybackService.RADIO).subtitle())
        assertEquals("pulled from Qobuz", shelves.getValue(PlaybackService.DISCOVER).subtitle())
        assertEquals("${model.repo.library.size} recordings", shelves.getValue(PlaybackService.LIBRARY).subtitle())
    }

    @Test
    fun forYouRowsShowTheirReasonInTheCar() {
        val car = car()
        val expected = model.repo.suggestionSongs().first()
        val why = expected.second.reasons.firstOrNull()
        assertNotNull("the sample library's first pick carries a reason", why)

        val first = children(car, PlaybackService.FOR_YOU).first()
        assertEquals(expected.first.title, first.title())
        assertEquals("${expected.first.artist} · $why", first.subtitle())
    }

    @Test
    fun theDialsSleevesSayWhatTheyAreAndWhyInTheCar() {
        val shelf = seedTheDial(model, reason = "a favourite of yours")
        val car = car()

        val sleeves = children(car, PlaybackService.QUICK_PICK)
        assertEquals(shelf.first().title, sleeves.first().title())
        val line = sleeves.first().subtitle().orEmpty()
        assertTrue("the sleeve names its artist: $line", line.contains(shelf.first().artist))
        assertTrue("and the dial's why: $line", line.contains("a favourite of yours"))
        assertTrue("a sleeve plays when pressed", sleeves.all { it.isPlayable && !it.isBrowsable })
    }

    @Test
    fun anEmptyDialSaysSoOnItsShelf() {
        model.repo.albumSuggestions = emptyList()
        val car = car()
        val quick = children(car, car.root).first { it.mediaId == PlaybackService.QUICK_PICK }
        assertEquals("nothing on the dial yet — play something", quick.subtitle())
    }

    // ── the root's tabs ─────────────────────────────────────────────────────

    private val everyShelf = listOf(
        "For You", "Quick pick", "Radio", "Made for you", "New for you",
        "Recently played", "Your library", "Genres", "Albums", "Artists",
    )

    @Test
    fun aCarThatShowsFourTabsGetsThreeShelvesAndMoreHoldingTheRest() {
        val car = car(tabs(4))
        val root = children(car, car.root)

        assertEquals(listOf("For You", "Quick pick", "Radio", "More"), root.map { it.title() })
        assertTrue("a root tab is a folder", root.all { it.isBrowsable && !it.isPlayable })
        val more = children(car, root.last().mediaId!!)
        assertEquals("no shelf is left out", everyShelf.drop(3), more.map { it.title() })
        assertTrue(more.all { it.isBrowsable })
        // a shelf reached through More opens as it does from the root
        val radio = children(car, root[2].mediaId!!)
        val stations = children(car, more.first { it.title() == "Made for you" }.mediaId!!)
        assertTrue(radio.isNotEmpty() && stations.isNotEmpty())
    }

    @Test
    fun aCarWithoutATabLimitKeepsEveryShelfOnTheRoot() {
        for (hints in listOf(null, Bundle(), tabs(10), tabs(20))) {
            val car = car(hints)
            assertEquals("hints $hints", everyShelf, children(car, car.root).map { it.title() })
        }
    }

    // ── a press ─────────────────────────────────────────────────────────────

    /**
     * A dashboard's press: `playFromMediaId` from Android Auto's package.
     *
     * Robolectric's platform `MediaController` is a stand-in that sends
     * nothing, and there is no system server to carry a press from another
     * app to the session. So the press is handed to the session's legacy
     * callback (`MediaSessionLegacyStub.onPlayFromMediaId`, the one a real
     * dashboard's press reaches) with the platform session's "current
     * controller" set to the dashboard, as the platform's own callback
     * handler sets it for the length of the call. Everything from there on —
     * the new controller's `onConnect`, `onSetMediaItems` with `INDEX_UNSET`,
     * and the queue — is the real path.
     */
    @Suppress("UNUSED_PARAMETER")
    private fun press(car: MediaBrowser, mediaId: String) {
        val media3 = PlaybackService::class.java.getDeclaredField("session")
            .apply { isAccessible = true }.get(service!!.get())
        val impl = androidx.media3.session.MediaSession::class.java.getDeclaredMethod("getImpl")
            .apply { isAccessible = true }.invoke(media3)
        var cls: Class<*>? = impl.javaClass
        var stub: Any? = null
        while (cls != null && stub == null) {
            stub = runCatching { cls!!.getDeclaredField("sessionLegacyStub").apply { isAccessible = true }.get(impl) }.getOrNull()
            cls = cls.superclass
        }
        val compat = androidx.media3.session.MediaSession::class.java.getDeclaredMethod("getSessionCompat")
            .apply { isAccessible = true }.invoke(media3)
        val platform = compat.javaClass.getMethod("getMediaSession").invoke(compat) as android.media.session.MediaSession
        val handler = android.media.session.MediaSession::class.java.getDeclaredField("mCallback")
            .apply { isAccessible = true }.get(platform)
        val current = handler.javaClass.getDeclaredField("mCurrentControllerInfo").apply { isAccessible = true }
        current.set(handler, android.media.session.MediaSessionManager.RemoteUserInfo(
            "com.google.android.projection.gearhead", 4242, android.os.Process.myUid()
        ))
        try {
            stub!!.javaClass.getMethod("onPlayFromMediaId", String::class.java, Bundle::class.java)
                .apply { isAccessible = true }.invoke(stub, mediaId, null)
        } finally {
            current.set(handler, null)
        }
    }

    @Test
    fun aSleevePressedInTheCarPlaysThatReleaseAndTheOnesBehindIt() {
        seedTheDial(model)
        val car = car()
        val sleeves = children(car, PlaybackService.QUICK_PICK)

        val expected = dialRunFrom(model, 1)
        press(car, sleeves[1].mediaId!!)
        ScreenshotHarness.idleUntil("the release to be queued") { phoneQueue() == expected }
        assertEquals(0, model.playback.controller!!.currentMediaItemIndex)
    }

    @Test
    fun aPressThatFindsNothingLeavesTheQueueAlone() {
        val songs = model.repo.library.songs.take(3)
        model.playback.play(songs, 0)
        val before = songs.map { PlaybackService.TRACK_PREFIX + it.qid }
        ScreenshotHarness.idleUntil("the phone's queue") { theServicesQueue(service!!.get()) == before }

        model.repo.albumSuggestions = emptyList()
        val car = car()
        // the empty dial pressed as a whole, and a release that is not there
        for (id in listOf(PlaybackService.QUICK_PICK, PlaybackService.PICK_PREFIX + 987_654)) {
            press(car, id)
            settle()
            assertEquals("a press on $id", before, theServicesQueue(service!!.get()))
        }
    }

    @Test
    fun theWholeQuickPickPressedPlaysTheWholeShelf() {
        seedTheDial(model)
        val car = car()
        press(car, PlaybackService.QUICK_PICK)
        val expected = dialRunFrom(model, 0)
        ScreenshotHarness.idleUntil("the shelf to be queued") { phoneQueue() == expected }
        assertFalse(expected.isEmpty())
    }
}
