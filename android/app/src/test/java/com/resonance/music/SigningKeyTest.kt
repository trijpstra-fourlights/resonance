package com.resonance.music

import com.resonance.music.update.SigningKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The words the updater uses when Android would refuse an update because the
 * copy in hand carries another key than the release (`update/SigningKey.kt`).
 * Pure JVM: the keys are passed in.
 */
class SigningKeyTest {

    private val old = "A1B2C3D4E5F60718293A4B5C6D7E8F90A1B2C3D4E5F60718293A4B5C6D7E8F90"

    @Test
    fun `keytool's colon form and lower case are the same key`() {
        val colons = SigningKey.RELEASE.lowercase().chunked(2).joinToString(":")
        assertTrue(SigningKey.same(colons, SigningKey.RELEASE))
    }

    @Test
    fun `short form keeps the first and last eight digits`() {
        assertEquals("1154C12C…DBB51D5E", SigningKey.short(SigningKey.RELEASE))
    }

    @Test
    fun `same key or an unknown key stands in nobody's way`() {
        assertNull(SigningKey.mismatch(SigningKey.RELEASE, SigningKey.RELEASE, "1.31.34"))
        assertNull(SigningKey.mismatch(null, SigningKey.RELEASE, "1.31.34"))
        assertNull(SigningKey.mismatch(old, null, "1.31.34"))
    }

    @Test
    fun `an old copy under a release update is told to uninstall once`() {
        val why = SigningKey.mismatch(old, SigningKey.RELEASE, "1.31.34")!!
        assertTrue(why, why.contains("A1B2C3D4…6D7E8F90"))
        assertTrue(why, why.contains("1154C12C…DBB51D5E"))
        assertTrue(why, why.contains("Uninstall Resonance once"))
    }

    @Test
    fun `an APK with a stranger key is named as such`() {
        val why = SigningKey.mismatch(SigningKey.RELEASE, old, "1.31.34")!!
        assertTrue(why, why.contains("signed with key A1B2C3D4…6D7E8F90"))
    }
}
