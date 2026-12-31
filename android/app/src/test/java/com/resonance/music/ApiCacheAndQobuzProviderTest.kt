package com.resonance.music

import com.resonance.music.data.ApiCache
import com.resonance.music.data.CacheLookup
import com.resonance.music.model.Catalog
import com.resonance.music.net.QobuzApi
import com.resonance.music.providers.CandidatePoolStore
import com.resonance.music.providers.LabelSeed
import com.resonance.music.providers.QobuzTasteProvider
import com.resonance.music.providers.SeedSnapshot
import com.resonance.music.taste.Recommender
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.Tuning
import com.resonance.music.taste.ffi.AcquireOutcome
import com.resonance.music.taste.ffi.CircuitState
import com.resonance.music.taste.ffi.DiscoveryBudget
import com.resonance.music.taste.ffi.HostKind
import com.resonance.music.taste.ffi.HostLimiter
import com.resonance.music.taste.ffi.cacheFilenameHex
import com.resonance.music.taste.ffi.cacheTierPolicy
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

class ApiCacheAndQobuzProviderTest {

    private lateinit var tempDir: File
    private lateinit var server: MockWebServer

    @Before
    fun setUp() {
        tempDir = Files.createTempDirectory("resonance-phase2-test").toFile()
        server = MockWebServer().also { it.start() }
    }

    @After
    fun tearDown() {
        server.shutdown()
        tempDir.deleteRecursively()
    }

    private fun readFixture(name: String): String {
        val candidates = listOf(
            File("../tests/fixtures/$name"),
            File("../../tests/fixtures/$name"),
            File("tests/fixtures/$name")
        )
        val file = candidates.firstOrNull { it.exists() }
            ?: error("fixture $name not found from ${File(".").absolutePath}")
        return file.readText()
    }

    @Test
    fun apiCacheNeverRewritesIndexOnReadHitsAndSupportsNegativeCaching() {
        val cache = ApiCache(File(tempDir, "api-cache"))
        cache.put("qobuz/album", "alb-1", """{"id":"alb-1"}""", nowS = 1_000L)
        cache.flush()
        val writesBefore = cache.indexWrites("qobuz/album")

        for (t in 1_001L..1_030L) {
            assertEquals(
                CacheLookup.Hit("""{"id":"alb-1"}"""),
                cache.get("qobuz/album", "alb-1", nowS = t)
            )
        }
        assertEquals("read hits must never rewrite index.json", writesBefore, cache.indexWrites("qobuz/album"))

        // Negative cache entry lasts negativeTtlS (7 days for qobuz/album).
        val tier = cacheTierPolicy("qobuz/album")
        cache.putMiss("qobuz/album", "missing-404", nowS = 2_000L)
        assertEquals(CacheLookup.Miss, cache.get("qobuz/album", "missing-404", nowS = 2_000L + tier.negativeTtlS.toLong()))
        assertEquals(CacheLookup.Absent, cache.get("qobuz/album", "missing-404", nowS = 2_000L + tier.negativeTtlS.toLong() + 1L))

        // Filenames use 32-char SHA-256 hex stem.
        assertEquals(32, cacheFilenameHex("alb-1").length)
        val albumDir = File(File(File(tempDir, "api-cache"), "qobuz"), "album")
        val dataFiles = albumDir.listFiles()?.filter { it.name != "index.json" }.orEmpty()
        assertEquals(1, dataFiles.size)
        assertEquals(32 + 5, dataFiles[0].name.length)
        assertFalse(dataFiles[0].name.endsWith(".tmp"))
    }

    @Test
    fun apiCacheSingleFlightDeduplicatesConcurrentMisses() {
        val cache = ApiCache(File(tempDir, "sf-cache"))
        val fetches = AtomicInteger(0)
        val threads = 10
        val start = CountDownLatch(1)
        val done = CountDownLatch(threads)
        val pool = Executors.newFixedThreadPool(threads)
        val bodies = Array(threads) { "" }

        for (i in 0 until threads) {
            pool.execute {
                start.await()
                val res = cache.getOrFetch("qobuz/label", "lbl-7", nowS = 500L) {
                    fetches.incrementAndGet()
                    Thread.sleep(35)
                    """{"name":"Houndstooth"}"""
                }
                bodies[i] = (res.lookup as CacheLookup.Hit).body
                done.countDown()
            }
        }
        start.countDown()
        done.await()
        pool.shutdown()

        assertEquals(1, fetches.get())
        for (b in bodies) assertEquals("""{"name":"Houndstooth"}""", b)
    }

