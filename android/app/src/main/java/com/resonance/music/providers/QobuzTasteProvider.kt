package com.resonance.music.providers

import com.resonance.music.data.ApiCache
import com.resonance.music.data.CacheLookup
import com.resonance.music.net.QobuzApi
import com.resonance.music.net.QobuzException
import com.resonance.music.net.RemoteAlbum
import com.resonance.music.net.RemoteTrack
import com.resonance.music.taste.ffi.AcquireOutcome
import com.resonance.music.taste.ffi.CircuitState
import com.resonance.music.taste.ffi.DiscoveryBudget
import com.resonance.music.taste.ffi.HostLimiter
import org.json.JSONObject
import kotlin.math.ln

/**
 * Qobuz implementation of [TasteProvider] for Android.
 *
 * Mirrors desktop `src/providers/qobuz.rs`:
 * - Routes every discovery endpoint through [ApiCache], [HostLimiter], and
 *   [DiscoveryBudget] (<= 20 live cache misses per refresh, <= 3 concurrency,
 *   >= 200ms spacing, negative caching on 404, circuit breaker on 429/503/5xx).
 * - Queries `genre/list`, `label/get`, `artist/getSimilarArtists`,
 *   `artist/get?extra=albums`, score-before-expand `album/suggest`,
 *   genre-targeted `album/getFeatured`, `radio/album`, `radio/track`, and
 *   filtered `radio/artist` (self-tracks capped at <= 2).
 * - Extracts all free payload metadata (`label.albums_count`, `genre.path`,
 *   `performers`, `composer`, `isrc`, `upc`) into `SignalContribution("qobuz")`.
 */
