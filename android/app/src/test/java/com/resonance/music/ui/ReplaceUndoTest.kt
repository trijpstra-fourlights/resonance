package com.resonance.music.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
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
 * Replace suggestion can be taken back. One mis-tap used to remove a release
 * for good and lower its artist's and genre's scores with it; the model had an
 * undo (`AppModel.unWaveAway`, `Repository.restoreAlbum`) that nothing called.
 * The notice a replace leaves now carries **Undo**, and says what happened in
 * the button's own word ("replaced", no longer "waved away", a gesture that
 * went on 2026-11-13) and whether anything took the record's place.
 *
 * On the built-in sample library (`ScreenshotHarness.newModel`), not signed in.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class ReplaceUndoTest {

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
    }

    @After
    fun tearDown() {
        model.playback.release()
        runCatching { service?.destroy() }
    }

    /** A release from the sample library's own shelf, or — when the sample
     *  library ranks no whole release — one of its albums put as the wheel
     *  would offer it. */
    private fun aSuggestion(): AlbumSuggestion =
        model.repo.albumShelf().firstOrNull() ?: model.repo.library.songs.first().let { song ->
            AlbumSuggestion(
                albumKey = song.albumKey,
                title = song.album,
                artist = song.artist,
                cover = null,
                genre = song.genre,
                label = "",
                year = 0,
                trackCount = 1,
                inLibrary = true,
                score = 1f,
                reasons = emptyList(),
                exploratory = false
            )
        }

    private fun wavedAway(): Set<Int> = model.repo.store.wavedAwayAlbums()

    @Test
    fun replaceSaysReplacedAndUndoPutsTheRecordBack() {
        val target = aSuggestion()
        val before = model.repo.albumShelf().map { it.albumKey }

        compose.runOnUiThread { model.waveAway(target) }

        assertTrue("the release is remembered as replaced", target.albumKey in wavedAway())
        val after = model.repo.albumShelf().map { it.albumKey }
        // which of the two sentences is ReplaceNoticeTest's business; this pins
        // that the model says it about the shelf it really re-ranked
        assertEquals(replacedNotice(target.title, target.albumKey, before, after), model.notice)
        assertTrue(model.notice!!.startsWith("“${target.title}” replaced — "))
        val undo = checkNotNull(model.noticeAction) { "the replace notice offers an action" }
        assertEquals("Undo", undo.label)
        assertEquals(model.notice, undo.notice)

        compose.runOnUiThread { undo.run() }

        assertFalse("Undo takes the release off the replaced list", target.albumKey in wavedAway())
        assertEquals("“${target.title}” is back on the wheel.", model.notice)
    }

    /** The notice at the bottom of the app shows Undo as a real button, and
     *  pressing it undoes the replace. */
    @Test
    fun theNoticeShowsUndoAsAButton() {
        val target = aSuggestion()
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.runOnUiThread { model.waveAway(target) }
        compose.waitForIdle()

        compose.shoot("for_you_replace_undo")
        compose.onNodeWithText("Undo")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
            .assertHeightIsAtLeast(MinTouchTarget)
            .performClick()

        assertFalse(target.albumKey in wavedAway())
    }

    /** Undo belongs to the notice it came with: any other notice that takes
     *  its place shows no Undo. */
    @Test
    fun anotherNoticeDropsTheUndo() {
        val target = aSuggestion()
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.runOnUiThread { model.waveAway(target) }
        compose.runOnUiThread { model.notice = "Added to queue." }
        compose.waitForIdle()

        compose.onNodeWithText("Undo").assertDoesNotExist()
    }
}
