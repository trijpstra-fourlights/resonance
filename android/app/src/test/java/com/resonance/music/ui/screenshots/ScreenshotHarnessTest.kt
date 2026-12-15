package com.resonance.music.ui.screenshots

import android.os.Handler
import android.os.Looper
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.atomic.AtomicBoolean

/** The harness's own waiting helpers, which the player and car tests lean on
 *  to prove that something did not happen. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class ScreenshotHarnessTest {

    @Test
    fun drainingTheMainLooperRunsWorkThatArrivesFromAnotherThreadMeanwhile() {
        // what Media3 and ExoPlayer do: answer on the main looper a little
        // later, from a thread of their own
        val ran = AtomicBoolean(false)
        val main = Handler(Looper.getMainLooper())
        Thread {
            Thread.sleep(20)
            main.post { ran.set(true) }
        }.start()

        ScreenshotHarness.drainMainLooper(forMs = 100)

        assertTrue("work posted 20 ms in runs within a 100 ms drain", ran.get())
    }
}
