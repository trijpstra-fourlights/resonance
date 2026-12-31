package com.resonance.music.providers

import android.content.Context
import com.resonance.music.data.ApiCache
import com.resonance.music.model.Catalog
import com.resonance.music.net.RemoteAlbum
import com.resonance.music.net.RemoteTrack
import com.resonance.music.taste.engineIndexMap
import com.resonance.music.taste.ffi.CandidateProvenance as FfiCandidateProvenance
import com.resonance.music.taste.ffi.CreditLink as FfiCreditLink
import com.resonance.music.taste.ffi.CreditRole as FfiCreditRole
import com.resonance.music.taste.ffi.DiscoveryBudget
import com.resonance.music.taste.ffi.EntityTags as FfiEntityTags
import com.resonance.music.taste.ffi.EntityTarget as FfiEntityTarget
import com.resonance.music.taste.ffi.HostLimiter
import com.resonance.music.taste.ffi.LabelMetadata as FfiLabelMetadata
import com.resonance.music.taste.ffi.SignalContribution as FfiSignalContribution
import com.resonance.music.taste.ffi.SimilarityEdge as FfiSimilarityEdge
import com.resonance.music.taste.ffi.SimilarityKind as FfiSimilarityKind
import com.resonance.music.taste.ffi.WeightedTag as FfiWeightedTag
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** One niche label seed ranked by `profile_affinity * label_specificity`. */
data class LabelSeed(
    val labelId: String,
    val labelName: String,
    val albumsCount: Int,
    val priority: Float
)

/** Read-only snapshot handed to every [TasteProvider]. */
data class SeedSnapshot(
    val albumSeeds: List<String> = emptyList(),
    val artistSeeds: List<String> = emptyList(),
    val trackSeeds: List<String> = emptyList(),
    val nicheLabelSeeds: List<LabelSeed> = emptyList(),
    val rootGenreIds: List<Int> = emptyList(),
    val ownedTrackIds: Set<String> = emptySet(),
    val ownedAlbumIds: Set<String> = emptySet(),
    val ownedArtistIds: Set<String> = emptySet(),
    val likedGenres: Map<String, Float> = emptyMap(),
    val likedLabels: Map<String, Float> = emptyMap(),
    val pullSeed: Long = 0L
)

sealed class SavedEntityRef {
    data class Track(val qid: String) : SavedEntityRef()
    data class Album(val qid: String) : SavedEntityRef()
    data class Artist(val qid: String) : SavedEntityRef()

    fun toJson(): JSONObject = when (this) {
        is Track -> JSONObject().put("kind", "track").put("qid", qid)
        is Album -> JSONObject().put("kind", "album").put("qid", qid)
        is Artist -> JSONObject().put("kind", "artist").put("qid", qid)
    }

    companion object {
        fun fromJson(o: JSONObject?): SavedEntityRef? {
            if (o == null) return null
            val qid = o.optString("qid")
            if (qid.isBlank()) return null
            return when (o.optString("kind")) {
                "track" -> Track(qid)
                "album" -> Album(qid)
                "artist" -> Artist(qid)
                else -> null
            }
        }
    }
}

data class SavedLabelMeta(
    val labelKey: String,
    val totalReleases: Int? = null,
    val parentGroup: String? = null,
    val isConglomerate: Boolean? = null
)

data class SavedWeightedTag(
    val name: String,
    val weight: Float
)

data class SavedEntityTags(
    val target: SavedEntityRef,
    val tags: MutableList<SavedWeightedTag> = ArrayList()
)

data class SavedCredit(
    val target: SavedEntityRef,
    val personName: String,
    val role: String,
    val viaArtistName: String? = null
)

data class SavedSimilarity(
    val seed: SavedEntityRef,
    val candidate: SavedEntityRef,
    val weight: Float,
    val kind: String
)

data class SavedProvenance(
    val target: SavedEntityRef,
    val channel: String,
    val editorialShelf: String? = null
)

/** Serializable, Qobuz-ID-keyed provider signals that re-bind cleanly onto any
 *  rebuilt [Catalog] as a generic [FfiSignalContribution]. */
