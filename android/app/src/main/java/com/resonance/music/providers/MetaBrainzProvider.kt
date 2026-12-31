package com.resonance.music.providers

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import com.resonance.music.BUILD_VERSION
import com.resonance.music.data.ApiCache
import com.resonance.music.data.CacheLookup
import com.resonance.music.model.Catalog
import com.resonance.music.taste.ffi.AcquireOutcome
import com.resonance.music.taste.ffi.CircuitState
import com.resonance.music.taste.ffi.DiscoveryBudget
import com.resonance.music.taste.ffi.HostKind
import com.resonance.music.taste.ffi.HostLimiter
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.net.URLEncoder
import java.util.concurrent.TimeUnit
import kotlin.math.ln

/**
 * Standalone Android MetaBrainz (MusicBrainz + ListenBrainz) provider module.
 *
 * Strict provider modularity:
 * - Zero coupling into `:taste` (`android/taste`) or `resonance-taste-ffi`.
 * - Consumes only generic entity descriptors (`artistName`, `title`,
 *   `albumTitle`, `isrc`) and emits generic [SavedProviderSignals] under
 *   `"musicbrainz"` and `"listenbrainz"`, plus triangulated unowned
 *   [ArtistLead]s for [QobuzTasteProvider.resolveArtistLeads].
 * - Enforces unmetered/Wi-Fi-only execution via [ConnectivityManager]
 *   ([isUnmeteredNetwork]), tiered caching in [ApiCache], per-host rate
 *   limiting via [HostLimiter] (surfacing `Retry-After`,
 *   `X-RateLimit-Remaining`, `X-RateLimit-Reset-In`), and soft-fail dynamic
 *   algorithm fallback on ListenBrainz Labs HTTP 400 responses.
 */
