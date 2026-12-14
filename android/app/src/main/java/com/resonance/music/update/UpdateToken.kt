package com.resonance.music.update

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import java.io.File

/**
 * The GitHub token the updater reads the private repository's releases with.
 *
 * The person's choice of 2026-12-14: the token is typed into Settings once and
 * kept on the phone, rather than built into the APK (anyone holding a copy of
 * the APK could read a built-in token out of it). It is kept in
 * `EncryptedSharedPreferences`, whose key lives in the Android Keystore, apart
 * from the app's other state, and is never shown again once saved — the
 * Settings screen only says whether one is kept.
 *
 * What the token needs: a fine-grained personal access token with
 * **Contents: read** on `trijpstra-fourlights/resonance` (or a classic token
 * with `repo`). Nothing else.
 */
class UpdateToken(context: Context) {
    private val app = context.applicationContext

    @Volatile
    private var opened: SharedPreferences? = null

    /** The saved token, or null when none is kept (or the store is unreadable). */
    fun get(): String? = runCatching { prefs()?.getString(KEY, null) }.getOrNull()?.takeIf { it.isNotBlank() }

    /** Keeps [value] (trimmed). False when it is not [acceptable] or the
     *  encrypted store could not be written. Touches the Keystore: call it off
     *  the main thread. */
    fun set(value: String): Boolean {
        val t = value.trim()
        if (!acceptable(t)) return false
        val p = prefs() ?: return false
        return runCatching { p.edit().putString(KEY, t).commit() }.getOrDefault(false)
    }

    fun clear() {
        runCatching { prefs()?.edit()?.remove(KEY)?.commit() }
    }

    private fun prefs(): SharedPreferences? =
        opened ?: synchronized(this) { opened ?: open()?.also { opened = it } }

    /** A keystore that lost its key (a restore onto another phone, a reset
     *  lock screen on some devices) leaves a file that can never be read again:
     *  it is removed and a fresh one made, and the person saves the token anew. */
    private fun open(): SharedPreferences? =
        runCatching { create() }.recoverCatching {
            if (Build.VERSION.SDK_INT >= 24) {
                app.deleteSharedPreferences(FILE)
            } else {
                File(app.applicationInfo.dataDir, "shared_prefs/$FILE.xml").delete()
            }
            create()
        }.getOrNull()

    private fun create(): SharedPreferences =
        EncryptedSharedPreferences.create(
            app,
            FILE,
            MasterKey.Builder(app).setKeyScheme(MasterKey.KeyScheme.AES256_GCM).build(),
            EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
            EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM
        )

    companion object {
        /** Whether [value] can be a token at all: not empty, no white space
         *  inside it. Checked before anything is written. */
        fun acceptable(value: String): Boolean {
            val t = value.trim()
            return t.isNotEmpty() && t.none { it.isWhitespace() }
        }

        private const val FILE = "resonance_update_secret"
        private const val KEY = "github_token"
    }
}
