package com.resonance.music

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.core.content.ContextCompat
import com.resonance.music.ui.AppModel
import com.resonance.music.ui.AppRoot
import com.resonance.music.ui.CoverCache
import com.resonance.music.ui.ResonanceTheme
import com.resonance.music.update.UpdateSchedule
import com.resonance.music.update.Updater

class MainActivity : ComponentActivity() {

    private val model: AppModel by viewModels()

    private val notificationPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        CoverCache.init(applicationContext)
        askForNotifications()
        // the hourly update tick (update/UpdateWorker.kt); keeps its schedule
        UpdateSchedule.ensure(this)
        handleIntent(intent)
        setContent {
            ResonanceTheme {
                AppRoot(model)
            }
        }
    }

    /** Whether an update prompt can be opened at once or goes into a
     *  notification (Android does not let a background app open a screen). */
    override fun onStart() {
        super.onStart()
        Updater.foreground = true
    }

    override fun onStop() {
        Updater.foreground = false
        super.onStop()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIntent(intent)
    }

    /** Where Qobuz lands after the browser round-trip: `resonance://oauth?code=…`.
     *
     *  The **whole address** is handed to the app's own reader, not one query
     *  parameter of it. That is what the original app does with a deep link — its
     *  `QobuzDeepLinkActivity.onCreate` reads `Intent;->getDataString()`
     *  (classes.dex, `QobuzDeepLinkActivity` code-unit `0076`) and hands the whole
     *  URI to its deep-link parser — and it is the fix for the reported sign-in
     *  failure: reading only `code` meant every return that arrived another way (a
     *  `#code=…` fragment, Qobuz's own `code_autorisation`, or a bare code) was
     *  dropped in silence, so the app sat on its sign-in screen and looked as if
     *  nothing had happened. `OAuth.parseRedirect` takes every one of those shapes
     *  and says so on screen when the address carries nothing. */
    private fun handleIntent(intent: Intent?) {
        val data = intent?.data ?: return
        if (data.scheme != "resonance") return
        model.completeFromAddress(data.toString())
    }

    /** Android 13+ needs the permission before the media notification shows. */
    private fun askForNotifications() {
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
}
