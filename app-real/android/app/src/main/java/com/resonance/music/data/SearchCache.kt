package com.resonance.music.data

import android.content.Context
import com.resonance.music.taste.ffi.searchCacheKey
import com.resonance.music.taste.ffi.searchConstants
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * The phone's search/entity cache on disk — the same policy as the desktop:
 * 24 hours, 500 search replies and 1000 `album/get`/`artist/get` entries, least
 * recently used dropped first. One `index.json` holds the metadata and one file
 * per entry holds the raw reply, so a cached search is parsed by the same code a
 * live answer is.
 *
 * `ctx.cacheDir` is Android's own cache folder: the system may clear it, and
 * "Clear cache" in the app removes it along with the covers and songs.
 */
class SearchCache(context: Context, kind: String = "search") {
    private val dir = File(File(context.cacheDir, "search"), kind)
    private val indexFile = File(dir, "index.json")
    private val constants = searchConstants()
    private val cap = when (kind) {
        "search" -> constants.searchCacheEntries
        else -> constants.entityCacheEntries
    }

    private data class Entry(val key: String, val file: String, val storedAt: Long, val usedAt: Long)

    fun get(key: String, nowS: Long = nowSeconds()): JSONObject? {
        val k = searchCacheKey(key)
        val entries = loadIndex().toMutableList()
        val e = entries.firstOrNull { it.key == k } ?: return null
        if (nowS - e.storedAt > constants.ttlS.toLong()) {
            entries.remove(e)
            File(dir, e.file).delete()
            saveIndex(entries)
            return null
        }
        val body = runCatching { File(dir, e.file).readText() }.getOrNull()
        if (body == null) {
            entries.remove(e)
            saveIndex(entries)
            return null
        }
        val touched = e.copy(usedAt = nowS)
        val pos = entries.indexOf(e)
        entries[pos] = touched
        saveIndex(entries)
        return runCatching { JSONObject(body) }.getOrNull()
    }

    fun put(key: String, body: JSONObject, nowS: Long = nowSeconds()) {
        val k = searchCacheKey(key)
        if (k.isBlank()) return
        runCatching {
            dir.mkdirs()
            val name = Integer.toHexString(k.hashCode()) + ".json"
            File(dir, name).writeText(body.toString())
            val entries = loadIndex().filter { it.key != k }.toMutableList()
            entries.add(Entry(k, name, nowS, nowS))
            // oldest first out
            while (entries.size > cap) {
                val victim = entries.minByOrNull { it.usedAt } ?: break
                entries.remove(victim)
                File(dir, victim.file).delete()
            }
            saveIndex(entries)
        }
    }

    fun clear() {
        runCatching {
            dir.listFiles()?.forEach { it.delete() }
            dir.delete()
        }
    }

    private fun loadIndex(): List<Entry> = runCatching {
        val arr = JSONArray(indexFile.readText())
        (0 until arr.length()).mapNotNull { i ->
            val o = arr.optJSONObject(i) ?: return@mapNotNull null
            Entry(
                o.optString("key"),
                o.optString("file"),
                o.optLong("storedAt"),
                o.optLong("usedAt")
            )
        }
    }.getOrDefault(emptyList())

    private fun saveIndex(entries: List<Entry>) {
        runCatching {
            dir.mkdirs()
            val arr = JSONArray()
            for (e in entries) {
                arr.put(
                    JSONObject()
                        .put("key", e.key)
                        .put("file", e.file)
                        .put("storedAt", e.storedAt)
                        .put("usedAt", e.usedAt)
                )
            }
            indexFile.writeText(arr.toString())
        }
    }

    companion object {
        fun nowSeconds(): Long = System.currentTimeMillis() / 1000
    }
}