data class SavedProviderSignals(
    val labels: MutableList<SavedLabelMeta> = ArrayList(),
    val entityTags: MutableList<SavedEntityTags> = ArrayList(),
    val credits: MutableList<SavedCredit> = ArrayList(),
    val similarityEdges: MutableList<SavedSimilarity> = ArrayList(),
    val provenance: MutableList<SavedProvenance> = ArrayList()
) {
    val isEmpty: Boolean
        get() = labels.isEmpty() && entityTags.isEmpty() && credits.isEmpty() &&
            similarityEdges.isEmpty() && provenance.isEmpty()

    fun mergeFrom(other: SavedProviderSignals) {
        val labelIdx = HashMap<String, Int>()
        labels.forEachIndexed { idx, l -> labelIdx[l.labelKey.trim().lowercase()] = idx }
        for (l in other.labels) {
            val k = l.labelKey.trim().lowercase()
            if (k.isBlank()) continue
            val existing = labelIdx[k]
            if (existing != null) {
                val prev = labels[existing]
                labels[existing] = prev.copy(
                    totalReleases = maxOfNotNull(prev.totalReleases, l.totalReleases),
                    parentGroup = prev.parentGroup ?: l.parentGroup,
                    isConglomerate = when {
                        prev.isConglomerate == true || l.isConglomerate == true -> true
                        prev.isConglomerate != null -> prev.isConglomerate
                        else -> l.isConglomerate
                    }
                )
            } else {
                labelIdx[k] = labels.size
                labels.add(l)
            }
        }
        val tagIdx = HashMap<SavedEntityRef, Int>()
        entityTags.forEachIndexed { idx, et -> tagIdx[et.target] = idx }
        for (et in other.entityTags) {
            if (et.tags.isEmpty()) continue
            val existingIdx = tagIdx[et.target]
            if (existingIdx != null) {
                val dest = entityTags[existingIdx].tags
                val byName = HashMap<String, Int>()
                dest.forEachIndexed { i, wt -> byName[wt.name.trim().lowercase()] = i }
                for (wt in et.tags) {
                    val k = wt.name.trim().lowercase()
                    if (k.isBlank() || wt.weight <= 0f) continue
                    val pos = byName[k]
                    if (pos != null) {
                        if (wt.weight > dest[pos].weight) dest[pos] = dest[pos].copy(weight = wt.weight)
                    } else {
                        byName[k] = dest.size
                        dest.add(wt)
                    }
                }
            } else {
                tagIdx[et.target] = entityTags.size
                entityTags.add(SavedEntityTags(et.target, ArrayList(et.tags)))
            }
        }
        val seenCredits = credits.mapTo(HashSet()) { Triple(it.target, it.personName.trim().lowercase(), it.role) }
        for (c in other.credits) {
            if (seenCredits.add(Triple(c.target, c.personName.trim().lowercase(), c.role))) {
                credits.add(c)
            }
        }
        val seenEdges = similarityEdges.mapTo(HashSet()) { Triple(it.seed, it.candidate, it.kind) }
        for (e in other.similarityEdges) {
            if (seenEdges.add(Triple(e.seed, e.candidate, e.kind))) {
                similarityEdges.add(e)
            }
        }
        val seenProv = provenance.mapTo(HashSet()) { it.target to it.channel }
        for (p in other.provenance) {
            if (seenProv.add(p.target to p.channel)) {
                provenance.add(p)
            }
        }
    }

    fun toFfiContribution(provider: String, cat: Catalog): FfiSignalContribution {
        val idx = engineIndexMap(cat)
        fun resolve(ref: SavedEntityRef): FfiEntityTarget? = when (ref) {
            is SavedEntityRef.Track -> idx.trackIdByQid[ref.qid]?.let { FfiEntityTarget.Track(it) }
            is SavedEntityRef.Album -> idx.albumIdByQid[ref.qid]?.let { FfiEntityTarget.Album(it) }
            is SavedEntityRef.Artist -> idx.artistIdByQid[ref.qid]?.let { FfiEntityTarget.Artist(it) }
        }
        return FfiSignalContribution(
            provider = provider,
            labels = labels.map {
                FfiLabelMetadata(
                    labelKey = it.labelKey,
                    totalReleases = it.totalReleases,
                    parentGroup = it.parentGroup,
                    isConglomerate = it.isConglomerate
                )
            },
            entityTags = entityTags.mapNotNull { et ->
                if (et.tags.isEmpty()) return@mapNotNull null
                val t = resolve(et.target) ?: return@mapNotNull null
                FfiEntityTags(
                    target = t,
                    tags = et.tags.map { FfiWeightedTag(name = it.name, weight = it.weight) }
                )
            },
            credits = credits.mapNotNull { c ->
                val t = resolve(c.target) ?: return@mapNotNull null
                FfiCreditLink(
                    target = t,
                    personName = c.personName,
                    role = roleFromName(c.role),
                    viaArtistName = c.viaArtistName
                )
            },
            similarityEdges = similarityEdges.mapNotNull { e ->
                val s = resolve(e.seed) ?: return@mapNotNull null
                val cand = resolve(e.candidate) ?: return@mapNotNull null
                FfiSimilarityEdge(
                    seed = s,
                    candidate = cand,
                    weight = e.weight,
                    kind = simKindFromName(e.kind)
                )
            },
            provenance = provenance.mapNotNull { p ->
                val t = resolve(p.target) ?: return@mapNotNull null
                FfiCandidateProvenance(
                    target = t,
                    channel = p.channel,
                    editorialShelf = p.editorialShelf
                )
            }
        )
    }

    fun toJson(): JSONObject {
        val lArr = JSONArray()
        for (l in labels) {
            val o = JSONObject().put("labelKey", l.labelKey)
            l.totalReleases?.let { o.put("totalReleases", it) }
            l.parentGroup?.let { o.put("parentGroup", it) }
            l.isConglomerate?.let { o.put("isConglomerate", it) }
            lArr.put(o)
        }
        val tArr = JSONArray()
        for (et in entityTags) {
            if (et.tags.isEmpty()) continue
            val tagsJson = JSONArray()
            for (wt in et.tags) {
                tagsJson.put(JSONObject().put("name", wt.name).put("weight", wt.weight.toDouble()))
            }
            tArr.put(JSONObject().put("target", et.target.toJson()).put("tags", tagsJson))
        }
        val cArr = JSONArray()
        for (c in credits) {
            val o = JSONObject()
                .put("target", c.target.toJson())
                .put("personName", c.personName)
                .put("role", c.role)
            c.viaArtistName?.let { o.put("viaArtistName", it) }
            cArr.put(o)
        }
        val eArr = JSONArray()
        for (e in similarityEdges) {
            eArr.put(
                JSONObject()
                    .put("seed", e.seed.toJson())
                    .put("candidate", e.candidate.toJson())
                    .put("weight", e.weight.toDouble())
                    .put("kind", e.kind)
            )
        }
        val pArr = JSONArray()
        for (p in provenance) {
            val o = JSONObject()
                .put("target", p.target.toJson())
                .put("channel", p.channel)
            p.editorialShelf?.let { o.put("editorialShelf", it) }
            pArr.put(o)
        }
        return JSONObject()
            .put("labels", lArr)
            .put("entityTags", tArr)
            .put("credits", cArr)
            .put("similarityEdges", eArr)
            .put("provenance", pArr)
    }

    companion object {
        fun fromJson(o: JSONObject?): SavedProviderSignals {
            val out = SavedProviderSignals()
            if (o == null) return out
            val lArr = o.optJSONArray("labels")
            if (lArr != null) for (i in 0 until lArr.length()) {
                val it = lArr.optJSONObject(i) ?: continue
                val key = it.optString("labelKey")
                if (key.isBlank()) continue
                out.labels.add(
                    SavedLabelMeta(
                        labelKey = key,
                        totalReleases = if (it.has("totalReleases")) it.optInt("totalReleases") else null,
                        parentGroup = it.optString("parentGroup").ifBlank { null },
                        isConglomerate = if (it.has("isConglomerate")) it.optBoolean("isConglomerate") else null
                    )
                )
            }
            val tArr = o.optJSONArray("entityTags")
            if (tArr != null) for (i in 0 until tArr.length()) {
                val it = tArr.optJSONObject(i) ?: continue
                val target = SavedEntityRef.fromJson(it.optJSONObject("target")) ?: continue
                val tagsJson = it.optJSONArray("tags") ?: continue
                val tags = ArrayList<SavedWeightedTag>()
                for (j in 0 until tagsJson.length()) {
                    val wt = tagsJson.optJSONObject(j) ?: continue
                    val name = wt.optString("name").trim()
                    val weight = wt.optDouble("weight", 1.0).toFloat()
                    if (name.isNotEmpty() && weight > 0f) tags.add(SavedWeightedTag(name, weight))
                }
                if (tags.isNotEmpty()) out.entityTags.add(SavedEntityTags(target, tags))
            }
            val cArr = o.optJSONArray("credits")
            if (cArr != null) for (i in 0 until cArr.length()) {
                val it = cArr.optJSONObject(i) ?: continue
                val target = SavedEntityRef.fromJson(it.optJSONObject("target")) ?: continue
                val person = it.optString("personName")
                if (person.isBlank()) continue
                out.credits.add(
                    SavedCredit(
                        target = target,
                        personName = person,
                        role = it.optString("role"),
                        viaArtistName = it.optString("viaArtistName").ifBlank { null }
                    )
                )
            }
            val eArr = o.optJSONArray("similarityEdges")
            if (eArr != null) for (i in 0 until eArr.length()) {
                val it = eArr.optJSONObject(i) ?: continue
                val seed = SavedEntityRef.fromJson(it.optJSONObject("seed")) ?: continue
                val cand = SavedEntityRef.fromJson(it.optJSONObject("candidate")) ?: continue
                out.similarityEdges.add(
                    SavedSimilarity(
                        seed = seed,
                        candidate = cand,
                        weight = it.optDouble("weight", 0.5).toFloat(),
                        kind = it.optString("kind", "similar_artist")
                    )
                )
            }
            val pArr = o.optJSONArray("provenance")
            if (pArr != null) for (i in 0 until pArr.length()) {
                val it = pArr.optJSONObject(i) ?: continue
                val target = SavedEntityRef.fromJson(it.optJSONObject("target")) ?: continue
                val ch = it.optString("channel")
                if (ch.isBlank()) continue
                out.provenance.add(
                    SavedProvenance(
                        target = target,
                        channel = ch,
                        editorialShelf = it.optString("editorialShelf").ifBlank { null }
                    )
                )
            }
            return out
        }

        private fun maxOfNotNull(a: Int?, b: Int?): Int? = when {
            a == null -> b
            b == null -> a
            else -> maxOf(a, b)
        }

        private fun roleFromName(role: String): FfiCreditRole = when (role.lowercase()) {
            "producer" -> FfiCreditRole.Producer
            "engineer" -> FfiCreditRole.Engineer
            "composer" -> FfiCreditRole.Composer
            "band_member" -> FfiCreditRole.BandMember
            "founder" -> FfiCreditRole.Founder
            "collaborator" -> FfiCreditRole.Collaborator
            else -> FfiCreditRole.Other(role)
        }

        private fun simKindFromName(kind: String): FfiSimilarityKind = when (kind.lowercase()) {
            "co_listen" -> FfiSimilarityKind.CoListen
            "similar_artist" -> FfiSimilarityKind.SimilarArtist
            "related_graph" -> FfiSimilarityKind.RelatedGraph
            else -> FfiSimilarityKind.Custom(kind)
        }
    }
}

