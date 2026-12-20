package com.resonance.music.ui.screenshots

import android.app.Application
import android.content.ComponentName
import android.content.Intent
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.AndroidComposeTestRule
import androidx.compose.ui.test.onRoot
import androidx.media3.session.MediaLibraryService
import androidx.test.ext.junit.rules.ActivityScenarioRule
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.captureRoboImage
import com.github.takahirom.roborazzi.captureScreenRoboImage
import com.resonance.music.R
import com.resonance.music.data.Repository
import com.resonance.music.play.PlaybackService
import com.resonance.music.ui.AppModel
import com.resonance.music.update.Updater
import kotlinx.coroutines.sync.Mutex
import org.junit.rules.ExternalResource
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ServiceController

/**
 * What every phone screenshot test needs, in one place: a host activity, a
 * fresh [AppModel] on the built-in sample library, the real [PlaybackService]
 * behind the player, and one way to write a PNG.
 *
 * Shots are written to [shotsDir] (`app/build/outputs/roborazzi/phone` unless
 * Gradle passes `-PresonanceShotsDir=…`); `android/screenshots.sh` is the one
 * command that records or verifies them (AGENTS.md, "Phone screenshots").
 */
object ScreenshotHarness {

    /** Where the PNGs go, relative to the `app/` module (Gradle's test working
     *  directory) unless absolute. */
    val shotsDir: String =
        System.getProperty("resonance.shots.dir")?.takeIf { it.isNotBlank() }
            ?: "build/outputs/roborazzi/phone"

    /** Half the Pixel 5's 1080×2340 pixels: sharp enough to read every line on
     *  a pull request, small enough to keep a baseline set in the repository. */
    private val options = RoborazziOptions(recordOptions = RoborazziOptions.RecordOptions(resizeScale = 0.5))

    /** Write the whole compose root as `<shotsDir>/<name>.png`. */
    fun AndroidComposeTestRule<ActivityScenarioRule<ComponentActivity>, ComponentActivity>.shoot(name: String) {
        waitForIdle()
        onRoot().captureRoboImage("$shotsDir/$name.png", options)
    }

    /**
     * Keeps the self-updater from asking GitHub while a scene is drawn. Opening
     * Settings is one of the updater's doors (`Updater.request`); left alone, a
     * check from a scene goes out to the real api.github.com on its own thread,
     * and whether the updates card shows "Not checked yet", "Asking GitHub…" or
     * a refusal depends on the network and on the moment the shot is taken.
     *
     * The updater runs one check at a time and a door knocked while one runs
     * does nothing ("never twice at once", `Updater.check`). Holding that lock
     * is exactly that state: every door returns at once and the card shows
     * what is stored — nothing, on a fresh install. The app itself is not
     * changed.
     */
    fun holdUpdaterChecks(app: Application) {
        val updater = Updater.get(app)
        val lock = Updater::class.java.getDeclaredField("running")
            .apply { isAccessible = true }
            .get(updater) as Mutex
        val deadline = System.currentTimeMillis() + 20_000
        while (!lock.tryLock()) {
            check(System.currentTimeMillis() < deadline) { "the updater kept its check lock" }
            Thread.sleep(5)
        }
    }

    /**
     * Give the app under test the release signing certificate, the way an APK
     * from GitHub carries it. Robolectric's package has no signer, so without
     * this the updates card leaves out its "Signed with …" line
     * (`update/SigningKey.kt`). The certificate is public: it is the one every
     * release APK prints with `keytool -printcert -jarfile`.
     */
    fun signWithReleaseKey(app: Application) {
        val cert = java.util.Base64.getDecoder().decode(RELEASE_CERT_B64)
        val signing = org.robolectric.util.ReflectionHelpers.callConstructor(android.content.pm.SigningInfo::class.java)
        shadowOf(signing).setSignatures(arrayOf(android.content.pm.Signature(cert)))
        shadowOf(app.packageManager).getInternalMutablePackageInfo(app.packageName).signingInfo = signing
    }

