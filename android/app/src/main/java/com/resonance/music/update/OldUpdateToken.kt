package com.resonance.music.update

import android.content.Context
import android.os.Build
import java.io.File
import java.security.KeyStore

/**
 * Wipes the GitHub token earlier builds kept for the updater.
 *
 * From 2026-12-14 the repository was private and the person typed a
 * fine-grained token into Settings, kept in its own `EncryptedSharedPreferences`
 * file whose key lived in the Android Keystore. On 2026-12-15 the repository
 * was made public and the person asked for the token to go altogether
 * ("token is niet optioneel, hij is public. dus dat moet gewoon weg dan."): no
 * build sends one any more, so a token left on the phone is a secret kept for
 * nothing. [erase] removes the file, the Keystore key that encrypted it (the
 * androidx security library's default alias, which nothing else in this app
 * used) and the plain "a token is kept" flag in the updater's preferences.
 *
 * Plain Android only, with no encryption library: the file is deleted, never
 * read. Each step is best-effort and idempotent, so it runs on every start of
 * the updater, off the main thread.
 */
object OldUpdateToken {
    private const val FILE = "resonance_update_secret"
    private const val UPDATER_PREFS = "resonance_update"
    private const val HAS_TOKEN = "has_token"
    private const val KEY_ALIAS = "_androidx_security_master_key_"

    fun erase(context: Context) {
        val app = context.applicationContext
        val file = File(app.applicationInfo.dataDir, "shared_prefs/$FILE.xml")
        if (file.exists()) {
            runCatching {
                if (Build.VERSION.SDK_INT >= 24) app.deleteSharedPreferences(FILE) else file.delete()
            }
            if (file.exists()) runCatching { file.delete() }
            runCatching {
                val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
                if (store.containsAlias(KEY_ALIAS)) store.deleteEntry(KEY_ALIAS)
            }
        }
        val prefs = app.getSharedPreferences(UPDATER_PREFS, Context.MODE_PRIVATE)
        if (prefs.contains(HAS_TOKEN)) prefs.edit().remove(HAS_TOKEN).apply()
    }
}
