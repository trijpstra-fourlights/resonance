package com.resonance.music.data

import android.content.Context
import com.resonance.music.taste.ffi.CacheTierPolicy
import com.resonance.music.taste.ffi.cacheFilenameHex
import com.resonance.music.taste.ffi.cacheTierPolicy
import com.resonance.music.taste.ffi.searchCacheKey
import com.resonance.music.taste.ffi.searchConstants
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicLong

/**
 * Lookup outcome from [ApiCache].
 */
sealed class CacheLookup {
    data class Hit(val body: String) : CacheLookup()
    data object Miss : CacheLookup()
    data object Absent : CacheLookup()
}

data class CacheFetchResult(
    val lookup: CacheLookup,
    val fromCache: Boolean
)

/**
 * Thread-safe, atomic, tiered disk cache under `context.cacheDir/api-cache/`.
 *
 * Mirrors the desktop `src/search_cache.rs::ApiCache`:
 * - Per-namespace lock so independent namespaces never block each other.
 * - Single-flight deduplication so concurrent misses for the same key run the
 *   fetcher once.
 * - 128-bit SHA-256 hex filenames via the shared Rust `cacheFilenameHex`
 *   (replacing collision-prone 32-bit `String.hashCode()`).
 * - Atomic `.tmp` -> rename writes for both entries and `index.json`.
 * - Lazy / debounced index flushes: read hits update `usedAt` in memory only
 *   and never rewrite `index.json`.
 * - First-class negative caching (`CacheLookup.Miss`) bounded by each
 *   namespace's `negativeTtlS`.
 */
class ApiCache(val rootDir: File) {
    constructor(context: Context) : this(File(context.cacheDir, "api-cache"))

    private data class Entry(
        val key: String,
        val file: String,
        val storedAt: Long,
        var usedAt: Long,
        val negative: Boolean
    )

    private class NamespaceState(
        val dir: File,
        val policy: CacheTierPolicy
    ) {
        val lock = Any()
        var entries: MutableList<Entry>? = null
        var dirty: Boolean = false
        var dirtyOps: Int = 0
        var lastFlushS: Long? = null
        var indexWrites: Long = 0

        val indexFile: File get() = File(dir, "index.json")

        fun ensureLoaded(): MutableList<Entry> {
            entries?.let { return it }
            val loaded = runCatching {
                if (!indexFile.exists()) return@runCatching ArrayList<Entry>()
                val arr = JSONArray(indexFile.readText())
                val list = ArrayList<Entry>(arr.length())
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    list.add(
                        Entry(
                            key = o.optString("key"),
                            file = o.optString("file"),
                            storedAt = o.optLong("storedAt"),
                            usedAt = o.optLong("usedAt"),
                            negative = o.optBoolean("negative", false)
                        )
                    )
                }
                list
            }.getOrDefault(ArrayList())
            entries = loaded
            return loaded
        }

        fun isFresh(e: Entry, nowS: Long): Boolean {
            val ttl = if (e.negative) policy.negativeTtlS.toLong() else policy.positiveTtlS.toLong()
            return (nowS - e.storedAt).coerceAtLeast(0L) <= ttl
        }

        fun evict(nowS: Long) {
            val list = ensureLoaded()
            val it = list.iterator()
            while (it.hasNext()) {
                val e = it.next()
                if (!isFresh(e, nowS)) {
                    it.remove()
                    if (e.file.isNotBlank()) File(dir, e.file).delete()
                }
            }
            val cap = policy.maxEntries.coerceAtLeast(1)
            while (list.size > cap) {
                val victim = list.minWithOrNull(compareBy<Entry> { it.usedAt }.thenBy { it.key }) ?: break
                list.remove(victim)
                if (victim.file.isNotBlank()) File(dir, victim.file).delete()
            }
        }

        fun markDirty(nowS: Long) {
            dirty = true
            dirtyOps++
            val last = lastFlushS
            val dueByTime = last == null || (nowS - last) >= INDEX_FLUSH_DEBOUNCE_S
            if (dueByTime || dirtyOps >= INDEX_FLUSH_DIRTY_OPS) {
                flushNow(nowS)
            }
        }