class MetaBrainzProvider(
    private val client: OkHttpClient = defaultHttpClient(),
    private val musicBrainzBaseUrl: String = MUSICBRAINZ_BASE_URL,
    private val listenBrainzBaseUrl: String = LISTENBRAINZ_BASE_URL,
    private val listenBrainzLabsBaseUrl: String = LISTENBRAINZ_LABS_BASE_URL,
    private val appVersion: String = BUILD_VERSION,
    private val trickleLimit: Int = TRICKLE_ITEMS_PER_SESSION,
    private val artistRelationsLimit: Int = MB_ARTIST_RELATIONS_PER_SESSION,
    private val maxArtistLeads: Int = MAX_ARTIST_LEADS_PER_REFRESH,
    private val sleepOnWait: Boolean = true,
    private val unmeteredCheck: () -> Boolean = { true }
) : TasteProvider {

    override val id: String = PROVIDER_LISTENBRAINZ

    data class EntityDescriptor(
        val localTrackId: String,
        val localArtistId: String = "",
        val localAlbumId: String = "",
        val artistName: String,
        val title: String,
        val albumTitle: String = "",
        val isrc: String = "",
        val upc: String = ""
    )

    data class ArtistDescriptor(
        val localArtistId: String,
        val name: String
    )

    data class ResolvedRecording(
        val recordingMbid: String,
        val title: String,
        val artistMbids: List<String>,
        val artistNames: List<String>,
        val releaseMbid: String? = null
    )

    data class SimilarArtistHit(
        val artistMbid: String,
        val name: String,
        val score: Float
    )

    data class SimilarRecordingHit(
        val recordingMbid: String,
        val recordingName: String,
        val artistMbid: String,
        val artistName: String,
        val score: Float
    )

    data class RawArtistLeadEdge(
        val candidateMbid: String,
        val candidateName: String,
        val seedLocalArtistId: String,
        val seedArtistName: String,
        val score: Float,
        val provider: String,
        val viaBandMember: String? = null
    )

    data class ArtistLead(
        val artistMbid: String,
        val artistName: String,
        val seedLocalArtistIds: List<String>,
        val seedArtistNames: List<String>,
        val providers: List<String>,
        val maxScore: Float,
        val combinedScore: Float,
        val seedCount: Int,
        val viaBandMember: String? = null
    )

    data class EnrichmentResult(
        val musicBrainzSignals: SavedProviderSignals = SavedProviderSignals(),
        val listenBrainzSignals: SavedProviderSignals = SavedProviderSignals(),
        val artistLeads: List<ArtistLead> = emptyList(),
        val enrichedTrackIds: List<String> = emptyList(),
        val enrichedArtistMbids: List<String> = emptyList(),
        val mbLiveCalls: Int = 0,
        val lbLiveCalls: Int = 0,
        val cacheHits: Int = 0,
        val skippedMetered: Boolean = false,
        val notes: List<String> = emptyList()
    ) {
        fun toProviderOutput(): ProviderOutput {
            val extra = LinkedHashMap<String, SavedProviderSignals>()
            if (!musicBrainzSignals.isEmpty) {
                extra[PROVIDER_MUSICBRAINZ] = musicBrainzSignals
            }
            return ProviderOutput(
                providerId = PROVIDER_LISTENBRAINZ,
                signals = listenBrainzSignals,
                extraProviderSignals = extra,
                notes = notes,
                cacheHits = cacheHits,
                liveCalls = mbLiveCalls + lbLiveCalls
            )
        }
    }

    private data class HttpReply(
        val status: Int,
        val body: String,
        val retryAfter: String?,
        val remaining: String?,
        val resetIn: String?
    )

    private var snapshotItems: List<EntityDescriptor> = emptyList()
    private var snapshotArtists: List<ArtistDescriptor> = emptyList()
    private var snapshotOwnedNames: Set<String> = emptySet()
    private var snapshotCorroboratedNames: Set<String> = emptySet()

    fun withLibrarySnapshot(
        items: List<EntityDescriptor>,
        artists: List<ArtistDescriptor>,
        ownedArtistNames: Set<String>,
        corroboratedArtistNames: Set<String> = emptySet()
    ): MetaBrainzProvider {
        snapshotItems = items
        snapshotArtists = artists
        snapshotOwnedNames = ownedArtistNames
        snapshotCorroboratedNames = corroboratedArtistNames
        return this
    }

    override fun discover(
        seeds: SeedSnapshot,
        cache: ApiCache,
        limiter: HostLimiter,
        budget: DiscoveryBudget,
        nowS: Long
    ): ProviderOutput {
        val mbLimiter = HostLimiter(HostKind.MUSIC_BRAINZ)
        val mbBudget = DiscoveryBudget(minOf(budget.remaining(), 10))
        return enrich(
            items = snapshotItems,
            artists = snapshotArtists,
            ownedArtistNames = snapshotOwnedNames,
            corroboratedArtistNames = snapshotCorroboratedNames,
            alreadyEnrichedTracks = emptySet(),
            alreadyEnrichedArtistMbids = emptySet(),
            cache = cache,
            mbLimiter = mbLimiter,
            lbLimiter = limiter,
            mbBudget = mbBudget,
            lbBudget = budget,
            nowS = nowS
        ).toProviderOutput()
    }

    fun enrich(
        items: List<EntityDescriptor>,
        artists: List<ArtistDescriptor>,
        ownedArtistNames: Set<String>,
        corroboratedArtistNames: Set<String>,
        alreadyEnrichedTracks: Set<String>,
        alreadyEnrichedArtistMbids: Set<String>,
        cache: ApiCache,
        mbLimiter: HostLimiter,
        lbLimiter: HostLimiter,
        mbBudget: DiscoveryBudget,
        lbBudget: DiscoveryBudget,
        nowS: Long = ApiCache.nowSeconds()
    ): EnrichmentResult {
        if (!unmeteredCheck()) {
            return EnrichmentResult(
                skippedMetered = true,
                notes = listOf("skipped background metadata trickle on metered network")
            )
        }

        val selected = selectTrickleItems(items, alreadyEnrichedTracks, trickleLimit)
        if (selected.isEmpty()) return EnrichmentResult()

        var virtualClockMs = nowS * 1000L
        var mbLive = 0
        var lbLive = 0
        var cacheHits = 0
        val notes = ArrayList<String>()
        val mbSignals = SavedProviderSignals()
        val lbSignals = SavedProviderSignals()
        val doneTracks = ArrayList<String>()
        val doneArtistMbids = ArrayList<String>()

        fun nowMs(): Long = if (sleepOnWait) System.currentTimeMillis() else virtualClockMs

        fun executePolite(
            method: String,
            url: String,
            body: String?,
            limiter: HostLimiter,
            budget: DiscoveryBudget,
            isMb: Boolean
        ): HttpReply? {
            if (limiter.circuitState(nowMs().toULong()) == CircuitState.OPEN) {
                notes.add("circuit breaker open")
                return null
            }
            if (!budget.tryConsume()) {
                notes.add("enrichment budget exhausted")
                return null
            }
            while (true) {
                when (val outcome = limiter.tryAcquire(nowMs().toULong())) {
                    AcquireOutcome.Granted -> break
                    is AcquireOutcome.Wait -> {
                        val waitMs = outcome.waitMs.toLong().coerceAtLeast(1L)
                        if (sleepOnWait) Thread.sleep(waitMs.coerceAtMost(2_500L))
                        else virtualClockMs += waitMs
                    }
                    is AcquireOutcome.CircuitOpen -> {
                        notes.add("circuit breaker open")
                        return null
                    }
                }
            }
            var released = false
            try {
                val rb = Request.Builder()
                    .url(url)
                    .header("User-Agent", userAgent(appVersion))
                    .header("Accept", "application/json")
                if (method == "POST") {
                    rb.post((body ?: "{}").toRequestBody(JSON_MEDIA_TYPE))
                } else {
                    rb.get()
                }
                client.newCall(rb.build()).execute().use { resp ->
                    val reply = HttpReply(
                        status = resp.code,
                        body = resp.body?.string().orEmpty(),
                        retryAfter = resp.header("Retry-After"),
                        remaining = resp.header("X-RateLimit-Remaining"),
                        resetIn = resp.header("X-RateLimit-Reset-In")
                    )
                    limiter.releaseStatus(
                        nowMs().toULong(),
                        reply.status,
                        reply.retryAfter,
                        reply.remaining,
                        reply.resetIn
                    )
                    released = true
                    if (isMb) mbLive++ else lbLive++
                    return reply
                }
            } catch (e: Exception) {
                limiter.releaseNetworkError(nowMs().toULong())
                released = true
                if (isMb) mbLive++ else lbLive++
                notes.add("$url: ${e.message}")
                return null
            } finally {
                if (!released) limiter.releaseAborted()
            }
        }

        val recMbidToTracks = LinkedHashMap<String, MutableList<EntityDescriptor>>()
        val artistMbidToLocal = LinkedHashMap<String, Pair<String, String>>()
        val localArtistToMbid = LinkedHashMap<String, String>()
        val knownArtistNameToLocal = HashMap<String, String>()
        for (it in items) {
            if (it.localArtistId.isNotBlank() && it.artistName.isNotBlank()) {
                knownArtistNameToLocal.putIfAbsent(normalizeName(it.artistName), it.localArtistId)
            }
        }
        for (ar in artists) {
            if (ar.localArtistId.isNotBlank() && ar.name.isNotBlank()) {
                knownArtistNameToLocal.putIfAbsent(normalizeName(ar.name), ar.localArtistId)
            }
        }

        // ── Stage 1: MBID Resolution (90d positive / 30d negative) ───────────
        for (item in selected) {
            val normIsrc = normalizeIsrc(item.isrc)
            var definitive = false
            val resolved: ResolvedRecording? = if (normIsrc != null) {
                val url = "${musicBrainzBaseUrl.trimEnd('/')}/ws/2/isrc/${encodeSegment(normIsrc)}?inc=artist-credits&fmt=json"
                val fetch = runCatching {
                    cache.getOrFetch("mb/isrc", normIsrc, nowS) {
                        val reply = executePolite("GET", url, null, mbLimiter, mbBudget, isMb = true)
                            ?: throw IllegalStateException("mb isrc skipped")
                        when {
                            reply.status in 200..299 -> {
                                val parsed = parseMbIsrcResponse(reply.body)
                                if (parsed.isEmpty()) null else reply.body
                            }
                            reply.status == 404 -> null
                            else -> throw IllegalStateException("musicbrainz isrc HTTP ${reply.status}")
                        }
                    }
                }.getOrNull()
                if (fetch != null) {
                    definitive = true
                    if (fetch.fromCache) cacheHits++
                    when (val l = fetch.lookup) {
                        is CacheLookup.Hit -> parseMbIsrcResponse(l.body).firstOrNull()
                        else -> null
                    }
                } else null
            } else if (item.artistName.isNotBlank() && item.title.isNotBlank()) {
                val key = lbLookupCacheKey(item.artistName, item.title, item.albumTitle)
                val sb = StringBuilder("${listenBrainzBaseUrl.trimEnd('/')}/1/metadata/lookup/?")
                    .append("artist_name=").append(encodeParam(item.artistName.trim()))
                    .append("&recording_name=").append(encodeParam(item.title.trim()))
                if (item.albumTitle.isNotBlank()) {
                    sb.append("&release_name=").append(encodeParam(item.albumTitle.trim()))
                }
                val url = sb.toString()
                val fetch = runCatching {
                    cache.getOrFetch("lb/lookup", key, nowS) {
                        val reply = executePolite("GET", url, null, lbLimiter, lbBudget, isMb = false)
                            ?: throw IllegalStateException("lb lookup skipped")
                        when {
                            reply.status in 200..299 -> {
                                if (parseLbLookupResponse(reply.body) == null) null else reply.body
                            }
                            reply.status == 404 -> null
                            else -> throw IllegalStateException("listenbrainz lookup HTTP ${reply.status}")
                        }
                    }
                }.getOrNull()
                if (fetch != null) {
                    definitive = true
                    if (fetch.fromCache) cacheHits++
                    when (val l = fetch.lookup) {
                        is CacheLookup.Hit -> parseLbLookupResponse(l.body)
                        else -> null
                    }
                } else null
            } else {
                definitive = true
                null
            }

            // Only mark tracks as enriched on a definitive Hit or Miss (200/404);
            // transient failures (circuit open, budget exhausted, 5xx, network)
            // remain eligible for retry on the next trickle pass.
            if (!definitive) continue
            doneTracks.add(item.localTrackId)
            if (resolved != null) {
                recMbidToTracks.getOrPut(resolved.recordingMbid) { ArrayList() }.add(item)
                val firstArt = resolved.artistMbids.firstOrNull()
                if (!firstArt.isNullOrBlank() && item.localArtistId.isNotBlank()) {
                    artistMbidToLocal.putIfAbsent(firstArt, item.localArtistId to item.artistName)
                    localArtistToMbid.putIfAbsent(item.localArtistId, firstArt)
                }
            }
        }

        // ── Stage 2: Bulk Tags & Metadata via ListenBrainz v1 (30d per MBID) ─
        val uncachedRecs = ArrayList<String>()
        val recMetaJson = LinkedHashMap<String, JSONObject>()
        for (mbid in recMbidToTracks.keys) {
            when (val l = cache.get("lb/meta_rec", mbid, nowS)) {
                is CacheLookup.Hit -> {
                    cacheHits++
                    runCatching { JSONObject(l.body) }.getOrNull()?.let { recMetaJson[mbid] = it }
                }
                CacheLookup.Miss -> cacheHits++
                CacheLookup.Absent -> uncachedRecs.add(mbid)
            }
        }
        for (batch in splitBatches(uncachedRecs, LB_META_BATCH_SIZE)) {
            val payload = JSONObject()
                .put("recording_mbids", JSONArray(batch))
                .put("inc", "artist tag release")
                .toString()
            val url = "${listenBrainzBaseUrl.trimEnd('/')}/1/metadata/recording/"
            val reply = executePolite("POST", url, payload, lbLimiter, lbBudget, isMb = false) ?: break
            if (reply.status in 200..299) {
                val split = splitLbRecordingMetadataResponse(reply.body)
                for (mbid in batch) {
                    val entry = split[mbid]
                    if (entry != null) {
                        cache.put("lb/meta_rec", mbid, entry.toString(), nowS)
                        recMetaJson[mbid] = entry
                    } else {
                        cache.putMiss("lb/meta_rec", mbid, nowS)
                    }
                }
            } else {
                notes.add("listenbrainz metadata/recording HTTP ${reply.status}")
            }
        }
        for ((mbid, entry) in recMetaJson) {
            val tracks = recMbidToTracks[mbid] ?: continue
            val tagObj = entry.optJSONObject("tag")
            val recTags = parseTagArray(tagObj?.optJSONArray("recording"), 1.0f)
            val rgTags = parseTagArray(tagObj?.optJSONArray("release_group"), 0.90f)
            val artTags = parseTagArray(tagObj?.optJSONArray("artist"), 0.85f)
            val mergedTrackTags = mergeWeightedTags(recTags, rgTags)
            val artistsArr = entry.optJSONObject("artist")?.optJSONArray("artists")
            val firstArtistMbid = if (artistsArr != null && artistsArr.length() > 0) {
                artistsArr.optJSONObject(0)?.optString("artist_mbid")?.trim().orEmpty()
            } else ""
            for (trk in tracks) {
                if (mergedTrackTags.isNotEmpty() && trk.localTrackId.isNotBlank()) {
                    lbSignals.entityTags.add(
                        SavedEntityTags(SavedEntityRef.Track(trk.localTrackId), ArrayList(mergedTrackTags))
                    )
                }
                if (artTags.isNotEmpty() && trk.localArtistId.isNotBlank()) {
                    lbSignals.entityTags.add(
                        SavedEntityTags(SavedEntityRef.Artist(trk.localArtistId), ArrayList(artTags))
                    )
                }
                if (firstArtistMbid.isNotBlank() && trk.localArtistId.isNotBlank()) {
                    artistMbidToLocal.putIfAbsent(firstArtistMbid, trk.localArtistId to trk.artistName)
                    localArtistToMbid.putIfAbsent(trk.localArtistId, firstArtistMbid)
                }
            }
        }

        val uncachedArtists = ArrayList<String>()
        val artMetaJson = LinkedHashMap<String, JSONObject>()
        for (mbid in artistMbidToLocal.keys) {
            when (val l = cache.get("lb/meta_artist", mbid, nowS)) {
                is CacheLookup.Hit -> {
                    cacheHits++
                    runCatching { JSONObject(l.body) }.getOrNull()?.let { artMetaJson[mbid] = it }
                }
                CacheLookup.Miss -> cacheHits++
                CacheLookup.Absent -> uncachedArtists.add(mbid)
            }
        }
        for (batch in splitBatches(uncachedArtists, LB_META_BATCH_SIZE)) {
            val payload = JSONObject()
                .put("artist_mbids", JSONArray(batch))
                .put("inc", "tag")
                .toString()
            val url = "${listenBrainzBaseUrl.trimEnd('/')}/1/metadata/artist/"
            val reply = executePolite("POST", url, payload, lbLimiter, lbBudget, isMb = false) ?: break
            if (reply.status in 200..299) {
                val split = splitLbArtistMetadataResponse(reply.body)
                for (mbid in batch) {
                    val entry = split[mbid]
                    if (entry != null) {
                        cache.put("lb/meta_artist", mbid, entry.toString(), nowS)
                        artMetaJson[mbid] = entry
                    } else {
                        cache.putMiss("lb/meta_artist", mbid, nowS)
                    }
                }
            } else {
                notes.add("listenbrainz metadata/artist HTTP ${reply.status}")
            }
        }
        for ((mbid, entry) in artMetaJson) {
            val (localAid, _) = artistMbidToLocal[mbid] ?: continue
            val arr = entry.optJSONObject("tag")?.optJSONArray("artist") ?: entry.optJSONArray("tags")
            val tags = parseTagArray(arr, 1.0f)
            if (tags.isNotEmpty() && localAid.isNotBlank()) {
                lbSignals.entityTags.add(SavedEntityTags(SavedEntityRef.Artist(localAid), ArrayList(tags)))
            }
        }

        val leadEdges = ArrayList<RawArtistLeadEdge>()

        // ── Stage 3: Selective MusicBrainz Artist/Label Relations (2–5/session) ──
        val relTargets = selectArtistRelationTargets(
            artists, localArtistToMbid, alreadyEnrichedArtistMbids, artistRelationsLimit
        )
        for ((arDesc, artMbid) in relTargets) {
            val url = "${musicBrainzBaseUrl.trimEnd('/')}/ws/2/artist/${encodeSegment(artMbid)}?inc=tags+artist-rels+label-rels&fmt=json"
            val fetch = runCatching {
                cache.getOrFetch("mb/artist", artMbid, nowS) {
                    val reply = executePolite("GET", url, null, mbLimiter, mbBudget, isMb = true)
                        ?: throw IllegalStateException("mb artist skipped")
                    when {
                        reply.status in 200..299 -> {
                            JSONObject(reply.body)
                            reply.body
                        }
                        reply.status == 404 -> null
                        else -> throw IllegalStateException("musicbrainz artist HTTP ${reply.status}")
                    }
                }
            }.getOrNull() ?: continue
            if (fetch.fromCache) cacheHits++
            val body = (fetch.lookup as? CacheLookup.Hit)?.body ?: continue
            val parsed = runCatching { parseMbArtistRelations(body) }.getOrNull() ?: continue
            doneArtistMbids.add(artMbid)
            if (parsed.tags.isNotEmpty() && arDesc.localArtistId.isNotBlank()) {
                mbSignals.entityTags.add(
                    SavedEntityTags(SavedEntityRef.Artist(arDesc.localArtistId), ArrayList(parsed.tags))
                )
            }
            mbSignals.labels.addAll(parsed.labels)
            for (rel in parsed.artistRelations) {
                val via = arDesc.name.ifBlank { null }
                if (arDesc.localArtistId.isNotBlank()) {
                    mbSignals.credits.add(
                        SavedCredit(
                            target = SavedEntityRef.Artist(arDesc.localArtistId),
                            personName = rel.relatedName,
                            role = rel.role,
                            viaArtistName = via
                        )
                    )
                    // On forward relations (solo artist -> band), also attach the
                    // bridging person onto the seed artist so taste engine credits match.
                    val bridge = rel.bridgingPerson
                    if (!bridge.isNullOrBlank() && !bridge.equals(rel.relatedName, ignoreCase = true)) {
                        mbSignals.credits.add(
                            SavedCredit(
                                target = SavedEntityRef.Artist(arDesc.localArtistId),
                                personName = bridge,
                                role = rel.role,
                                viaArtistName = via
                            )
                        )
                    }
                }
                if (rel.isArtistLead) {
                    leadEdges.add(
                        RawArtistLeadEdge(
                            candidateMbid = rel.relatedMbid,
                            candidateName = rel.relatedName,
                            seedLocalArtistId = arDesc.localArtistId,
                            seedArtistName = arDesc.name,
                            score = 0.78f,
                            provider = PROVIDER_MUSICBRAINZ,
                            viaBandMember = rel.bridgingPerson ?: via
                        )
                    )
                }
            }
        }

        // ── Stage 4: Batch Co-Listen Similarity via ListenBrainz Labs (14d) ──
        fun postLabsWithFallback(
            endpoint: String,
            activeAlgos: MutableList<String>,
            buildBody: (String) -> String
        ): Pair<String, String>? {
            val tried = HashSet<String>()
            var discoveredOnce = false
            var idx = 0
            while (idx < activeAlgos.size) {
                val algo = activeAlgos[idx++]
                if (!tried.add(algo)) continue
                val url = "${listenBrainzLabsBaseUrl.trimEnd('/')}/$endpoint"
                val reply = executePolite("POST", url, buildBody(algo), lbLimiter, lbBudget, isMb = false)
                    ?: return null
                when {
                    reply.status in 200..299 -> {
                        if (activeAlgos.firstOrNull() != algo) {
                            activeAlgos.remove(algo)
                            activeAlgos.add(0, algo)
                        }
                        return algo to reply.body
                    }
                    reply.status == 400 -> {
                        var found = extractLabsAlgorithms(reply.body)
                        if (found.isEmpty() && !discoveredOnce) {
                            discoveredOnce = true
                            val probe = executePolite("GET", url, null, lbLimiter, lbBudget, isMb = false)
                            if (probe != null) found = extractLabsAlgorithms(probe.body)
                        }
                        var insertAt = idx
                        for (cand in found) {
                            if (cand !in tried && cand !in activeAlgos) {
                                activeAlgos.add(insertAt++, cand)
                            }
                        }
                    }
                    else -> {
                        notes.add("listenbrainz labs $endpoint HTTP ${reply.status}")
                        return null
                    }
                }
            }
            notes.add("listenbrainz labs $endpoint: no active algorithm accepted (soft-failed)")
            return null
        }

        // Similar artists
        val uncachedSimArt = ArrayList<String>()
        val simArtResults = LinkedHashMap<String, List<SimilarArtistHit>>()
        for (mbid in artistMbidToLocal.keys) {
            when (val l = cache.get("lb/sim_artists", mbid, nowS)) {
                is CacheLookup.Hit -> {
                    cacheHits++
                    simArtResults[mbid] = parseCachedSimilarArtists(l.body)
                }
                CacheLookup.Miss -> cacheHits++
                CacheLookup.Absent -> uncachedSimArt.add(mbid)
            }
        }
        val artAlgoCacheKey = lbLabsActiveAlgorithmCacheKey("similar-artists/json")
        val artAlgos = ArrayList<String>()
        (cache.get("lb/sim_artists", artAlgoCacheKey, nowS) as? CacheLookup.Hit)
            ?.body?.trim()?.takeIf { it.isNotBlank() }?.let { artAlgos.add(it) }
        for (a in DEFAULT_SIMILAR_ARTISTS_ALGORITHMS) if (a !in artAlgos) artAlgos.add(a)
        for (batch in splitBatches(uncachedSimArt, LB_SIMILAR_BATCH_SIZE)) {
            val (acceptedAlgo, replyBody) = postLabsWithFallback("similar-artists/json", artAlgos) { algo ->
                JSONArray().put(
                    JSONObject()
                        .put("artist_mbids", JSONArray(batch))
                        .put("algorithm", algo)
                ).toString()
            } ?: continue
            cache.put("lb/sim_artists", artAlgoCacheKey, acceptedAlgo, nowS)
            val isEmptyArr = runCatching { JSONArray(replyBody).length() == 0 }.getOrDefault(false)
            val parsed = parseLbSimilarArtistsResponse(replyBody, batch)
            val safeToNegCache = parsed.isNotEmpty() || isEmptyArr
            for (mbid in batch) {
                val hits = parsed[mbid]
                if (hits != null) {
                    cache.put("lb/sim_artists", mbid, serializeSimilarArtists(hits), nowS)
                    simArtResults[mbid] = hits
                } else if (safeToNegCache) {
                    cache.putMiss("lb/sim_artists", mbid, nowS)
                }
            }
        }
        for ((seedMbid, hits) in simArtResults) {
            val (seedLocalAid, seedName) = artistMbidToLocal[seedMbid] ?: continue
            for (hit in hits) {
                val knownCand = knownArtistNameToLocal[normalizeName(hit.name)]
                if (knownCand != null && knownCand != seedLocalAid) {
                    lbSignals.similarityEdges.add(
                        SavedSimilarity(
                            seed = SavedEntityRef.Artist(seedLocalAid),
                            candidate = SavedEntityRef.Artist(knownCand),
                            weight = hit.score,
                            kind = "co_listen"
                        )
                    )
                }
                leadEdges.add(
                    RawArtistLeadEdge(
                        candidateMbid = hit.artistMbid,
                        candidateName = hit.name,
                        seedLocalArtistId = seedLocalAid,
                        seedArtistName = seedName,
                        score = hit.score,
                        provider = PROVIDER_LISTENBRAINZ
                    )
                )
            }
        }

        // Similar recordings
        val uncachedSimRec = ArrayList<String>()
        val simRecResults = LinkedHashMap<String, List<SimilarRecordingHit>>()
        for (mbid in recMbidToTracks.keys) {
            when (val l = cache.get("lb/sim_recordings", mbid, nowS)) {
                is CacheLookup.Hit -> {
                    cacheHits++
                    simRecResults[mbid] = parseCachedSimilarRecordings(l.body)
                }
                CacheLookup.Miss -> cacheHits++
                CacheLookup.Absent -> uncachedSimRec.add(mbid)
            }
        }
        val recAlgoCacheKey = lbLabsActiveAlgorithmCacheKey("similar-recordings/json")
        val recAlgos = ArrayList<String>()
        (cache.get("lb/sim_recordings", recAlgoCacheKey, nowS) as? CacheLookup.Hit)
            ?.body?.trim()?.takeIf { it.isNotBlank() }?.let { recAlgos.add(it) }
        for (a in DEFAULT_SIMILAR_RECORDINGS_ALGORITHMS) if (a !in recAlgos) recAlgos.add(a)
        for (batch in splitBatches(uncachedSimRec, LB_SIMILAR_BATCH_SIZE)) {
            val (acceptedAlgo, replyBody) = postLabsWithFallback("similar-recordings/json", recAlgos) { algo ->
                JSONArray().put(
                    JSONObject()
                        .put("recording_mbids", JSONArray(batch))
                        .put("algorithm", algo)
                ).toString()
            } ?: continue
            cache.put("lb/sim_recordings", recAlgoCacheKey, acceptedAlgo, nowS)
            val isEmptyArr = runCatching { JSONArray(replyBody).length() == 0 }.getOrDefault(false)
            val parsed = parseLbSimilarRecordingsResponse(replyBody, batch)
            val safeToNegCache = parsed.isNotEmpty() || isEmptyArr
            for (mbid in batch) {
                val hits = parsed[mbid]
                if (hits != null) {
                    cache.put("lb/sim_recordings", mbid, serializeSimilarRecordings(hits), nowS)
                    simRecResults[mbid] = hits
                } else if (safeToNegCache) {
                    cache.putMiss("lb/sim_recordings", mbid, nowS)
                }
            }
        }
        for ((seedRecMbid, hits) in simRecResults) {
            val firstSeed = recMbidToTracks[seedRecMbid]?.firstOrNull() ?: continue
            for (hit in hits) {
                if (hit.artistName.isNotBlank()) {
                    leadEdges.add(
                        RawArtistLeadEdge(
                            candidateMbid = hit.artistMbid,
                            candidateName = hit.artistName,
                            seedLocalArtistId = firstSeed.localArtistId,
                            seedArtistName = firstSeed.artistName,
                            score = hit.score * 0.90f,
                            provider = PROVIDER_LISTENBRAINZ
                        )
                    )
                }
            }
        }

        // ── Stage 5: Multi-Seed Triangulation (top 3–5 unowned leads) ────────
        val leads = triangulateArtistLeads(
            leadEdges,
            ownedArtistNames,
            corroboratedArtistNames,
            maxArtistLeads
        )

        cache.flush()
        return EnrichmentResult(
            musicBrainzSignals = mbSignals,
            listenBrainzSignals = lbSignals,
            artistLeads = leads,
            enrichedTrackIds = doneTracks,
            enrichedArtistMbids = doneArtistMbids,
            mbLiveCalls = mbLive,
            lbLiveCalls = lbLive,
            cacheHits = cacheHits,
            skippedMetered = false,
            notes = notes
        )
    }

    private data class ParsedArtistRelation(
        val relatedMbid: String,
        val relatedName: String,
        val role: String,
        val isArtistLead: Boolean,
        val bridgingPerson: String?
    )

    private data class ParsedMbArtistRelations(
        val tags: List<SavedWeightedTag>,
        val artistRelations: List<ParsedArtistRelation>,
        val labels: List<SavedLabelMeta>
    )

    private fun parseMbArtistRelations(jsonStr: String): ParsedMbArtistRelations {
        val v = JSONObject(jsonStr)
        val artistMbid = v.optString("id").trim()
        val artistName = v.optString("name").trim()
        val tags = parseTagArray(v.optJSONArray("tags"), 1.0f)
        val artistRels = ArrayList<ParsedArtistRelation>()
        val seenRel = HashSet<Pair<String, String>>()
        val labels = ArrayList<SavedLabelMeta>()
        val seenLabels = HashSet<String>()

        val rels = v.optJSONArray("relations")
        if (rels != null) for (i in 0 until rels.length()) {
            val rel = rels.optJSONObject(i) ?: continue
            val targetType = rel.optString("target-type").trim().lowercase()
            val relType = rel.optString("type").trim().lowercase()
            val direction = rel.optString("direction").trim().lowercase()

            if (targetType == "artist" || (targetType.isBlank() && rel.has("artist"))) {
                val role = mapMbArtistRelType(relType) ?: continue
                val target = rel.optJSONObject("artist") ?: continue
                val relName = target.optString("name").trim()
                val relMbid = target.optString("id").trim()
                if (relName.isBlank() || relMbid == artistMbid) continue
                val isLead = (relType == "member of band" && (direction == "forward" || direction == "backward")) ||
                    (relType == "founder" && (direction == "forward" || direction == "backward")) ||
                    relType == "collaboration" ||
                    relType == "subgroup"
                val bridgingPerson = when {
                    (relType == "member of band" || relType == "founder") && direction == "backward" -> relName
                    relType == "member of band" || relType == "founder" ||
                        relType == "collaboration" || relType == "subgroup" -> artistName.ifBlank { null }
                    else -> null
                }
                if (seenRel.add(relName.lowercase() to role)) {
                    artistRels.add(ParsedArtistRelation(relMbid, relName, role, isLead, bridgingPerson))
                }
            } else if (targetType == "label" || (targetType.isBlank() && rel.has("label"))) {
                val lbl = rel.optJSONObject("label") ?: continue
                val labelName = lbl.optString("name").trim()
                if (labelName.isBlank()) continue
                val disambig = lbl.optString("disambiguation").trim()
                val explicitParent = lbl.optString("parent_group").trim().ifBlank { null }
                val parentGroup = explicitParent ?: when {
                    disambig.isNotBlank() && isConglomerateName(disambig) -> disambig
                    relType in setOf("imprint", "label ownership", "holding", "parent") &&
                        isConglomerateName(labelName) -> labelName
                    else -> null
                }
                val isCong = if (isConglomerateName(labelName) ||
                    (parentGroup != null && isConglomerateName(parentGroup))
                ) true else null
                if (seenLabels.add(labelName.lowercase())) {
                    labels.add(
                        SavedLabelMeta(
                            labelKey = labelName,
                            totalReleases = null,
                            parentGroup = parentGroup,
                            isConglomerate = isCong
                        )
                    )
                }
            }
        }
        return ParsedMbArtistRelations(tags, artistRels, labels)
    }

    companion object {
        const val PROVIDER_MUSICBRAINZ = "musicbrainz"
        const val PROVIDER_LISTENBRAINZ = "listenbrainz"

        const val MUSICBRAINZ_BASE_URL = "https://musicbrainz.org"
        const val LISTENBRAINZ_BASE_URL = "https://api.listenbrainz.org"
        const val LISTENBRAINZ_LABS_BASE_URL = "https://labs.api.listenbrainz.org"
        const val PROJECT_CONTACT_URL = "https://github.com/trijpstra-fourlights/resonance"

        const val LB_META_BATCH_SIZE = 50
        const val LB_META_MAX_BATCH_SIZE = 100
        const val LB_SIMILAR_BATCH_SIZE = 25
        const val MB_ARTIST_RELATIONS_PER_SESSION = 4
        const val TRICKLE_ITEMS_PER_SESSION = 8
        const val TRICKLE_INTERVAL_S = 30L * 60L
        const val MAX_ARTIST_LEADS_PER_REFRESH = 4
        const val MAX_ARTIST_LEADS_HARD_CAP = 5
        const val MAX_TAGS_PER_ENTITY = 12

        private const val TRIANGULATION_MULTI_SEED_BOOST = 0.55f
        private const val TRIANGULATION_CORROBORATION_BOOST = 0.45f

        val DEFAULT_SIMILAR_ARTISTS_ALGORITHMS = listOf(
            "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30",
            "session_based_days_9000_session_300_contribution_5_threshold_15_limit_50_skip_30",
            "session_based_days_1825_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30"
        )

        val DEFAULT_SIMILAR_RECORDINGS_ALGORITHMS = listOf(
            "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30",
            "session_based_days_9000_session_300_contribution_5_threshold_15_limit_50_skip_30",
            "session_based_days_1825_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30"
        )

        private val JSON_MEDIA_TYPE = "application/json; charset=utf-8".toMediaType()

        private val CONGLOMERATE_HINTS = listOf(
            "universal music", "universal records", "sony music", "sony classical", "sony bmg",
            "warner music", "warner bros", "warner records", "warner classics",
            "emi", "bmg", "decca", "polydor", "parlophone", "capitol", "columbia",
            "atlantic", "virgin", "rca", "rhino", "legacy", "interscope",
            "distrokid", "tunecore", "cd baby", "cdbaby", "awal"
        )

        fun defaultHttpClient(): OkHttpClient = OkHttpClient.Builder()
            .connectTimeout(12, TimeUnit.SECONDS)
            .readTimeout(20, TimeUnit.SECONDS)
            .build()

        fun userAgent(version: String = BUILD_VERSION): String {
            val v = version.trim().ifBlank { "0.0.0" }
            return "Resonance/$v (+$PROJECT_CONTACT_URL)"
        }

        /** True only when Android's active network is unmetered (e.g. Wi-Fi). */
        fun isUnmeteredNetwork(context: Context): Boolean {
            val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
                ?: return false
            val net = cm.activeNetwork ?: return false
            val caps = cm.getNetworkCapabilities(net) ?: return false
            return caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
                caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) &&
                !cm.isActiveNetworkMetered
        }

        fun normalizeIsrc(raw: String): String? {
            val cleaned = buildString {
                for (c in raw) if (c.isLetterOrDigit()) append(c.uppercaseChar())
            }
            return if (cleaned.length == 12) cleaned else null
        }

        fun normalizeName(raw: String): String =
            raw.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ").lowercase()

        fun lbLookupCacheKey(artist: String, recording: String, release: String): String =
            "${normalizeName(artist)}|${normalizeName(recording)}|${normalizeName(release)}"

        fun lbLabsActiveAlgorithmCacheKey(endpoint: String): String =
            "_active_algorithm:${endpoint.trimStart('/')}"

        fun splitBatches(items: List<String>, batchSize: Int): List<List<String>> {
            val size = batchSize.coerceIn(1, LB_META_MAX_BATCH_SIZE)
            val deduped = items.map { it.trim() }.filter { it.isNotEmpty() }.distinct()
            return deduped.chunked(size)
        }

        fun selectTrickleItems(
            items: List<EntityDescriptor>,
            alreadyEnriched: Set<String>,
            limit: Int
        ): List<EntityDescriptor> {
            if (limit <= 0 || items.isEmpty()) return emptyList()
            val withIsrc = ArrayList<EntityDescriptor>()
            val withoutIsrc = ArrayList<EntityDescriptor>()
            val seen = HashSet<String>()
            for (item in items) {
                val id = item.localTrackId.trim()
                if (id.isEmpty() || id in alreadyEnriched || !seen.add(id)) continue
                if (normalizeIsrc(item.isrc) != null) withIsrc.add(item)
                else if (item.artistName.isNotBlank() && item.title.isNotBlank()) withoutIsrc.add(item)
            }
            return (withIsrc + withoutIsrc).take(limit)
        }

        fun selectArtistRelationTargets(
            artists: List<ArtistDescriptor>,
            mbidByLocalArtist: Map<String, String>,
            alreadyEnrichedMbids: Set<String>,
            limit: Int
        ): List<Pair<ArtistDescriptor, String>> {
            if (limit <= 0) return emptyList()
            val out = ArrayList<Pair<ArtistDescriptor, String>>()
            val seen = HashSet<String>()
            for (ar in artists) {
                if (out.size >= limit) break
                val mbid = mbidByLocalArtist[ar.localArtistId]?.trim().orEmpty()
                if (mbid.isBlank() || mbid in alreadyEnrichedMbids || !seen.add(mbid)) continue
                out.add(ar to mbid)
            }
            return out
        }

        fun descriptorsFromCatalog(cat: Catalog): Triple<List<EntityDescriptor>, List<ArtistDescriptor>, Set<String>> {
            val items = ArrayList<EntityDescriptor>()
            val seenTracks = HashSet<String>()
            val artists = ArrayList<ArtistDescriptor>()
            val seenArtists = HashSet<String>()
            val ownedNames = HashSet<String>()
            for (s in cat.songs) {
                if (!s.inLibrary) continue
                if (s.artist.isNotBlank()) ownedNames.add(s.artist)
                if (s.artistQid.isNotBlank() && seenArtists.add(s.artistQid)) {
                    artists.add(ArtistDescriptor(s.artistQid, s.artist))
                }
                if (s.qid.isNotBlank() && seenTracks.add(s.qid)) {
                    items.add(
                        EntityDescriptor(
                            localTrackId = s.qid,
                            localArtistId = s.artistQid,
                            localAlbumId = s.albumQid,
                            artistName = s.artist,
                            title = s.title,
                            albumTitle = s.album,
                            isrc = s.isrc
                        )
                    )
                }
            }
            for (k in cat.savedAlbumKeys()) {
                val meta = cat.albumMeta(k) ?: continue
                if (meta.artist.isNotBlank()) ownedNames.add(meta.artist)
                if (meta.artistQid.isNotBlank() && seenArtists.add(meta.artistQid)) {
                    artists.add(ArtistDescriptor(meta.artistQid, meta.artist))
                }
            }
            for (k in cat.followedArtistKeys()) {
                val meta = cat.artistMeta(k) ?: continue
                if (meta.name.isNotBlank()) ownedNames.add(meta.name)
                if (meta.qid.isNotBlank() && seenArtists.add(meta.qid)) {
                    artists.add(ArtistDescriptor(meta.qid, meta.name))
                }
            }
            return Triple(items, artists, ownedNames)
        }

        fun parseMbIsrcResponse(jsonStr: String): List<ResolvedRecording> {
            val v = runCatching { JSONObject(jsonStr) }.getOrNull() ?: return emptyList()
            val recs = v.optJSONArray("recordings") ?: return emptyList()
            val out = ArrayList<ResolvedRecording>()
            for (i in 0 until recs.length()) {
                val rec = recs.optJSONObject(i) ?: continue
                val id = rec.optString("id").trim()
                if (id.isBlank()) continue
                val title = rec.optString("title").trim()
                val artMbids = ArrayList<String>()
                val artNames = ArrayList<String>()
                val credits = rec.optJSONArray("artist-credit")
                if (credits != null) for (j in 0 until credits.length()) {
                    val cr = credits.optJSONObject(j) ?: continue
                    val art = cr.optJSONObject("artist") ?: continue
                    val aid = art.optString("id").trim()
                    if (aid.isNotBlank() && aid !in artMbids) artMbids.add(aid)
                    val aname = art.optString("name").trim().ifBlank { cr.optString("name").trim() }
                    if (aname.isNotBlank() && aname !in artNames) artNames.add(aname)
                }
                out.add(ResolvedRecording(id, title, artMbids, artNames))
            }
            return out
        }

        fun parseLbLookupResponse(jsonStr: String): ResolvedRecording? {
            val v = runCatching { JSONObject(jsonStr) }.getOrNull() ?: return null
            val recMbid = v.optString("recording_mbid").trim()
            if (recMbid.isBlank()) return null
            val artMbids = ArrayList<String>()
            val arr = v.optJSONArray("artist_mbids")
            if (arr != null) for (i in 0 until arr.length()) {
                val id = arr.optString(i).trim()
                if (id.isNotBlank()) artMbids.add(id)
            }
            val creditName = v.optString("artist_credit_name").trim()
            return ResolvedRecording(
                recordingMbid = recMbid,
                title = v.optString("recording_name").trim(),
                artistMbids = artMbids,
                artistNames = if (creditName.isNotBlank()) listOf(creditName) else emptyList(),
                releaseMbid = v.optString("release_mbid").trim().ifBlank { null }
            )
        }

        fun splitLbRecordingMetadataResponse(jsonStr: String): Map<String, JSONObject> {
            val v = runCatching { JSONObject(jsonStr) }.getOrNull() ?: return emptyMap()
            val out = LinkedHashMap<String, JSONObject>()
            for (k in v.keys()) {
                val entry = v.optJSONObject(k) ?: continue
                if (k.isNotBlank()) out[k.trim()] = entry
            }
            return out
        }

        fun splitLbArtistMetadataResponse(jsonStr: String): Map<String, JSONObject> {
            val trimmed = jsonStr.trim()
            val out = LinkedHashMap<String, JSONObject>()
            if (trimmed.startsWith("[")) {
                val arr = runCatching { JSONArray(trimmed) }.getOrNull() ?: return emptyMap()
                for (i in 0 until arr.length()) {
                    val entry = arr.optJSONObject(i) ?: continue
                    val mbid = entry.optString("artist_mbid").trim()
                    if (mbid.isNotBlank()) out[mbid] = entry
                }
            } else {
                val obj = runCatching { JSONObject(trimmed) }.getOrNull() ?: return emptyMap()
                for (k in obj.keys()) {
                    val entry = obj.optJSONObject(k) ?: continue
                    if (k.isNotBlank()) out[k.trim()] = entry
                }
            }
            return out
        }

        fun extractLabsAlgorithms(body: String): List<String> {
            val regex = Regex("session_based_days_[A-Za-z0-9_-]+")
            return regex.findAll(body).map { it.value }.distinct().toList()
        }

        fun parseLbSimilarArtistsResponse(
            jsonStr: String,
            requestedSeeds: List<String>
        ): Map<String, List<SimilarArtistHit>> {
            val arr = runCatching { JSONArray(jsonStr) }.getOrNull() ?: return emptyMap()
            val singleSeed = if (requestedSeeds.size == 1) requestedSeeds[0] else null
            val perSeed = LinkedHashMap<String, MutableList<SimilarArtistHit>>()
            for (i in 0 until arr.length()) {
                val row = arr.optJSONObject(i) ?: continue
                val children = row.optJSONArray("similar_artists")
                if (children != null) {
                    val seed = row.optString("artist_mbid").trim()
                        .ifBlank { row.optString("reference_mbid").trim() }
                        .ifBlank { singleSeed.orEmpty() }
                    if (seed.isBlank()) continue
                    val bucket = perSeed.getOrPut(seed) { ArrayList() }
                    for (j in 0 until children.length()) {
                        parseSimilarArtistItem(children.optJSONObject(j) ?: continue, seed)?.let(bucket::add)
                    }
                    continue
                }
                val seed = row.optString("reference_mbid").trim()
                    .ifBlank { row.optString("seed_artist_mbid").trim() }
                    .ifBlank { row.optString("seed_mbid").trim() }
                    .ifBlank { singleSeed.orEmpty() }
                if (seed.isBlank()) continue
                parseSimilarArtistItem(row, seed)?.let {
                    perSeed.getOrPut(seed) { ArrayList() }.add(it)
                }
            }
            return perSeed.mapValues { (_, list) -> normalizeArtistHits(list) }
        }

        fun parseLbSimilarRecordingsResponse(
            jsonStr: String,
            requestedSeeds: List<String>
        ): Map<String, List<SimilarRecordingHit>> {
            val arr = runCatching { JSONArray(jsonStr) }.getOrNull() ?: return emptyMap()
            val singleSeed = if (requestedSeeds.size == 1) requestedSeeds[0] else null
            val perSeed = LinkedHashMap<String, MutableList<SimilarRecordingHit>>()
            for (i in 0 until arr.length()) {
                val row = arr.optJSONObject(i) ?: continue
                val children = row.optJSONArray("similar_recordings")
                if (children != null) {
                    val seed = row.optString("recording_mbid").trim()
                        .ifBlank { row.optString("reference_mbid").trim() }
                        .ifBlank { singleSeed.orEmpty() }
                    if (seed.isBlank()) continue
                    val bucket = perSeed.getOrPut(seed) { ArrayList() }
                    for (j in 0 until children.length()) {
                        parseSimilarRecordingItem(children.optJSONObject(j) ?: continue, seed)?.let(bucket::add)
                    }
                    continue
                }
                val seed = row.optString("reference_mbid").trim()
                    .ifBlank { row.optString("seed_recording_mbid").trim() }
                    .ifBlank { row.optString("seed_mbid").trim() }
                    .ifBlank { singleSeed.orEmpty() }
                if (seed.isBlank()) continue
                parseSimilarRecordingItem(row, seed)?.let {
                    perSeed.getOrPut(seed) { ArrayList() }.add(it)
                }
            }
            return perSeed.mapValues { (_, list) -> normalizeRecordingHits(list) }
        }

        fun triangulateArtistLeads(
            edges: List<RawArtistLeadEdge>,
            ownedArtistNames: Set<String>,
            corroboratedArtistNames: Set<String>,
            maxLeads: Int = MAX_ARTIST_LEADS_PER_REFRESH
        ): List<ArtistLead> {
            if (maxLeads <= 0 || edges.isEmpty()) return emptyList()
            val ownedNorm = ownedArtistNames.mapTo(HashSet()) { normalizeName(it) }
            val corrobNorm = corroboratedArtistNames.mapTo(HashSet()) { normalizeName(it) }

            class Acc(
                var mbid: String,
                val name: String,
                val seedIds: MutableList<String> = ArrayList(),
                val seedNames: MutableList<String> = ArrayList(),
                val providers: MutableList<String> = ArrayList(),
                var scoreSum: Float = 0f,
                var maxScore: Float = 0f,
                var viaBandMember: String? = null
            )

            val buckets = LinkedHashMap<String, Acc>()
            for (edge in edges) {
                val name = edge.candidateName.trim()
                val norm = normalizeName(name)
                if (norm.isBlank() || norm in ownedNorm) continue
                val w = edge.score.coerceIn(0f, 1f)
                if (!w.isFinite() || w <= 0f) continue
                val acc = buckets.getOrPut(norm) { Acc(edge.candidateMbid.trim(), name) }
                if (acc.mbid.isBlank() && edge.candidateMbid.isNotBlank()) acc.mbid = edge.candidateMbid.trim()
                val sid = edge.seedLocalArtistId.trim()
                if (sid.isNotBlank() && sid !in acc.seedIds) acc.seedIds.add(sid)
                val sname = edge.seedArtistName.trim()
                if (sname.isNotBlank() && acc.seedNames.none { it.equals(sname, ignoreCase = true) }) {
                    acc.seedNames.add(sname)
                }
                val prov = edge.provider.trim()
                if (prov.isNotBlank() && prov !in acc.providers) acc.providers.add(prov)
                if (acc.viaBandMember == null && !edge.viaBandMember.isNullOrBlank()) {
                    acc.viaBandMember = edge.viaBandMember.trim()
                }
                acc.scoreSum += w
                if (w > acc.maxScore) acc.maxScore = w
            }

            return buckets.entries.map { (norm, acc) ->
                val seedCount = maxOf(acc.seedIds.size, acc.seedNames.size, 1)
                val extraSeeds = (seedCount - 1).coerceIn(0, 4).toFloat()
                val providerCount = acc.providers.size + if (norm in corrobNorm) 1 else 0
                val multiProvider = providerCount >= 2
                val triangulated = seedCount >= 2 || multiProvider
                val combined = acc.maxScore +
                    0.25f * (acc.scoreSum - acc.maxScore).coerceAtMost(2f) +
                    extraSeeds * TRIANGULATION_MULTI_SEED_BOOST +
                    if (multiProvider) TRIANGULATION_CORROBORATION_BOOST else 0f
                triangulated to ArtistLead(
                    artistMbid = acc.mbid,
                    artistName = acc.name,
                    seedLocalArtistIds = acc.seedIds,
                    seedArtistNames = acc.seedNames,
                    providers = acc.providers,
                    maxScore = acc.maxScore,
                    combinedScore = combined,
                    seedCount = seedCount,
                    viaBandMember = acc.viaBandMember
                )
            }
                .sortedWith(
                    compareByDescending<Pair<Boolean, ArtistLead>> { it.first }
                        .thenByDescending { it.second.combinedScore }
                        .thenByDescending { it.second.seedCount }
                        .thenBy { it.second.artistName }
                )
                .take(maxLeads)
                .map { it.second }
        }

        private fun parseSimilarArtistItem(v: JSONObject, seedMbid: String): SimilarArtistHit? {
            val mbid = v.optString("similar_artist_mbid").trim()
                .ifBlank { v.optString("artist_mbid").trim() }
            if (mbid.isBlank() || mbid == seedMbid) return null
            val name = v.optString("name").trim().ifBlank { v.optString("artist_name").trim() }
            if (name.isBlank()) return null
            val score = v.optDouble("score", 0.5).toFloat()
            if (!score.isFinite() || score <= 0f) return null
            return SimilarArtistHit(mbid, name, score)
        }

        private fun parseSimilarRecordingItem(v: JSONObject, seedMbid: String): SimilarRecordingHit? {
            val recMbid = v.optString("similar_recording_mbid").trim()
                .ifBlank { v.optString("recording_mbid").trim() }
            if (recMbid.isBlank() || recMbid == seedMbid) return null
            val recName = v.optString("recording_name").trim().ifBlank { v.optString("name").trim() }
            val artMbid = v.optString("artist_mbid").trim().ifBlank {
                v.optJSONArray("artist_mbids")?.optString(0)?.trim().orEmpty()
            }
            val artName = v.optString("artist_credit_name").trim()
                .ifBlank { v.optString("artist_name").trim() }
            if (artName.isBlank() && recName.isBlank()) return null
            val score = v.optDouble("score", 0.5).toFloat()
            if (!score.isFinite() || score <= 0f) return null
            return SimilarRecordingHit(recMbid, recName, artMbid, artName, score)
        }

        private fun normalizeArtistHits(list: List<SimilarArtistHit>): List<SimilarArtistHit> {
            val maxS = list.maxOfOrNull { it.score } ?: return emptyList()
            if (maxS <= 0f) return emptyList()
            return list.map { h ->
                val norm = if (maxS <= 1f) h.score.coerceIn(0.15f, 0.95f)
                else (0.15f + 0.80f * (h.score / maxS)).coerceIn(0.15f, 0.95f)
                h.copy(score = norm)
            }.sortedWith(compareByDescending<SimilarArtistHit> { it.score }.thenBy { it.artistMbid })
        }

        private fun normalizeRecordingHits(list: List<SimilarRecordingHit>): List<SimilarRecordingHit> {
            val maxS = list.maxOfOrNull { it.score } ?: return emptyList()
            if (maxS <= 0f) return emptyList()
            return list.map { h ->
                val norm = if (maxS <= 1f) h.score.coerceIn(0.15f, 0.95f)
                else (0.15f + 0.80f * (h.score / maxS)).coerceIn(0.15f, 0.95f)
                h.copy(score = norm)
            }.sortedWith(compareByDescending<SimilarRecordingHit> { it.score }.thenBy { it.recordingMbid })
        }

        private fun serializeSimilarArtists(hits: List<SimilarArtistHit>): String {
            val arr = JSONArray()
            for (h in hits) {
                arr.put(JSONObject().put("mbid", h.artistMbid).put("name", h.name).put("score", h.score.toDouble()))
            }
            return arr.toString()
        }

        private fun parseCachedSimilarArtists(body: String): List<SimilarArtistHit> {
            val arr = runCatching { JSONArray(body) }.getOrNull() ?: return emptyList()
            val out = ArrayList<SimilarArtistHit>(arr.length())
            for (i in 0 until arr.length()) {
                val o = arr.optJSONObject(i) ?: continue
                out.add(SimilarArtistHit(o.optString("mbid"), o.optString("name"), o.optDouble("score", 0.5).toFloat()))
            }
            return out
        }

        private fun serializeSimilarRecordings(hits: List<SimilarRecordingHit>): String {
            val arr = JSONArray()
            for (h in hits) {
                arr.put(
                    JSONObject()
                        .put("recMbid", h.recordingMbid)
                        .put("recName", h.recordingName)
                        .put("artMbid", h.artistMbid)
                        .put("artName", h.artistName)
                        .put("score", h.score.toDouble())
                )
            }
            return arr.toString()
        }

        private fun parseCachedSimilarRecordings(body: String): List<SimilarRecordingHit> {
            val arr = runCatching { JSONArray(body) }.getOrNull() ?: return emptyList()
            val out = ArrayList<SimilarRecordingHit>(arr.length())
            for (i in 0 until arr.length()) {
                val o = arr.optJSONObject(i) ?: continue
                out.add(
                    SimilarRecordingHit(
                        o.optString("recMbid"),
                        o.optString("recName"),
                        o.optString("artMbid"),
                        o.optString("artName"),
                        o.optDouble("score", 0.5).toFloat()
                    )
                )
            }
            return out
        }

        private fun parseTagArray(arr: JSONArray?, scale: Float): List<SavedWeightedTag> {
            if (arr == null) return emptyList()
            val byKey = LinkedHashMap<String, SavedWeightedTag>()
            for (i in 0 until arr.length()) {
                val it = arr.optJSONObject(i) ?: continue
                val name = it.optString("tag").trim().ifBlank { it.optString("name").trim() }
                if (name.isBlank()) continue
                val count = it.optDouble("count", 1.0)
                if (!count.isFinite() || count <= 0.0) continue
                val w = ((1.0 + ln(1.0 + count)) * scale).toFloat()
                val k = name.lowercase()
                val prev = byKey[k]
                if (prev == null || w > prev.weight) byKey[k] = SavedWeightedTag(name, w)
            }
            return byKey.values
                .sortedWith(compareByDescending<SavedWeightedTag> { it.weight }.thenBy { it.name })
                .take(MAX_TAGS_PER_ENTITY)
        }

        private fun mergeWeightedTags(vararg groups: List<SavedWeightedTag>): List<SavedWeightedTag> {
            val byKey = LinkedHashMap<String, SavedWeightedTag>()
            for (g in groups) {
                for (wt in g) {
                    val k = wt.name.trim().lowercase()
                    if (k.isBlank() || wt.weight <= 0f) continue
                    val prev = byKey[k]
                    if (prev == null || wt.weight > prev.weight) byKey[k] = wt
                }
            }
            return byKey.values
                .sortedWith(compareByDescending<SavedWeightedTag> { it.weight }.thenBy { it.name })
                .take(MAX_TAGS_PER_ENTITY)
        }

        private fun mapMbArtistRelType(relType: String): String? = when (relType) {
            "member of band" -> "band_member"
            "founder" -> "founder"
            "collaboration", "supporting musician", "subgroup", "vocal", "instrumental", "is person" -> "collaborator"
            "producer" -> "producer"
            "composer" -> "composer"
            else -> null
        }

        private fun isConglomerateName(name: String): Boolean {
            val norm = name.trim().lowercase()
            if (norm.isBlank()) return false
            return CONGLOMERATE_HINTS.any { phrase ->
                val idx = norm.indexOf(phrase)
                if (idx < 0) false
                else {
                    val leftOk = idx == 0 || !norm[idx - 1].isLetterOrDigit()
                    val end = idx + phrase.length
                    val rightOk = end == norm.length || !norm[end].isLetterOrDigit()
                    leftOk && rightOk
                }
            }
        }

        private fun encodeParam(v: String): String =
            URLEncoder.encode(v, "UTF-8").replace("+", "%20")

        private fun encodeSegment(v: String): String = encodeParam(v)
    }
}
