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
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowContentProvider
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

    /** Whether each download asked for may follow a redirect. */
    private val follows = ArrayList<Boolean>()

    private val cover = "https://static.qobuz.com/images/covers/ab/cd/abcdef_600.jpg"

    /** The first bytes of a JPEG file, then some body: enough to be one. */
    private val jpeg = byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte(), 1, 2, 3, 4, 5)

    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
        // the cache's folder is this test's own, not one a test before it had
        CoverFiles.resetForTest()
        provider = Robolectric.setupContentProvider(CoverProvider::class.java, CoverProvider.authority(app))
        // the caller is Android Auto unless a test says otherwise
        provider.calledBy(ANDROID_AUTO)
        CoverFiles.fetcher = { _, _ -> downloads++; null }
    }

    /** The package the provider sees as its caller (`getCallingPackage()`),
     *  as the system sets it for a call from another app. */
    private fun CoverProvider.calledBy(pkg: String?) {
        Shadow.extract<ShadowContentProvider>(this).setCallingPackage(pkg)
    }

    /** The download stand-in answers [bytes], noting each ask. */
    private fun downloadsGive(bytes: ByteArray?) {
        CoverFiles.fetcher = { _, followRedirects -> downloads++; follows += followRedirects; bytes }
    }

    private fun refused(uri: Uri): Boolean = try {
        provider.openFile(uri, "r")
        false
    } catch (expected: FileNotFoundException) {
        true
    } catch (expected: SecurityException) {
        true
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
        downloadsGive(jpeg)
        val uri = CoverProvider.uriFor(app, cover)!!

        assertArrayEquals(jpeg, read(provider.openFile(uri, "r")!!))
        assertArrayEquals(jpeg, read(provider.openFile(uri, "r")!!))
        assertEquals(1, downloads)
        assertEquals("a redirect is never followed", listOf(false), follows)
        assertArrayEquals("the phone's screens read the same file", jpeg, CoverFiles.fileFor(cover)!!.readBytes())
    }

    @Test
    fun whatIsNotAnImageIsNeitherServedNorKept() {
        CoverFiles.fetcher = { _, _ -> downloads++; "<html>not a cover</html>".toByteArray() }
        val uri = CoverProvider.uriFor(app, cover)!!

        try {
            provider.openFile(uri, "r")
            fail("a page that is not an image was served")
        } catch (expected: FileNotFoundException) {
        }
        assertFalse(CoverFiles.fileFor(cover)!!.exists())
    }

    /**
     * Every check the provider makes on an address, each with at least one
     * address that **only** that check refuses: with the check loosened, its
     * own case is served and this test fails, naming the check (each was
     * loosened in turn and seen failing here; the verifier's finding of
     * 2026-12-15 was that the '..' case was also refused by the extension
     * check and that no '%' case existed).
     */
    @Test
    fun onlyAQobuzCoverIsEverServed() {
        val q = "https://static.qobuz.com"
        val refusals = listOf(
            // webCover(): the cover address in `u`
            "a scheme other than https" to content("/cover", "http://static.qobuz.com/images/covers/x.jpg"),
            "a scheme other than https (a file)" to content("/cover", "file:///images/covers/x.jpg"),
            "another host" to content("/cover", "https://example.com/images/covers/x.jpg"),
            "a look-alike host" to content("/cover", "https://static.qobuz.com.example.com/images/covers/x.jpg"),
            "no host" to content("/cover", "https:///images/covers/x.jpg"),
            "no host (an opaque address)" to content("/cover", "https:static.qobuz.com/images/covers/x.jpg"),
            "a user part" to content("/cover", "https://someone@static.qobuz.com/images/covers/x.jpg"),
            "a port" to content("/cover", "https://static.qobuz.com:8443/images/covers/x.jpg"),
            "a query" to content("/cover", "$q/images/covers/x.jpg?size=max"),
            "a fragment" to content("/cover", "$q/images/covers/x.jpg#top"),
            "a path outside /images/" to content("/cover", "$q/api/covers/x.jpg"),
            "a '..' segment" to content("/cover", "$q/images/../x.jpg"),
            "a '.' segment" to content("/cover", "$q/images/./x.jpg"),
            "a %-escape ('..' spelt %2e%2e)" to content("/cover", "$q/images/%2e%2e/x.jpg"),
            "a file that is not an image" to content("/cover", "$q/images/covers/x.html"),
            "an address that does not parse" to content("/cover", "$q/images/covers/a b.jpg"),
            "an empty address" to content("/cover", ""),
            "no address" to content("/cover", null),
            // coverOf(): the provider's own address
            "another path" to content("/other", cover),
            "a path of more than one segment" to content("/cover/../cover", cover),
            "another authority" to Uri.parse("content://com.example.covers/cover?u=" + Uri.encode(cover)),
            "a scheme other than content" to
                Uri.parse("file://${CoverProvider.authority(app)}/cover?u=" + Uri.encode(cover)),
        )
        // each refused address is on disk already, so nothing but the check
        // stands between it and being served
        for ((_, uri) in refusals) {
            uri.getQueryParameter("u")?.let { u -> CoverFiles.fileFor(u)!!.writeBytes(jpeg) }
        }
        downloadsGive(jpeg)
        for ((check, uri) in refusals) {
            assertTrue("$check was served: $uri", refused(uri))
            assertNull("$check has a type: $uri", provider.getType(uri))
        }
        assertEquals("nothing was downloaded for an address it refuses", 0, downloads)
    }

    /** What [provider] answers [caller] for [uri]: the file's bytes, or the
     *  kind of refusal and its message. */
    private fun answerTo(caller: String?, uri: Uri): String {
        provider.calledBy(caller)
        return try {
            "served " + read(provider.openFile(uri, "r")!!).toList()
        } catch (e: Exception) {
            "refused ${e.javaClass.simpleName}: ${e.message}"
        }
    }

    @Test
    fun anotherAppLearnsNothingAboutTheCache() {
        // The verifier's findings of 2026-12-15. First: any app could have the
        // provider download covers, pushing the person's own out of the
        // 400-file cache, and tell from the time it took which were there.
        // Then: a cover already on disk was still served to any app, so the
        // answer itself said which covers (which releases the person had
        // browsed or played) were cached. Only a car's host is answered at
        // all; anyone else gets the same refusal, cover cached or not.
        downloadsGive(jpeg)
        val onDisk = "https://static.qobuz.com/images/covers/aa/aa/aaaa_600.jpg"
        CoverFiles.fileFor(onDisk)!!.writeBytes(jpeg)
        val cached = CoverProvider.uriFor(app, onDisk)!!
        val notCached = CoverProvider.uriFor(app, cover)!!

        for (caller in listOf("com.example.snoop", app.packageName, null)) {
            val answer = answerTo(caller, cached)
            assertTrue("$caller was served a cover on disk: $answer", answer.startsWith("refused"))
            assertEquals("$caller can tell a cached cover from one that is not", answer, answerTo(caller, notCached))
            for (uri in listOf(cached, notCached)) {
                assertNull("$caller was told a type for $uri", provider.getType(uri))
                assertNull("$caller was answered a query for $uri", provider.query(uri, null, null, null, null))
            }
        }
        assertEquals(0, downloads)
        assertFalse("nothing was kept", CoverFiles.fileFor(cover)!!.exists())
        assertArrayEquals("the cover on disk is left as it was", jpeg, CoverFiles.fileFor(onDisk)!!.readBytes())

        // and the car's host is still served the very same cover
        assertEquals("served " + jpeg.toList(), answerTo(ANDROID_AUTO, cached))
        assertEquals("image/jpeg", provider.getType(cached))
    }

    @Test
    fun eachCarHostMayHaveACoverDownloaded() {
        // the hosts Media3 1.4.1 itself knows as the car's
        // (MediaSessionImpl.isAutoCompanionController / isAutomotiveController)
        downloadsGive(jpeg)
        for ((i, host) in CoverProvider.CAR_HOSTS.withIndex()) {
            provider.calledBy(host)
            val url = "https://static.qobuz.com/images/covers/cc/cc/car${i}_600.jpg"
            assertArrayEquals(host, jpeg, read(provider.openFile(CoverProvider.uriFor(app, url)!!, "r")!!))
        }
        assertEquals(CoverProvider.CAR_HOSTS.size, downloads)
        assertEquals(
            setOf("com.google.android.projection.gearhead", "com.android.car.media", "com.android.car.carlauncher"),
            CoverProvider.CAR_HOSTS,
        )
    }

    @Test
    fun anOversizedDownloadIsNeitherServedNorKept() {
        downloadsGive(jpeg + ByteArray(CoverFiles.MAX_BYTES))
        assertTrue(refused(CoverProvider.uriFor(app, cover)!!))
        assertFalse(CoverFiles.fileFor(cover)!!.exists())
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
        fresh.calledBy(ANDROID_AUTO)
        downloadsGive(jpeg)
        assertArrayEquals(jpeg, read(fresh.openFile(CoverProvider.uriFor(app, cover)!!, "r")!!))
        assertTrue(CoverFiles.fileFor(cover)!!.exists())
    }

    private companion object {
        const val ANDROID_AUTO = "com.google.android.projection.gearhead"
    }
}
