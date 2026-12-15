package com.resonance.music

import android.app.Application
import android.content.ComponentName
import android.content.Intent
import android.media.browse.MediaBrowser as PlatformBrowser
import android.media.session.MediaSession as PlatformSession
import android.media.session.PlaybackState
import android.os.Bundle
import android.os.Process
import android.service.media.MediaBrowserService
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.session.CommandButton
import androidx.media3.session.MediaBrowser
import androidx.media3.session.MediaConstants
import androidx.media3.session.MediaSession
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.AppModel
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ServiceController
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.annotation.RealObject
import org.robolectric.util.reflector.ForType
import org.robolectric.util.reflector.Reflector.reflector

/**
 * The car's controls, against the real media service bound in-process: a
 * `MediaBrowser` stands in for the dashboard, as `CarBrowseTest` does on a
 * device. The person's report of 2026-12-15: in Android Auto only play/pause
 * and ±10 s were there, never the next or previous track.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], shadows = [RecordingPlatformSession::class])
class CarControlsTest {

    private lateinit var app: Application
    private lateinit var model: AppModel
    private var service: ServiceController<PlaybackService>? = null
    private val browsers = ArrayList<MediaBrowser>()
    private val platformBrowsers = ArrayList<PlatformBrowser>()

    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
        ScreenshotHarness.resetSingletons()
        service = ScreenshotHarness.bindPlaybackService(app)
        model = ScreenshotHarness.newModel(app)
        ScreenshotHarness.idleUntil("the player to connect") { model.playback.connected }
    }

    @After
    fun tearDown() {
        browsers.forEach { it.release() }
        platformBrowsers.forEach { it.disconnect() }
        if (::model.isInitialized) model.playback.release()
        runCatching { service?.destroy() }
    }

    private fun <T> await(what: String, future: ListenableFuture<T>): T {
        ScreenshotHarness.idleUntil(what) { future.isDone }
        return future.get()
    }

    /** A dashboard: any controller that is not the phone's own player. */
    private fun car(): MediaBrowser {
        val token = SessionToken(app, ComponentName(app, PlaybackService::class.java))
        return await("the car to connect", MediaBrowser.Builder(app, token).buildAsync()).also { browsers += it }
    }

    /** The first release folder in the car's Albums with at least three
     *  tracks, read the way a car reads it: the shelf, then the folder. */
    private fun albumTracksAsTheCarReadsThem(car: MediaBrowser): List<MediaItem> {
        val albums = await("Albums", car.getChildren(PlaybackService.ALBUMS, 0, 100, null)).value!!
        for (album in albums) {
            val tracks = await("an album", car.getChildren(album.mediaId, 0, 100, null)).value!!
            if (tracks.size >= 3) return tracks
        }
        throw AssertionError("the sample library has no release of three tracks")
    }

    @Test
    fun aTrackPressedInTheCarPlaysOnIntoTheRestOfItsList() {
        val car = car()
        val tracks = albumTracksAsTheCarReadsThem(car)

        // what a dashboard sends for a pressed row: that one row
        car.setMediaItem(tracks[1])
        ScreenshotHarness.idleUntil("the list to be queued") { car.mediaItemCount == tracks.size }

        assertEquals("the queue starts on the pressed track", 1, car.currentMediaItemIndex)
        assertEquals(tracks.map { it.mediaId }, (0 until car.mediaItemCount).map { car.getMediaItemAt(it).mediaId })
        assertTrue("there is a next track to skip to", car.isCommandAvailable(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM))
        assertTrue("and a previous one", car.isCommandAvailable(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM))
    }

    @Test
    fun thePhonesOwnPlayerStillPlaysALoneTrackAlone() {
        val tracks = albumTracksAsTheCarReadsThem(car())
        val phone = model.playback.controller!!

        phone.setMediaItem(tracks[1])
        ScreenshotHarness.idleUntil("the phone's track to be queued") { phone.mediaItemCount > 0 }
        repeat(20) { ScreenshotHarness.idleUntil("a moment") { true }; Thread.sleep(5) }

        assertEquals(1, phone.mediaItemCount)
    }

    @Test
    fun theCarKeepsItsTenSecondJumpsBesideTheSkipButtons() {
        val car = car()

        val names = car.customLayout.map { it.displayName.toString() }
        assertEquals(listOf("Back 10 seconds", "Forward 10 seconds"), names)
        assertEquals(10_000L, car.seekBackIncrement)
        assertEquals(10_000L, car.seekForwardIncrement)

        for (action in listOf(PlaybackService.SEEK_BACK_COMMAND, PlaybackService.SEEK_FORWARD_COMMAND)) {
            val result = await(action, car.sendCustomCommand(SessionCommand(action, Bundle.EMPTY), Bundle.EMPTY))
            assertEquals(action, SessionResult.RESULT_SUCCESS, result.resultCode)
        }
    }

    // ── the path Android Auto really takes ──────────────────────────────────
    //
    // Android Auto is not a Media3 controller: it binds the service as a
    // platform `MediaBrowserService` (`android.media.browse.MediaBrowser`),
    // reads folders with `subscribe`, and drives playback through the platform
    // session (`android.media.session.MediaController`, `playFromMediaId`). What
    // it draws comes from that session's `PlaybackState` (its actions and custom
    // actions) and the session extras, which Media3 fills from the media
    // notification controller's connection (`MediaSessionImpl.onConnectOnHandler`
    // → `setAvailableFrameworkControllerCommands`) and from `setSessionExtras`.
    // The tests above use the Media3 binder path; these use the car's own.
    //
    // Under Robolectric a platform `android.media.session.MediaController`
    // cannot drive or read the platform session: `ShadowMediaController`
    // answers its getters from values a test sets, and the session's binder
    // to the system (`ISession`, from Robolectric's `MediaSessionManager`)
    // drops every call, so `transportControls.playFromMediaId` goes nowhere
    // and `getPlaybackState` / `getQueue` / `getExtras` never see what the app
    // set. So both ends are taken where the system itself stands:
    //  - in: the session's own `ISessionCallback` binder (`mCbStub`), called
    //    as the system server calls it for Android Auto's controller
    //    (`onPlayFromMediaId`, `onNext`, `onCustomAction`, with the caller's
    //    package, pid and uid), which runs Media3's real legacy path;
    //  - out: [RecordingPlatformSession] keeps what the app hands the platform
    //    session (`setPlaybackState`, `setQueue`, `setExtras`) — what the
    //    system would pass on to the car.
    // The car's browse reads use a real platform `MediaBrowser`.

    /** The car's browser: a platform `MediaBrowser` bound to the service's
     *  legacy browse binder (Robolectric answers a bind with whatever binder
     *  is registered for the intent; the harness registers the Media3 one for
     *  the component, so the car's own action gets the legacy one). */
    private fun platformCar(): PlatformBrowser {
        val component = ComponentName(app, PlaybackService::class.java)
        val legacy = service!!.get().onBind(Intent(MediaBrowserService.SERVICE_INTERFACE))
        shadowOf(app).setComponentNameAndServiceForBindServiceForIntent(
            Intent(MediaBrowserService.SERVICE_INTERFACE).setComponent(component),
            component,
            legacy,
        )
        var connected = false
        val browser = PlatformBrowser(app, component, object : PlatformBrowser.ConnectionCallback() {
            override fun onConnected() { connected = true }
        }, null)
        platformBrowsers += browser
        browser.connect()
        ScreenshotHarness.idleUntil("the car's platform browser to connect") { connected }
        return browser
    }

    private fun PlatformBrowser.children(parentId: String): List<PlatformBrowser.MediaItem> {
        var rows: List<PlatformBrowser.MediaItem>? = null
        subscribe(parentId, object : PlatformBrowser.SubscriptionCallback() {
            override fun onChildrenLoaded(parentId: String, children: List<PlatformBrowser.MediaItem>) {
                rows = children
            }
        })
        ScreenshotHarness.idleUntil("the car to read $parentId") { rows != null }
        unsubscribe(parentId)
        return rows!!
    }

    /** The platform session Media3 keeps for the service's one
     *  `MediaLibrarySession` — the session Android Auto is handed a token to. */
    private fun platformSession(): PlatformSession {
        val token = service!!.get().sessions.first().platformToken
        return RecordingPlatformSession.sessions.first { it.sessionToken == token }
    }

    /** What the system server does when Android Auto calls a transport
     *  control on its `MediaController`: a call on the session's
     *  `ISessionCallback` binder, naming Android Auto as the caller. */
    private fun PlatformSession.fromTheCar(call: (Any) -> Unit) {
        val stub = PlatformSession::class.java.getDeclaredField("mCbStub").apply { isAccessible = true }.get(this)!!
        call(stub)
    }

    private fun PlatformSession.carPlaysFromMediaId(mediaId: String) = fromTheCar { stub ->
        stub.javaClass.getMethod(
            "onPlayFromMediaId", String::class.java, Int::class.java, Int::class.java, String::class.java, Bundle::class.java
        ).invoke(stub, ANDROID_AUTO, Process.myPid(), Process.myUid(), mediaId, null)
    }

    private fun PlatformSession.carSendsCustomAction(action: String) = fromTheCar { stub ->
        stub.javaClass.getMethod(
            "onCustomAction", String::class.java, Int::class.java, Int::class.java, String::class.java, Bundle::class.java
        ).invoke(stub, ANDROID_AUTO, Process.myPid(), Process.myUid(), action, null)
    }

    private fun PlatformSession.carSkipsToNext() = fromTheCar { stub ->
        stub.javaClass.getMethod("onNext", String::class.java, Int::class.java, Int::class.java)
            .invoke(stub, ANDROID_AUTO, Process.myPid(), Process.myUid())
    }

    private fun albumAsTheCarReadsIt(): List<PlatformBrowser.MediaItem> {
        val browser = platformCar()
        return browser.children(PlaybackService.ALBUMS)
            .map { browser.children(it.mediaId!!) }
            .first { it.size >= 3 }
    }

    @Test
    fun theCarsOwnPathSkipsTracksAndKeepsBothJumpsOnceEach() {
        val album = albumAsTheCarReadsIt()
        val session = platformSession()
        val record = RecordingPlatformSession.of(session)

        // what Android Auto sends when a row is pressed: that row's id alone
        session.carPlaysFromMediaId(album[1].mediaId!!)
        ScreenshotHarness.idleUntil("the car's queue to widen") { record.queue?.size == album.size }
        assertEquals(album.map { it.mediaId }, record.queue!!.map { it.description.mediaId })

        ScreenshotHarness.idleUntil("the platform state to offer next") {
            (record.state?.actions ?: 0L) and PlaybackState.ACTION_SKIP_TO_NEXT != 0L
        }
        val state = record.state!!
        assertTrue("next track", state.actions and PlaybackState.ACTION_SKIP_TO_NEXT != 0L)
        assertTrue("previous track", state.actions and PlaybackState.ACTION_SKIP_TO_PREVIOUS != 0L)
        // the jumps are the session's own two buttons, not the platform's
        // rewind / fast-forward as well (the person's dashboard showed the
        // jumps where the skips belong). Here the player never offers the
        // jumps itself (no track loads under Robolectric, so nothing is
        // seekable), so these two lines alone would hold either way; what
        // keeps them true on a phone is checked at the source in
        // onlyTheSystemsMediaControlsLoseRewindAndFastForward.
        assertFalse("no rewind beside them", state.actions and PlaybackState.ACTION_REWIND != 0L)
        assertFalse("no fast-forward beside them", state.actions and PlaybackState.ACTION_FAST_FORWARD != 0L)

        val custom = state.customActions
        assertEquals(
            listOf(PlaybackService.SEEK_BACK_COMMAND, PlaybackService.SEEK_FORWARD_COMMAND),
            custom.map { it.action },
        )
        assertEquals(listOf("Back 10 seconds", "Forward 10 seconds"), custom.map { it.name.toString() })
        assertEquals(listOf(R.drawable.ic_car_replay_10, R.drawable.ic_car_forward_10), custom.map { it.icon })
        assertEquals(
            "the standard ±10 icons a car may draw instead of the app's own",
            listOf(CommandButton.ICON_SKIP_BACK_10, CommandButton.ICON_SKIP_FORWARD_10),
            custom.map { it.extras?.getInt(MediaConstants.EXTRAS_KEY_COMMAND_BUTTON_ICON_COMPAT) },
        )
    }

    @Test
    fun theCarAlwaysKeepsThePlacesBesidePlayForSkipping() {
        // previous / next keep the two places beside play whatever the queue
        // holds (a lone track, the last track): the ±10 buttons can never
        // move into them, which is what the person saw
        val extras = RecordingPlatformSession.of(platformSession()).extras
        assertTrue("slot kept for previous", extras?.getBoolean(MediaConstants.EXTRAS_KEY_SLOT_RESERVATION_SEEK_TO_PREV) == true)
        assertTrue("slot kept for next", extras?.getBoolean(MediaConstants.EXTRAS_KEY_SLOT_RESERVATION_SEEK_TO_NEXT) == true)
    }

    @Test
    fun theCarsSkipAndJumpButtonsMoveThePlayer() {
        val album = albumAsTheCarReadsIt()
        val session = platformSession()
        val player = service!!.get().sessions.first().player
        session.carPlaysFromMediaId(album[1].mediaId!!)
        ScreenshotHarness.idleUntil("the player to have the list") { player.mediaItemCount == album.size }
        assertEquals(1, player.currentMediaItemIndex)

        session.carSkipsToNext()
        ScreenshotHarness.idleUntil("the skip to the next track") { player.currentMediaItemIndex == 2 }

        // the jumps reach the player through the session's own commands, so
        // they work with rewind / fast-forward gone from the platform state
        val before = player.currentPosition
        session.carSendsCustomAction(PlaybackService.SEEK_FORWARD_COMMAND)
        ScreenshotHarness.idleUntil("the jump forward") { player.currentPosition >= before + 9_000L }
        val after = player.currentPosition
        session.carSendsCustomAction(PlaybackService.SEEK_BACK_COMMAND)
        ScreenshotHarness.idleUntil("the jump back") { player.currentPosition <= after - 9_000L }
    }

    @Test
    fun theCarsOwnControllerKeepsRewindAndFastForward() {
        // A headset's or an older dashboard's rewind / fast-forward key comes
        // in as the platform's onRewind / onFastForward from a controller of
        // its own (Android Auto's here), not from the system's media controls,
        // and Media3 checks it against that controller's commands: they keep
        // the jumps. (The key press itself cannot be driven here: Media3 also
        // asks the player to offer the jump, and under Robolectric no track
        // ever loads, so the playing item is never seekable.)
        val album = albumAsTheCarReadsIt()
        platformSession().carPlaysFromMediaId(album[1].mediaId!!)
        val player = service!!.get().sessions.first().player
        ScreenshotHarness.idleUntil("the player to have the list") { player.mediaItemCount == album.size }

        val car = legacyControllers().first { it.packageName == ANDROID_AUTO }
        val granted = grantedPlayerCommands(car, legacy = true)
        assertTrue("car: jump back key", granted.contains(Player.COMMAND_SEEK_BACK))
        assertTrue("car: jump forward key", granted.contains(Player.COMMAND_SEEK_FORWARD))
    }

    /**
     * The player commands the session granted [controller] when it connected
     * (Media3's `ConnectedControllersManager`, reached by reflection: 1.4.1 has
     * no public getter). A controller's own `isCommandAvailable` cannot show
     * them here: under Robolectric no track ever loads, so the playing item is
     * never seekable and the player itself never offers the jumps.
     */
    private fun grantedPlayerCommands(controller: MediaSession.ControllerInfo, legacy: Boolean = false): Player.Commands {
        val manager = controllersManager(legacy)
        return manager.javaClass.getMethod("getAvailablePlayerCommands", MediaSession.ControllerInfo::class.java)
            .apply { isAccessible = true }
            .invoke(manager, controller) as Player.Commands
    }

    /** The controllers that came in through the platform session (a car,
     *  a headset's keys): Media3's legacy stub keeps them apart. */
    @Suppress("UNCHECKED_CAST")
    private fun legacyControllers(): List<MediaSession.ControllerInfo> {
        val manager = controllersManager(legacy = true)
        return manager.javaClass.getMethod("getConnectedControllers").apply { isAccessible = true }
            .invoke(manager) as List<MediaSession.ControllerInfo>
    }

    /** Media3's `ConnectedControllersManager` of the Media3 binder path, or
     *  ([legacy]) of the platform-session path. */
    private fun controllersManager(legacy: Boolean): Any {
        val session = service!!.get().sessions.first()
        val impl = MediaSession::class.java.getDeclaredMethod("getImpl").apply { isAccessible = true }.invoke(session)!!
        val implClass = Class.forName("androidx.media3.session.MediaSessionImpl")
        val stub = implClass.getDeclaredField(if (legacy) "sessionLegacyStub" else "sessionStub")
            .apply { isAccessible = true }.get(impl)!!
        return stub.javaClass.getMethod("getConnectedControllersManager").apply { isAccessible = true }.invoke(stub)!!
    }

    @Test
    fun onlyTheSystemsMediaControlsLoseRewindAndFastForward() {
        val session = service!!.get().sessions.first()
        ScreenshotHarness.idleUntil("the media notification controller to connect") {
            session.mediaNotificationControllerInfo != null
        }
        // The media notification controller's commands are the ones the
        // platform session exports (`setAvailableFrameworkControllerCommands`):
        // what Android Auto, the notification and the lock screen read. No
        // rewind / fast-forward there, so the car has nothing to put in the
        // skip places; the jumps are the two custom actions instead.
        val system = grantedPlayerCommands(session.mediaNotificationControllerInfo!!)
        assertFalse("system: no rewind", system.contains(Player.COMMAND_SEEK_BACK))
        assertFalse("system: no fast-forward", system.contains(Player.COMMAND_SEEK_FORWARD))
        assertTrue("system: next track", system.contains(Player.COMMAND_SEEK_TO_NEXT))
        assertTrue("system: previous track", system.contains(Player.COMMAND_SEEK_TO_PREVIOUS))

        // The phone's own player keeps every command it had: its screens and
        // a headset's jump keys still reach the player through it.
        val phoneInfo = session.connectedControllers.first {
            it.connectionHints.getBoolean(PlaybackService.PHONE_UI_HINT, false)
        }
        val phone = grantedPlayerCommands(phoneInfo)
        assertTrue("phone: jump back", phone.contains(Player.COMMAND_SEEK_BACK))
        assertTrue("phone: jump forward", phone.contains(Player.COMMAND_SEEK_FORWARD))
        assertEquals("phone: as before", MediaSession.ConnectionResult.DEFAULT_PLAYER_COMMANDS, phone)
    }

    private companion object {
        /** Android Auto's package on the phone, as the system names the caller. */
        const val ANDROID_AUTO = "com.google.android.projection.gearhead"
    }
}

