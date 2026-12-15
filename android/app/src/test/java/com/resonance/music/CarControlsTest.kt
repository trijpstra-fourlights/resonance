package com.resonance.music

import android.app.Application
import android.content.ComponentName
import android.os.Bundle
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.session.MediaBrowser
import androidx.media3.session.MediaConstants
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import com.resonance.music.play.PlaybackService
import com.resonance.music.taste.ALBUM_DIAL_SIZE
import com.resonance.music.taste.AlbumSuggestion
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
    private val browsers = ArrayList<MediaBrowser>()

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

        // The sample library's releases are undescribed, so the engine holds
        // them back and the dial starts empty; six of its releases are put on
        // the shelf here, as the engine puts suggestions there on a real account.
        val releases = model.repo.library.songs.groupBy { it.albumKey }.keys.take(6)
        assertTrue("the sample library has releases", releases.size >= 2)
        model.repo.albumSuggestions = releases.map { key ->
            val songs = model.repo.suggestedAlbumSongs(key)
            AlbumSuggestion(
                albumKey = key, title = model.repo.merged.albumTitle(key), artist = songs.first().artist,
                cover = null, genre = "", label = "", year = 0, trackCount = songs.size, inLibrary = true,
                score = 1f, reasons = listOf("because you play it"), exploratory = false
            )
        }
        val wheel = model.repo.albumShelf().take(ALBUM_DIAL_SIZE)
                val sleeves = await("the Quick pick", car.getChildren(quick.mediaId, 0, 50, null)).value!!
        assertEquals("the same releases as the phone's dial, in its order",
            wheel.map { PlaybackService.PICK_PREFIX + it.albumKey }, sleeves.map { it.mediaId })
        assertTrue("each sleeve plays when pressed", sleeves.all { it.mediaMetadata.isPlayable == true })

        // the dial's middle button: that release, then the ones behind it
        val pressed = wheel.size - 1
        val expected = (pressed until model.repo.albumShelf().size)
            .flatMap { model.repo.suggestedAlbumSongs(model.repo.albumShelf()[it].albumKey) }
            .map { PlaybackService.TRACK_PREFIX + it.qid }
        car.setMediaItem(sleeves[pressed])
        ScreenshotHarness.idleUntil("the release to be queued") { car.mediaItemCount == expected.size }
        assertEquals(expected, (0 until car.mediaItemCount).map { car.getMediaItemAt(it).mediaId })
        assertEquals(0, car.currentMediaItemIndex)
    }
}