        fun flushNow(nowS: Long? = null) {
            if (!dirty) return
            val list = entries ?: run {
                dirty = false
                dirtyOps = 0
                return
            }
            val arr = JSONArray()
            for (e in list) {
                arr.put(
                    JSONObject()
                        .put("key", e.key)
                        .put("file", e.file)
                        .put("storedAt", e.storedAt)
                        .put("usedAt", e.usedAt)
                        .put("negative", e.negative)
                )
            }
            if (atomicWriteText(indexFile, arr.toString())) {
                dirty = false
                dirtyOps = 0
                if (nowS != null) lastFlushS = nowS
                indexWrites++
            }
        }
    }

    private class InFlightSlot {
        val latch = CountDownLatch(1)
        @Volatile var result: Result<CacheLookup>? = null
    }

    private val namespaces = ConcurrentHashMap<String, NamespaceState>()
    private val inFlight = ConcurrentHashMap<String, InFlightSlot>()

    private fun namespaceDir(namespace: String): File {
        var dir = rootDir
        for (seg in namespace.split('/')) {
            val safe = seg.trim().map { c ->
                if (c.isLetterOrDigit() || c == '-' || c == '_') c else '_'
            }.joinToString("")
            if (safe.isNotEmpty()) dir = File(dir, safe)
        }
        return dir
    }

    private fun stateFor(namespace: String): NamespaceState {
        val ns = namespace.trim().lowercase()
        return namespaces.computeIfAbsent(ns) {
            NamespaceState(namespaceDir(ns), cacheTierPolicy(ns))
        }
    }

    fun get(namespace: String, key: String, nowS: Long = nowSeconds()): CacheLookup {
        val k = searchCacheKey(key)
        if (k.isBlank()) return CacheLookup.Absent
        val st = stateFor(namespace)
        val fileToRead: String
        synchronized(st.lock) {
            val list = st.ensureLoaded()
            val idx = list.indexOfFirst { it.key == k }
            if (idx < 0) return CacheLookup.Absent
            val entry = list[idx]
            if (!st.isFresh(entry, nowS)) {
                list.removeAt(idx)
                if (entry.file.isNotBlank()) File(st.dir, entry.file).delete()
                st.markDirty(nowS)
                return CacheLookup.Absent
            }
            // Touch in memory only — never rewrite index.json on read hits.
            entry.usedAt = nowS
            if (entry.negative) return CacheLookup.Miss
            fileToRead = entry.file
        }
        val body = runCatching { File(st.dir, fileToRead).readText() }.getOrNull()
        if (body == null) {
            synchronized(st.lock) {
                st.ensureLoaded().removeAll { it.key == k }
                st.markDirty(nowS)
            }
            return CacheLookup.Absent
        }
        return CacheLookup.Hit(body)
    }

    fun contains(namespace: String, key: String, nowS: Long = nowSeconds()): Boolean {
        val k = searchCacheKey(key)
        if (k.isBlank()) return false
        val st = stateFor(namespace)
        synchronized(st.lock) {
            val e = st.ensureLoaded().firstOrNull { it.key == k } ?: return false
            return !e.negative && st.isFresh(e, nowS)
        }
    }

    fun put(namespace: String, key: String, body: String, nowS: Long = nowSeconds()) {
        val k = searchCacheKey(key)
        if (k.isBlank() || body.isBlank()) return
        val st = stateFor(namespace)
        val name = cacheFilenameHex(k) + ".json"
        if (!atomicWriteText(File(st.dir, name), body)) return
        synchronized(st.lock) {
            val list = st.ensureLoaded()
            list.removeAll { it.key == k }
            list.add(Entry(k, name, nowS, nowS, negative = false))
            st.evict(nowS)
            st.markDirty(nowS)
        }
    }

    fun putMiss(namespace: String, key: String, nowS: Long = nowSeconds()) {
        val k = searchCacheKey(key)
        if (k.isBlank()) return
        val st = stateFor(namespace)
        synchronized(st.lock) {
            val list = st.ensureLoaded()
            for (old in list) {
                if (old.key == k && old.file.isNotBlank()) File(st.dir, old.file).delete()
            }
            list.removeAll { it.key == k }
            list.add(Entry(k, "", nowS, nowS, negative = true))
            st.evict(nowS)
            st.markDirty(nowS)
        }
    }

    /**
     * Single-flight read-through fetch.
     * [fetcher] returns `String` on hit, `null` for a confirmed absence (cached
     * negatively as [CacheLookup.Miss]), or throws to propagate without caching.
     */
    fun getOrFetch(
        namespace: String,
        key: String,
        nowS: Long = nowSeconds(),
        fetcher: () -> String?
    ): CacheFetchResult {
        when (val existing = get(namespace, key, nowS)) {
            is CacheLookup.Hit -> return CacheFetchResult(existing, fromCache = true)
            CacheLookup.Miss -> return CacheFetchResult(CacheLookup.Miss, fromCache = true)
            CacheLookup.Absent -> Unit
        }
        val k = searchCacheKey(key)
        require(k.isNotBlank()) { "empty cache key" }
        val sfKey = "${namespace.trim().lowercase()}::$k"
        val mine = InFlightSlot()
        val prior = inFlight.putIfAbsent(sfKey, mine)
        if (prior != null) {
            prior.latch.await()
            val outcome = prior.result
                ?: throw IllegalStateException("in-flight cache fetch cancelled")
            return CacheFetchResult(outcome.getOrThrow(), fromCache = true)
        }
        try {
            // Re-check after claiming leadership.
            when (val existing = get(namespace, key, nowS)) {
                is CacheLookup.Hit -> {
                    mine.result = Result.success(existing)
                    return CacheFetchResult(existing, fromCache = true)
                }
                CacheLookup.Miss -> {
                    mine.result = Result.success(CacheLookup.Miss)
                    return CacheFetchResult(CacheLookup.Miss, fromCache = true)
                }
                CacheLookup.Absent -> Unit
            }
            val fetched = fetcher()
            val lookup = if (fetched != null) {
                put(namespace, key, fetched, nowS)
                CacheLookup.Hit(fetched)
            } else {
                putMiss(namespace, key, nowS)
                CacheLookup.Miss
            }
            mine.result = Result.success(lookup)
            return CacheFetchResult(lookup, fromCache = false)
        } catch (t: Throwable) {
            mine.result = Result.failure(t)
            throw t
        } finally {
            inFlight.remove(sfKey, mine)
            mine.latch.countDown()
        }
    }

    fun flush() {
        for (st in namespaces.values) {
            synchronized(st.lock) { st.flushNow(null) }
        }
    }

    fun clearNamespace(namespace: String) {
        val st = stateFor(namespace)
        synchronized(st.lock) {
            st.entries?.clear()
            st.dirty = false
            st.dirtyOps = 0
            runCatching {
                st.dir.listFiles()?.forEach { it.delete() }
                st.dir.delete()
            }
        }
    }

    fun clearAll() {
        for (st in namespaces.values) {
            synchronized(st.lock) {
                st.entries?.clear()
                st.dirty = false
                st.dirtyOps = 0
            }
        }
        namespaces.clear()
        runCatching { rootDir.deleteRecursively() }
    }

    internal fun indexWrites(namespace: String): Long {
        val st = stateFor(namespace)
        synchronized(st.lock) { return st.indexWrites }
    }

    companion object {
        const val INDEX_FLUSH_DEBOUNCE_S = 5L
        const val INDEX_FLUSH_DIRTY_OPS = 16
        private val tmpSeq = AtomicLong(1L)

        init {
            // Warm up JNA's Structure.ByValue (RustBuffer.ByValue) layout cache
            // under the JVM class-initialization lock before any concurrent
            // coroutines or worker threads call UniFFI functions.
            searchCacheKey("warmup")
            cacheFilenameHex("warmup")
            cacheTierPolicy("qobuz/album")
        }

        fun nowSeconds(): Long = System.currentTimeMillis() / 1000L

        fun atomicWriteText(target: File, text: String): Boolean = runCatching {
            target.parentFile?.mkdirs()
            val tmp = File(
                target.parentFile,
                ".${target.name}.${Thread.currentThread().id}.${tmpSeq.getAndIncrement()}.tmp"
            )
            try {
                tmp.writeText(text)
                if (!tmp.renameTo(target)) {
                    // Fallback on filesystems where rename over existing fails.
                    if (target.exists()) target.delete()
                    if (!tmp.renameTo(target)) {
                        target.writeText(text)
                        tmp.delete()
                    }
                }
                true
            } catch (e: Exception) {
                tmp.delete()
                throw e
            }
        }.getOrDefault(false)
    }
}