/**
 * Robolectric's `MediaSessionManager` hands the platform session a binder that
 * drops every call, so what the app tells the platform session (and the system
 * would pass on to Android Auto) cannot be read back through a platform
 * `MediaController`. This shadow keeps the last playback state, queue and
 * extras each platform session was given, exactly as handed over.
 */
@Implements(PlatformSession::class)
class RecordingPlatformSession {

    class Record {
        @Volatile var state: PlaybackState? = null
        @Volatile var queue: List<PlatformSession.QueueItem>? = null
        @Volatile var extras: Bundle? = null
    }

    @RealObject
    private lateinit var real: PlatformSession

    /** Every platform session is given a callback when it is made (Media3's
     *  legacy session sets it at once): the moment it becomes known here. */
    @Implementation
    fun setCallback(callback: PlatformSession.Callback?, handler: android.os.Handler?) {
        of(real)
        reflector(Direct::class.java, real).setCallback(callback, handler)
    }

    @Implementation
    fun setPlaybackState(state: PlaybackState?) {
        of(real).state = state
        reflector(Direct::class.java, real).setPlaybackState(state)
    }

    @Implementation
    fun setQueue(queue: List<PlatformSession.QueueItem>?) {
        of(real).queue = queue
        reflector(Direct::class.java, real).setQueue(queue)
    }

    @Implementation
    fun setExtras(extras: Bundle?) {
        of(real).extras = extras
        reflector(Direct::class.java, real).setExtras(extras)
    }

    @ForType(PlatformSession::class)
    interface Direct {
        @org.robolectric.util.reflector.Direct fun setCallback(callback: PlatformSession.Callback?, handler: android.os.Handler?)
        @org.robolectric.util.reflector.Direct fun setPlaybackState(state: PlaybackState?)
        @org.robolectric.util.reflector.Direct fun setQueue(queue: List<PlatformSession.QueueItem>?)
        @org.robolectric.util.reflector.Direct fun setExtras(extras: Bundle?)
    }

    companion object {
        private val records = java.util.Collections.synchronizedMap(java.util.WeakHashMap<PlatformSession, Record>())
        val sessions: List<PlatformSession> get() = synchronized(records) { records.keys.toList() }
        fun of(session: PlatformSession): Record = synchronized(records) { records.getOrPut(session) { Record() } }
    }
}
