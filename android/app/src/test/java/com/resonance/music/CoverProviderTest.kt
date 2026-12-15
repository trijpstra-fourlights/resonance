package com.resonance.music

import android.app.Application
import android.net.Uri
import android.os.ParcelFileDescriptor
import com.resonance.music.data.CoverFiles
import com.resonance.music.play.CoverProvider
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.FileNotFoundException

/**
 * The covers a car can load (`play/CoverProvider.kt`).
 *
 * Android Auto draws a browse item's artwork only from a `content://` (or
 * `android.resource://`) address, and Media3 1.4.1 hands it the item's
 * artwork address unchanged, so a Qobuz `https` cover was never drawn. The
 * provider answers a `content://` address for one Qobuz cover from the same
 * disk cache the phone's own screens use (`data/CoverFiles.kt`).
 *
 * Nothing here reaches Qobuz: a cover is put in the cache beforehand, or the
 * download is a stand-in ([CoverFiles.fetcher]).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class CoverProviderTest {

    private lateinit var app: Application
    private lateinit var provider: CoverProvider
    private val realFetcher = CoverFiles.fetcher
    private var downloads = 0

    private val cover = "https://static.qobuz.com/images/covers/ab/cd/abcdef_600.jpg"

    /** The first bytes of a JPEG file, then some body: enough to be one. */
    private val jpeg = byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte(), 1, 2, 3, 4, 5)

    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
        // the cache's folder is this test's own, not one a test before it had
        CoverFiles.resetForTest()
        provider = Robolectric.setupContentProvider(CoverProvider::class.java, CoverProvider.authority(app))
        CoverFiles.fetcher = { downloads++; null }
    }

    @After
    fun tearDown() {
        CoverFiles.fetcher = realFetcher
    }

    private fun read(pfd: ParcelFileDescriptor): ByteArray =
        ParcelFileDescriptor.AutoCloseInputStream(pfd).use { it.readBytes() }

    private fun content(path: String, u: String?): Uri =
        Uri.Builder().scheme("content").authority(CoverProvider.authority(app)).path(path)
            .apply { if (u != null) appendQueryParameter("u", u) }
            .build()

    @Test
    fun aCoverAlreadyOnDiskIsServedWithoutTheNetwork() {
        CoverFiles.fileFor(cover)!!.writeBytes(jpeg)
        val uri = CoverProvider.uriFor(app, cover)!!

        assertArrayEquals(jpeg, read(provider.openFile(uri, "r")!!))
        assertEquals("image/jpeg", provider.getType(uri))
        assertEquals("nothing was downloaded", 0, downloads)
    }

    @Test
    fun aCoverIsDownloadedOnceAndKept() {
        CoverFiles.fetcher = { downloads++; jpeg }
        val uri = CoverProvider.uriFor(app, cover)!!

        assertArrayEquals(jpeg, read(provider.openFile(uri, "r")!!))
        assertArrayEquals(jpeg, read(provider.openFile(uri, "r")!!))
        assertEquals(1, downloads)
        assertArrayEquals("the phone's screens read the same file", jpeg, CoverFiles.fileFor(cover)!!.readBytes())
    }

    @Test
    fun whatIsNotAnImageIsNeitherServedNorKept() {
        CoverFiles.fetcher = { downloads++; "<html>not a cover</html>".toByteArray() }
        val uri = CoverProvider.uriFor(app, cover)!!

        try {
            provider.openFile(uri, "r")
            fail("a page that is not an image was served")
        } catch (expected: FileNotFoundException) {
        }
        assertFalse(CoverFiles.fileFor(cover)!!.exists())
    }

    @Test
    fun onlyAQobuzCoverIsEverServed() {
        CoverFiles.fileFor(cover)!!.writeBytes(jpeg)
        val refused = listOf(
            content("/cover", "https://example.com/images/covers/x.jpg"),
            content("/cover", "http://static.qobuz.com/images/covers/ab/cd/abcdef_600.jpg"),
            content("/cover", "https://static.qobuz.com.example.com/images/covers/x.jpg"),
            content("/cover", "https://someone@static.qobuz.com/images/covers/x.jpg"),
            content("/cover", "https://static.qobuz.com:8443/images/covers/x.jpg"),
            content("/cover", "https://static.qobuz.com/images/../api/user.json"),
            content("/cover", "https://static.qobuz.com/api.json/x"),
            content("/cover", "https://static.qobuz.com/images/covers/x.html"),
            content("/cover", "file:///data/data/com.resonance.music/shared_prefs/x.jpg"),
            content("/cover", ""),
            content("/cover", null),
            content("/other", cover),
            content("/cover/../cover", cover),
        )
        for (uri in refused) {
            try {
                provider.openFile(uri, "r")
                fail("served $uri")
            } catch (expected: FileNotFoundException) {
            } catch (expected: SecurityException) {
            }
            assertNull("no type for $uri", provider.getType(uri))
        }
        assertEquals("nothing was downloaded for an address it refuses", 0, downloads)
    }

    @Test
    fun itIsReadOnly() {
        CoverFiles.fileFor(cover)!!.writeBytes(jpeg)
        val uri = CoverProvider.uriFor(app, cover)!!
        for (mode in listOf("w", "rw", "wt", "rwt", "wa")) {
            try {
                provider.openFile(uri, mode)
                fail("opened for $mode")
            } catch (expected: SecurityException) {
            } catch (expected: FileNotFoundException) {
            }
        }
        for (write in listOf<() -> Unit>(
            { provider.insert(uri, null) },
            { provider.update(uri, null, null, null) },
            { provider.delete(uri, null, null) },
        )) {
            try {
                write()
                fail("a write went through")
            } catch (expected: UnsupportedOperationException) {
            }
        }
        assertArrayEquals(jpeg, CoverFiles.fileFor(cover)!!.readBytes())
    }

    @Test
    fun theCarsAddressNamesTheCoverAndLeadsBackToIt() {
        val uri = CoverProvider.uriFor(app, cover)!!
        assertEquals("content", uri.scheme)
        assertEquals("com.resonance.music.covers", uri.authority)
        assertEquals(cover, uri.getQueryParameter("u"))
        assertEquals(cover, CoverProvider.webUrlOf(uri.toString()))
        // the phone's own addresses pass through as they are
        assertEquals(cover, CoverProvider.webUrlOf(cover))
        // an old plain-http Qobuz address is asked for over https
        val plain = cover.replace("https://", "http://")
        assertEquals(cover, CoverProvider.uriFor(app, plain)!!.getQueryParameter("u"))
        // anything else has no car address
        assertNull(CoverProvider.uriFor(app, "https://example.com/images/covers/x.jpg"))
        assertNull(CoverProvider.uriFor(app, "not a url"))
    }

    @Test
    fun theProviderNeedsNoScreenToHaveRunFirst() {
        // A car may start only the media service: the provider sets the
        // cache up from its own context, as the activity would.
        CoverFiles.resetForTest()
        val fresh = Robolectric.setupContentProvider(CoverProvider::class.java, CoverProvider.authority(app))
        CoverFiles.fetcher = { downloads++; jpeg }
        assertArrayEquals(jpeg, read(fresh.openFile(CoverProvider.uriFor(app, cover)!!, "r")!!))
        assertTrue(CoverFiles.fileFor(cover)!!.exists())
    }
}
