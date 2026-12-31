package com.resonance.music.data

import android.content.Context
import com.resonance.music.model.Catalog
import com.resonance.music.model.Song
import org.json.JSONObject
import java.io.File

/**
 * Persistent impression store — remembers when tracks, releases, and artists
 * were last shown on taste surfaces across restarts.
 *
 * Stored atomically at `context.filesDir/impressions-<user>.json`, capped at
 * [IMPRESSIONS_CAP] (2,000 entries per map) and [IMPRESSIONS_MAX_AGE_S] (14 days),
 * and wiped on sign-out or "Clear all cached data".
 */
class ImpressionStore(private val filesDir: File) {

    constructor(ctx: Context) : this(ctx.filesDir)

    data class Data(
        val version: Int = IMPRESSIONS_VERSION,
        var userId: String = "",
        val tracks: MutableMap<String, Long> = LinkedHashMap(),
        val albums: MutableMap<String, Long> = LinkedHashMap(),
        val artists: MutableMap<String, Long> = LinkedHashMap()
    ) {
        val isEmpty: Boolean
            get() = tracks.isEmpty() && albums.isEmpty() && artists.isEmpty()

        fun clear() {
            tracks.clear()
            albums.clear()
            artists.clear()
        }

        fun prune(nowS: Long) {
            pruneMap(tracks, nowS)
            pruneMap(albums, nowS)
            pruneMap(artists, nowS)
        }

        fun recordShown(
            trackKeys: Iterable<String>,
            albumKeys: Iterable<String>,
            artistKeys: Iterable<String>,
            nowS: Long
        ) {
            for (k in trackKeys) if (k.isNotBlank()) tracks[k] = nowS
            for (k in albumKeys) if (k.isNotBlank()) albums[k] = nowS
            for (k in artistKeys) if (k.isNotBlank()) artists[k] = nowS
            prune(nowS)
        }

        fun recordFromCatalog(
            cat: Catalog,
            songIds: Collection<Int>,
            albumKeys: Collection<Int>,
            nowS: Long
        ) {
            val tKeys = ArrayList<String>(songIds.size)
            val alKeys = ArrayList<String>(albumKeys.size + songIds.size)
            val arKeys = ArrayList<String>(albumKeys.size + songIds.size)
            val byId = cat.songs.associateBy { it.id }

            for (sid in songIds) {
                val s = byId[sid] ?: continue
                tKeys.add(trackKey(s))
                albumKey(cat, s.albumKey)?.let(alKeys::add)
                artistKey(s.artistQid, s.artist)?.let(arKeys::add)
            }
            for (ak in albumKeys) {
                albumKey(cat, ak)?.let(alKeys::add)
                val meta = cat.albumMeta(ak)
                if (meta != null) {
                    artistKey(meta.artistQid, meta.artist)?.let(arKeys::add)
                } else {
                    val s = cat.songs.firstOrNull { it.albumKey == ak }
                    if (s != null) artistKey(s.artistQid, s.artist)?.let(arKeys::add)
                }
            }
            recordShown(tKeys, alKeys, arKeys, nowS)
        }

        fun isRecentTrack(key: String, nowS: Long): Boolean = isRecent(tracks, key, nowS)
        fun isRecentAlbum(key: String, nowS: Long): Boolean = isRecent(albums, key, nowS)

        fun countUnshownUpstream(
            cat: Catalog,
            ownedAlbumQids: Set<String>,
            includeEps: Boolean,
            nowS: Long
        ): Pair<Int, Int> {
            val unshownTracks = cat.songs.count { s ->
                !s.inLibrary && !isRecent(tracks, trackKey(s), nowS)
            }
            val inLibAlbums = HashSet<Int>()
            for (s in cat.songs) {
                if (s.inLibrary) inLibAlbums.add(s.albumKey)
            }
            var unshownAlbums = 0
            for (key in cat.albumTitles.indices) {
                val offerable = if (includeEps) {
                    cat.albumIsReleasedAlbum(key) || cat.albumIsEp(key)
                } else {
                    cat.albumIsReleasedAlbum(key)
                }
                if (!offerable) continue
                if (key in inLibAlbums) continue
                val qid = cat.albumQobuzId(key)
                if (qid.isNotBlank() && qid in ownedAlbumQids) continue
                val meta = cat.albumMeta(key)
                if (meta != null && meta.inLibrary) continue
                val ak = albumKey(cat, key)
                if (ak == null || !isRecent(albums, ak, nowS)) {
                    unshownAlbums++
                }
            }
            return unshownTracks to unshownAlbums
        }

        private fun isRecent(map: Map<String, Long>, key: String, nowS: Long): Boolean {
            val ts = map[key] ?: return false
            return (nowS - ts).coerceAtLeast(0L) <= IMPRESSIONS_MAX_AGE_S
        }
    }