/** Result of one [TasteProvider.discover] call. */
data class ProviderOutput(
    val providerId: String,
    val tracks: List<RemoteTrack> = emptyList(),
    val albums: List<RemoteAlbum> = emptyList(),
    val genreParents: Map<Int, String> = emptyMap(),
    val signals: SavedProviderSignals = SavedProviderSignals(),
    val extraProviderSignals: Map<String, SavedProviderSignals> = emptyMap(),
    val notes: List<String> = emptyList(),
    val cacheHits: Int = 0,
    val liveCalls: Int = 0
) {
    fun buildSignalContribution(cat: Catalog): FfiSignalContribution =
        signals.toFfiContribution(providerId, cat)
}

/**
 * Pluggable upstream discovery provider contract.
 *
 * `resonance-taste` remains 100% provider-agnostic; Qobuz, MetaBrainz, or any
 * custom source implements this interface and emits candidates plus generic
 * [SavedProviderSignals] tagged with its [id].
 */
interface TasteProvider {
    val id: String

    fun discover(
        seeds: SeedSnapshot,
        cache: ApiCache,
        limiter: HostLimiter,
        budget: DiscoveryBudget,
        nowS: Long = ApiCache.nowSeconds()
    ): ProviderOutput
}

/**
 * Persistent aging candidate pool stored atomically in
 * `context.cacheDir/candidates-<safeUserId>.json` (migrated out of
 * `SharedPreferences` XML so bulk discovery data never bloats prefs).
 */
