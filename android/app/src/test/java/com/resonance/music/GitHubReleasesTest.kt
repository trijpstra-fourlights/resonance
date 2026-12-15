package com.resonance.music

import com.resonance.music.update.GitHubReleases
import com.resonance.music.update.GitHubReleases.Listing
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.security.MessageDigest

/**
 * The phone's conversation with GitHub, against a stand-in server (never the
 * real GitHub): what it sends, what it makes of each refusal, and that the
 * APK it keeps is exactly the bytes the release states.
 */
class GitHubReleasesTest {

    private lateinit var api: MockWebServer
    private lateinit var storage: MockWebServer
    private lateinit var dir: File
    private val http = OkHttpClient()

    @Before
    fun start() {
        api = MockWebServer().also { it.start() }
        storage = MockWebServer().also { it.start() }
        dir = Files.createTempDirectory("resonance-update-test").toFile()
    }

    @After
    fun stop() {
        api.shutdown()
        storage.shutdown()
        dir.deleteRecursively()
    }

    private fun client() = GitHubReleases(http, api.url("/repos/o/r/releases?per_page=20").toString(), "Resonance-Android/1.31.0")

    private fun sha256(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

    // ── the release list ─────────────────────────────────────────────────────

    @Test
    fun the_list_is_asked_for_with_githubs_own_headers_and_no_credentials() {
        api.enqueue(MockResponse().setBody("[]").setHeader("ETag", "W/\"abc\""))
        val got = client().list(etag = null)
        assertEquals(Listing.Fresh("[]", "W/\"abc\""), got)
        val req = api.takeRequest()
        assertEquals("/repos/o/r/releases?per_page=20", req.path)
        assertNull("the repository is public: no token is sent", req.getHeader("Authorization"))
        assertEquals("application/vnd.github+json", req.getHeader("Accept"))
        assertEquals("2022-11-28", req.getHeader("X-GitHub-Api-Version"))
        assertEquals("Resonance-Android/1.31.0", req.getHeader("User-Agent"))
        assertNull("no etag kept yet, so no conditional request", req.getHeader("If-None-Match"))
    }

    @Test
    fun an_unchanged_list_is_asked_for_conditionally() {
        api.enqueue(MockResponse().setResponseCode(304))
        assertEquals(Listing.NotModified, client().list(etag = "W/\"abc\""))
        assertEquals("W/\"abc\"", api.takeRequest().getHeader("If-None-Match"))
    }

    @Test
    fun each_refusal_says_what_happens_next_and_never_asks_for_a_token() {
        api.enqueue(MockResponse().setResponseCode(404))
        val gone = client().list(etag = null) as Listing.Refused
        assertEquals(404, gone.code)
        assertTrue(gone.reason, gone.reason.contains("404"))
        assertTrue(gone.reason, gone.reason.contains("public", ignoreCase = true))

        api.enqueue(MockResponse().setResponseCode(403).setHeader("X-RateLimit-Remaining", "0"))
        val limited = client().list(etag = null) as Listing.Refused
        assertTrue(limited.reason, limited.reason.contains("rate limit", ignoreCase = true))

        api.enqueue(MockResponse().setResponseCode(429))
        val tooMany = client().list(etag = null) as Listing.Refused
        assertTrue(tooMany.reason, tooMany.reason.contains("rate limit", ignoreCase = true))

        api.enqueue(MockResponse().setResponseCode(403))
        val refused = client().list(etag = null) as Listing.Refused
        assertTrue(refused.reason, refused.reason.contains("403"))

        api.enqueue(MockResponse().setResponseCode(401).setBody("{\"message\":\"Bad credentials\"}"))
        val odd = client().list(etag = null) as Listing.Refused
        assertTrue(odd.reason, odd.reason.contains("401"))

        api.enqueue(MockResponse().setResponseCode(502))
        val down = client().list(etag = null) as Listing.Refused
        assertTrue(down.reason, down.reason.contains("502"))

        for (r in listOf(gone, limited, tooMany, refused, odd, down)) {
            assertFalse("no refusal asks for a token: ${r.reason}", r.reason.contains("token", ignoreCase = true))
        }
    }

    // ── the APK itself ───────────────────────────────────────────────────────

    @Test
    fun the_apk_is_fetched_through_the_api_without_credentials() {
        val apk = ByteArray(200_000) { (it % 251).toByte() }
        storage.enqueue(MockResponse().setBody(Buffer().write(apk)))
        api.enqueue(
            MockResponse().setResponseCode(302)
                .setHeader("Location", storage.url("/signed/resonance.apk?sig=1").toString())
        )
        val into = File(dir, "resonance-1.32.4-android.apk")
        val seen = mutableListOf<Float>()
        val sum = client().download(
            url = api.url("/repos/o/r/releases/assets/11").toString(),
            into = into,
            expectedSize = apk.size.toLong(),
            expectedSha256 = sha256(apk),
            onProgress = { seen += it }
        )
        assertEquals(sha256(apk), sum)
        assertTrue(into.readBytes().contentEquals(apk))
        assertFalse("the partial file is gone", File(dir, into.name + ".part").exists())
        assertTrue("progress reached the end", seen.isNotEmpty() && seen.last() == 1f)

        val first = api.takeRequest()
        assertNull("no token is sent", first.getHeader("Authorization"))
        assertEquals("application/octet-stream", first.getHeader("Accept"))
        val second = storage.takeRequest()
        assertNull("nor to the signed storage address", second.getHeader("Authorization"))
    }

    @Test
    fun an_apk_whose_checksum_differs_is_thrown_away() {
        api.enqueue(MockResponse().setBody("not the apk"))
        val into = File(dir, "x.apk")
        try {
            client().download(api.url("/a").toString(), into, 11, "0".repeat(64))
            fail("a wrong checksum was accepted")
        } catch (e: IOException) {
            assertTrue(e.message, e.message!!.contains("checksum", ignoreCase = true))
        }
        assertFalse(into.exists())
        assertFalse(File(dir, "x.apk.part").exists())
    }

    @Test
    fun an_apk_of_the_wrong_size_is_thrown_away() {
        api.enqueue(MockResponse().setBody("short"))
        val into = File(dir, "y.apk")
        try {
            client().download(api.url("/a").toString(), into, 1_000, null)
            fail("a short download was accepted")
        } catch (e: IOException) {
            assertTrue(e.message, e.message!!.contains("size", ignoreCase = true))
        }
        assertFalse(into.exists())
    }

    @Test
    fun a_refused_download_is_an_error_not_a_file() {
        api.enqueue(MockResponse().setResponseCode(404))
        val into = File(dir, "z.apk")
        try {
            client().download(api.url("/a").toString(), into, 10, null)
            fail("a 404 was written to disk")
        } catch (e: IOException) {
            assertTrue(e.message, e.message!!.contains("404"))
        }
        assertFalse(into.exists())
    }

    @Test
    fun the_checksum_file_is_read_as_text_through_the_api() {
        api.enqueue(MockResponse().setBody("abc  resonance-1.32.4-android.apk\n"))
        val text = client().fetchText(api.url("/repos/o/r/releases/assets/14").toString())
        assertEquals("abc  resonance-1.32.4-android.apk\n", text)
        val req = api.takeRequest()
        assertEquals("application/octet-stream", req.getHeader("Accept"))
        assertNull(req.getHeader("Authorization"))
    }

    @Test
    fun the_release_list_address_names_the_repository() {
        assertEquals(
            "https://api.github.com/repos/trijpstra-fourlights/resonance/releases?per_page=20",
            GitHubReleases.releasesUrl("trijpstra-fourlights/resonance", 20)
        )
    }
}
