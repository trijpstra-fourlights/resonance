package com.resonance.music

import com.resonance.music.update.ApkRelease
import com.resonance.music.update.Releases
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Reading GitHub's release list for the phone's own APK, and choosing which
 * one (if any) is newer than the build installed. The list below has the shape
 * `GET /repos/{owner}/{repo}/releases` answers with, cut to the fields read,
 * and the asset names the release workflow writes
 * (`.github/workflows/release.yml`: `resonance-$VERSION-android.apk` and
 * `SHA256SUMS`).
 */
class ReleasesTest {

    private fun asset(id: Long, name: String, size: Long = 1000, state: String = "uploaded") = """
        {"id": $id, "name": "$name", "state": "$state", "size": $size,
         "url": "https://api.github.com/repos/o/r/releases/assets/$id",
         "browser_download_url": "https://github.com/o/r/releases/download/x/$name"}
    """

    private fun release(
        tag: String,
        prerelease: Boolean,
        draft: Boolean = false,
        vararg assets: String
    ) = """
        {"tag_name": "$tag", "name": "Release $tag", "draft": $draft, "prerelease": $prerelease,
         "published_at": "2026-12-10T22:41:45Z", "assets": [${assets.joinToString(",")}]}
    """

    private val list = "[" + listOf(
        release(
            "dev", prerelease = true, draft = false,
            asset(11, "resonance-1.32.4-android.apk", size = 26_308_059),
            asset(12, "resonance-1.32.4-linux-x86_64"),
            asset(13, "resonance-taste-android-1.32.4.aar"),
            asset(14, "SHA256SUMS", size = 700)
        ),
        release(
            "v1.32.0", prerelease = false, draft = false,
            asset(21, "resonance-1.32.0-android.apk", size = 26_000_000),
            asset(22, "SHA256SUMS")
        ),
        release(
            "v1.31.0", prerelease = false, draft = false,
            asset(31, "resonance-1.31.0-android.apk")
        ),
        // a draft is never offered, however new
        release("v9.0.0", prerelease = false, draft = true, asset(41, "resonance-9.0.0-android.apk")),
        // a release whose APK upload never finished is not offered either
        release("v1.33.0", prerelease = false, draft = false, asset(51, "resonance-1.33.0-android.apk", state = "new")),
        // a release with no APK at all
        release("v1.30.0", prerelease = false, draft = false, asset(61, "resonance-1.30.0-linux-x86_64"))
    ).joinToString(",") + "]"

    @Test
    fun the_version_number_is_the_one_build_all_writes() {
        // major*10000 + minor*100 + patch, the rule src/version.rs and
        // build.gradle.kts share; a part of 100 or more cannot be written.
        assertEquals(13204, Releases.versionCode("1.32.4"))
        assertEquals(13100, Releases.versionCode("1.31.0"))
        assertEquals(20000, Releases.versionCode("2.0.0"))
        assertNull(Releases.versionCode("1.100.0"))
        assertNull(Releases.versionCode("1.2.100"))
        assertNull(Releases.versionCode("1.2"))
        assertNull(Releases.versionCode("v1.2.3"))
        assertNull(Releases.versionCode(""))
    }

    @Test
    fun only_finished_published_apks_are_read() {
        val found = Releases.parse(list)
        assertEquals(listOf("dev", "v1.32.0", "v1.31.0"), found.map { it.tag })
        val dev = found.first()
        assertEquals("1.32.4", dev.version)
        assertEquals(13204, dev.versionCode)
        assertTrue(dev.prerelease)
        assertEquals("resonance-1.32.4-android.apk", dev.apkName)
        assertEquals("https://api.github.com/repos/o/r/releases/assets/11", dev.apkUrl)
        assertEquals(26_308_059L, dev.apkSize)
        assertEquals("https://api.github.com/repos/o/r/releases/assets/14", dev.sumsUrl)
        assertNull("v1.31.0 carries no SHA256SUMS", found[2].sumsUrl)
    }

    @Test
    fun an_unreadable_list_reads_as_nothing_rather_than_crashing() {
        assertEquals(emptyList<ApkRelease>(), Releases.parse("{\"message\": \"Not Found\"}"))
        assertEquals(emptyList<ApkRelease>(), Releases.parse("not json"))
        assertEquals(emptyList<ApkRelease>(), Releases.parse("[]"))
        assertEquals(emptyList<ApkRelease>(), Releases.parse("[{\"tag_name\": \"x\"}]"))
    }

    @Test
    fun with_dev_builds_on_the_newest_of_all_is_chosen() {
        val pick = Releases.pick(Releases.parse(list), installedCode = 13100, includeDev = true)
        assertEquals("1.32.4", pick?.version)
    }

    @Test
    fun with_dev_builds_off_only_a_tagged_release_is_chosen() {
        val pick = Releases.pick(Releases.parse(list), installedCode = 13100, includeDev = false)
        assertEquals("1.32.0", pick?.version)
        assertEquals("v1.32.0", pick?.tag)
    }

    @Test
    fun nothing_is_chosen_when_the_installed_build_is_as_new_or_newer() {
        val found = Releases.parse(list)
        assertNull(Releases.pick(found, installedCode = 13204, includeDev = true))
        assertNull(Releases.pick(found, installedCode = 13300, includeDev = true))
        assertNull(
            "a dev build installed is never replaced by an older tag",
            Releases.pick(found, installedCode = 13204, includeDev = false)
        )
        assertNull(Releases.pick(emptyList(), installedCode = 0, includeDev = true))
    }

    @Test
    fun the_checksum_is_read_from_sha256sums() {
        val sums = """
            3c6610201e538bebd0da8b12c2af0c53bd3e70942ec8df4d850fc488f71e9e5d  resonance-1.31.3-android.apk
            e06b7c56f661bec5f774f6859e7ae0ed4f4ee5e2a46352a27e39b6d9f0d96ad2  resonance-1.31.3-linux-x86_64
            AAAA7c56f661bec5f774f6859e7ae0ed4f4ee5e2a46352a27e39b6d9f0d96ad2 *resonance-1.31.4-android.apk
        """.trimIndent()
        assertEquals(
            "3c6610201e538bebd0da8b12c2af0c53bd3e70942ec8df4d850fc488f71e9e5d",
            Releases.sha256From(sums, "resonance-1.31.3-android.apk")
        )
        assertEquals(
            "binary-mode lines (`*name`) are read, and the hex is lower-cased",
            "aaaa7c56f661bec5f774f6859e7ae0ed4f4ee5e2a46352a27e39b6d9f0d96ad2",
            Releases.sha256From(sums, "resonance-1.31.4-android.apk")
        )
        assertNull(Releases.sha256From(sums, "resonance-1.31.3"))
        assertNull(Releases.sha256From("nonsense  resonance-1.31.3-android.apk", "resonance-1.31.3-android.apk"))
    }
}