class CandidatePoolStore(private val cacheDir: File) {
    constructor(context: Context) : this(context.cacheDir)

    data class AgedEntry(
        val json: JSONObject,
        val id: String,
        val addedAtS: Long,
        var shownWithoutPlay: Int = 0
    )

    data class PoolData(
        val userId: String,
        val updatedAtS: Long,
        val catalog: Catalog,
        val genreParents: Map<Int, String>,
        val providerSignals: Map<String, SavedProviderSignals>,
        val trackAges: Map<String, Pair<Long, Int>>,
        val albumAges: Map<String, Pair<Long, Int>>,
        val enrichedTrackIds: Set<String> = emptySet(),
        val enrichedArtistMbids: Set<String> = emptySet()
    )

    fun fileFor(userId: String): File {
        val safe = userId.ifBlank { "default" }.map { c ->
            if (c.isLetterOrDigit() || c == '-' || c == '_') c else '_'
        }.joinToString("")
        return File(cacheDir, "candidates-$safe.json")
    }

    fun load(userId: String, nowS: Long = ApiCache.nowSeconds()): PoolData? {
        val file = fileFor(userId)
        if (!file.exists()) return null
        return runCatching {
            val root = JSONObject(file.readText())
            if (root.optInt("version", 0) != VERSION) return null
            val storedUser = root.optString("userId")
            if (userId.isNotBlank() && storedUser.isNotBlank() && storedUser != userId) return null

            val cat = Catalog.fromJson(root.optJSONObject("catalog") ?: JSONObject())
            val gpObj = root.optJSONObject("genreParents")
            val gp = LinkedHashMap<Int, String>()
            if (gpObj != null) {
                for (k in gpObj.keys()) {
                    val id = k.toIntOrNull() ?: continue
                    val name = gpObj.optString(k)
                    if (name.isNotBlank()) gp[id] = name
                }
            }
            val sigsObj = root.optJSONObject("providerSignals")
            val sigs = LinkedHashMap<String, SavedProviderSignals>()
            if (sigsObj != null) {
                for (prov in sigsObj.keys()) {
                    sigs[prov] = SavedProviderSignals.fromJson(sigsObj.optJSONObject(prov))
                }
            }
            val tAges = parseAges(root.optJSONObject("trackAges"))
            val aAges = parseAges(root.optJSONObject("albumAges"))

            val prunedCat = pruneCatalog(cat, tAges, aAges, nowS)
            val keptAlbumQids = HashSet<String>()
            for (k in prunedCat.albumTitles.indices) {
                val q = prunedCat.albumQobuzId(k)
                if (q.isNotBlank()) keptAlbumQids.add(q)
            }
            val enrichedTracks = HashSet<String>()
            root.optJSONArray("enrichedTrackIds")?.let { arr ->
                for (i in 0 until arr.length()) arr.optString(i).trim().takeIf { it.isNotEmpty() }?.let(enrichedTracks::add)
            }
            val enrichedArtists = HashSet<String>()
            root.optJSONArray("enrichedArtistMbids")?.let { arr ->
                for (i in 0 until arr.length()) arr.optString(i).trim().takeIf { it.isNotEmpty() }?.let(enrichedArtists::add)
            }
            PoolData(
                userId = storedUser.ifBlank { userId },
                updatedAtS = root.optLong("updatedAtS", 0L),
                catalog = prunedCat,
                genreParents = gp,
                providerSignals = sigs,
                trackAges = tAges.filterKeys { prunedCat.byQid(it) != null },
                albumAges = aAges.filterKeys { it in keptAlbumQids },
                enrichedTrackIds = enrichedTracks,
                enrichedArtistMbids = enrichedArtists
            )
        }.getOrNull()
    }

