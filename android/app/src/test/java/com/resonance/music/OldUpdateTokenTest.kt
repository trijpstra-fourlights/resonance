package com.resonance.music

import android.content.Context
import com.resonance.music.update.OldUpdateToken
import org.junit.Assert.assertEquals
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

        assertTrue("old state was found", OldUpdateToken.erase(app))

        assertFalse("the old token's file is gone", prefsFile("resonance_update_secret").exists())
        val left = app.getSharedPreferences("resonance_update", Context.MODE_PRIVATE)
        assertFalse("the flag is gone", left.contains("has_token"))
        assertFalse("the updater's other settings stay", left.getBoolean("include_dev", true))
    }

    @Test
    fun with_nothing_saved_erasing_does_nothing_and_does_not_fail() {
        assertFalse(OldUpdateToken.erase(app))
        assertFalse(OldUpdateToken.erase(app))
        assertFalse(prefsFile("resonance_update_secret").exists())
    }

    @Test
    fun a_failed_line_an_earlier_build_left_is_cleared_once_so_it_cannot_ask_for_a_token() {
        // an earlier build wrote has_token on every start, token or not, and
        // its refusal sentences asked for a token
        app.getSharedPreferences("resonance_update", Context.MODE_PRIVATE).edit()
            .putBoolean("has_token", false)
            .putString("status_phase", "FAILED")
            .putString("status_line", "The repository is private: save a GitHub token with Contents: read")
            .putLong("last_check_at", 1_000L)
            .commit()

        assertTrue(OldUpdateToken.erase(app))

        val left = app.getSharedPreferences("resonance_update", Context.MODE_PRIVATE)
        assertFalse("the old sentence is gone", left.contains("status_line"))
        assertFalse(left.contains("status_phase"))
        assertFalse("the next Settings visit checks at once", left.contains("last_check_at"))
        assertFalse("only once", OldUpdateToken.erase(app))
    }

    @Test
    fun a_line_that_did_not_fail_is_left_alone() {
        app.getSharedPreferences("resonance_update", Context.MODE_PRIVATE).edit()
            .putBoolean("has_token", true)
            .putString("status_phase", "UP_TO_DATE")
            .putString("status_line", "This is the newest build.")
            .putLong("last_check_at", 1_000L)
            .commit()

        assertTrue(OldUpdateToken.erase(app))

        val left = app.getSharedPreferences("resonance_update", Context.MODE_PRIVATE)
        assertEquals("This is the newest build.", left.getString("status_line", null))
        assertEquals("UP_TO_DATE", left.getString("status_phase", null))
        assertEquals(1_000L, left.getLong("last_check_at", 0L))
    }
}
