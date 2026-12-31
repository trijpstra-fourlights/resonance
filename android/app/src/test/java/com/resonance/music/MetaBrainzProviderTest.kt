package com.resonance.music

import com.resonance.music.data.ApiCache
import com.resonance.music.data.CacheLookup
import com.resonance.music.data.Settings
import com.resonance.music.data.SettingsStore
import com.resonance.music.model.Catalog
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.net.QobuzApi
import com.resonance.music.providers.MetaBrainzProvider
import com.resonance.music.providers.QobuzTasteProvider
import com.resonance.music.providers.SavedProviderSignals
import com.resonance.music.providers.SeedSnapshot
import com.resonance.music.taste.Recommender
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.Tuning
import com.resonance.music.taste.ffi.CircuitState
import com.resonance.music.taste.ffi.DiscoveryBudget
import com.resonance.music.taste.ffi.HostKind
import com.resonance.music.taste.ffi.HostLimiter
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.concurrent.atomic.AtomicInteger

class MetaBrainzProviderTest {

    private lateinit var tempDir: File
    private lateinit var mbServer: MockWebServer
    private lateinit var lbServer: MockWebServer
    private lateinit var qobuzServer: MockWebServer

    @Before
    fun setUp() {
        tempDir = Files.createTempDirectory("resonance-phase4-mb-test").toFile()
        mbServer = MockWebServer().also { it.start() }
        lbServer = MockWebServer().also { it.start() }
        qobuzServer = MockWebServer().also { it.start() }
    }

    @After
    fun tearDown() {
        mbServer.shutdown()
        lbServer.shutdown()
        qobuzServer.shutdown()
        tempDir.deleteRecursively()
    }