class QobuzTasteProvider(
    private val api: QobuzApi,
    private val sleepOnWait: Boolean = true
) : TasteProvider {

    override val id: String = PROVIDER_ID

    private class AbortException(val isBudgetOrCircuit: Boolean, message: String) : Exception(message)

    override fun discover(
        seeds: SeedSnapshot,
        cache: ApiCache,
        limiter: HostLimiter,
        budget: DiscoveryBudget,
        nowS: Long
    ): ProviderOutput {
        var virtualClockMs = nowS * 1000L
        var cacheHits = 0
        var liveCalls = 0
        var aborted = false
        val notes = ArrayList<String>()
        val signals = SavedProviderSignals()
        var genreParents: Map<Int, String> = emptyMap()

        val candidateAlbums = ArrayList<Pair<RemoteAlbum, String>>()
        val seenAlbumIds = HashSet<String>()
        val tracks = ArrayList<RemoteTrack>()
        val seenTrackIds = HashSet<String>()

        fun nowMs(): Long = if (sleepOnWait) System.currentTimeMillis() else virtualClockMs

        fun cachedGet(
            namespace: String,
            key: String,
            path: String,
            params: List<Pair<String, String>> = emptyList()
        ): JSONObject? {
            val res = try {
                cache.getOrFetch(namespace, key, nowS) {
                    // Check circuit breaker before consuming budget so an open
                    // circuit never wastes per-refresh miss tokens.
                    if (limiter.circuitState(nowMs().toULong()) == CircuitState.OPEN) {
                        throw AbortException(true, "circuit breaker open")
                    }
                    if (!budget.tryConsume()) {
                        throw AbortException(true, "discovery budget exhausted")
                    }

                    while (true) {
                        when (val outcome = limiter.tryAcquire(nowMs().toULong())) {
                            AcquireOutcome.Granted -> break
                            is AcquireOutcome.Wait -> {
                                val waitMs = outcome.waitMs.toLong().coerceAtLeast(1L)
                                if (sleepOnWait) Thread.sleep(waitMs.coerceAtMost(2_000L))
                                else virtualClockMs += waitMs
                            }
                            is AcquireOutcome.CircuitOpen -> {
                                throw AbortException(true, "circuit breaker open")
                            }
                        }
                    }

                    var released = false
                    try {
                        val raw = api.getRaw(path, params)
                        limiter.releaseSuccess(nowMs().toULong(), null, null)
                        released = true
                        liveCalls++
                        // Validate JSON BEFORE caching so malformed/captive-portal
                        // 200 HTML bodies never poison the tiered disk cache.
                        try {
                            JSONObject(raw)
                        } catch (e: Exception) {
                            throw AbortException(false, "$path: invalid JSON: ${e.message}")
                        }
                        raw
                    } catch (e: AbortException) {
                        throw e
                    } catch (e: QobuzException) {
                        val code = e.statusCode
                        if (code == 404) {
                            limiter.releaseStatus(nowMs().toULong(), 404, null, null, null)
                            released = true
                            liveCalls++
                            null
                        } else {
                            if (code in 400..599) {
                                limiter.releaseStatus(nowMs().toULong(), code, null, null, null)
                            } else {
                                limiter.releaseNetworkError(nowMs().toULong())
                            }
                            released = true
                            liveCalls++
                            throw AbortException(false, "$path: ${e.message}")
                        }
                    } catch (e: Exception) {
                        limiter.releaseNetworkError(nowMs().toULong())
                        released = true
                        liveCalls++
                        throw AbortException(false, "$path: ${e.message}")
                    } finally {
                        if (!released) {
                            limiter.releaseAborted()
                        }
                    }
                }
            } catch (e: AbortException) {
                throw e
            } catch (e: Exception) {
                throw AbortException(false, "$path: ${e.message}")
            }

            if (res.fromCache) {
                cacheHits++
            }
            return when (val lookup = res.lookup) {
                is CacheLookup.Hit -> runCatching { JSONObject(lookup.body) }
                    .getOrElse { throw AbortException(false, "$path: ${it.message}") }
                CacheLookup.Miss, CacheLookup.Absent -> null
            }
        }

        fun pushAlbum(al: RemoteAlbum, channel: String, editorialShelf: String? = null) {
            if (al.id.isBlank() || al.id in seeds.ownedAlbumIds) return
            if (al.label.isNotBlank()) {
                signals.labels.add(
                    SavedLabelMeta(
                        labelKey = al.label,
                        totalReleases = al.labelAlbumsCount.takeIf { it > 0 }
                    )
                )
            }
            signals.provenance.add(
                SavedProvenance(
                    target = SavedEntityRef.Album(al.id),
                    channel = channel,
                    editorialShelf = editorialShelf
                )
            )
            if (seenAlbumIds.add(al.id)) {
                candidateAlbums.add(al to channel)
            }
        }

        fun pushTrack(t: RemoteTrack, channel: String) {
            if (t.id.isBlank() || !t.streamable || t.id in seeds.ownedTrackIds) return
            if (t.label.isNotBlank()) {
                signals.labels.add(
                    SavedLabelMeta(
                        labelKey = t.label,
                        totalReleases = t.labelAlbumsCount.takeIf { it > 0 }
                    )
                )
            }
            for ((person, role) in parsePerformers(t.performers, t.composer)) {
                signals.credits.add(
                    SavedCredit(
                        target = SavedEntityRef.Track(t.id),
                        personName = person,
                        role = role,
                        viaArtistName = t.artist.ifBlank { null }
                    )
                )
            }
            signals.provenance.add(
                SavedProvenance(
                    target = SavedEntityRef.Track(t.id),
                    channel = channel,
                    editorialShelf = null
                )
            )
            if (seenTrackIds.add(t.id)) {
                tracks.add(t)
            }
        }

        // 1. `genre/list` (30d cache)
        try {
            cachedGet("qobuz/genre_list", "root", "genre/list")?.let {
                genreParents = QobuzApi.parseGenreList(it)
            }
        } catch (e: AbortException) {
            if (e.isBudgetOrCircuit) aborted = true else notes.add(e.message.orEmpty())
        }

        // 2. Niche-label roster mining (`label/get`, 14d cache)
        if (!aborted) {
            for (ls in rotateSlice(seeds.nicheLabelSeeds, seeds.pullSeed, NICHE_LABELS_PER_PULL)) {
                try {
                    val v = cachedGet(
                        "qobuz/label",
                        ls.labelId,
                        "label/get",
                        listOf("label_id" to ls.labelId, "extra" to "albums", "limit" to "$LABEL_ALBUMS_LIMIT")
                    ) ?: continue
                    val (labelMeta, albums) = QobuzApi.parseLabelGet(v)
                    if (labelMeta.name.isNotBlank()) {
                        signals.labels.add(
                            SavedLabelMeta(
                                labelKey = labelMeta.name,
                                totalReleases = labelMeta.albumsCount.takeIf { it > 0 }
                            )
                        )
                    }
                    for (al in albums) pushAlbum(al, "label_roster")
                } catch (e: AbortException) {
                    if (e.isBudgetOrCircuit) { aborted = true; break } else notes.add(e.message.orEmpty())
                }
            }
        }

        // 3. Similar artists (`artist/getSimilarArtists`, 14d cache) + discographies (7d cache)
        if (!aborted) {
            val unownedSimilar = ArrayList<String>()
            for (artistId in rotateSlice(seeds.artistSeeds, seeds.pullSeed, SIMILAR_SEEDS_PER_PULL)) {
                try {
                    val v = cachedGet(
                        "qobuz/similar_artists",
                        artistId,
                        "artist/getSimilarArtists",
                        listOf("artist_id" to artistId, "limit" to "$SIMILAR_ARTISTS_LIMIT")
                    ) ?: continue
                    val similar = QobuzApi.parseArtistSimilar(v)
                    val n = similar.size.coerceAtLeast(1).toFloat()
                    similar.forEachIndexed { idx, ar ->
                        if (ar.id.isBlank() || ar.id == artistId) return@forEachIndexed
                        val weight = (1f - idx.toFloat() / (n + 2f)).coerceIn(0.3f, 0.95f)
                        signals.similarityEdges.add(
                            SavedSimilarity(
                                seed = SavedEntityRef.Artist(artistId),
                                candidate = SavedEntityRef.Artist(ar.id),
                                weight = weight,
                                kind = "similar_artist"
                            )
                        )
                        if (ar.id !in seeds.ownedArtistIds && ar.id !in unownedSimilar) {
                            unownedSimilar.add(ar.id)
                        }
                    }
                } catch (e: AbortException) {
                    if (e.isBudgetOrCircuit) { aborted = true; break } else notes.add(e.message.orEmpty())
                }
            }
            if (!aborted) {
                for (simId in unownedSimilar.take(SIMILAR_ARTISTS_EXPANDED)) {
                    try {
                        val v = cachedGet(
                            "qobuz/artist",
                            simId,
                            "artist/get",
                            listOf("artist_id" to simId, "extra" to "albums")
                        ) ?: continue
                        for (al in QobuzApi.parseArtistAlbums(v).take(6)) {
                            pushAlbum(al, "similar_artist")
                        }
                    } catch (e: AbortException) {
                        if (e.isBudgetOrCircuit) { aborted = true; break } else notes.add(e.message.orEmpty())
                    }
                }
            }
        }

        // 4. Score-before-expand `album/suggest` (7d cache)
        if (!aborted) {
            for (seedAlbumId in rotateSlice(seeds.albumSeeds, seeds.pullSeed, SUGGEST_SEEDS_PER_PULL)) {
                try {
                    val v = cachedGet(
                        "qobuz/album_suggest",
                        seedAlbumId,
                        "album/suggest",
                        listOf("album_id" to seedAlbumId, "limit" to "12")
                    ) ?: continue
                    for (al in QobuzApi.parseAlbumsList(v).take(12)) {
                        pushAlbum(al, "album_suggest")
                    }
                } catch (e: AbortException) {
                    if (e.isBudgetOrCircuit) { aborted = true; break } else notes.add(e.message.orEmpty())
                }
            }
        }

        // 5. Genre-targeted `album/getFeatured` (24h cache)
        if (!aborted && seeds.rootGenreIds.isNotEmpty()) {
            val idx = ((seeds.pullSeed % FEATURED_TYPES.size.toLong()).toInt() + FEATURED_TYPES.size) % FEATURED_TYPES.size
            val (shelfType, shelfLabel) = FEATURED_TYPES[idx]
            val genreId = seeds.rootGenreIds.first()
            try {
                val v = cachedGet(
                    "qobuz/featured",
                    "$shelfType:$genreId",
                    "album/getFeatured",
                    listOf("type" to shelfType, "genre_id" to "$genreId", "limit" to "$FEATURED_SHELF_LIMIT")
                )
                if (v != null) {
                    for (al in QobuzApi.parseAlbumsList(v)) {
                        pushAlbum(al, "editorial", shelfLabel)
                    }
                }
            } catch (e: AbortException) {
                if (e.isBudgetOrCircuit) aborted = true else notes.add(e.message.orEmpty())
            }
        }

        // 6. Radio channels (24h cache): radio/album, radio/track, filtered radio/artist
        if (!aborted) {
            rotateSlice(seeds.albumSeeds, seeds.pullSeed, 1).firstOrNull()?.let { albSeed ->
                try {
                    cachedGet("qobuz/radio_album", albSeed, "radio/album", listOf("album_id" to albSeed))
                        ?.let { v -> for (t in QobuzApi.parseRadioTracks(v)) pushTrack(t, "radio") }
                } catch (e: AbortException) {
                    if (e.isBudgetOrCircuit) aborted = true else notes.add(e.message.orEmpty())
                }
            }
        }
        if (!aborted) {
            rotateSlice(seeds.trackSeeds, seeds.pullSeed, 1).firstOrNull()?.let { trkSeed ->
                try {
                    cachedGet("qobuz/radio_track", trkSeed, "radio/track", listOf("track_id" to trkSeed))
                        ?.let { v -> for (t in QobuzApi.parseRadioTracks(v)) pushTrack(t, "radio") }
                } catch (e: AbortException) {
                    if (e.isBudgetOrCircuit) aborted = true else notes.add(e.message.orEmpty())
                }
            }
        }
        if (!aborted) {
            for (artistSeed in rotateSlice(seeds.artistSeeds, seeds.pullSeed + 1L, 2)) {
                try {
                    val v = cachedGet(
                        "qobuz/radio_artist",
                        artistSeed,
                        "radio/artist",
                        listOf("artist_id" to artistSeed, "limit" to "30")
                    ) ?: continue
                    var selfCount = 0
                    for (t in QobuzApi.parseRadioTracks(v)) {
                        if (t.artistId.isNotBlank() && t.artistId == artistSeed) {
                            if (selfCount >= RADIO_ARTIST_SELF_TRACK_CAP) continue
                            selfCount++
                        }
                        pushTrack(t, "radio")
                    }
                } catch (e: AbortException) {
                    if (e.isBudgetOrCircuit) { aborted = true; break } else notes.add(e.message.orEmpty())
                }
            }
        }

        // 7. Score-before-expand: keep ALL unexpanded candidate albums, and only
        //    call cached `album/get` (30d shared cache) for the top diverse picks.
        val ranked = candidateAlbums.indices
            .map { idx -> preScoreCandidateAlbum(candidateAlbums[idx].first, candidateAlbums[idx].second, seeds) to idx }
            .sortedWith(compareByDescending<Pair<Float, Int>> { it.first }.thenBy { candidateAlbums[it.second].first.id })

        val expandedArtists = HashSet<String>()
        val toExpand = ArrayList<Pair<Int, String>>()
        for ((_, idx) in ranked) {
            if (toExpand.size >= SCORE_BEFORE_EXPAND_TOP_K) break
            val (al, ch) = candidateAlbums[idx]
            val aKey = al.artistId.ifBlank { al.artist.lowercase() }
            if (aKey.isNotBlank() && !expandedArtists.add(aKey)) continue
            toExpand.add(idx to ch)
        }

        if (!aborted) {
            for ((idx, ch) in toExpand) {
                val albumId = candidateAlbums[idx].first.id
                try {
                    val v = cachedGet(
                        "qobuz/album",
                        albumId,
                        "album/get",
                        listOf("album_id" to albumId)
                    ) ?: continue
                    val full = QobuzApi.remoteAlbum(v)
                    if (full.id.isNotBlank()) candidateAlbums[idx] = full to ch
                    for (t in api.parseAlbumTracks(v)) pushTrack(t, ch)
                } catch (e: AbortException) {
                    if (e.isBudgetOrCircuit) break else notes.add(e.message.orEmpty())
                }
            }
        }

        cache.flush()

        return ProviderOutput(
            providerId = PROVIDER_ID,
            tracks = tracks,
            albums = ranked.map { candidateAlbums[it.second].first },
            genreParents = genreParents,
            signals = signals,
            notes = notes,
            cacheHits = cacheHits,
            liveCalls = liveCalls
        )
    }

    /**
     * Budgeted resolution of up to [maxLeads] (3–5) triangulated unowned
     * [MetaBrainzProvider.ArtistLead]s via cached `qobuz/resolve` (30d positive
     * / 14d negative on miss) + `catalog/search` + cached `artist/get?extra=albums`
     * (7d) + optional top album `album/get` (30d).
     */
    fun resolveArtistLeads(
        leads: List<MetaBrainzProvider.ArtistLead>,
        seeds: SeedSnapshot,
        cache: ApiCache,
        limiter: HostLimiter,
        budget: DiscoveryBudget,
        nowS: Long = ApiCache.nowSeconds(),
        maxLeads: Int = MetaBrainzProvider.MAX_ARTIST_LEADS_PER_REFRESH
    ): ProviderOutput {
        val cap = minOf(maxLeads, MetaBrainzProvider.MAX_ARTIST_LEADS_HARD_CAP)
        if (cap <= 0 || leads.isEmpty()) return ProviderOutput(providerId = PROVIDER_ID)

        var virtualClockMs = nowS * 1000L
        var cacheHits = 0
        var liveCalls = 0
        val notes = ArrayList<String>()
        val signals = SavedProviderSignals()
        val extraSignals = LinkedHashMap<String, SavedProviderSignals>()
        val albums = ArrayList<RemoteAlbum>()
        val seenAlbums = HashSet<String>()
        val tracks = ArrayList<RemoteTrack>()
        val seenTracks = HashSet<String>()
        var resolvedCount = 0

        fun nowMs(): Long = if (sleepOnWait) System.currentTimeMillis() else virtualClockMs

        fun politeRawGet(path: String, params: List<Pair<String, String>>): String? {
            if (limiter.circuitState(nowMs().toULong()) == CircuitState.OPEN) {
                throw AbortException(true, "circuit breaker open")
            }
            if (!budget.tryConsume()) {
                throw AbortException(true, "discovery budget exhausted")
            }
            while (true) {
                when (val outcome = limiter.tryAcquire(nowMs().toULong())) {
                    AcquireOutcome.Granted -> break
                    is AcquireOutcome.Wait -> {
                        val waitMs = outcome.waitMs.toLong().coerceAtLeast(1L)
                        if (sleepOnWait) Thread.sleep(waitMs.coerceAtMost(2_000L))
                        else virtualClockMs += waitMs
                    }
                    is AcquireOutcome.CircuitOpen -> throw AbortException(true, "circuit breaker open")
                }
            }
            var released = false
            return try {
                val raw = api.getRaw(path, params)
                limiter.releaseSuccess(nowMs().toULong(), null, null)
                released = true
                liveCalls++
                JSONObject(raw)
                raw
            } catch (e: QobuzException) {
                val code = e.statusCode
                if (code == 404) {
                    limiter.releaseStatus(nowMs().toULong(), 404, null, null, null)
                    released = true
                    liveCalls++
                    null
                } else {
                    if (code in 400..599) limiter.releaseStatus(nowMs().toULong(), code, null, null, null)
                    else limiter.releaseNetworkError(nowMs().toULong())
                    released = true
                    liveCalls++
                    throw AbortException(false, "$path: ${e.message}")
                }
            } catch (e: AbortException) {
                throw e
            } catch (e: Exception) {
                limiter.releaseNetworkError(nowMs().toULong())
                released = true
                liveCalls++
                throw AbortException(false, "$path: ${e.message}")
            } finally {
                if (!released) limiter.releaseAborted()
            }
        }

        for (lead in leads) {
            if (resolvedCount >= cap) break
            val name = lead.artistName.trim()
            val normKey = MetaBrainzProvider.normalizeName(name)
            if (normKey.isBlank()) continue

            val resolved: Pair<String, String>? = try {
                val fetch = cache.getOrFetch("qobuz/resolve", normKey, nowS) {
                    val raw = politeRawGet("catalog/search", listOf("query" to name, "limit" to "5"))
                        ?: return@getOrFetch null
                    val v = JSONObject(raw)
                    val artists = QobuzApi.parseArtistSimilar(v)
                    val best = pickBestArtistMatch(name, artists)
                    if (best != null) {
                        JSONObject().put("artist_id", best.id).put("name", best.name).toString()
                    } else {
                        null // negative-cached 14 days
                    }
                }
                if (fetch.fromCache) cacheHits++
                when (val l = fetch.lookup) {
                    is CacheLookup.Hit -> runCatching {
                        val o = JSONObject(l.body)
                        val id = o.optString("artist_id").trim()
                        val n = o.optString("name").ifBlank { name }
                        if (id.isBlank()) null else id to n
                    }.getOrNull()
                    else -> null
                }
            } catch (e: AbortException) {
                if (e.isBudgetOrCircuit) break else { notes.add(e.message.orEmpty()); null }
            }

            val (artistQid, _) = resolved ?: continue
            if (artistQid in seeds.ownedArtistIds) continue
            resolvedCount++

            val hasLb = MetaBrainzProvider.PROVIDER_LISTENBRAINZ in lead.providers
            if (hasLb) {
                val lbSigs = extraSignals.getOrPut(MetaBrainzProvider.PROVIDER_LISTENBRAINZ) { SavedProviderSignals() }
                for (seedQid in lead.seedLocalArtistIds) {
                    if (seedQid.isNotBlank() && seedQid != artistQid) {
                        lbSigs.similarityEdges.add(
                            SavedSimilarity(
                                seed = SavedEntityRef.Artist(seedQid),
                                candidate = SavedEntityRef.Artist(artistQid),
                                weight = lead.maxScore.coerceIn(0.2f, 0.95f),
                                kind = "co_listen"
                            )
                        )
                    }
                }
            }
            if (!lead.viaBandMember.isNullOrBlank()) {
                val mbSigs = extraSignals.getOrPut(MetaBrainzProvider.PROVIDER_MUSICBRAINZ) { SavedProviderSignals() }
                mbSigs.credits.add(
                    SavedCredit(
                        target = SavedEntityRef.Artist(artistQid),
                        personName = lead.viaBandMember,
                        role = "band_member",
                        viaArtistName = lead.seedArtistNames.firstOrNull()
                    )
                )
            }

            val channel = if (!lead.viaBandMember.isNullOrBlank() && !hasLb) "band_connection" else "co_listen"
            try {
                val artFetch = cache.getOrFetch("qobuz/artist", artistQid, nowS) {
                    politeRawGet("artist/get", listOf("artist_id" to artistQid, "extra" to "albums"))
                }
                if (artFetch.fromCache) cacheHits++
                val artBody = (artFetch.lookup as? CacheLookup.Hit)?.body ?: continue
                val foundAlbums = QobuzApi.parseArtistAlbums(JSONObject(artBody))
                    .filter { it.id.isNotBlank() && it.id !in seeds.ownedAlbumIds }
                    .take(4)
                val topAlbumId = foundAlbums.firstOrNull()?.id
                for (al in foundAlbums) {
                    if (al.label.isNotBlank()) {
                        signals.labels.add(
                            SavedLabelMeta(al.label, al.labelAlbumsCount.takeIf { it > 0 })
                        )
                    }
                    signals.provenance.add(SavedProvenance(SavedEntityRef.Album(al.id), channel))
                    if (seenAlbums.add(al.id)) albums.add(al)
                }
                if (!topAlbumId.isNullOrBlank()) {
                    val albFetch = cache.getOrFetch("qobuz/album", topAlbumId, nowS) {
                        politeRawGet("album/get", listOf("album_id" to topAlbumId))
                    }
                    if (albFetch.fromCache) cacheHits++
                    val albBody = (albFetch.lookup as? CacheLookup.Hit)?.body
                    if (albBody != null) {
                        for (t in api.parseAlbumTracks(JSONObject(albBody))) {
                            if (t.id.isBlank() || !t.streamable || t.id in seeds.ownedTrackIds) continue
                            signals.provenance.add(SavedProvenance(SavedEntityRef.Track(t.id), channel))
                            if (seenTracks.add(t.id)) tracks.add(t)
                        }
                    }
                }
            } catch (e: AbortException) {
                if (e.isBudgetOrCircuit) break else notes.add(e.message.orEmpty())
            }
        }

        cache.flush()
        return ProviderOutput(
            providerId = PROVIDER_ID,
            tracks = tracks,
            albums = albums,
            signals = signals,
            extraProviderSignals = extraSignals,
            notes = notes,
            cacheHits = cacheHits,
            liveCalls = liveCalls
        )
    }

    private fun canonicalArtistMatchKey(name: String): String {
        val norm = MetaBrainzProvider.normalizeName(name)
        return norm.removePrefix("the ").trim()
    }

    private fun alnumArtistMatchKey(name: String): String =
        canonicalArtistMatchKey(name).filter { it.isLetterOrDigit() }

    private fun pickBestArtistMatch(
        query: String,
        candidates: List<com.resonance.music.net.RemoteArtist>
    ): com.resonance.music.net.RemoteArtist? {
        val target = canonicalArtistMatchKey(query)
        if (target.isBlank()) return null
        // 1. Exact normalized match, preferring the artist entry with the most albums.
        candidates
            .filter { it.id.isNotBlank() && canonicalArtistMatchKey(it.name) == target }
            .maxByOrNull { it.albumsCount }
            ?.let { return it }
        // 2. Exact punctuation-insensitive match ("Neu!" vs "Neu"), never arbitrary
        //    substring prefixes like "Can" -> "Candlemass".
        val targetAlnum = alnumArtistMatchKey(query)
        if (targetAlnum.length >= 2) {
            candidates
                .filter { it.id.isNotBlank() && alnumArtistMatchKey(it.name) == targetAlnum }
                .maxByOrNull { it.albumsCount }
                ?.let { return it }
        }
        return null
    }

    companion object {
        const val PROVIDER_ID = "qobuz"
        const val SUGGEST_SEEDS_PER_PULL = 8
        const val LABEL_ALBUMS_LIMIT = 30
        const val SIMILAR_ARTISTS_LIMIT = 20
        const val SCORE_BEFORE_EXPAND_TOP_K = 10
        const val RADIO_ARTIST_SELF_TRACK_CAP = 2
        const val NICHE_LABELS_PER_PULL = 2
        const val SIMILAR_SEEDS_PER_PULL = 2
        const val SIMILAR_ARTISTS_EXPANDED = 2
        const val FEATURED_SHELF_LIMIT = 15

        val FEATURED_TYPES = listOf(
            "press-awards" to "Press Awards",
            "qobuzissims" to "Qobuzissims",
            "ideal-discography" to "Ideal Discography",
            "new-releases" to "New Releases"
        )

        private val CONGLOMERATE_HINTS = listOf(
            "universal music", "universal records", "sony music", "sony classical", "sony bmg",
            "warner music", "warner bros", "warner records", "warner classics",
            "emi", "bmg", "decca", "polydor", "parlophone", "capitol", "columbia",
            "atlantic", "virgin", "rca", "rhino", "legacy", "interscope",
            "distrokid", "tunecore", "cd baby", "cdbaby", "awal"
        )

        /** Local parser matching desktop `src/providers/qobuz.rs::parse_performers`. */
        fun parsePerformers(raw: String, composer: String = ""): List<Pair<String, String>> {
            val out = ArrayList<Pair<String, String>>()
            val seen = HashSet<Pair<String, String>>()

            fun push(name: String, role: String) {
                val trimmed = name.trim()
                if (trimmed.isEmpty()) return
                if (seen.add(trimmed.lowercase() to role)) out.add(trimmed to role)
            }

            if (raw.isNotBlank()) {
                for (segment in raw.split(" - ")) {
                    val parts = segment.split(',').map { it.trim() }.filter { it.isNotEmpty() }
                    if (parts.size < 2) continue
                    val person = parts[0]
                    for (i in 1 until parts.size) {
                        mapRole(parts[i])?.let { push(person, it) }
                    }
                }
            }
            if (composer.isNotBlank()) {
                for (c in composer.split(',', ';')) {
                    if (c.trim().isNotEmpty()) push(c, "composer")
                }
            }
            return out
        }

        private fun mapRole(raw: String): String? {
            val r = raw.trim().lowercase()
            return when {
                r.isEmpty() -> null
                "producer" in r -> "producer"
                "composer" in r -> "composer"
                "engineer" in r || "mixer" in r || "mixing" in r || "mastering" in r -> "engineer"
                r == "featuredartist" || r == "featured artist" || "remixer" in r || "arranger" in r -> "collaborator"
                else -> null
            }
        }

        private fun isConglomerate(label: String): Boolean {
            val lower = label.trim().lowercase()
            if (lower.isEmpty()) return false
            return CONGLOMERATE_HINTS.any { phrase ->
                val idx = lower.indexOf(phrase)
                if (idx < 0) false
                else {
                    val leftOk = idx == 0 || !lower[idx - 1].isLetterOrDigit()
                    val end = idx + phrase.length
                    val rightOk = end == lower.length || !lower[end].isLetterOrDigit()
                    leftOk && rightOk
                }
            }
        }

        /** Niche label specificity with conglomerate dampening, matching
         *  `resonance_taste::label_specificity_from`. */
        fun labelSpecificity(label: String, albumsCount: Int): Float {
            if (label.isBlank()) return 0f
            val cong = isConglomerate(label)
            val factor = if (cong) 0.25f else 1.0f
            val count = if (albumsCount > 0) albumsCount else if (cong) 5000 else 150
            return (factor / (1f + ln(1f + count.toFloat() / 30f))).coerceIn(0f, 1f)
        }

        fun preScoreCandidateAlbum(album: RemoteAlbum, channel: String, seeds: SeedSnapshot): Float {
            var score = 0f
            if (album.artistId.isNotBlank() && album.artistId !in seeds.ownedArtistIds) {
                score += 0.55f
            }
            if (album.label.isNotBlank()) {
                val spec = labelSpecificity(album.label, album.labelAlbumsCount)
                val aff = seeds.likedLabels[album.label.trim().lowercase()] ?: 0.25f
                score += spec * (0.40f + aff)
            }
            if (album.genre.isNotBlank()) {
                val g = seeds.likedGenres[album.genre.trim().lowercase()] ?: 0f
                score += 0.35f * (g / (g + 0.5f))
            }
            score += when (channel) {
                "label_roster" -> 0.25f
                "similar_artist" -> 0.22f
                "album_suggest" -> 0.18f
                "editorial" -> 0.15f
                else -> 0.10f
            }
            if (album.isSingleOrEp) score -= 0.25f
            return score
        }

        private fun <T> rotateSlice(items: List<T>, seed: Long, count: Int): List<T> {
            if (items.isEmpty() || count <= 0) return emptyList()
            val start = ((seed % items.size.toLong()).toInt() + items.size) % items.size
            val take = minOf(count, items.size)
            return List(take) { i -> items[(start + i) % items.size] }
        }
    }
}
