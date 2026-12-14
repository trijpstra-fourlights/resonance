package com.resonance.music.ui.screenshots

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.AppModel
import com.resonance.music.ui.AppRoot
import com.resonance.music.ui.ResonanceTheme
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
 * The app shell's passing messages, which no screen scene shows: a notice (the
 * line an action leaves behind, e.g. "Added to queue.") and the busy line,
 * both over the Library tab with the mini player showing, so the shot proves
 * neither covers the mini player or the bottom bar.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class ShellScreenshotTest {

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
        checkNotNull(service) { "the player did not connect under Robolectric" }
        ScreenshotHarness.idleUntil("the player to connect") { model.playback.connected }
        val songs = model.repo.library.songs.take(3)
        compose.runOnUiThread { model.playback.enqueue(songs) }
        ScreenshotHarness.idleUntil("the queue to reach the mini player") { model.playback.currentTitle != null }
        compose.runOnUiThread { model.tab = Tab.LIBRARY }
    }

    @After
    fun tearDown() {
        model.playback.release()
        runCatching { service?.destroy() }
    }

    @Test
    fun notice() {
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.runOnUiThread { model.notice = "Added to queue. (3 tracks)" }
        compose.shoot("14_toast_notice")
    }

    @Test
    fun busy() {
        // the busy line turns a spinner; stop the clock so every run draws the
        // same frame of it
        compose.mainClock.autoAdvance = false
        compose.setContent { ResonanceTheme { AppRoot(model) } }
        compose.runOnUiThread { model.busy = "Syncing your library…" }
        compose.mainClock.advanceTimeBy(500)
        compose.shoot("14_toast_busy")
    }
}
