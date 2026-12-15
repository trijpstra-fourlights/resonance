package com.resonance.music

import android.content.Context
import com.resonance.music.update.OldUpdateToken
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.File

/**
 * Since 2026-12-15 the repository is public and the updater asks for no
 * token. A phone that saved one under the earlier builds still holds it in
 * its own encrypted preferences file; [OldUpdateToken.erase] removes that
 * file and the plain "a token is kept" flag, and is safe to run every start.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class OldUpdateTokenTest {
    private val app: Context = RuntimeEnvironment.getApplication()

    private fun prefsFile(name: String) = File(app.applicationInfo.dataDir, "shared_prefs/$name.xml")

    @Test
    fun a_token_saved_by_an_earlier_build_is_wiped_with_its_flag() {
        app.getSharedPreferences("resonance_update_secret", Context.MODE_PRIVATE)
            .edit().putString("github_token", "github_pat_old").commit()
        app.getSharedPreferences("resonance_update", Context.MODE_PRIVATE)
            .edit().putBoolean("has_token", true).putBoolean("include_dev", false).commit()
        assertTrue("the stand-in old store is on disk", prefsFile("resonance_update_secret").exists())

        OldUpdateToken.erase(app)

        assertFalse("the old token's file is gone", prefsFile("resonance_update_secret").exists())
        val left = app.getSharedPreferences("resonance_update", Context.MODE_PRIVATE)
        assertFalse("the flag is gone", left.contains("has_token"))
        assertFalse("the updater's other settings stay", left.getBoolean("include_dev", true))
    }

    @Test
    fun with_nothing_saved_erasing_does_nothing_and_does_not_fail() {
        OldUpdateToken.erase(app)
        OldUpdateToken.erase(app)
        assertFalse(prefsFile("resonance_update_secret").exists())
    }
}
