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
import com.resonance.music.model.Song
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.screenshots.ScreenshotHarness
import com.resonance.music.ui.screenshots.ScreenshotHarness.shoot
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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

        val c = model.playback.controller!!
        assertEquals("back on the fourth track", 3, c.currentMediaItemIndex)
        ScreenshotHarness.idleUntil("the old place in it") { c.currentPosition == 42_000L }
        assertFalse("it was paused, and it is paused again", c.playWhenReady)
        assertEquals(PLAY_UNDONE, model.notice)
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