    fun save(data: PoolData): Boolean {
        val root = JSONObject()
            .put("version", VERSION)
            .put("userId", data.userId)
            .put("updatedAtS", data.updatedAtS)
            .put("catalog", data.catalog.toJson())
        val gpObj = JSONObject()
        for ((k, v) in data.genreParents) gpObj.put(k.toString(), v)
        root.put("genreParents", gpObj)
        val sigsObj = JSONObject()
        for ((prov, sigs) in data.providerSignals) sigsObj.put(prov, sigs.toJson())
        root.put("providerSignals", sigsObj)
        root.put("trackAges", writeAges(data.trackAges))
        root.put("albumAges", writeAges(data.albumAges))
        root.put("enrichedTrackIds", JSONArray(data.enrichedTrackIds.toList()))
        root.put("enrichedArtistMbids", JSONArray(data.enrichedArtistMbids.toList()))
        return ApiCache.atomicWriteText(fileFor(data.userId), root.toString())
    }

    fun clear(userId: String) {
        runCatching { fileFor(userId).delete() }
    }

    private fun parseAges(obj: JSONObject?): MutableMap<String, Pair<Long, Int>> {
        val out = HashMap<String, Pair<Long, Int>>()
        if (obj == null) return out
        for (k in obj.keys()) {
            val v = obj.optJSONObject(k) ?: continue
            out[k] = v.optLong("at", 0L) to v.optInt("shown", 0)
        }
        return out
    }

