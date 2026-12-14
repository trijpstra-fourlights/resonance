package com.resonance.music.update

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build

/**
 * Android's answer to an install session ([ApkInstaller]).
 *
 * * **A prompt to show** ([PackageInstaller.STATUS_PENDING_USER_ACTION]): the
 *   system's own "Do you want to update this app?" screen, or its "allow this
 *   source" screen the first time. When the app is on screen it is opened at
 *   once; otherwise (Android does not let a background app open a screen) it
 *   is put in a notification the person taps when they want it.
 * * **Turned down** ([PackageInstaller.STATUS_FAILURE_ABORTED]): that version
 *   is not offered again on its own; "Install" in Settings still installs it.
 * * **Success**: on a self-update the process is replaced before this arrives,
 *   so it is [PackageReplacedReceiver] in the new copy that says it worked.
 */
class InstallResultReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ApkInstaller.ACTION_RESULT) return
        val updater = Updater.get(context)
        val version = intent.getStringExtra(ApkInstaller.EXTRA_VERSION).orEmpty()
        // An answer about a session the updater has since replaced (abandoning
        // it answers "aborted") is not about the update in flight.
        if (!updater.isCurrentSession(intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1))) return
        when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val confirm: Intent? = if (Build.VERSION.SDK_INT >= 33) {
                    intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra(Intent.EXTRA_INTENT)
                }
                if (confirm == null) {
                    updater.onInstallFailed(version, status, "Android asked for a confirmation but sent no screen for it")
                } else {
                    updater.onNeedsConfirmation(confirm, version)
                }
            }
            PackageInstaller.STATUS_SUCCESS -> updater.onInstalled(version)
            else -> updater.onInstallFailed(
                version, status, intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
            )
        }
    }
}

/**
 * The first thing the new copy hears after an update replaced the old one
 * (`ACTION_MY_PACKAGE_REPLACED`, sent to this app only): the downloaded APK is
 * cleared away and, when the update went through with nobody looking, a
 * notification says which version is now installed.
 */
class PackageReplacedReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        Updater.get(context).onReplaced()
    }
}
