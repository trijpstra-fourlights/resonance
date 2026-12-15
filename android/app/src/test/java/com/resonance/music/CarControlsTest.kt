package com.resonance.music

import android.app.Application
import android.content.ComponentName
import android.os.Bundle
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.session.MediaBrowser
import androidx.media3.session.MediaConstants
import androidx.media3.session.MediaLibraryService
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import com.resonance.music.play.CoverProvider
import com.resonance.music.data.CoverFiles
import com.resonance.music.play.PlaybackService
import com.resonance.music.taste.ALBUM_DIAL_SIZE
import com.resonance.music.ui.AppModel
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.android.controller.ServiceController
import org.robolectric.annotation.Config

/**
 * The car's controls, against the real media service bound in-process: a
 * `MediaBrowser` stands in for the dashboard, as `CarBrowseTest` does on a
 * device. The person's report of 2026-12-15: in Android Auto only play/pause
 * and ±10 s were there, never the next or previous track.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class CarControlsTest {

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
        CoverFiles.fetcher = { null }
        service = ScreenshotHarness.bindPlaybackService(app)
        model = ScreenshotHarness.newModel(app)
        ScreenshotHarness.idleUntil("the player to connect") { model.playback.connected }
    }

    @After
    fun tearDown() {
        browsers.forEach { it.release() }
        if (::model.isInitialized) model.playback.release()
        runCatching { service?.destroy() }
        CoverFiles.fetcher = realCoverFetcher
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
        // the phone's controller shows its own request at once; what the
        // service's player made of it is only known once the press has run
        drainTheService(service!!.get())

        assertEquals(listOf(tracks[1].mediaId), theServicesQueue(service!!.get()))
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

    @Test
    fun theCarOffersTheDialsReleasesAsAGridOfSleevesThatPlayWhenPressed() {
        val car = car()
        val root = await("the root", car.getLibraryRoot(null)).value!!
        val shelves = await("the root's shelves", car.getChildren(root.mediaId, 0, 50, null)).value!!

        val quick = shelves.firstOrNull { it.mediaId == PlaybackService.QUICK_PICK }
            ?: throw AssertionError("the car's root has no Quick pick: ${shelves.map { it.mediaMetadata.title }}")
        assertEquals("right after For You, where a driver reaches first", 1, shelves.indexOf(quick))
        assertEquals("drawn as a grid of sleeves", MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_GRID_ITEM,
            quick.mediaMetadata.extras?.getInt(MediaConstants.EXTRAS_KEY_CONTENT_STYLE_PLAYABLE))

        val wheel = seedTheDial(model).take(ALBUM_DIAL_SIZE)
        val sleeves = await("the Quick pick", car.getChildren(quick.mediaId, 0, 50, null)).value!!
        assertEquals("the same releases as the phone's dial, in its order",
            wheel.map { PlaybackService.PICK_PREFIX + it.albumKey }, sleeves.map { it.mediaId })
        assertTrue("each sleeve plays when pressed", sleeves.all { it.mediaMetadata.isPlayable == true })

        // the dial's middle button: that release, then the ones behind it
        val pressed = wheel.size - 1
        val expected = dialRunFrom(model, pressed)
        car.setMediaItem(sleeves[pressed])
        ScreenshotHarness.idleUntil("the release to be queued") { car.mediaItemCount == expected.size }
        assertEquals(expected, (0 until car.mediaItemCount).map { car.getMediaItemAt(it).mediaId })
        assertEquals(0, car.currentMediaItemIndex)
    }

    private fun phoneQueue(): List<String> {
        val phone = model.playback.controller!!
        return (0 until phone.mediaItemCount).map { phone.getMediaItemAt(it).mediaId }
    }

    @Test
    fun severalSleevesInOneRequestQueueJustEachRelease() {
        val shelf = seedTheDial(model)
        val car = car()
        val sleeves = await("the Quick pick", car.getChildren(PlaybackService.QUICK_PICK, 0, 50, null)).value!!
        val a = model.repo.suggestedAlbumSongs(shelf[0].albumKey).map { PlaybackService.TRACK_PREFIX + it.qid }
        val c = model.repo.suggestedAlbumSongs(shelf[2].albumKey).map { PlaybackService.TRACK_PREFIX + it.qid }

        // a controller other than a dashboard may hand over a list of sleeves:
        // each is its own release then, and the start is the second one's top
        car.setMediaItems(listOf(sleeves[0], sleeves[2]), 1, 0L)
        ScreenshotHarness.idleUntil("the two releases to be queued") { phoneQueue() == a + c }
        assertEquals(a.size, model.playback.controller!!.currentMediaItemIndex)
    }

    @Test
    fun aSleeveThatIsNoLongerThereDoesNotWipeTheQueue() {
        val songs = model.repo.library.songs.take(3)
        model.playback.play(songs, 0)
        val before = songs.map { PlaybackService.TRACK_PREFIX + it.qid }
        ScreenshotHarness.idleUntil("the phone's queue") { theServicesQueue(service!!.get()) == before }

        val car = car()
        val gone = MediaItem.Builder().setMediaId(PlaybackService.PICK_PREFIX + 987_654).build()
        car.setMediaItem(gone)
        drainTheService(service!!.get())
        assertEquals(before, theServicesQueue(service!!.get()))
    }

    @Test
    fun theCarsQuickPickIsRedrawnWhenTheDialChanges() {
        val changed = ArrayList<String>()
        val token = SessionToken(app, ComponentName(app, PlaybackService::class.java))
        val car = await(
            "the car to connect",
            MediaBrowser.Builder(app, token).setListener(object : MediaBrowser.Listener {
                override fun onChildrenChanged(
                    browser: MediaBrowser,
                    parentId: String,
                    itemCount: Int,
                    params: MediaLibraryService.LibraryParams?
                ) {
                    changed += parentId
                }
            }).buildAsync()
        ).also { browsers += it }
        await("the subscription", car.subscribe(PlaybackService.QUICK_PICK, null))
        // a subscription is answered with one change of its own; only a
        // change after it counts
        drainTheService(service!!.get())
        changed.clear()

        seedTheDial(model)
        ScreenshotHarness.idleUntil("the car to be told") { PlaybackService.QUICK_PICK in changed }
    }

    @Test
    fun everyCarItemWithASubtitleAlsoHasADisplayTitle() {
        // Media3 hands a car a line under the title only when the item has a
        // display title (LegacyConversions.convertToMediaDescriptionCompat);
        // without one the car is sent the artist and the album instead.
        seedTheDial(model)
        val car = car()
        val root = await("the root", car.getLibraryRoot(null)).value!!
        val shelves = await("the root's shelves", car.getChildren(root.mediaId, 0, 50, null)).value!!
        val seen = ArrayList<MediaItem>(shelves)
        for (shelf in shelves) seen += await(shelf.mediaId, car.getChildren(shelf.mediaId, 0, 20, null)).value!!
        val withLine = seen.filter { it.mediaMetadata.subtitle != null }
        assertTrue("the tree has lines under its titles", withLine.size > 5)
        for (item in withLine) {
            assertEquals("${item.mediaId} shows its own title", item.mediaMetadata.title, item.mediaMetadata.displayTitle)
        }
    }

    @Test
    fun aCarCanAskForOneSleeveOrTheShelfByItself() {
        val shelf = seedTheDial(model)
        val car = car()
        val sleeve = await("a sleeve", car.getItem(PlaybackService.PICK_PREFIX + shelf[0].albumKey)).value!!
        assertTrue(sleeve.mediaMetadata.isPlayable == true && sleeve.mediaMetadata.isBrowsable == false)
        val quick = await("the shelf", car.getItem(PlaybackService.QUICK_PICK)).value!!
        assertEquals(MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_GRID_ITEM,
            quick.mediaMetadata.extras?.getInt(MediaConstants.EXTRAS_KEY_CONTENT_STYLE_PLAYABLE))
    }

    // ── covers the car can load ─────────────────────────────────────────────

    private val qobuzCover = "https://static.qobuz.com/images/covers/ab/cd/abcdef_600.jpg"

    @Test
    fun theCarsSleevesCarryCoversTheCarCanLoad() {
        seedTheDial(model, cover = qobuzCover)
        val car = car()
        val sleeves = await("the Quick pick", car.getChildren(PlaybackService.QUICK_PICK, 0, 50, null)).value!!
        for (sleeve in sleeves) {
            val art = sleeve.mediaMetadata.artworkUri!!
            assertEquals("content", art.scheme)
            assertEquals(CoverProvider.authority(app), art.authority)
            assertEquals(qobuzCover, art.getQueryParameter("u"))
        }
    }

    @Test
    fun aQueueStartedInTheCarKeepsTheWebCoverForThePhone() {
        // a dashboard hands back the row it was shown, car cover and all
        val song = model.repo.library.songs.first()
        val shown = MediaItem.Builder()
            .setMediaId(PlaybackService.TRACK_PREFIX + song.qid)
            .setMediaMetadata(
                androidx.media3.common.MediaMetadata.Builder()
                    .setTitle(song.title)
                    .setArtworkUri(CoverProvider.uriFor(app, qobuzCover))
                    .build()
            )
            .build()
        car().setMediaItem(shown)
        ScreenshotHarness.idleUntil("the track to be queued") { theServicesQueue(service!!.get()).isNotEmpty() }

        val player = PlaybackService::class.java.getDeclaredField("player")
            .apply { isAccessible = true }.get(service!!.get()) as Player
        // the phone's player bar loads this address itself (`CoverCache`)
        assertEquals(qobuzCover, player.getMediaItemAt(0).mediaMetadata.artworkUri.toString())
    }

    @Test
    fun thePhonesOwnRowsKeepTheWebCover() {
        val song = model.repo.library.songs.first().copy(cover = qobuzCover)
        assertEquals(qobuzCover, model.playback.itemFor(song).mediaMetadata.artworkUri.toString())
    }
}
