package com.resonance.music.update

import android.content.Context
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build
import java.io.File
import java.security.MessageDigest

/**
 * Which key a copy of Resonance is signed with, as the SHA-256 of its
 * certificate (the number `apksigner verify --print-certs` and
 * `scripts/apk-signer-check.sh` print).
 *
 * Android installs an update only over a copy signed with the same key. Every
 * APK the release workflow publishes since 1.31.32 (2026-12-15) carries the
 * fixed key [RELEASE]; a copy installed before that carries a key made during
 * its own build, and no update installs over it without one uninstall. On
 * 2026-12-20 the person still had to uninstall for an update, and nothing on
 * the phone said which of the two was the case: the Settings card now shows
 * the key of the copy in hand, and the updater compares the downloaded APK's
 * key with it before handing the file to Android, so a mismatch is named in
 * plain words instead of ending in Android's bare "conflict".
 */
object SigningKey {
    /** The fixed debug key every release APK is signed with
     *  (`ANDROID_DEBUG_KEYSTORE_B64`, certificate dated 2026-08-01). */
    const val RELEASE = "1154C12CA60B86243A95164EF5EEEA7222BCCD2790D0AEEF5EE5706ADBB51D5E"

    /** The key of the copy that is running, or null when Android names none. */
    fun installed(context: Context): String? = runCatching {
        val pm = context.packageManager
        val info = if (Build.VERSION.SDK_INT >= 28) {
            pm.getPackageInfo(context.packageName, PackageManager.GET_SIGNING_CERTIFICATES)
        } else {
            @Suppress("DEPRECATION")
            pm.getPackageInfo(context.packageName, PackageManager.GET_SIGNATURES)
        }
        of(info)
    }.getOrNull()

    /** The key [apk] is signed with, or null when Android cannot read it. */
    fun ofApk(context: Context, apk: File): String? = runCatching {
        val flags = if (Build.VERSION.SDK_INT >= 28) PackageManager.GET_SIGNING_CERTIFICATES
        else @Suppress("DEPRECATION") PackageManager.GET_SIGNATURES
        @Suppress("DEPRECATION")
        context.packageManager.getPackageArchiveInfo(apk.path, flags)?.let { of(it) }
    }.getOrNull()

    private fun of(info: PackageInfo): String? {
        val cert: ByteArray? = if (Build.VERSION.SDK_INT >= 28) {
            val signing = info.signingInfo ?: return null
            // the current signer: an APK rotated to a new key lists its past
            // keys in the history, and the last one is the key it carries now
            val certs = if (signing.hasMultipleSigners()) signing.apkContentsSigners
            else signing.signingCertificateHistory
            certs?.lastOrNull()?.toByteArray()
        } else {
            @Suppress("DEPRECATION")
            info.signatures?.firstOrNull()?.toByteArray()
        }
        return cert?.let { sha256(it) }
    }

    fun sha256(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02X".format(it) }

    /** The first and last eight hex digits, as in "1154C12C…DBB51D5E". */
    fun short(key: String): String {
        val k = normalized(key)
        return if (k.length <= 16) k else "${k.take(8)}…${k.takeLast(8)}"
    }

    /** Upper case, without the colons `keytool` puts between the bytes. */
    fun normalized(key: String): String = key.replace(":", "").trim().uppercase()

    fun same(a: String, b: String): Boolean = normalized(a) == normalized(b)

    /** What stands in the way of installing an APK signed with [apk] over a
     *  copy signed with [installed], in words; null when nothing does, or when
     *  either key is unknown (then Android itself decides, as before). */
    fun mismatch(installed: String?, apk: String?, version: String): String? {
        if (installed == null || apk == null || same(installed, apk)) return null
        val mine = short(installed)
        val theirs = short(apk)
        return if (same(apk, RELEASE)) {
            "this copy is signed with an older key ($mine) than every release since 1.31.32 " +
                "($theirs), so Android will not install $version over it. Uninstall Resonance " +
                "once and install $version by hand; every update after that installs over it"
        } else {
            "$version is signed with key $theirs, not with this copy's key $mine or the release key, " +
                "so Android will not install it over this copy"
        }
    }
}