    @Test
    fun sharedPolitenessFfiEnforcesLimitsAndCircuitBreaker() {
        val lim = HostLimiter(HostKind.QOBUZ_DISCOVERY)
        assertEquals(AcquireOutcome.Granted, lim.tryAcquire(0UL))
        assertEquals(AcquireOutcome.Wait(200UL), lim.tryAcquire(0UL))
        assertEquals(AcquireOutcome.Granted, lim.tryAcquire(200UL))
        assertEquals(AcquireOutcome.Granted, lim.tryAcquire(400UL))
        assertEquals(3, lim.inFlight())
        lim.releaseStatus(450UL, 429, null, null, null)
        assertEquals(CircuitState.OPEN, lim.circuitState(450UL))
        assertTrue(lim.tryAcquire(500UL) is AcquireOutcome.CircuitOpen)

        val budget = DiscoveryBudget(2)
        assertTrue(budget.tryConsume())
        assertTrue(budget.tryConsume())
        assertFalse(budget.tryConsume())
        assertTrue(budget.exhausted())
    }

    @Test
    fun performersParserExtractsCreditsCleanly() {
        val raw = "Djrum, MainArtist, Producer - Felix Manuel, Composer, Arranger - Evren Göknar, Mastering Engineer"
        val parsed = QobuzTasteProvider.parsePerformers(raw, "Felix Manuel")
        assertTrue(("Djrum" to "producer") in parsed)
        assertTrue(("Felix Manuel" to "composer") in parsed)
        assertTrue(("Felix Manuel" to "collaborator") in parsed)
        assertTrue(("Evren Göknar" to "engineer") in parsed)
        assertEquals(1, parsed.count { it == ("Felix Manuel" to "composer") })
    }