/**
 * Backwards-compatible single-namespace wrapper over [ApiCache] so existing
 * search/album/artist browse call sites automatically share `cacheDir/api-cache/`
 * with the discovery providers (atomic writes, SHA-256 filenames, no index
 * rewrites on read hits, tiered TTLs).
 */
class SearchCache(
    private val apiCache: ApiCache,
    kind: String = "search"
) {
    private val namespace: String = when (kind) {
        "search" -> "qobuz/search"
        "album" -> "qobuz/album"
        "artist" -> "qobuz/artist"
        else -> if (kind.contains('/')) kind else "qobuz/$kind"
    }

    constructor(context: Context, kind: String = "search") : this(
        apiCache = ApiCache(context),
        kind = kind
    )

    val defaultSearchCap: Int = searchConstants().searchCacheEntries

    fun get(key: String, nowS: Long = ApiCache.nowSeconds()): JSONObject? =
        when (val res = apiCache.get(namespace, key, nowS)) {
            is CacheLookup.Hit -> runCatching { JSONObject(res.body) }.getOrNull()
            else -> null
        }

    fun contains(key: String, nowS: Long = ApiCache.nowSeconds()): Boolean =
        apiCache.contains(namespace, key, nowS)

    fun put(key: String, body: JSONObject, nowS: Long = ApiCache.nowSeconds()) {
        apiCache.put(namespace, key, body.toString(), nowS)
    }

    fun flush() = apiCache.flush()

    fun clear() = apiCache.clearNamespace(namespace)

    companion object {
        fun nowSeconds(): Long = ApiCache.nowSeconds()
    }
}
