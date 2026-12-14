package com.resonance.music.ui

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.resonance.music.model.Song
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

/**
 * Real album art.
 *
 * The desktop build downloads each cover once into
 * `~/.cache/resonance/covers` and keeps the decoded image as a GPU texture; the
 * phone does the same two layers with the tools it has: a bitmap LRU in memory
 * and a file cache keyed by the URL's md5. Nothing runs on the UI thread — a
 * cover that is not ready returns the drawn placeholder and is swapped in when
 * the download and the decode finish.
 *
 * This is what the person was missing: the phone was showing gradient initials
 * while the desktop showed the record sleeves, even though every [Song] carries
 * the same `cover` URL from Qobuz.
 */
object CoverCache {

    /** Decoded covers kept in memory. A 600px cover is ~1.4 MB, so this is
     *  roughly forty sleeves — the same order as the desktop's texture cap. */
    private const val MEMORY_BYTES = 64 * 1024 * 1024

    /** Cover files kept on disk before the oldest are pruned. */
    private const val DISK_CAP = 400

    /** Refuse anything bigger than this before decoding it. */
    private const val MAX_BYTES = 8 * 1024 * 1024

    private val http = OkHttpClient.Builder()
        .connectTimeout(12, TimeUnit.SECONDS)
        .readTimeout(20, TimeUnit.SECONDS)
        .build()

    @Volatile private var dir: File? = null

    private val memory = object : LruCache<String, Bitmap>(MEMORY_BYTES) {
        override fun sizeOf(key: String, value: Bitmap): Int = value.byteCount
    }

    /** Called once from the activity; safe to call again. */
    fun init(context: Context) {
        if (dir != null) return
        val d = File(context.applicationContext.cacheDir, "covers")
        if (!d.exists()) d.mkdirs()
        dir = d
        prune(d)
    }

    /** The decoded cover for one Qobuz URL, or null if it cannot be had. */
    suspend fun load(url: String): Bitmap? = withContext(Dispatchers.IO) { loadBlocking(url) }

    private fun loadBlocking(url: String): Bitmap? {
        memory.get(url)?.let { return it }
        val file = fileFor(url)
        if (file != null && file.exists() && file.length() > 0) {
            decodeFile(file)?.let {
                memory.put(url, it)
                return it
            }
        }
        val bytes = fetch(url) ?: return null
        val bitmap = decodeBytes(bytes) ?: return null
        memory.put(url, bitmap)
        if (file != null) write(file, bytes)
        return bitmap
    }

    private fun fileFor(url: String): File? {
        val d = dir ?: return null
        val name = MessageDigest.getInstance("MD5")
            .digest(url.toByteArray(Charsets.UTF_8))
            .joinToString("") { "%02x".format(it) }
        return File(d, "$name.img")
    }

    private fun fetch(url: String): ByteArray? = try {
        val request = Request.Builder()
            .url(url)
            .header("User-Agent", "Resonance/1.0 (Android)")
            .get()
            .build()
        http.newCall(request).execute().use { response ->
            if (!response.isSuccessful) {
                null
            } else {
                response.body?.bytes()?.takeIf { it.size in 1..MAX_BYTES }
            }
        }
    } catch (e: Exception) {
        null
    }

    private fun write(file: File, bytes: ByteArray) {
        try {
            val tmp = File(file.parentFile, file.name + ".part")
            tmp.writeBytes(bytes)
            if (!tmp.renameTo(file)) tmp.delete()
            prune(dir ?: return)
        } catch (e: Exception) {
            // a cache that cannot be written is still a working cache
        }
    }

    private fun decodeFile(file: File): Bitmap? = try {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.absolutePath, bounds)
        val sample = sampleFor(bounds.outWidth, bounds.outHeight)
        val options = BitmapFactory.Options().apply {
            inSampleSize = sample
            inPreferredConfig = Bitmap.Config.RGB_565
        }
        BitmapFactory.decodeFile(file.absolutePath, options)
    } catch (e: Exception) {
        null
    }

    private fun decodeBytes(bytes: ByteArray): Bitmap? = try {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        val sample = sampleFor(bounds.outWidth, bounds.outHeight)
        val options = BitmapFactory.Options().apply {
            inSampleSize = sample
            inPreferredConfig = Bitmap.Config.RGB_565
        }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    } catch (e: Exception) {
        null
    }

    /** Covers arrive at 600px; keep them at 600 or halve, never below ~300, so a
     *  small thumbnail does not pay for a full-size bitmap. */
    private fun sampleFor(width: Int, height: Int): Int {
        val longest = maxOf(width, height)
        var sample = 1
        while (longest / (sample * 2) >= 300) sample *= 2
        return sample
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
}

/** The drawn stand-in: a gradient block with the record's initials. Shown while
 *  a real cover loads, and kept where the catalogue has no cover URL at all
 *  (the sample library, and a Qobuz record that arrived without one). */
@Composable
fun PlaceholderCover(
    seed: String,
    size: Dp,
    radius: Dp = 10.dp,
    modifier: Modifier = Modifier
) {
    val hue = ((seed.hashCode() and 0x7fffffff) % 360).toFloat()
    val brush = Brush.linearGradient(
        listOf(
            Color.hsv(hue, 0.42f, 0.42f),
            Color.hsv((hue + 38f) % 360f, 0.55f, 0.20f)
        )
    )
    val initials = seed.split(' ', '-', '(', ')')
        .filter { it.isNotBlank() }
        .take(2)
        .map { it.first().uppercaseChar() }
        .joinToString("")
        .ifBlank { "♪" }
    Box(
        modifier
            .size(size)
            .clip(RoundedCornerShape(radius))
            .background(brush)
            // named as the loaded sleeve is (CoverArt), so a screen reader
            // says the record's name rather than spelling out its initials
            .clearAndSetSemantics { contentDescription = seed },
        contentAlignment = Alignment.Center
    ) {
        Text(
            initials,
            color = Color.White.copy(alpha = 0.82f),
            fontFamily = FontFamily.Serif,
            fontWeight = FontWeight.Bold,
            fontSize = (size.value * 0.28f).sp
        )
    }
}

/**
 * A cover: the real sleeve when [cover] carries a URL, the drawn placeholder
 * until it arrives (or when there is none).
 */
@Composable
fun CoverArt(
    seed: String,
    size: Dp,
    radius: Dp = 10.dp,
    modifier: Modifier = Modifier,
    cover: String? = null
) {
    val url = cover?.takeIf { it.isNotBlank() }
    var image by remember(url) { mutableStateOf<ImageBitmap?>(null) }

    LaunchedEffect(url) {
        if (url == null) return@LaunchedEffect
        val b = CoverCache.load(url)
        if (b != null) image = b.asImageBitmap()
    }

    val bmp = image
    if (bmp == null) {
        PlaceholderCover(seed, size, radius, modifier)
    } else {
        Image(
            bitmap = bmp,
            contentDescription = seed,
            contentScale = ContentScale.Crop,
            modifier = modifier
                .size(size)
                .clip(RoundedCornerShape(radius))
                .semantics { contentDescription = seed }
        )
    }
}

/** A track's sleeve, named the way the desktop build names it. */
@Composable
fun SongCover(song: Song, size: Dp, radius: Dp = 10.dp, modifier: Modifier = Modifier) {
    CoverArt(
        seed = song.album.ifBlank { song.title },
        size = size,
        radius = radius,
        modifier = modifier,
        cover = song.cover
    )
}