    @Test
    fun qobuzTasteProviderUsesFixturesCacheLimiterBudgetAndPersistsPool() {
        val genreList = readFixture("qobuz_genre_list.json")
        val labelGet = readFixture("qobuz_label_get.json")
        val artistSimilar = readFixture("qobuz_artist_similar.json")
        val radioAlbum = readFixture("qobuz_radio_album.json")
        val radioTrack = readFixture("qobuz_radio_track.json")
        val albumFeatured = readFixture("qobuz_album_featured.json")

        val radioArtist = """
            {"algorithm":"radio","tracks":{"items":[
              {"id":1001,"title":"Self 1","duration":200,"artists":[{"id":902548,"name":"Djrum"}],"album":{"id":"ra1","title":"A1","genre":{"id":65,"name":"Ambient","path":[64,65]},"label":{"id":1,"name":"Houndstooth"}}},
              {"id":1002,"title":"Self 2","duration":200,"artists":[{"id":902548,"name":"Djrum"}],"album":{"id":"ra1","title":"A1","genre":{"id":65,"name":"Ambient","path":[64,65]},"label":{"id":1,"name":"Houndstooth"}}},
              {"id":1003,"title":"Self 3","duration":200,"artists":[{"id":902548,"name":"Djrum"}],"album":{"id":"ra1","title":"A1","genre":{"id":65,"name":"Ambient","path":[64,65]},"label":{"id":1,"name":"Houndstooth"}}},
              {"id":2001,"title":"Other 1","duration":210,"artists":[{"id":7777,"name":"New Voice"}],"album":{"id":"ra2","title":"A2","genre":{"id":65,"name":"Ambient","path":[64,65]},"label":{"id":2,"name":"Tiny Wax"}}}
            ]}}
        """.trimIndent()
        val artistAlbums = """
            {"id":53272,"name":"Squarepusher","albums_count":98,"albums":{"items":[
              {"id":"sq-1","title":"Ultravisitor","tracks_count":15,"release_type":"album","product_type":"album",
               "genre":{"id":67,"name":"Drum 'n' bass","path":[64,67]},"label":{"id":10,"name":"Warp","albums_count":400},"release_date_original":"2004-03-08"}
            ]}}
        """.trimIndent()
        val albumSuggest = """
            {"albums":{"items":[
              {"id":"sug-indie","title":"Micro Indie Gem","tracks_count":10,"release_type":"album","product_type":"album",
               "artist":{"id":8888,"name":"Unheard Indie"},"genre":{"id":65,"name":"Ambient","path":[64,65]},
               "label":{"id":99,"name":"Tiny Cassette","albums_count":12},"release_date_original":"2024-01-10"},
              {"id":"sug-major","title":"Major Pop","tracks_count":10,"release_type":"album","product_type":"album",
               "artist":{"id":902548,"name":"Djrum"},"genre":{"id":112,"name":"Pop/Rock","path":[112]},
               "label":{"id":100,"name":"Universal Music UK","albums_count":9000},"release_date_original":"2024-01-10"}
            ]}}
        """.trimIndent()
        val albumGetIndie = """
            {"id":"sug-indie","title":"Micro Indie Gem","tracks_count":10,"release_type":"album","product_type":"album",
             "artist":{"id":8888,"name":"Unheard Indie","albums_count":3},"genre":{"id":65,"name":"Ambient","path":[64,65]},
             "label":{"id":99,"name":"Tiny Cassette","albums_count":12},"release_date_original":"2024-01-10",
             "tracks":{"items":[{"id":99001,"title":"Opening Drift","duration":240,"streamable":true,"isrc":"GBIND2400001","performers":"Unheard Indie, MainArtist - Sam Producer, Producer"}]}}
        """.trimIndent()

        val requestCount = AtomicInteger(0)
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                requestCount.incrementAndGet()
                val p = request.path.orEmpty()
                return when {
                    "genre/list" in p -> MockResponse().setBody(genreList)
                    "label/get" in p -> MockResponse().setBody(labelGet)
                    "artist/getSimilarArtists" in p -> MockResponse().setBody(artistSimilar)
                    "artist/get?" in p -> MockResponse().setBody(artistAlbums)
                    "album/suggest" in p -> MockResponse().setBody(albumSuggest)
                    "album/getFeatured" in p -> MockResponse().setBody(albumFeatured)
                    "radio/album" in p -> MockResponse().setBody(radioAlbum)
                    "radio/track" in p -> MockResponse().setBody(radioTrack)
                    "radio/artist" in p -> MockResponse().setBody(radioArtist)
                    "album_id=sug-indie" in p -> MockResponse().setBody(albumGetIndie)
                    else -> MockResponse().setResponseCode(404).setBody("""{"status":"error","code":404,"message":"No result"}""")
                }
            }
        }

        val baseUrl = server.url("").toString().trimEnd('/')
        val api = QobuzApi("app", "tok", emptyList(), baseUrl = baseUrl)
        val cache = ApiCache(File(tempDir, "provider-cache"))
        val limiter = HostLimiter(HostKind.QOBUZ_DISCOVERY)
        val provider = QobuzTasteProvider(api, sleepOnWait = false)

        val seeds = SeedSnapshot(
            albumSeeds = listOf("i652ck8sys9gc"),
            artistSeeds = listOf("902548"),
            trackSeeds = listOf("318712270"),
            nicheLabelSeeds = listOf(LabelSeed("6660130", "Houndstooth", 320, 0.8f)),
            rootGenreIds = listOf(64),
            ownedArtistIds = setOf("902548"),
            likedGenres = mapOf("ambient" to 1.0f),
            pullSeed = 0L
        )

        val out1 = provider.discover(seeds, cache, limiter, DiscoveryBudget(20), nowS = 10_000L)
        assertTrue("live calls within 20 budget: ${out1.liveCalls}", out1.liveCalls <= 20)
        assertEquals("Electronic", out1.genreParents[64])
        assertTrue(out1.albums.isNotEmpty())
        assertTrue(out1.tracks.isNotEmpty())
        assertTrue(out1.signals.similarityEdges.isNotEmpty())
        assertTrue(out1.signals.credits.any { it.personName == "Sam Producer" && it.role == "producer" })

        // Radio artist self-tracks capped at <= 2.
        val selfRadio = out1.tracks.count { it.id in setOf("1001", "1002", "1003") }
        assertEquals(2, selfRadio)

        // Score-before-expand prioritizes unheard niche indie over known-artist major.
        val idxIndie = out1.albums.indexOfFirst { it.id == "sug-indie" }
        val idxMajor = out1.albums.indexOfFirst { it.id == "sug-major" }
        assertTrue(idxIndie in 0 until idxMajor)

        val callsAfterFirst = requestCount.get()

        // Second pull inside cache TTL -> 0 live calls!
        val out2 = provider.discover(seeds, cache, limiter, DiscoveryBudget(20), nowS = 10_060L)
        assertEquals(0, out2.liveCalls)
        assertEquals(callsAfterFirst, requestCount.get())
        assertTrue(out2.cacheHits > 0)

        // Verify unexpanded noted album metadata flows cleanly into TasteProfile + Recommender
        // and CandidatePoolStore persists & prunes properly.
        val cat = Catalog()
        cat.noteAlbum(
            title = "Unexpanded Saved Gem",
            tracksCount = 10,
            releaseType = "album",
            productType = "album",
            albumId = "saved-unexp",
            artist = "Saved Artist",
            artistQid = "a-saved",
            genre = "Ambient",
            parentGenre = "Electronic",
            label = "Tiny Cassette",
            year = 2023,
            inLibrary = true,
            labelAlbumsCount = 12
        )
        cat.noteAlbum(
            title = "Unexpanded Candidate",
            tracksCount = 9,
            releaseType = "album",
            productType = "album",
            albumId = "cand-unexp",
            artist = "Brand New Artist",
            artistQid = "a-new",
            genre = "Ambient",
            parentGenre = "Electronic",
            label = "Tiny Cassette",
            year = 2024,
            inLibrary = false,
            labelAlbumsCount = 12
        )
        val profile = TasteProfile.build(cat, emptyList(), nowHour = null)
        assertTrue("unexpanded saved album must shape TasteProfile genre", profile.genre.containsKey("Ambient"))
        assertTrue("unexpanded saved album must shape TasteProfile label", profile.label.containsKey("Tiny Cassette"))

        val rec = Recommender(cat, seed = 0L, nowHour = { null })
        val albSugs = rec.suggestAlbums(profile, emptyList(), 5, Tuning())
        val candSug = albSugs.firstOrNull { it.title == "Unexpanded Candidate" }
        assertNotNull("unexpanded candidate album must be suggested with full metadata", candSug)
        assertEquals("Brand New Artist", candSug!!.artist)
        assertEquals("Ambient", candSug.genre)
        assertEquals("Tiny Cassette", candSug.label)
        assertEquals(2024, candSug.year)

        // CandidatePoolStore round-trip + 30-day aging eviction.
        val poolStore = CandidatePoolStore(tempDir)
        val saved = CandidatePoolStore.PoolData(
            userId = "u42",
            updatedAtS = 10_000L,
            catalog = cat,
            genreParents = out1.genreParents,
            providerSignals = mapOf("qobuz" to out1.signals),
            trackAges = emptyMap(),
            albumAges = mapOf("cand-unexp" to (10_000L to 0))
        )
        assertTrue(poolStore.save(saved))
        val reloaded = poolStore.load("u42", nowS = 10_100L)
        assertNotNull(reloaded)
        assertEquals("Electronic", reloaded!!.genreParents[64])
        assertFalse(reloaded.providerSignals["qobuz"]!!.isEmpty)

        // Past 30 days: aged album is pruned.
        val expired = poolStore.load("u42", nowS = 10_000L + CandidatePoolStore.MAX_AGE_S + 1L)
        assertNotNull(expired)
        assertFalse(expired!!.catalog.albumTitles.contains("Unexpanded Candidate"))
    }

    @Test
    fun malformed200DoesNotPoisonCacheOrTripCircuitAndOpenCircuitDoesNotBurnBudget() {
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse =
                MockResponse().setBody("<html>Captive Portal</html>")
        }
        val baseUrl = server.url("").toString().trimEnd('/')
        val api = QobuzApi("app", "tok", emptyList(), baseUrl = baseUrl)
        val cache = ApiCache(File(tempDir, "malformed-cache"))
        val limiter = HostLimiter(HostKind.QOBUZ_DISCOVERY)
        val provider = QobuzTasteProvider(api, sleepOnWait = false)

        val out = provider.discover(SeedSnapshot(), cache, limiter, DiscoveryBudget(20), nowS = 5_000L)
        assertTrue(out.notes.isNotEmpty())
        assertEquals(CacheLookup.Absent, cache.get("qobuz/genre_list", "root", nowS = 5_001L))
        assertEquals("limiter slot must be released once on malformed JSON", 0, limiter.inFlight())
        assertEquals(
            "malformed JSON must not double-release or trip circuit breaker",
            CircuitState.CLOSED,
            limiter.circuitState(5_001_000UL)
        )

        // Trip circuit breaker with 429; discover must spend 0 budget tokens.
        assertEquals(AcquireOutcome.Granted, limiter.tryAcquire(5_002_000UL))
        limiter.releaseStatus(5_002_050UL, 429, null, null, null)
        val budgetOpen = DiscoveryBudget(20)
        provider.discover(SeedSnapshot(), cache, limiter, budgetOpen, nowS = 5_003L)
        assertEquals(0, budgetOpen.spent())

        // releaseAborted frees concurrency slot cleanly.
        val lim2 = HostLimiter(HostKind.QOBUZ_DISCOVERY)
        assertEquals(AcquireOutcome.Granted, lim2.tryAcquire(0UL))
        assertEquals(1, lim2.inFlight())
        lim2.releaseAborted()
        assertEquals(0, lim2.inFlight())
    }

    @Test
    fun radioTracksHonorRightsAndCandidatePoolEvictsOldestAlbumsFirst() {
        val radioJson = org.json.JSONObject(
            """
            {"tracks":{"items":[
              {"id":1,"title":"Blocked","duration":180,"rights":{"streamable":false,"hires_streamable":false},"artists":[{"id":10,"name":"A"}]},
              {"id":2,"title":"HiRes","duration":200,"rights":{"streamable":true,"hires_streamable":true},"audio_info":{"maximum_bit_depth":24},"artists":[{"id":11,"name":"B"}]}
            ]}}
            """.trimIndent()
        )
        val parsed = QobuzApi.parseRadioTracks(radioJson)
        assertEquals(2, parsed.size)
        assertFalse(parsed[0].streamable)
        assertTrue(parsed[1].streamable)
        assertTrue(parsed[1].hires)

        // Label specificity ranks small indie ahead of conglomerate.
        val indie = QobuzTasteProvider.labelSpecificity("Houndstooth", 320)
        val major = QobuzTasteProvider.labelSpecificity("Universal Music UK", 320)
        assertTrue("indie ($indie) must outrank conglomerate ($major)", indie > major * 2f)

        // CandidatePoolStore keeps newest ALBUM_POOL_CAP albums when over cap.
        val cat = Catalog()
        val ages = HashMap<String, Pair<Long, Int>>()
        val total = CandidatePoolStore.ALBUM_POOL_CAP + 5
        for (i in 0 until total) {
            val qid = "alb-$i"
            cat.noteAlbum(
                title = "Album $i",
                tracksCount = 10,
                releaseType = "album",
                productType = "album",
                albumId = qid,
                artist = "Artist $i",
                genre = "Ambient"
            )
            ages[qid] = (1_000L + i.toLong()) to 0
        }
        val poolStore = CandidatePoolStore(tempDir)
        assertTrue(
            poolStore.save(
                CandidatePoolStore.PoolData(
                    userId = "u-cap",
                    updatedAtS = 2_000L,
                    catalog = cat,
                    genreParents = emptyMap(),
                    providerSignals = emptyMap(),
                    trackAges = emptyMap(),
                    albumAges = ages
                )
            )
        )
        val loaded = poolStore.load("u-cap", nowS = 2_000L)
        assertNotNull(loaded)
        assertEquals(CandidatePoolStore.ALBUM_POOL_CAP, loaded!!.catalog.albumTitles.size)
        assertTrue(
            "newest album must be retained",
            loaded.catalog.albumTitles.contains("Album ${total - 1}")
        )
        assertFalse(
            "oldest album must be evicted first",
            loaded.catalog.albumTitles.contains("Album 0")
        )
    }
}
