package com.resonance.music.data

import android.content.Context
import androidx.annotation.VisibleForTesting
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

/**
 * The cover files on disk, and their download: one file per cover URL, named
 * by the URL's md5, in the app's cache folder (`covers/`).
 *
 * Two readers share them. The phone's screens (`ui/CoverCache`) decode a file
 * into a bitmap and keep the bitmap in memory; the car's cover provider
 * (`play/CoverProvider`) hands the file itself to Android Auto, which cannot
 * load a web address for a browse item. A cover fetched for one is there for
 * the other. Kept free of the UI so the media service and the provider can use
 * it in a process where no screen ever ran.
 */
object CoverFiles {

    /** Cover files kept on disk before the oldest are pruned. */
    private const val DISK_CAP = 400

    /** Refuse anything bigger than this before decoding or serving it. */
    const val MAX_BYTES = 8 * 1024 * 1024

    private val http = OkHttpClient.Builder()
        .connectTimeout(12, TimeUnit.SECONDS)
        .readTimeout(20, TimeUnit.SECONDS)
        .build()

    /** The same client, made to stop at a redirect rather than follow it
     *  (OkHttp follows one by default, `https` to `http` included): the
     *  car's covers, whose address was checked before it was asked for. */
    private val httpNoRedirects = http.newBuilder()
        .followRedirects(false)
        .followSslRedirects(false)
        .build()

    @Volatile private var dir: File? = null

    /** Called from the activity and from the cover provider; safe to call
     *  again, and from either first. */
    fun init(context: Context) {
        if (dir != null) return
        synchronized(this) {
            if (dir != null) return
            val d = File(context.applicationContext.cacheDir, "covers")
            if (!d.exists()) d.mkdirs()
            dir = d
            prune(d)
        }
    }

    /** The file one cover URL is kept in, or null before [init]. */
    fun fileFor(url: String): File? {
        val d = dir ?: return null
        val name = MessageDigest.getInstance("MD5")
            .digest(url.toByteArray(Charsets.UTF_8))
            .joinToString("") { "%02x".format(it) }
        return File(d, "$name.img")
    }

    /** Downloads one cover (the address, and whether a redirect may be
     *  followed); null when it cannot be had or is too big. A test stands
     *  its own download in here, so no test reaches Qobuz. */
    @Volatile
    @VisibleForTesting
    var fetcher: (String, Boolean) -> ByteArray? = ::download

    /**
     * Downloads one cover. The phone's own screens ([followRedirects] true)
     * load whatever image address Qobuz handed them and follow a redirect, as
     * they always have. The car's covers (`play/CoverProvider`,
     * `play/CoverBitmapLoader`) pass false: their address was checked to be a
     * Qobuz cover before anything was asked, and a redirect would lead the
     * download somewhere that check never saw.
     */
    fun fetch(url: String, followRedirects: Boolean = true): ByteArray? = fetcher(url, followRedirects)

    private fun download(url: String, followRedirects: Boolean): ByteArray? = try {
        val request = Request.Builder()
            .url(url)
            .header("User-Agent", "Resonance/1.0 (Android)")
            .get()
            .build()
        (if (followRedirects) http else httpNoRedirects).newCall(request).execute().use { response ->
            if (!response.isSuccessful) {
                null
            } else {
                response.body?.bytes()?.takeIf { it.size in 1..MAX_BYTES }
            }
        }
    } catch (e: Exception) {
        null
    }

    /** Writes [bytes] as [file] whole or not at all (a `.part` file renamed
     *  into place), then prunes the folder. */
    fun write(file: File, bytes: ByteArray) {
        try {
            // the folder may have been emptied away under a running app
            file.parentFile?.mkdirs()
            val tmp = File(file.parentFile, file.name + ".part")
            tmp.writeBytes(bytes)
            if (!tmp.renameTo(file)) tmp.delete()
            prune(dir ?: return)
        } catch (e: Exception) {
            // a cache that cannot be written is still a working cache
        }
    }

    private fun prune(d: File) {
        try {
            val files = d.listFiles() ?: return
            if (files.size <= DISK_CAP) return
            files.sortedBy { it.lastModified() }
                .take(files.size - DISK_CAP)
                .forEach { it.delete() }
        } catch (e: Exception) {
            // pruning is housekeeping, never a reason to fail a screen
        }
    }

    /** Forgets the folder, as a fresh process would start. */
    @VisibleForTesting
    fun resetForTest() {
        dir = null
    }
}