    private fun writeAges(map: Map<String, Pair<Long, Int>>): JSONObject {
        val out = JSONObject()
        for ((k, v) in map) {
            out.put(k, JSONObject().put("at", v.first).put("shown", v.second))
        }
        return out
    }

    private fun pruneCatalog(
        cat: Catalog,
        trackAges: Map<String, Pair<Long, Int>>,
        albumAges: Map<String, Pair<Long, Int>>,
        nowS: Long
    ): Catalog {
        val kept = Catalog()
        val keptTracks = cat.songs
            .filter { s ->
                val age = trackAges[s.qid]
                if (age == null) true
                else (nowS - age.first) <= MAX_AGE_S && age.second < MAX_UNPLAYED_SHOWS
            }
            .sortedByDescending { trackAges[it.qid]?.first ?: nowS }
            .take(TRACK_POOL_CAP)
        for (s in keptTracks) {
            kept.put(
                s.qid, s.title, s.artist, s.album, s.label, s.genre, s.year,
                s.durationS, s.plays, s.hires, s.cover, false,
                s.artistQid, s.albumQid, s.albumTracksCount, s.albumReleaseType,
                s.albumProductType, s.parent
            )
        }
        val eligibleAlbums = cat.albumTitles.indices
            .mapNotNull { key ->
                val title = cat.albumTitles[key]
                val qid = cat.albumQobuzId(key)
                val age = albumAges[qid]
                if (age != null && ((nowS - age.first) > MAX_AGE_S || age.second >= MAX_UNPLAYED_SHOWS)) {
                    return@mapNotNull null
                }
                val meta = cat.albumMeta(key)
                val size = cat.albumReleaseTracks(key)
                val rt = cat.albumReleaseType(key)
                val pt = cat.albumProductType(key)
                if (qid.isBlank() && size <= 0 && rt.isBlank() && pt.isBlank() && meta == null) {
                    return@mapNotNull null
                }
                Triple(key, qid, age?.first ?: nowS)
            }
            .sortedWith(compareByDescending<Triple<Int, String, Long>> { it.third }.thenBy { it.second })
            .take(ALBUM_POOL_CAP)

        for ((key, qid, _) in eligibleAlbums) {
            val title = cat.albumTitles[key]
            val meta = cat.albumMeta(key)
            val size = cat.albumReleaseTracks(key)
            val rt = cat.albumReleaseType(key)
            val pt = cat.albumProductType(key)
            kept.noteAlbum(
                title = title,
                tracksCount = size,
                releaseType = rt,
                productType = pt,
                albumId = qid,
                artist = meta?.artist.orEmpty(),
                artistQid = meta?.artistQid.orEmpty(),
                genre = meta?.genre.orEmpty(),
                parentGenre = meta?.parentGenre.orEmpty(),
                label = meta?.label.orEmpty(),
                year = meta?.year ?: 0,
                cover = meta?.cover,
                hires = meta?.hires ?: false,
                inLibrary = false,
                labelId = meta?.labelId.orEmpty(),
                labelAlbumsCount = meta?.labelAlbumsCount ?: 0,
                genrePath = meta?.genrePath.orEmpty()
            )
        }
        return kept
    }

    companion object {
        const val VERSION = 1
        const val TRACK_POOL_CAP = 3_000
        const val ALBUM_POOL_CAP = 500
        const val MAX_AGE_S = 30L * 86_400L
        const val MAX_UNPLAYED_SHOWS = 5
    }
}
