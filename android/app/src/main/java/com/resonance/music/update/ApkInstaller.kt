package com.resonance.music.update

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.os.Build
import java.io.File

/**
 * Hands a downloaded APK to Android's own installer: a `PackageInstaller`
 * session, the platform's update mechanism (the one the Play Store itself
 * uses), rather than opening the file in a viewer.
 *
 * * The session names this app's own package ([PackageInstaller.SessionParams.setAppPackageName]),
 *   so Android refuses it outright if the file is any other app; and Android
 *   itself refuses an APK not signed with the same key as the installed copy.
 * * In the background ([requireUserAction] false, Android 12 and later) the
 *   session asks to go through without a prompt. That needs the
 *   `UPDATE_PACKAGES_WITHOUT_USER_ACTION` permission (in the manifest, granted
 *   at install) and "Install unknown apps" allowed for Resonance, and Android
 *   12–13 grant it only once this app is the installer of record of itself —
 *   from the second update it installed on; Android 14 and later also take a
 *   self-update as such. Otherwise, and on every update on Android 11 and
 *   earlier, Android asks.
 * * With one of the app's screens showing, the prompt is asked for, so the app
 *   does not vanish from under the person without a word.
 *
 * Android answers on [InstallResultReceiver]: a prompt to show, success, or a
 * failure with its reason.
 */
object ApkInstaller {
    const val ACTION_RESULT = "com.resonance.music.update.INSTALL_RESULT"
    const val EXTRA_VERSION = "com.resonance.music.update.VERSION"

    /** Writes [apk] into a new session and commits it. [beforeCommit] is told
     *  the session's id first, so an answer about an older session (one this
     *  call abandoned answers "aborted") can be told apart from this one's. */
    fun install(
        context: Context,
        apk: File,
        version: String,
        requireUserAction: Boolean,
        beforeCommit: (sessionId: Int) -> Unit
    ) {
        val installer = context.packageManager.packageInstaller
        // A session this app opened before and never finished (a prompt left
        // unanswered, a process that died mid-copy) is dropped first: only one
        // update is ever in flight.
        for (old in installer.mySessions) {
            runCatching { installer.abandonSession(old.sessionId) }
        }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        params.setSize(apk.length())
        if (Build.VERSION.SDK_INT >= 26) {
            params.setInstallReason(PackageManager.INSTALL_REASON_USER)
        }
        if (Build.VERSION.SDK_INT >= 31) {
            params.setRequireUserAction(
                if (requireUserAction) PackageInstaller.SessionParams.USER_ACTION_REQUIRED
                else PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED
            )
        }
        val id = installer.createSession(params)
        try {
            installer.openSession(id).use { session ->
                apk.inputStream().use { input ->
                    session.openWrite("base.apk", 0, apk.length()).use { out ->
                        input.copyTo(out, 64 * 1024)
                        session.fsync(out)
                    }
                }
                val result = Intent(context, InstallResultReceiver::class.java)
                    .setAction(ACTION_RESULT)
                    .setPackage(context.packageName)
                    .putExtra(EXTRA_VERSION, version)
                // Android fills the status into this intent, so it has to be
                // mutable from Android 12 on; it names its receiver explicitly.
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                    (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
                val pending = PendingIntent.getBroadcast(context, id, result, flags)
                beforeCommit(id)
                session.commit(pending.intentSender)
            }
        } catch (t: Throwable) {
            runCatching { installer.abandonSession(id) }
            throw t
        }
    }
}
