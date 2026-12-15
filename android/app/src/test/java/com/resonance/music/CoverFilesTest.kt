package com.resonance.music

import com.resonance.music.data.CoverFiles
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test

/**
 * The cover download itself (`data/CoverFiles.kt`), against a local stand-in
 * server: no test reaches Qobuz.
 *
 * The verifier's finding of 2026-12-15: the car's cover provider checks that
 * an address is a Qobuz cover before it downloads it, but OkHttp follows a
 * redirect by default, so the download could still end up at an address
 * that check never saw. A car's cover download now follows none; the phone's
 * own screens keep following one, as they always have.
 */
class CoverFilesTest {

    private lateinit var server: MockWebServer

    /** The first bytes of a JPEG file, then some body. */
    private val jpeg = byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte(), 1, 2, 3, 4, 5)

    @Before
    fun setUp() {
        server = MockWebServer()
        server.start()
    }

    @After
    fun tearDown() {
        server.shutdown()
    }

    private fun redirectThenImage() {
        server.enqueue(MockResponse().setResponseCode(302).setHeader("Location", server.url("/elsewhere/x.jpg")))
        server.enqueue(MockResponse().setBody(Buffer().write(jpeg)))
    }

    @Test
    fun aCarsCoverDownloadDoesNotFollowARedirect() {
        redirectThenImage()
        assertNull(CoverFiles.fetch(server.url("/images/covers/x.jpg").toString(), followRedirects = false))
        assertEquals("only the address asked for was requested", 1, server.requestCount)
    }

    @Test
    fun thePhonesOwnCoverDownloadStillFollowsOne() {
        redirectThenImage()
        assertArrayEquals(jpeg, CoverFiles.fetch(server.url("/images/covers/x.jpg").toString()))
        assertEquals(2, server.requestCount)
    }
}
