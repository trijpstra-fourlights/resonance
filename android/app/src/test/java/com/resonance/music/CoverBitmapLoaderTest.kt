package com.resonance.music

import android.app.Application
import android.graphics.Bitmap
import android.net.Uri
import androidx.media3.common.util.BitmapLoader
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.MoreExecutors
import com.resonance.music.data.CoverFiles
import com.resonance.music.play.CoverBitmapLoader
import com.resonance.music.play.CoverProvider
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayOutputStream

/**
 * The artwork of the item that is playing — the car's now-playing screen,
 * the lock screen and the notification — is loaded by the media session's
 * bitmap loader. `CoverBitmapLoader` reads a Qobuz cover through the same
 * disk cache as the phone's screens and the car's browse covers
 * (`data/CoverFiles`), whichever address form the row carries; anything else
 * goes to Media3's own loader. No test here reaches Qobuz.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class CoverBitmapLoaderTest {

    private lateinit var app: Application
    private val realFetcher = CoverFiles.fetcher
    private var downloads = 0
    private val cover = "https://static.qobuz.com/images/covers/ab/cd/abcdef_600.jpg"
    private val elsewhere = Uri.parse("https://example.com/some/picture.jpg")
    private val askedOfMedia3 = ArrayList<Uri>()

    private val media3 = object : BitmapLoader {
        override fun supportsMimeType(mimeType: String) = true
        override fun decodeBitmap(data: ByteArray): ListenableFuture<Bitmap> =
            Futures.immediateFailedFuture(AssertionError("not asked"))
        override fun loadBitmap(uri: Uri): ListenableFuture<Bitmap> {
            askedOfMedia3 += uri
            return Futures.immediateFuture(Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888))
        }
    }

    private fun png(size: Int): ByteArray {
        val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        return ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    }

    private val loader by lazy { CoverBitmapLoader(media3, MoreExecutors.newDirectExecutorService()) }

    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
        CoverFiles.resetForTest()
        CoverFiles.init(app)
        CoverFiles.fetcher = { _, _ -> downloads++; null }
    }

    @After
    fun tearDown() {
        CoverFiles.fetcher = realFetcher
    }

    @Test
    fun aCoverOnDiskIsLoadedFromDiskInEitherForm() {
        CoverFiles.fileFor(cover)!!.writeBytes(png(8))

        assertEquals(8, loader.loadBitmap(Uri.parse(cover)).get().width)
        assertEquals(8, loader.loadBitmap(CoverProvider.uriFor(app, cover)!!).get().width)
        assertEquals(0, downloads)
        assertTrue(askedOfMedia3.isEmpty())
    }

    @Test
    fun aCoverNotOnDiskIsDownloadedIntoTheSharedCache() {
        val bytes = png(6)
        val follows = ArrayList<Boolean>()
        CoverFiles.fetcher = { _, followRedirects -> downloads++; follows += followRedirects; bytes }

        assertEquals(6, loader.loadBitmap(Uri.parse(cover)).get().width)
        assertEquals(1, downloads)
        // the address was checked to be a Qobuz cover; a redirect would lead
        // the download somewhere that check never saw
        assertEquals("a redirect is not followed", listOf(false), follows)
        assertTrue("kept for the phone and the car", CoverFiles.fileFor(cover)!!.readBytes().contentEquals(bytes))
    }

    @Test
    fun anythingElseIsLeftToMedia3() {
        loader.loadBitmap(elsewhere).get()
        assertEquals(listOf(elsewhere), askedOfMedia3)
        assertEquals(0, downloads)
    }
}
