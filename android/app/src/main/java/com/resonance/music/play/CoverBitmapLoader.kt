package com.resonance.music.play

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.media3.common.util.BitmapLoader
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.resonance.music.data.CoverFiles
import java.io.IOException
import java.util.concurrent.Callable
import java.util.concurrent.ExecutorService

/**
 * The media session's loader for the artwork of the item that is playing:
 * the car's now-playing screen, the lock screen and the notification.
 *
 * A Qobuz cover — by its web address, or by the car's address for it
 * (`CoverProvider`) — is read from the same disk cache as the phone's screens
 * and the car's browse covers (`data/CoverFiles`), and downloaded into it when
 * it is not there yet; so one cover is fetched once, whoever asks first.
 * Anything else, and decoding bytes a row carries itself, is left to Media3's
 * own loader ([media3]).
 */
class CoverBitmapLoader(
    private val media3: BitmapLoader,
    private val executor: ExecutorService,
) : BitmapLoader {

    override fun supportsMimeType(mimeType: String): Boolean = media3.supportsMimeType(mimeType)

    override fun decodeBitmap(data: ByteArray): ListenableFuture<Bitmap> = media3.decodeBitmap(data)

    override fun loadBitmap(uri: Uri): ListenableFuture<Bitmap> {
        val cover = CoverProvider.webCover(CoverProvider.webUrlOf(uri.toString()))
            ?: return media3.loadBitmap(uri)
        return Futures.submit(Callable { load(cover) }, executor)
    }

    private fun load(cover: String): Bitmap {
        val file = CoverFiles.fileFor(cover)
        if (file != null && file.isFile) {
            BitmapFactory.decodeFile(file.absolutePath)?.let { return it }
        }
        // checked to be a Qobuz cover above: a redirect is not followed away
        val bytes = CoverFiles.fetch(cover, followRedirects = false) ?: throw IOException("cover could not be fetched")
        val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
            ?: throw IOException("not an image")
        if (file != null) CoverFiles.write(file, bytes)
        return bitmap
    }
}