    private const val RELEASE_CERT_B64 = "MIIC5DCCAcwCAQEwDQYJKoZIhvcNAQELBQAwNzEWMBQGA1UEAwwNQW5kcm9pZCBEZWJ1ZzEQMA4GA1UECgwHQW5kcm9pZDELMAkGA1UEBhMCVVMwIBcNMjYwODAxMTE0NTA0WhgPMjA1NjA3MjQxMTQ1MDRaMDcxFjAUBgNVBAMMDUFuZHJvaWQgRGVidWcxEDAOBgNVBAoMB0FuZHJvaWQxCzAJBgNVBAYTAlVTMIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEArntQQTfnhePdnXipEyg9SP2eGsc0kqx9PMpr49us/M5Ag65N8awNlM3GAvq9q2/1Z+CzBaHyIc1NGhnva2n3gi31q9fZnW1E1aiIMxECln7fxiaUt9SqkRZ7XIk4Q5SSljLjce/CUMredcUoxQUFeuARBjCJ6MdFotxB+Nq1YoQ1Js4O1JAME/MVvC63/v/AMIC4vqgnI/pGEWxbTedK5UiJMxpMZo7dFRuzVO7sJrkSSdVTsQ7VAzRqHOJUHe9YZ7NBIRRbGyh9hL9Voq4qQODqk4h9LTC29vpyZeRfkmOFPxMHlI3B2smdEfJKraglUHQvWDBdZikxljzYKSLSkwIDAQABMA0GCSqGSIb3DQEBCwUAA4IBAQBKQ4VKiM4l7CxD8SJfY+1AyYCwi0NjhknzNpJKXfcXMbrDu/xCieCEXS4LAaUc5sMe5bX55DnbdJQ5sRgZltz2rXdF0sc5XQ/xGmtrfIlCYk3g6q4nq+eT3XI80iuIG8gy+8p9LZNwX/BC/lkh2KoWy/6rIiTl1Aba0TMaN9E2Tu5EOFJMI4v64PL/lOx1kcPE0RtAn+DG1bgMGRhLkRnfofZXB4YWqucA3uO6jLnpibEGboisfAYqt5uucM0MtdNyaDHq+aac0TQAUjiRM6wyVLCGeq4fGRtc7I0bTfVJ65AFgnPW4O0/ZYyhevVQw9FBTLk5O5Dgq5dcQvbjAqqu"

    /** Write the whole screen as `<shotsDir>/<name>.png`, every window on it:
     *  for a dialog, which Compose draws in a window of its own above the
     *  activity's root. */
    fun AndroidComposeTestRule<ActivityScenarioRule<ComponentActivity>, ComponentActivity>.shootScreen(
        name: String
    ) {
        waitForIdle()
        captureScreenRoboImage("$shotsDir/$name.png", options)
    }

    /**
     * The app's singletons outlive one Robolectric test (the sandbox's class
     * loader is shared), and each would keep the previous test's application
     * and files. Every test starts from a clean process instead.
     */
    fun resetSingletons() {
        for ((owner, field) in listOf(Repository::class.java to "instance", Updater::class.java to "instance")) {
            owner.getDeclaredField(field).apply { isAccessible = true }.set(null, null)
        }
    }

    /**
     * Connects [com.resonance.music.ui.Playback]'s MediaController to the
     * app's own [PlaybackService], created in-process by Robolectric, so the
     * mini player, the player and the queue are drawn from a real Media3
     * session. Robolectric's default bind answers with no binder at all, which
     * Media3 turns into a failed connection.
     *
     * Returns the service controller (destroy it after the test), or null when
     * the service could not be created here; the screens then draw as with a
     * player that has not connected yet.
     */
    fun bindPlaybackService(app: Application): ServiceController<PlaybackService>? = runCatching {
        val controller = Robolectric.buildService(PlaybackService::class.java).create()
        val binder = controller.get().onBind(Intent(MediaLibraryService.SERVICE_INTERFACE))
        shadowOf(app).setComponentNameAndServiceForBindService(
            ComponentName(app, PlaybackService::class.java),
            binder
        )
        controller
    }.onFailure {
        println("ScreenshotHarness: PlaybackService not bound under Robolectric: $it")
    }.getOrNull()

    /** Run the main looper (where Media3 and the model's coroutines post) until
     *  [done] holds, or fail after [timeoutMs]. */
    fun idleUntil(what: String, timeoutMs: Long = 20_000, done: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMs
        val main = shadowOf(Looper.getMainLooper())
        while (!done()) {
            main.idle()
            if (done()) return
            check(System.currentTimeMillis() < deadline) { "Timed out waiting for $what" }
            Thread.sleep(5)
        }
    }

    /** Run the main looper for [forMs] of wall time, idling it again as work
     *  arrives from other threads (Media3's, the player's) — for a check that
     *  something did *not* happen. [idleUntil] with a condition that already
     *  holds returns at once without idling, so it cannot do this. Robolectric's
     *  clock is not advanced: only work already due runs. */
    fun drainMainLooper(forMs: Long = 100) {
        val deadline = System.currentTimeMillis() + forMs
        val main = shadowOf(Looper.getMainLooper())
        do {
            main.idle()
            Thread.sleep(5)
        } while (System.currentTimeMillis() < deadline)
        main.idle()
    }

    /** A model on the sample library: not signed in, so the repository loads
     *  the invented demo catalogue (`assets/sample_catalog.json`). Returns once
     *  that load has landed on the main thread. */
    fun newModel(app: Application): AppModel {
        val model = AppModel(app)
        idleUntil("the sample library to load") { model.version > 0 }
        check(model.repo.demo) { "expected the sample library, got a signed-in catalogue" }
        return model
    }

    /** Registers the bare [ComponentActivity] the compose rule launches, with
     *  the app's own window theme. The app's manifest does not declare it, and
     *  `ui-test-manifest` would add an exported activity to the shipped debug
     *  APK, so it is registered with Robolectric's package manager instead. */
    class HostActivityRule : ExternalResource() {
        override fun before() {
            val app = RuntimeEnvironment.getApplication()
            shadowOf(app.packageManager)
                .addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
                .theme = R.style.Theme_Resonance
        }
    }
}