    fun fileFor(userId: String): File = File(filesDir, "impressions-${safeUserId(userId)}.json")

    fun load(userId: String, nowS: Long): Data {
        if (userId.isBlank()) return Data(userId = "")
        val loaded = loadFrom(fileFor(userId), nowS)
        return if (loaded != null && loaded.userId == userId) loaded else Data(userId = userId)
    }

    fun loadFrom(file: File, nowS: Long): Data? {
        if (!file.exists()) return null
        return try {
            val o = JSONObject(file.readText(Charsets.UTF_8))
            if (o.optInt("version", 0) != IMPRESSIONS_VERSION) return null
            val data = Data(
                version = IMPRESSIONS_VERSION,
                userId = o.optString("user_id"),
                tracks = readLongMap(o.optJSONObject("tracks")),
                albums = readLongMap(o.optJSONObject("albums")),
                artists = readLongMap(o.optJSONObject("artists"))
            )
            data.prune(nowS)
            data
        } catch (_: Exception) {
            null
        }
    }

    fun save(data: Data) {
        if (data.userId.isBlank()) return
        saveTo(fileFor(data.userId), data)
    }

    fun saveTo(file: File, data: Data) {
        try {
            file.parentFile?.mkdirs()
            val o = JSONObject()
                .put("version", IMPRESSIONS_VERSION)
                .put("user_id", data.userId)
                .put("tracks", writeLongMap(data.tracks))
                .put("albums", writeLongMap(data.albums))
                .put("artists", writeLongMap(data.artists))
            val tmp = File(file.parentFile, "${file.name}.tmp")
            tmp.writeText(o.toString(), Charsets.UTF_8)
            if (!tmp.renameTo(file)) {
                tmp.copyTo(file, overwrite = true)
                tmp.delete()
            }
        } catch (_: Exception) {
        }
    }

    fun clear(userId: String) {
        if (userId.isNotBlank()) {
            fileFor(userId).delete()
        }
    }

    private fun readLongMap(o: JSONObject?): MutableMap<String, Long> {
        val out = LinkedHashMap<String, Long>()
        if (o == null) return out
        val keys = o.keys()
        while (keys.hasNext()) {
            val k = keys.next()
            if (k.isNotBlank()) out[k] = o.optLong(k, 0L)
        }
        return out
    }

    private fun writeLongMap(map: Map<String, Long>): JSONObject {
        val o = JSONObject()
        for ((k, v) in map) {
            if (k.isNotBlank()) o.put(k, v)
        }
        return o
    }

    companion object {
        const val IMPRESSIONS_VERSION = 1
        const val IMPRESSIONS_CAP = 2_000
        const val IMPRESSIONS_MAX_AGE_S = 14L * 86_400L

        fun safeUserId(userId: String): String {
            val clean = userId.map { c ->
                if (c.isLetterOrDigit() || c == '-' || c == '_') c else '_'
            }.joinToString("")
            return clean.ifBlank { "default" }
        }

        fun trackKey(s: Song): String =
            if (s.qid.isNotBlank()) "q:${s.qid}"
            else "n:${s.title.trim().lowercase()}|${s.artist.trim().lowercase()}|${s.album.trim().lowercase()}"

        fun albumKey(cat: Catalog, albumKey: Int): String? {
            val title = cat.albumTitles.getOrNull(albumKey) ?: return null
            val qid = cat.albumQobuzId(albumKey)
            if (qid.isNotBlank()) return "q:$qid"
            val artist = cat.albumMeta(albumKey)?.artist
                ?: cat.songs.firstOrNull { it.albumKey == albumKey }?.artist
                ?: ""
            return "n:${title.trim().lowercase()}|${artist.trim().lowercase()}"
        }

        fun artistKey(qid: String, name: String): String? {
            if (qid.isNotBlank()) return "q:$qid"
            val n = name.trim().lowercase()
            return if (n.isNotEmpty()) "n:$n" else null
        }

        internal fun pruneMap(map: MutableMap<String, Long>, nowS: Long) {
            val it = map.entries.iterator()
            while (it.hasNext()) {
                val e = it.next()
                val age = (nowS - e.value).coerceAtLeast(0L)
                if (e.key.isBlank() || age > IMPRESSIONS_MAX_AGE_S) {
                    it.remove()
                }
            }
            if (map.size > IMPRESSIONS_CAP) {
                // Keep the newest entries (largest timestamp); deterministic tie-break on key.
                val sorted = map.entries.sortedWith(
                    compareByDescending<Map.Entry<String, Long>> { it.value }.thenBy { it.key }
                ).take(IMPRESSIONS_CAP)
                map.clear()
                for (e in sorted) map[e.key] = e.value
            }
        }
    }
}