    @Test
    fun fullMetaBrainzPipelineCachesPerMbidHandles400FallbackTriangulatesAndResolvesOnQobuz() {
        val mbCalls = AtomicInteger(0)
        val labsAttempts = AtomicInteger(0)

        mbServer.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                mbCalls.incrementAndGet()
                val ua = request.getHeader("User-Agent").orEmpty()
                assertTrue(
                    "User-Agent must identify Resonance and project URL, got: $ua",
                    ua.startsWith("Resonance/") && "github.com/trijpstra-fourlights/resonance" in ua
                )
                val path = request.path.orEmpty()
                return when {
                    path.startsWith("/ws/2/isrc/GBIND2400001") -> {
                        assertTrue("ISRC lookup must request inc=artist-credits", "inc=artist-credits" in path)
                        MockResponse().setResponseCode(200).setBody(
                            """{
                                "recordings": [{
                                    "id": "rec-mbid-1",
                                    "title": "Hallogallo",
                                    "artist-credit": [{"artist": {"id": "art-mbid-neu", "name": "Neu!"}}]
                                }]
                            }"""
                        )
                    }
                    path.startsWith("/ws/2/artist/art-mbid-neu") -> {
                        assertTrue("artist lookup must request artist-rels and label-rels", "artist-rels" in path && "label-rels" in path)
                        MockResponse().setResponseCode(200).setBody(
                            """{
                                "id": "art-mbid-neu",
                                "name": "Neu!",
                                "tags": [{"name": "krautrock", "count": 30}],
                                "relations": [
                                    {
                                        "type": "member of band",
                                        "direction": "forward",
                                        "target-type": "artist",
                                        "artist": {"id": "art-mbid-harmonia", "name": "Harmonia"}
                                    },
                                    {
                                        "type": "recording contract",
                                        "target-type": "label",
                                        "label": {"id": "lbl-major", "name": "Grönland", "disambiguation": "EMI imprint"}
                                    }
                                ]
                            }"""
                        )
                    }
                    path.startsWith("/ws/2/artist/art-mbid-can") -> {
                        MockResponse().setResponseCode(200).setBody(
                            """{"id":"art-mbid-can","name":"Can","tags":[{"name":"avant-garde","count":14}],"relations":[]}"""
                        )
                    }
                    else -> MockResponse().setResponseCode(404).setBody("{}")
                }
            }
        }

        lbServer.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path.orEmpty()
                return when {
                    path.startsWith("/1/metadata/lookup/") -> {
                        MockResponse().setResponseCode(200)
                            .addHeader("X-RateLimit-Remaining", "5")
                            .addHeader("X-RateLimit-Reset-In", "1")
                            .setBody(
                                """{
                                    "recording_mbid": "rec-mbid-2",
                                    "artist_mbids": ["art-mbid-can"],
                                    "artist_credit_name": "Can",
                                    "recording_name": "Vitamin C"
                                }"""
                            )
                    }
                    path == "/1/metadata/recording/" -> {
                        assertEquals("POST", request.method)
                        val body = JSONObject(request.body.readUtf8())
                        assertEquals("artist tag release", body.getString("inc"))
                        assertEquals(2, body.getJSONArray("recording_mbids").length())
                        MockResponse().setResponseCode(200).setBody(
                            """{
                                "rec-mbid-1": {
                                    "artist": {"artists": [{"artist_mbid": "art-mbid-neu", "name": "Neu!"}]},
                                    "tag": {
                                        "recording": [{"tag": "motorik", "count": 14}],
                                        "artist": [{"tag": "krautrock", "count": 40}]
                                    }
                                },
                                "rec-mbid-2": {
                                    "artist": {"artists": [{"artist_mbid": "art-mbid-can", "name": "Can"}]},
                                    "tag": {"recording": [{"tag": "krautrock", "count": 25}]}
                                }
                            }"""
                        )
                    }
                    path == "/1/metadata/artist/" -> {
                        assertEquals("POST", request.method)
                        MockResponse().setResponseCode(200).setBody(
                            """[
                                {"artist_mbid": "art-mbid-neu", "name": "Neu!", "tag": {"artist": [{"tag": "kosmische", "count": 18}]}},
                                {"artist_mbid": "art-mbid-can", "name": "Can", "tag": {"artist": [{"tag": "experimental rock", "count": 22}]}}
                            ]"""
                        )
                    }
                    path == "/similar-artists/json" -> {
                        assertEquals("POST", request.method)
                        val arr = JSONArray(request.body.readUtf8())
                        assertEquals("datasethoster body must be a 1-element JSON array", 1, arr.length())
                        val attempt = labsAttempts.getAndIncrement()
                        if (attempt == 0) {
                            MockResponse().setResponseCode(400).setBody(
                                """{"error": "Unknown algorithm; available: session_based_days_9999_active"}"""
                            )
                        } else {
                            assertEquals("session_based_days_9999_active", arr.getJSONObject(0).getString("algorithm"))
                            MockResponse().setResponseCode(200).setBody(
                                """[
                                    {"reference_mbid": "art-mbid-neu", "artist_mbid": "art-mbid-harmonia", "name": "Harmonia", "score": 600},
                                    {"reference_mbid": "art-mbid-can", "artist_mbid": "art-mbid-harmonia", "name": "Harmonia", "score": 550},
                                    {"reference_mbid": "art-mbid-can", "artist_mbid": "art-mbid-solo", "name": "Solo Peak", "score": 900}
                                ]"""
                            )
                        }
                    }
                    path == "/similar-recordings/json" -> {
                        // Soft-fail HTTP 400 must not crash or trip circuit breaker.
                        MockResponse().setResponseCode(400).setBody("""{"error":"snapshot rotating"}""")
                    }
                    else -> MockResponse().setResponseCode(404).setBody("{}")
                }
            }
        }

        val cache = ApiCache(File(tempDir, "api-cache"))
        val mbLimiter = HostLimiter(HostKind.MUSIC_BRAINZ)
        val lbLimiter = HostLimiter(HostKind.LISTEN_BRAINZ)
        val provider = MetaBrainzProvider(
            musicBrainzBaseUrl = mbServer.url("/").toString(),
            listenBrainzBaseUrl = lbServer.url("/").toString(),
            listenBrainzLabsBaseUrl = lbServer.url("/").toString(),
            sleepOnWait = false,
            unmeteredCheck = { true }
        )

        val items = listOf(
            MetaBrainzProvider.EntityDescriptor(
                localTrackId = "q-t1",
                localArtistId = "q-a1",
                artistName = "Neu!",
                title = "Hallogallo",
                albumTitle = "Neu!",
                isrc = "GBIND2400001"
            ),
            MetaBrainzProvider.EntityDescriptor(
                localTrackId = "q-t2",
                localArtistId = "q-a2",
                artistName = "Can",
                title = "Vitamin C",
                albumTitle = "Ege Bamyasi",
                isrc = ""
            )
        )
        val artists = listOf(
            MetaBrainzProvider.ArtistDescriptor("q-a1", "Neu!"),
            MetaBrainzProvider.ArtistDescriptor("q-a2", "Can")
        )
        val owned = setOf("Neu!", "Can")

        val res = provider.enrich(
            items = items,
            artists = artists,
            ownedArtistNames = owned,
            corroboratedArtistNames = emptySet(),
            alreadyEnrichedTracks = emptySet(),
            alreadyEnrichedArtistMbids = emptySet(),
            cache = cache,
            mbLimiter = mbLimiter,
            lbLimiter = lbLimiter,
            mbBudget = DiscoveryBudget(10),
            lbBudget = DiscoveryBudget(20),
            nowS = 10_000L
        )

        assertFalse(res.skippedMetered)
        assertTrue(res.listenBrainzSignals.entityTags.isNotEmpty())
        assertTrue(res.musicBrainzSignals.credits.isNotEmpty())
        assertEquals(1, res.musicBrainzSignals.labels.size)
        assertEquals(true, res.musicBrainzSignals.labels[0].isConglomerate)
        assertEquals(2, labsAttempts.get())
        assertEquals(CircuitState.CLOSED, lbLimiter.circuitState(20_000UL))

        // Multi-seed + multi-provider triangulated Harmonia beats single-seed Solo Peak.
        assertEquals(2, res.artistLeads.size)
        assertEquals("Harmonia", res.artistLeads[0].artistName)
        assertEquals(2, res.artistLeads[0].seedCount)

        // Second pass hits per-MBID ApiCache entries: zero MusicBrainz live calls.
        val mbBefore = mbCalls.get()
        val res2 = provider.enrich(
            items = items,
            artists = artists,
            ownedArtistNames = owned,
            corroboratedArtistNames = emptySet(),
            alreadyEnrichedTracks = emptySet(),
            alreadyEnrichedArtistMbids = emptySet(),
            cache = cache,
            mbLimiter = mbLimiter,
            lbLimiter = lbLimiter,
            mbBudget = DiscoveryBudget(10),
            lbBudget = DiscoveryBudget(20),
            nowS = 10_100L
        )
        assertEquals(mbBefore, mbCalls.get())
        assertEquals(0, res2.mbLiveCalls)
        assertTrue("expected cached hits, got ${res2.cacheHits}", res2.cacheHits >= 8)

        // Resolve top artist leads through QobuzTasteProvider with negative caching on misses.
        qobuzServer.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path.orEmpty()
                return when {
                    path.startsWith("/catalog/search") && "Harmonia" in path -> MockResponse().setBody(
                        """{"artists":{"items":[{"id":5001,"name":"Harmonia","albums_count":4}]}}"""
                    )
                    path.startsWith("/catalog/search") -> MockResponse().setBody(
                        """{"artists":{"items":[]}}"""
                    )
                    path.startsWith("/artist/get") -> MockResponse().setBody(
                        """{
                            "id": 5001,
                            "name": "Harmonia",
                            "albums_count": 4,
                            "albums": {"items": [{
                                "id": "alb-harmonia-1",
                                "title": "Musik von Harmonia",
                                "artist": {"id": 5001, "name": "Harmonia"},
                                "genre": {"name": "Rock"},
                                "label": {"name": "Brain", "albums_count": 45},
                                "release_date_original": "1974-01-01",
                                "tracks_count": 8,
                                "release_type": "album",
                                "product_type": "album"
                            }]}
                        }"""
                    )
                    path.startsWith("/album/get") -> MockResponse().setBody(
                        """{
                            "id": "alb-harmonia-1",
                            "title": "Musik von Harmonia",
                            "artist": {"id": 5001, "name": "Harmonia"},
                            "genre": {"name": "Rock"},
                            "label": {"name": "Brain", "albums_count": 45},
                            "release_date_original": "1974-01-01",
                            "tracks_count": 1,
                            "release_type": "album",
                            "product_type": "album",
                            "tracks": {"items": [{"id": 90001, "title": "Watussi", "duration": 360, "streamable": true}]}
                        }"""
                    )
                    else -> MockResponse().setResponseCode(404).setBody("{}")
                }
            }
        }

        val qobuzApi = QobuzApi(
            appId = "app",
            token = "tok",
            signingSecrets = emptyList(),
            baseUrl = qobuzServer.url("/").toString().trimEnd('/')
        )
        val qobuzProvider = QobuzTasteProvider(qobuzApi, sleepOnWait = false)
        val qLimiter = HostLimiter(HostKind.QOBUZ_DISCOVERY)
        val resolved = qobuzProvider.resolveArtistLeads(
            leads = res.artistLeads,
            seeds = SeedSnapshot(),
            cache = cache,
            limiter = qLimiter,
            budget = DiscoveryBudget(10),
            nowS = 10_200L,
            maxLeads = 4
        )
        assertEquals(1, resolved.albums.size)
        assertEquals("Musik von Harmonia", resolved.albums[0].title)
        assertEquals(1, resolved.tracks.size)
        assertTrue(MetaBrainzProvider.PROVIDER_LISTENBRAINZ in resolved.extraProviderSignals)
        assertTrue(MetaBrainzProvider.PROVIDER_MUSICBRAINZ in resolved.extraProviderSignals)
        // Miss ("Solo Peak") is negative-cached for 14 days in qobuz/resolve.
        assertEquals(CacheLookup.Miss, cache.get("qobuz/resolve", "solo peak", nowS = 10_200L + 13L * 86_400L))
        assertEquals(CacheLookup.Absent, cache.get("qobuz/resolve", "solo peak", nowS = 10_200L + 15L * 86_400L))
    }

    @Test
    fun meteredNetworkSkipsMetaBrainzEnrichmentWithZeroHttpCalls() {
        val calls = AtomicInteger(0)
        mbServer.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                calls.incrementAndGet()
                return MockResponse().setResponseCode(200).setBody("{}")
            }
        }
        val provider = MetaBrainzProvider(
            musicBrainzBaseUrl = mbServer.url("/").toString(),
            listenBrainzBaseUrl = lbServer.url("/").toString(),
            listenBrainzLabsBaseUrl = lbServer.url("/").toString(),
            sleepOnWait = false,
            unmeteredCheck = { false }
        )
        val cache = ApiCache(File(tempDir, "metered-cache"))
        val res = provider.enrich(
            items = listOf(
                MetaBrainzProvider.EntityDescriptor("t1", "a1", "", "Neu!", "Hallogallo", "Neu!", "GBIND2400001")
            ),
            artists = emptyList(),
            ownedArtistNames = emptySet(),
            corroboratedArtistNames = emptySet(),
            alreadyEnrichedTracks = emptySet(),
            alreadyEnrichedArtistMbids = emptySet(),
            cache = cache,
            mbLimiter = HostLimiter(HostKind.MUSIC_BRAINZ),
            lbLimiter = HostLimiter(HostKind.LISTEN_BRAINZ),
            mbBudget = DiscoveryBudget(10),
            lbBudget = DiscoveryBudget(10),
            nowS = 1_000L
        )
        assertTrue(res.skippedMetered)
        assertEquals(0, calls.get())
        assertEquals(0, res.mbLiveCalls)
        assertEquals(0, res.lbLiveCalls)
    }

    @Test
    fun settingsExternalMetadataDefaultsOnAndEngineCleanlyRetractsProviderSignals() {
        assertTrue("externalMetadata must default ON", Settings().externalMetadata)
        val legacyJson = SettingsStore.toJson(Settings()).apply { remove("external_metadata") }
        assertTrue("legacy settings must upgrade to externalMetadata = true", SettingsStore.fromJson(legacyJson).externalMetadata)
        val offJson = SettingsStore.toJson(Settings(externalMetadata = false))
        assertFalse(SettingsStore.fromJson(offJson).externalMetadata)

        // Verify saved EntityTags + SimilarityEdges flow into Recommender and retract cleanly.
        val cat = Catalog()
        cat.put("t0", "Seed", "Neu!", "Neu!", "Brain", "Rock", 1972, 300, 5, false, null, true, "a0", "alb0")
        cat.put("t1", "Plain", "Other Band", "Other LP", "Ind", "Rock", 1974, 240, 0, false, null, false, "a1", "alb1")
        cat.put("t2", "CoListened", "Harmonia", "Musik", "Ind", "Rock", 1974, 240, 0, false, null, false, "a2", "alb2")

        val lbSaved = SavedProviderSignals()
        lbSaved.entityTags.add(
            com.resonance.music.providers.SavedEntityTags(
                com.resonance.music.providers.SavedEntityRef.Artist("a0"),
                mutableListOf(com.resonance.music.providers.SavedWeightedTag("krautrock", 1.0f))
            )
        )
        lbSaved.entityTags.add(
            com.resonance.music.providers.SavedEntityTags(
                com.resonance.music.providers.SavedEntityRef.Artist("a2"),
                mutableListOf(com.resonance.music.providers.SavedWeightedTag("krautrock", 1.0f))
            )
        )
        lbSaved.similarityEdges.add(
            com.resonance.music.providers.SavedSimilarity(
                com.resonance.music.providers.SavedEntityRef.Artist("a0"),
                com.resonance.music.providers.SavedEntityRef.Artist("a2"),
                0.9f,
                "co_listen"
            )
        )
        // Verify JSON round-trip preserves entityTags!
        val roundTripped = SavedProviderSignals.fromJson(lbSaved.toJson())
        assertEquals(2, roundTripped.entityTags.size)

        val sigs = mapOf(MetaBrainzProvider.PROVIDER_LISTENBRAINZ to roundTripped.toFfiContribution(MetaBrainzProvider.PROVIDER_LISTENBRAINZ, cat))
        val history = listOf(PlayEvent(0, 60L, true, PlaySource.LIBRARY))
        val tuning = Tuning(explorationShare = 0f, flow = 0f, diversityWeight = 0f)
        val profile = TasteProfile.build(cat, history, nowHour = null, providerSignals = sigs)
        val rec = Recommender(cat, seed = 0L, providerSignals = sigs, nowHour = { null })
        val withExt = rec.suggest(profile, history, n = 2, tuning = tuning, skip = setOf(0))
        assertEquals(2, withExt.first().songId)
        val scoreWithExt = withExt.first { it.songId == 2 }.score

        rec.removeSignals(MetaBrainzProvider.PROVIDER_LISTENBRAINZ)
        val withoutExt = rec.suggest(profile, history, n = 2, tuning = tuning, skip = setOf(0))
        val scoreWithoutExt = withoutExt.first { it.songId == 2 }.score
        assertTrue("retracting listenbrainz signals must drop score ($scoreWithExt -> $scoreWithoutExt)", scoreWithExt > scoreWithoutExt + 0.15f)
    }

    @Test
    fun tasteAarModuleHasZeroDependencyOnMetaBrainz() {
        val candidates = listOf(File("../taste"), File("taste"), File("android/taste"))
        val tasteDir = candidates.firstOrNull { it.isDirectory && File(it, "build.gradle.kts").exists() }
            ?: error("android/taste module not found from ${File(".").absolutePath}")
        val gradle = File(tasteDir, "build.gradle.kts").readText().lowercase()
        assertFalse("android/taste must not reference metabrainz", "metabrainz" in gradle)
        assertFalse("android/taste must not reference musicbrainz", "musicbrainz" in gradle)
        assertFalse("android/taste must not reference listenbrainz", "listenbrainz" in gradle)
    }

    @Test
    fun transientFailuresDoNotMarkEnrichedAndLabsAlgorithmIsCachedAcrossSessions() {
        val saw400 = AtomicInteger(0)
        mbServer.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path.orEmpty()
                return when {
                    path.startsWith("/ws/2/isrc/GBIND2400050") -> MockResponse().setResponseCode(503)
                        .addHeader("Retry-After", "60")
                        .setBody("busy")
                    path.startsWith("/ws/2/isrc/GBIND2400061") -> MockResponse().setResponseCode(200).setBody(
                        """{"recordings":[{"id":"r-1","title":"S1","artist-credit":[{"artist":{"id":"a-1","name":"Band One"}}]}]}"""
                    )
                    path.startsWith("/ws/2/isrc/GBIND2400062") -> MockResponse().setResponseCode(200).setBody(
                        """{"recordings":[{"id":"r-2","title":"S2","artist-credit":[{"artist":{"id":"a-2","name":"Band Two"}}]}]}"""
                    )
                    else -> MockResponse().setResponseCode(404).setBody("{}")
                }
            }
        }
        lbServer.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path.orEmpty()
                return when {
                    path.startsWith("/1/metadata/lookup/") -> MockResponse().setResponseCode(200).setBody("{}")
                    path == "/similar-artists/json" -> {
                        val arr = JSONArray(request.body.readUtf8())
                        val algo = arr.getJSONObject(0).getString("algorithm")
                        if (algo != "session_based_days_9999_active") {
                            saw400.incrementAndGet()
                            MockResponse().setResponseCode(400)
                                .setBody("""{"error":"use session_based_days_9999_active"}""")
                        } else {
                            MockResponse().setResponseCode(200).setBody(
                                """[{"reference_mbid":"a-1","similar_artist_mbid":"c-1","name":"Found One","score":100},
                                    {"reference_mbid":"a-2","similar_artist_mbid":"c-2","name":"Found Two","score":100}]"""
                            )
                        }
                    }
                    else -> MockResponse().setResponseCode(200).setBody("{}")
                }
            }
        }

        val cache = ApiCache(File(tempDir, "transient-and-algo"))
        val provider = MetaBrainzProvider(
            musicBrainzBaseUrl = mbServer.url("/").toString(),
            listenBrainzBaseUrl = lbServer.url("/").toString(),
            listenBrainzLabsBaseUrl = lbServer.url("/").toString(),
            sleepOnWait = false,
            unmeteredCheck = { true }
        )

        // 1. Transient 503 + open circuit breaker must NOT mark tracks as enriched.
        val resErr = provider.enrich(
            items = listOf(
                MetaBrainzProvider.EntityDescriptor("t-mb-1", "a1", "", "A", "S1", "", "GBIND2400050"),
                MetaBrainzProvider.EntityDescriptor("t-mb-2", "a2", "", "B", "S2", "", "GBIND2400051"),
                MetaBrainzProvider.EntityDescriptor("t-lb-miss", "a3", "", "C", "S3", "", "")
            ),
            artists = emptyList(),
            ownedArtistNames = emptySet(),
            corroboratedArtistNames = emptySet(),
            alreadyEnrichedTracks = emptySet(),
            alreadyEnrichedArtistMbids = emptySet(),
            cache = cache,
            mbLimiter = HostLimiter(HostKind.MUSIC_BRAINZ),
            lbLimiter = HostLimiter(HostKind.LISTEN_BRAINZ),
            mbBudget = DiscoveryBudget(10),
            lbBudget = DiscoveryBudget(10),
            nowS = 20_000L
        )
        assertFalse("503 item must not be marked enriched", "t-mb-1" in resErr.enrichedTrackIds)
        assertFalse("circuit-open skipped item must not be marked enriched", "t-mb-2" in resErr.enrichedTrackIds)
        assertTrue("definitive LB miss must be marked enriched", "t-lb-miss" in resErr.enrichedTrackIds)

        // 2. Discovered Labs algorithm persists in ApiCache and avoids 400 on Session 2.
        val mbFresh = HostLimiter(HostKind.MUSIC_BRAINZ)
        val lbFresh = HostLimiter(HostKind.LISTEN_BRAINZ)
        provider.enrich(
            items = listOf(MetaBrainzProvider.EntityDescriptor("q1", "qa1", "", "Band One", "S1", "", "GBIND2400061")),
            artists = emptyList(),
            ownedArtistNames = emptySet(),
            corroboratedArtistNames = emptySet(),
            alreadyEnrichedTracks = emptySet(),
            alreadyEnrichedArtistMbids = emptySet(),
            cache = cache,
            mbLimiter = mbFresh,
            lbLimiter = lbFresh,
            mbBudget = DiscoveryBudget(10),
            lbBudget = DiscoveryBudget(20),
            nowS = 30_000L
        )
        assertEquals(1, saw400.get())

        val res2 = provider.enrich(
            items = listOf(MetaBrainzProvider.EntityDescriptor("q2", "qa2", "", "Band Two", "S2", "", "GBIND2400062")),
            artists = emptyList(),
            ownedArtistNames = emptySet(),
            corroboratedArtistNames = emptySet(),
            alreadyEnrichedTracks = emptySet(),
            alreadyEnrichedArtistMbids = emptySet(),
            cache = cache,
            mbLimiter = mbFresh,
            lbLimiter = lbFresh,
            mbBudget = DiscoveryBudget(10),
            lbBudget = DiscoveryBudget(20),
            nowS = 30_500L
        )
        assertEquals("second session must reuse cached algorithm with zero extra 400s", 1, saw400.get())
        assertEquals(1, res2.artistLeads.size)
        assertEquals("Found Two", res2.artistLeads[0].artistName)
    }

    @Test
    fun bandMemberLeadsBothDirectionsScoreBandConnectionAndFalsePrefixIsRejected() {
        mbServer.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path.orEmpty()
                return when {
                    path.startsWith("/ws/2/isrc/GBIND2400010") -> MockResponse().setBody(
                        """{"recordings":[{"id":"rec-ls","title":"Solo","artist-credit":[{"artist":{"id":"art-ls","name":"Laetitia Sadier"}}]}]}"""
                    )
                    path.startsWith("/ws/2/isrc/GBIND2400011") -> MockResponse().setBody(
                        """{"recordings":[{"id":"rec-neu","title":"Hallogallo","artist-credit":[{"artist":{"id":"art-neu","name":"Neu!"}}]}]}"""
                    )
                    path.startsWith("/ws/2/artist/art-ls") -> MockResponse().setBody(
                        """{"id":"art-ls","name":"Laetitia Sadier","tags":[],"relations":[
                            {"type":"member of band","direction":"forward","target-type":"artist","artist":{"id":"art-sl","name":"Stereolab"}}
                        ]}"""
                    )
                    path.startsWith("/ws/2/artist/art-neu") -> MockResponse().setBody(
                        """{"id":"art-neu","name":"Neu!","tags":[],"relations":[
                            {"type":"member of band","direction":"backward","target-type":"artist","artist":{"id":"art-mr","name":"Michael Rother"}}
                        ]}"""
                    )
                    else -> MockResponse().setResponseCode(404).setBody("{}")
                }
            }
        }
        lbServer.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path.orEmpty()
                return if (path == "/similar-artists/json") {
                    MockResponse().setBody("""[{"reference_mbid":"art-neu","artist_mbid":"art-can","name":"Can","score":100}]""")
                } else {
                    MockResponse().setBody("{}")
                }
            }
        }
        qobuzServer.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path.orEmpty()
                return when {
                    path.startsWith("/catalog/search") && "Stereolab" in path -> MockResponse().setBody(
                        """{"artists":{"items":[{"id":6000,"name":"Stereolab","albums_count":0},{"id":6001,"name":"Stereolab","albums_count":12}]}}"""
                    )
                    path.startsWith("/catalog/search") && "Michael" in path -> MockResponse().setBody(
                        """{"artists":{"items":[{"id":6002,"name":"Michael Rother","albums_count":8}]}}"""
                    )
                    path.startsWith("/catalog/search") && "Can" in path -> MockResponse().setBody(
                        """{"artists":{"items":[{"id":6999,"name":"Candlemass","albums_count":15}]}}"""
                    )
                    path.startsWith("/artist/get") && "artist_id=6001" in path -> MockResponse().setBody(
                        """{"id":6001,"name":"Stereolab","albums_count":12,"albums":{"items":[{"id":"alb-sl","title":"Dots and Loops","artist":{"id":6001,"name":"Stereolab"},"genre":{"name":"Rock"},"label":{"name":"Duophonic","albums_count":20},"release_date_original":"1997-01-01","tracks_count":10,"release_type":"album","product_type":"album"}]}}"""
                    )
                    path.startsWith("/artist/get") && "artist_id=6002" in path -> MockResponse().setBody(
                        """{"id":6002,"name":"Michael Rother","albums_count":8,"albums":{"items":[{"id":"alb-mr","title":"Flammende Herzen","artist":{"id":6002,"name":"Michael Rother"},"genre":{"name":"Rock"},"label":{"name":"Sky","albums_count":30},"release_date_original":"1977-01-01","tracks_count":5,"release_type":"album","product_type":"album"}]}}"""
                    )
                    path.startsWith("/album/get") && "album_id=alb-sl" in path -> MockResponse().setBody(
                        """{"id":"alb-sl","title":"Dots and Loops","artist":{"id":6001,"name":"Stereolab"},"genre":{"name":"Rock"},"label":{"name":"Duophonic","albums_count":20},"release_date_original":"1997-01-01","tracks_count":1,"release_type":"album","product_type":"album","tracks":{"items":[{"id":91001,"title":"Brakhage","duration":330,"streamable":true}]}}"""
                    )
                    path.startsWith("/album/get") && "album_id=alb-mr" in path -> MockResponse().setBody(
                        """{"id":"alb-mr","title":"Flammende Herzen","artist":{"id":6002,"name":"Michael Rother"},"genre":{"name":"Rock"},"label":{"name":"Sky","albums_count":30},"release_date_original":"1977-01-01","tracks_count":1,"release_type":"album","product_type":"album","tracks":{"items":[{"id":91002,"title":"Feuerland","duration":420,"streamable":true}]}}"""
                    )
                    else -> MockResponse().setResponseCode(404).setBody("{}")
                }
            }
        }

        val cache = ApiCache(File(tempDir, "band-conn"))
        val provider = MetaBrainzProvider(
            musicBrainzBaseUrl = mbServer.url("/").toString(),
            listenBrainzBaseUrl = lbServer.url("/").toString(),
            listenBrainzLabsBaseUrl = lbServer.url("/").toString(),
            sleepOnWait = false,
            unmeteredCheck = { true }
        )
        val res = provider.enrich(
            items = listOf(
                MetaBrainzProvider.EntityDescriptor("q-ls-1", "qa-ls", "", "Laetitia Sadier", "Solo", "", "GBIND2400010"),
                MetaBrainzProvider.EntityDescriptor("q-neu-1", "qa-neu", "", "Neu!", "Hallogallo", "", "GBIND2400011")
            ),
            artists = listOf(
                MetaBrainzProvider.ArtistDescriptor("qa-ls", "Laetitia Sadier"),
                MetaBrainzProvider.ArtistDescriptor("qa-neu", "Neu!")
            ),
            ownedArtistNames = setOf("Laetitia Sadier", "Neu!"),
            corroboratedArtistNames = emptySet(),
            alreadyEnrichedTracks = emptySet(),
            alreadyEnrichedArtistMbids = emptySet(),
            cache = cache,
            mbLimiter = HostLimiter(HostKind.MUSIC_BRAINZ),
            lbLimiter = HostLimiter(HostKind.LISTEN_BRAINZ),
            mbBudget = DiscoveryBudget(15),
            lbBudget = DiscoveryBudget(15),
            nowS = 40_000L
        )

        val qApi = QobuzApi("app", "tok", emptyList(), baseUrl = qobuzServer.url("/").toString().trimEnd('/'))
        val qProv = QobuzTasteProvider(qApi, sleepOnWait = false)
        val resolved = qProv.resolveArtistLeads(
            leads = res.artistLeads,
            seeds = SeedSnapshot(),
            cache = cache,
            limiter = HostLimiter(HostKind.QOBUZ_DISCOVERY),
            budget = DiscoveryBudget(15),
            nowS = 40_100L,
            maxLeads = 5
        )
        assertTrue("Candlemass must not falsely match Can", resolved.albums.none { it.artist == "Candlemass" })
        assertEquals(CacheLookup.Miss, cache.get("qobuz/resolve", "can", nowS = 40_100L + 86_400L))
        assertTrue("Stereolab must resolve 12-album artist 6001 over 0-album 6000", resolved.albums.any { it.artistId == "6001" })
        assertTrue("Michael Rother backward band-member lead must resolve", resolved.albums.any { it.artistId == "6002" })

        // Verify CandidatePoolStore persists enrichedTrackIds & enrichedArtistMbids across restarts!
        val poolStore = com.resonance.music.providers.CandidatePoolStore(File(tempDir, "pool"))
        val poolCat = Catalog()
        poolStore.save(
            com.resonance.music.providers.CandidatePoolStore.PoolData(
                userId = "u1",
                updatedAtS = 12_345L,
                catalog = poolCat,
                genreParents = emptyMap(),
                providerSignals = emptyMap(),
                trackAges = emptyMap(),
                albumAges = emptyMap(),
                enrichedTrackIds = res.enrichedTrackIds.toSet(),
                enrichedArtistMbids = res.enrichedArtistMbids.toSet()
            )
        )
        val reloaded = poolStore.load("u1", nowS = 40_200L)!!
        assertEquals(res.enrichedTrackIds.toSet(), reloaded.enrichedTrackIds)
        assertEquals(res.enrichedArtistMbids.toSet(), reloaded.enrichedArtistMbids)

        // Verify BOTH forward (Stereolab) and backward (Michael Rother) emit BandConnection in the real engine!
        val cat = Catalog()
        cat.put("q-ls-1", "Solo", "Laetitia Sadier", "Silencio", "Drag City", "Pop", 2012, 240, 5, false, null, true, "qa-ls", "q-alb-ls")
        cat.put("q-neu-1", "Hallogallo", "Neu!", "Neu!", "Brain", "Rock", 1972, 600, 5, false, null, true, "qa-neu", "q-alb-neu")
        for (t in resolved.tracks) {
            cat.put(t.id, t.title, t.artist, t.album, t.label, t.genre, t.year, t.durationS, 0, t.hires, t.cover, false, t.artistId, t.albumId)
        }
        val mergedMb = SavedProviderSignals().apply {
            mergeFrom(res.musicBrainzSignals)
            resolved.extraProviderSignals[MetaBrainzProvider.PROVIDER_MUSICBRAINZ]?.let(::mergeFrom)
        }
        val sigs = mapOf(
            MetaBrainzProvider.PROVIDER_MUSICBRAINZ to mergedMb.toFfiContribution(MetaBrainzProvider.PROVIDER_MUSICBRAINZ, cat)
        )
        val history = listOf(
            PlayEvent(0, 60L, true, PlaySource.LIBRARY),
            PlayEvent(1, 60L, true, PlaySource.LIBRARY)
        )
        val profile = TasteProfile.build(cat, history, nowHour = null, providerSignals = sigs)
        val rec = Recommender(cat, seed = 0L, providerSignals = sigs, nowHour = { null })
        val picks = rec.suggest(profile, history, n = 5, tuning = Tuning(), skip = setOf(0, 1))
        val slPick = picks.first { cat.songs[it.songId].title == "Brakhage" }
        val mrPick = picks.first { cat.songs[it.songId].title == "Feuerland" }
        assertTrue(
            "forward band-member lead (Stereolab) must emit BandConnection reason, got ${slPick.reasons}",
            slPick.reasons.any { "band connection" in it && "Laetitia Sadier" in it }
        )
        assertTrue(
            "backward band-member lead (Michael Rother) must emit BandConnection reason, got ${mrPick.reasons}",
            mrPick.reasons.any { "band connection" in it && "Michael Rother" in it }
        )
    }
}
