package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.model.PlaySource
import com.resonance.music.model.Song
import com.resonance.music.play.PlaybackService
import com.resonance.music.taste.AlbumSuggestion
import com.resonance.music.ui.screenshots.ScreenshotHarness
import com.resonance.music.ui.screenshots.ScreenshotHarness.shoot
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
import org.robolectric.annotation.GraphicsMode

/**
 * A record started from the wheel can be taken back. Playing a release from
 * the album shelf (the wheel's middle, Play album, a shelf card's Play)
 * replaces the whole queue with that release and every release behind it, and
 * nothing undid it: Thomas named "starting an album by accident" as one of the
 * three things about the dial that bother him most (2026-12-15). The notice
 * that play leaves now carries **Undo**, which puts back the queue that was
 * there, the track it was on, how far in, and whether it was playing.
 *
 * On the built-in sample library (not signed in, so nothing is ever signed or
 * fetched: the player fails each track for want of an account, which leaves
 * the queue itself to test) with the real [PlaybackService] bound in-process.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class PlayUndoTest {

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
        ScreenshotHarness.idleUntil("the player to connect") { model.playback.connected }
    }

    @After
    fun tearDown() {
        model.playback.release()
        runCatching { service?.destroy() }
    }

    private fun queued(): List<String> = model.playback.queue.map { it.mediaId }
    private fun ids(songs: List<Song>) = songs.map { PlaybackService.TRACK_PREFIX + it.qid }

    /** Seven tracks queued, the fourth one 42 s in, paused. */
    private fun aQueueHalfwayThrough(): List<Song> {
        val before = model.repo.library.songs.take(7)
        compose.runOnUiThread { model.playback.enqueue(before) }
        ScreenshotHarness.idleUntil("the queue to fill") { model.playback.queue.size == 7 }
        compose.runOnUiThread { model.playback.controller!!.seekTo(3, 42_000L) }
        ScreenshotHarness.idleUntil("the queue to move on") { model.playback.queuePosition() == 3 }
        return before
    }

    @Test
    fun undoPutsBackTheQueueTheTrackAndThePlaceInIt() {
        val before = aQueueHalfwayThrough()
        val record = model.repo.library.songs.drop(7).take(4)

        compose.runOnUiThread { model.playUndoably(record, 0, "4 tracks queued: this release") }
        ScreenshotHarness.idleUntil("the record to replace the queue") { queued() == ids(record) }

        assertEquals("4 tracks queued: this release", model.notice)
        val undo = checkNotNull(model.noticeAction) { "the play's notice offers an action" }
        assertEquals("Undo", undo.label)
        assertEquals(model.notice, undo.notice)

        compose.runOnUiThread { undo.run() }
        ScreenshotHarness.idleUntil("the old queue to come back") { queued() == ids(before) }

        // where the player itself is: the controller's copy of the position
        // can sit at 0 while the sample's tracks (no account) are retried, and
        // waiting on it timed out on a slow run with the code unchanged
        val player = service!!.get().player
        ScreenshotHarness.idleUntil("the old place in it") {
            var at: Pair<Int, Long>? = null
            compose.runOnUiThread { at = player.currentMediaItemIndex to player.currentPosition }
            at == (3 to 42_000L)
        }
        val c = model.playback.controller!!
        assertEquals("back on the fourth track", 3, c.currentMediaItemIndex)
        assertFalse("it was paused, and it is paused again", c.playWhenReady)
        assertEquals(PLAY_UNDONE, model.notice)
    }

    /**
     * The real way in: the wheel's middle and Play album call
     * [AppModel.playAlbum], which plays the release and every one behind it on
     * the album shelf. Its notice carries Undo, and Undo puts back the queue
     * and the taste queue as they were, so a track of the shelf's that was
     * not in the taste queue before is a library play again, and the For you
     * queue that was there is still filed as the taste playlist's.
     *
     * The app plays only for a signed-in account (`canPlay`), so a stand-in
     * token is set for the one synchronous call and taken away again before
     * the player sees a single item: nothing is ever signed or fetched.
     */
    @Test
    fun playAlbumOffersUndoThatPutsTheQueueAndTheTasteQueueBack() {
        val before = aQueueHalfwayThrough()
        compose.runOnUiThread { model.repo.noteTasteQueue(before.map { it.qid }) }
        val shelf = aShelfOfTwo(apartFrom = before)
        val record = model.repo.suggestedAlbumSongs(shelf[0].albumKey) +
            model.repo.suggestedAlbumSongs(shelf[1].albumKey)
        val fresh = record.first().qid
        assertEquals(PlaySource.LIBRARY, model.repo.sourceOf(fresh))

        // the repository ranks again on its own whenever the queue changes
        // (AppModel.publishQueue, off the main thread); a shelf set while that
        // was still running was ranked away before the play read it
        theRankToLand()
        compose.runOnUiThread {
            model.repo.albumSuggestions = shelf
            model.repo.store.saveSession("stand-in", "", "", "", "", "", "", "")
            try {
                model.playAlbum(shelf.first())
            } finally {
                model.repo.store.clearSession()
            }
        }
        ScreenshotHarness.idleUntil("the shelf to replace the queue") { queued() == ids(record) }
        assertTrue(model.notice!!.contains("behind it on the album shelf"))
        assertEquals(PlaySource.SUGGESTION, model.repo.sourceOf(fresh))
        val undo = checkNotNull(model.noticeAction) { "Play album's notice offers an action" }
        assertEquals("Undo", undo.label)

        compose.runOnUiThread { undo.run() }
        ScreenshotHarness.idleUntil("the old queue to come back") { queued() == ids(before) }

        assertEquals("back on the fourth track", 3, model.playback.controller!!.currentMediaItemIndex)
        assertEquals(PLAY_UNDONE, model.notice)
        assertEquals("the shelf's tracks are no longer the taste queue's", PlaySource.LIBRARY, model.repo.sourceOf(fresh))
        assertEquals(
            "the queue that is back is filed as it was",
            PlaySource.SUGGESTION, model.repo.sourceOf(before.first().qid)
        )
    }

    /** Waits until the model has not redrawn for a while: the re-rank a
     *  queue change starts has landed and no other is running. */
    private fun theRankToLand() {
        var last = -1
        var still = 0
        ScreenshotHarness.idleUntil("the repository to stop ranking") {
            val v = model.version
            if (v == last) still++ else {
                last = v
                still = 0
            }
            still >= 100
        }
    }

    /** Two of the sample library's albums, none of whose tracks is in
     *  [apartFrom], as the wheel would offer them on the album shelf. The
     *  sample library ranks no whole release of its own (its records carry no
     *  release type), so the shelf is set here; everything after that — the
     *  tracks of each release, the play, the notice, Undo — is the app's. */
    private fun aShelfOfTwo(apartFrom: List<Song>): List<AlbumSuggestion> {
        val taken = apartFrom.map { it.albumKey }.toSet()
        val shelf = model.repo.library.songs.filter { it.albumKey !in taken }
            .distinctBy { it.albumKey }.take(2)
            .map { song ->
                AlbumSuggestion(
                    albumKey = song.albumKey, title = song.album, artist = song.artist, cover = null,
                    genre = song.genre, label = "", year = 0, trackCount = 1, inLibrary = true,
                    score = 1f, reasons = emptyList(), exploratory = false
                )
            }
        check(shelf.size == 2) { "the sample library holds two more albums" }
        return shelf
    }

    /** Nothing was queued before: Undo leaves nothing queued and stops. */
    @Test
    fun undoAfterAnEmptyQueueEmptiesItAgain() {
        val record = model.repo.library.songs.take(3)

        compose.runOnUiThread { model.playUndoably(record, 0, "3 tracks queued") }
        ScreenshotHarness.idleUntil("the record to be queued") { queued() == ids(record) }
        compose.runOnUiThread { model.noticeAction!!.run() }
        ScreenshotHarness.idleUntil("the queue to empty") { model.playback.queue.isEmpty() }

        assertFalse(model.playback.controller!!.playWhenReady)
    }

    /** The notice at the bottom of the app shows Undo as a real button. */
    @Test
    fun theNoticeShowsUndoAsAButton() {
        val before = aQueueHalfwayThrough()
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.runOnUiThread { model.playUndoably(model.repo.library.songs.drop(7).take(2), 0, "2 tracks queued") }
        compose.waitForIdle()

        compose.shoot("for_you_play_undo")
        compose.onNodeWithText("Undo")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
            .performClick()
        ScreenshotHarness.idleUntil("the old queue to come back") { queued() == ids(before) }
    }
}
