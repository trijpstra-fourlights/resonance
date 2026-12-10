package com.resonance.music.play

import android.content.Context
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.cache.LeastRecentlyUsedCacheEvictor
import androidx.media3.datasource.cache.SimpleCache
import java.io.File
import kotlin.math.max
import kotlin.math.min

/**
 * The songs this app has already streamed, kept on the card.
 *
 * The original app is an Android app and its own storage screen says exactly
 * what this is (`res/values`, read out of the package this pass):
 *
 *   * `settings_player_storage_title` = "Storage & cache"
 *   * `settings_player_storage_cache` = "Cache"
 *   * `settings_player_storage_cache_max` = "Max cache size"
 *   * `settings_player_storage_cache_desc` = "We'll automatically clear older
 *     files when you reach this limit."
 *   * `…_delete_cache_warning` = "Clear app cache?"
 *   * `…_delete_cache_warning_button` = "Clear cache"
 *   * `…_delete_cache_warning_desc` = "This will free up space by removing
 *     temporary files. Your downloads and library won't be affected."
 *
 * and the limit itself is the player's own: the DEX holds
 * `InternalStream(databaseName=stream, folderName=stream,
 * settingsCacheMaxSpaceKey=key.cache.max_space,
 * defaultMaxSpace=5000000000)` — a [CACHE_BYTES]-byte default for the streamed
 * audio, with `key.cache.path` and `key.cache.storage` beside it as the other
 * two keys of that store.
 *
 * The phone streams through Media3's ExoPlayer, which carries its own disk
 * cache for exactly this, so the cache is that one: a [SimpleCache] under
 * `cacheDir/songs`, evicting least-recently-used first, bounded by the
 * original's own byte figure. A track played once is then served from the card
 * the next time — no signing call, no download — which is what the desktop copy
 * does with its own `cache.rs`.
 *
 * Clearing it is the original's "Clear cache": the downloads and the library
 * copy are not touched by it, and the sign-in is not in this folder at all (the
 * token lives in the app's own preferences), which is exactly what the person
 * asked for — "allow clearing cached songs and clearing all cached data
 * (excluding token obviously)".
 */
object SongCache {

    /** The original's own default for its streaming cache:
     *  `defaultMaxSpace=5000000000` (the DEX, `InternalStream`). */
    const val CACHE_BYTES: Long = 5_000_000_000L

    /** The folder the streamed songs are kept in, under the app's cache folder. */
    private const val SONGS_FOLDER = "songs"

    @Volatile private var instance: SimpleCache? = null

    /** The one cache for this process, opened on first use. Safe to call from
     *  any thread: two callers cannot open two caches on one folder. */
    @Synchronized
    fun open(context: Context): SimpleCache {
        instance?.let { return it }
        val dir = File(context.applicationContext.cacheDir, SONGS_FOLDER)
        if (!dir.exists()) dir.mkdirs()
        val cache = SimpleCache(
            dir,
            LeastRecentlyUsedCacheEvictor(CACHE_BYTES),
            StandaloneDatabaseProvider(context.applicationContext)
        )
        instance = cache
        return cache
    }

    /** What the cache holds right now: how many pieces, and how many bytes.
     *  Read straight off the disk, so it is the real size and not a counter. */
    fun usage(context: Context): Pair<Int, Long> {
        val dir = File(context.applicationContext.cacheDir, SONGS_FOLDER)
        return usageIn(dir)
    }

    /** Empty the song cache — the original's own "Clear cache", which its
     *  screen says leaves the downloads and the library alone. The cache object
     *  is closed first so the files are not held open while they are removed. */
    @Synchronized
    fun clearSongs(context: Context): Pair<Int, Long> {
        val dir = File(context.applicationContext.cacheDir, SONGS_FOLDER)
        val freed = usageIn(dir)
        runCatching { instance?.release() }
        instance = null
        removeContents(dir)
        return freed
    }

    /** Every cached copy this app keeps on the phone, and its total size. */
    fun allUsage(context: Context): Pair<Int, Long> =
        usageIn(context.applicationContext.cacheDir)

    /** Empty every cached copy — the streamed songs, the artwork files and
     *  anything else kept here — and leave the sign-in alone: the token is not
     *  in the cache folder at all. */
    @Synchronized
    fun clearAll(context: Context): Pair<Int, Long> {
        val root = context.applicationContext.cacheDir
        val freed = usageIn(root)
        runCatching { instance?.release() }
        instance = null
        removeContents(root)
        return freed
    }

    private fun usageIn(root: File): Pair<Int, Long> {
        var files = 0
        var bytes = 0L
        val stack = ArrayDeque<File>()
        stack.addLast(root)
        while (stack.isNotEmpty()) {
            val dir = stack.removeLast()
            val entries = dir.listFiles() ?: continue
            for (f in entries) {
                if (f.isDirectory) stack.addLast(f) else {
                    files++
                    bytes += f.length()
                }
            }
        }
        return files to bytes
    }

    /** Remove what is inside [root] (the folder itself is left standing), so the
     *  cache can be reopened in place. */
    private fun removeContents(root: File) {
        val entries = root.listFiles() ?: return
        for (f in entries) {
            if (f.isDirectory) {
                f.deleteRecursively()
            } else {
                f.delete()
            }
        }
    }

    /** "12 MB", "1.4 GB" — for the storage card, which is where the person reads
     *  how much of the phone this app is using. The same wording the desktop
     *  build's own storage screen uses. */
    fun humanBytes(n: Long): String {
        val kb = 1000.0
        val v = max(0L, n).toDouble()
        return when {
            v < kb -> "${n} B"
            v < kb * kb -> "${(v / kb).toInt()} kB"
            v < kb * kb * kb -> String.format("%.1f MB", v / (kb * kb))
            else -> String.format("%.2f GB", v / (kb * kb * kb))
        }
    }

    /** Bytes left of the ceiling, so the card can say how full it is. */
    fun remaining(cachedBytes: Long): Long = min(CACHE_BYTES, max(0L, CACHE_BYTES - cachedBytes))
}
