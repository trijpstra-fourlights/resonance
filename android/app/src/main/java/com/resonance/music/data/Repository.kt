package com.resonance.music.data

import android.content.Context
import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import com.resonance.music.model.Catalog
import com.resonance.music.model.Kind
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.model.Song
import com.resonance.music.model.orderedAlbumSongs
import com.resonance.music.net.Credentials
import com.resonance.music.net.WEB_APP_ID
import com.resonance.music.net.QobuzApi
import com.resonance.music.net.QobuzException
import com.resonance.music.net.RemotePlaylist
import com.resonance.music.net.RemoteArtistPage
import com.resonance.music.net.RemoteAlbum
import com.resonance.music.net.SearchReply
import com.resonance.music.net.RemoteTrack
import com.resonance.music.search.SearchIndex
import com.resonance.music.search.SearchResults
import com.resonance.music.net.MediaFile
import com.resonance.music.net.StreamLadder
import com.resonance.music.play.SignedTrack
import com.resonance.music.providers.CandidatePoolStore
import com.resonance.music.providers.LabelSeed
import com.resonance.music.providers.MetaBrainzProvider
import com.resonance.music.providers.QobuzTasteProvider
import com.resonance.music.providers.SavedProviderSignals
import com.resonance.music.providers.SeedSnapshot
import com.resonance.music.taste.Recommender
import com.resonance.music.taste.buildFfiImpressions
import com.resonance.music.taste.ffi.DiscoveryBudget
import com.resonance.music.taste.ffi.HostKind
import com.resonance.music.taste.ffi.HostLimiter
import com.resonance.music.taste.ffi.SignalContribution as FfiSignalContribution
import com.resonance.music.taste.ffi.politenessConstants
import com.resonance.music.taste.ALBUM_SUGGESTION_LIMIT
import com.resonance.music.taste.AlbumSuggestion
import com.resonance.music.taste.EXCLUDE_QUEUED_TRACKS
import com.resonance.music.taste.EXCLUDE_SEED_TRACKS
import com.resonance.music.taste.SUGGESTION_BATCH
import com.resonance.music.taste.SUGGESTION_PAGES_KEPT
import com.resonance.music.taste.ShelfEntry
import com.resonance.music.taste.Suggestion
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.radioSeedPlan
import com.resonance.music.taste.seedTrackIds
import com.resonance.music.taste.upstreamSeedOrder
import com.resonance.music.taste.varietySeed
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader

/**
 * The app's single meeting point for the three things that matter: the Qobuz
 * account's library, the play history the taste engine learns from, and the two
 * upstream sources that make a suggestion list worth reading.
 *
 * Nothing here touches the UI; every network call is a suspend function so the
 * screens never block on Qobuz.
 */
class Repository private constructor(private val ctx: Context) {

    val store = Store(ctx)

    @Volatile var library = Catalog()
        private set
    @Volatile var catalog = Catalog()
        private set
    /** catalogue + upstream + the Qobuz hits this session's searches brought in;
     *  the search index and every album/artist lookup resolve against this, so a
     *  hit's ids stay valid. */
    @Volatile var merged = Catalog()
        private set
    @Volatile var profile = TasteProfile()
        private set
    @Volatile var suggestions: List<Suggestion> = emptyList()
        private set
    /** Told whenever [albumSuggestions] is replaced, on whichever thread
     *  replaced it. The car's Quick pick (`PlaybackService`) listens, so a
     *  dashboard that is showing the dial's releases is told to read them
     *  again when the shelf is ranked anew or a page is stepped to. */
    private val albumShelfListeners = java.util.concurrent.CopyOnWriteArrayList<() -> Unit>()

    fun addAlbumShelfListener(listener: () -> Unit) {
        albumShelfListeners.add(listener)
    }

    fun removeAlbumShelfListener(listener: () -> Unit) {
        albumShelfListeners.remove(listener)
    }

    /** The whole-release shelf, ranked by the same profile (see
     *  `taste::Recommender::suggestAlbums`). The dial and the "Albums for you"
     *  row both read this. Set only by the ranking here, and by the JVM tests:
     *  the sample library ranks no whole release of its own (its records
     *  carry no release type), and `PlayUndoTest` plays a shelf through
     *  `AppModel.playAlbum`. */
    @Volatile var albumSuggestions: List<AlbumSuggestion> = emptyList()
        // set from a test only to stand a shelf in for the sample library,
        // whose undescribed releases the engine rightly holds back
        @androidx.annotation.VisibleForTesting internal set(value) {
            field = value
            for (listener in albumShelfListeners) listener()
        }
    @Volatile var history: List<PlayEvent> = emptyList()
        private set
    /** The account's playlists, read with the library. The desktop copy's
     *  Playlists screen has had these from the first build; the phone lists the
     *  same ones, because `app/FEATURES.md` says every copy keeps them. */
    @Volatile var playlists: List<RemotePlaylist> = emptyList()
        private set
    @Volatile var status: String = "Starting…"
        private set
    @Volatile var demo = false
        private set
    @Volatile var upstreamTracks = 0
        private set
    @Volatile var upstreamNote: String = ""
        private set
    @Volatile var lastDiscoveryAt: Long = 0L
        private set
    @Volatile var pendingDiscoveries: Int = 0
        private set
    @Volatile var topUpBanner: String = ""
        private set
    /** The releases whose sleeve has been waved off the wheel, remembered across
     *  runs. The album shelf and the wheel leave them out, and their artists and
     *  genres fall with them — the gesture teaches the engine. */
    @Volatile var wavedAway: Set<Int> = emptySet()
        private set
    /** The order a release's tracks were read from Qobuz in, by album key, so a
     *  freshly opened album lists its tracks in the release's own order rather
     *  than in whatever order they happened to be filed. */
    @Volatile var albumOrder: Map<Int, List<String>> = emptyMap()
        private set

    /**
     * What the player must not offer back as a suggestion: every track in the
     * play queue, and the one playing. The original reads exactly this off its
     * queue (`Lcx8;->f` fills `listenedTracksIds` from the queue's last
     * [com.resonance.music.taste.LISTENED_WINDOW] entries) and drops those
     * tracks from the reply (`Lfr4;->a`).
     */
    @Volatile var queuedIds: Set<Int> = emptySet()
        private set

    /** The tracks one suggestion request must not offer back: what is queued or
     *  playing, plus — when [EXCLUDE_SEED_TRACKS] — the tracks the batch's taste
     *  was read from, which `Lfr4;->a` filters out in its second pass. */
    private fun exclusions(): Set<Int> {
        val out = HashSet<Int>()
        if (EXCLUDE_QUEUED_TRACKS) out.addAll(queuedIds)
        if (EXCLUDE_SEED_TRACKS) out.addAll(seedTrackIds(history))
        return out
    }

    /**
     * The player tells the engine what is queued, so a fresh batch is other
     * music rather than the same records again. Called whenever the queue
     * changes (see `AppModel.publishQueue`), which is what makes the rule
     * visible while the app is open rather than only at the next start.
     */
    fun setQueueExclusions(ids: Set<Int>) {
        if (ids == queuedIds) return
        queuedIds = ids
        synchronized(lock) {
            rebuildLists()
            pushPage()
        }
    }

    /**
     * One batch, kept as a page of the For you playlist: the tracks, the album
     * shelf and the track shelf that were on screen together. Keeping them
     * together is what makes "back" mean the batch the person was looking at.
     */
    private data class SuggestionPage(
        val tracks: List<Suggestion>,
        val albums: List<AlbumSuggestion>,
        val shelf: List<ShelfEntry>
    )

    /** The pages built so far, and which one is on screen. */
    @Volatile private var pages: List<SuggestionPage> = emptyList()
    @Volatile var pageIndex: Int = 0
        private set

    val pageCount: Int get() = pages.size

    /** Every page built, in the order they were built. */
    private fun rebuildLists() {
        val set = store.settings()
        val sigs = boundProviderSignals(catalog)
        profile = TasteProfile.build(catalog, history, providerSignals = sigs)
        rankLists(set.tuning, set.tuning.share(), sigs)
    }

    /** The salt of the variety seed (report of 2026-12-20: "de suggestions zijn
     *  elke keer hetzelfde"): rolled when the app starts and on every
     *  [newBatch]. The seed mixes it with the day and the part of the day, so
     *  the batch moves with the clock but does not churn after every play. */
    @Volatile private var varietySalt: Long = freshSalt()

    /** The variety seed the lists are ranked with right now; 0 (the fixed
     *  ranking) while the salt is 0. */
    private fun currentSeed(): Long = if (varietySalt == 0L) 0L else varietySeed(varietySalt)

    /** A random salt — or 0 under Robolectric, so the JVM tests and the
     *  phone screenshots keep the fixed ranking they were written against. */
    private fun freshSalt(): Long =
        if (android.os.Build.FINGERPRINT == "robolectric") 0L
        else kotlin.random.Random.nextLong().let { if (it == 0L) 1L else it }

    /** Outcome of pressing the unified "Refresh all" action. */
    data class RefreshAllResult(
        val debounced: Boolean,
        val rotated: Boolean,
        val shouldTopUp: Boolean,
        val pageIndex: Int,
        val pageCount: Int
    )

    /** A fresh non-zero salt strictly different from [current], so consecutive
     *  "Refresh all" taps advance cluster spotlight (deterministic under Robolectric). */
    private fun nextSalt(current: Long): Long {
        if (android.os.Build.FINGERPRINT == "robolectric") {
            return if (current == 0L) 1L else (current + 2L) or 1L
        }
        val rolled = kotlin.random.Random.nextLong().let { if (it == 0L) 1L else it }
        return if (rolled == current) (current + 2L) or 1L else rolled
    }

    /**
     * Unified "Refresh all": 500 ms debounced, instant 0 ms local rotation
     * across Quick pick, Albums for you, and For you playlist/picks with 0%
     * overlap against the previous batch, persistent impression logging,
     * `Earlier page` preservation, and a budgeted background top-up decision.
     */
    fun refreshAll(
        nowMs: Long = System.currentTimeMillis(),
        nowS: Long = ApiCache.nowSeconds()
    ): RefreshAllResult {
        synchronized(lock) {
            if (lastRefreshAllMs != Long.MIN_VALUE &&
                (nowMs - lastRefreshAllMs) < Brakes.REFRESH_DEBOUNCE_MS
            ) {
                return RefreshAllResult(
                    debounced = true,
                    rotated = false,
                    shouldTopUp = false,
                    pageIndex = pageIndex,
                    pageCount = pages.size
                )
            }
            lastRefreshAllMs = nowMs

            // 1. Collect every currently displayed track and release across all taste surfaces.
            val shownTracks = LinkedHashSet<Int>(suggestions.size + shelfEntries.size)
            val shownAlbums = LinkedHashSet<Int>(albumSuggestions.size + shelfEntries.size)
            for (s in suggestions) shownTracks.add(s.songId)
            for (a in albumSuggestions) shownAlbums.add(a.albumKey)
            for (entry in shelfEntries) {
                when (entry) {
                    is ShelfEntry.Track -> shownTracks.add(entry.song.id)
                    is ShelfEntry.Release -> shownAlbums.add(entry.albumKey)
                }
            }

            if (shownTracks.isNotEmpty() || shownAlbums.isNotEmpty()) {
                if (impressions.userId.isBlank() && store.userId.isNotBlank()) {
                    impressions.userId = store.userId
                }
                impressions.recordFromCatalog(catalog, shownTracks, shownAlbums, nowS)
                impressionStore.save(impressions)

                val byId = catalog.songs.associateBy { it.id }
                for (sid in shownTracks) {
                    val qid = byId[sid]?.qid.orEmpty()
                    if (qid.isNotBlank()) {
                        trackAges[qid]?.let { (added, shows) ->
                            trackAges[qid] = added to (shows + 1)
                        }
                    }
                }
                for (ak in shownAlbums) {
                    val qid = catalog.albumQobuzId(ak)
                    if (qid.isNotBlank()) {
                        albumAges[qid]?.let { (added, shows) ->
                            albumAges[qid] = added to (shows + 1)
                        }
                    }
                }
            }

            // 2. Clear any "ready for your next Refresh all" banner — new pool
            //    discoveries are folded into the freshly rotated batch below.
            pendingDiscoveries = 0
            topUpBanner = ""

            // 3. Roll a fresh variety salt and rotate all taste surfaces with
            //    0% overlap against the prior batch and updated Impressions.
            varietySalt = nextSalt(varietySalt)
            val set = store.settings()
            val sigs = boundProviderSignals(catalog)
            profile = TasteProfile.build(catalog, history, providerSignals = sigs)
            rankLists(
                tuning = set.tuning,
                share = set.tuning.share(),
                sigs = sigs,
                excludeTracks = shownTracks,
                excludeAlbums = shownAlbums,
                nowS = nowS
            )
            pushPage()

            val needTopUp = shouldBackgroundTopUpLocked(nowS)
            return RefreshAllResult(
                debounced = false,
                rotated = true,
                shouldTopUp = needTopUp,
                pageIndex = pageIndex,
                pageCount = pages.size
            )
        }
    }

    /** Legacy delegate kept for compatibility; routes through [refreshAll]. */
    fun newBatch() {
        refreshAll()
    }

    /** True when signed-in unshown fresh candidates drop below floor or the
     *  last pull is older than 6 h, respecting single-flight & UPSTREAM_MIN_GAP_S. */
    fun shouldBackgroundTopUp(nowS: Long = ApiCache.nowSeconds()): Boolean =
        synchronized(lock) { shouldBackgroundTopUpLocked(nowS) }

    private fun shouldBackgroundTopUpLocked(nowS: Long): Boolean {
        if (!store.isSignedIn || demo || catalog.isEmpty) return false
        val ownedAlbums = HashSet<String>().apply {
            for (s in library.songs) if (s.albumQid.isNotBlank()) add(s.albumQid)
            for (k in library.savedAlbumKeys()) library.albumQobuzId(k).takeIf { it.isNotBlank() }?.let(::add)
        }
        val includeEps = store.settings().tuning.includeEpsInAlbums
        val (unshownTracks, unshownAlbums) = impressions.countUnshownUpstream(
            catalog,
            ownedAlbums,
            includeEps,
            nowS
        )
        val lastPullS = if (lastDiscoveryAt > 0L) lastDiscoveryAt / 1000L else store.upstreamPulledAt() / 1000L
        val lastPullAgeS = if (lastPullS > 0L) (nowS - lastPullS).coerceAtLeast(0L) else null
        val sinceAttemptS = if (lastTopUpAttemptAtS > 0L) (nowS - lastTopUpAttemptAtS).coerceAtLeast(0L) else null
        return Brakes.shouldBackgroundTopUp(
            unshownTracks = unshownTracks,
            unshownAlbums = unshownAlbums,
            lastPullAgeS = lastPullAgeS,
            sinceLastAttemptS = sinceAttemptS,
            inFlight = topUpInFlight.get()
        )
    }

    /** Rank every list from the current catalogue, history, impressions and waved-away set.
     *  The caller holds [lock]. */
    private fun rankLists(
        tuning: com.resonance.music.taste.Tuning,
        share: Float,
        sigs: Map<String, FfiSignalContribution> = boundProviderSignals(catalog),
        excludeTracks: Set<Int> = emptySet(),
        excludeAlbums: Set<Int> = emptySet(),
        nowS: Long = ApiCache.nowSeconds()
    ) {
        val ffiImp = buildFfiImpressions(catalog, impressions, nowS)
        val rec = Recommender(
            catalog,
            seed = currentSeed(),
            providerSignals = sigs,
            impressions = ffiImp
        )
        val away = wavedAway
        val skip = exclusions()
        suggestions = rec.suggest(profile, history, SUGGESTION_BATCH, tuning, away, skip, excludeTracks)
        albumSuggestions =
            rec.suggestAlbums(profile, history, ALBUM_SUGGESTION_LIMIT, tuning, away, excludeAlbums)
        shelfEntries = rec.shelfEntries(
            profile,
            history,
            SUGGESTION_BATCH,
            tuning,
            away,
            skip,
            excludeTracks,
            excludeAlbums
        )
    }

    private fun boundProviderSignals(cat: Catalog): Map<String, FfiSignalContribution> {
        if (providerSignals.isEmpty()) return emptyMap()
        val extOn = store.settings().externalMetadata
        val out = LinkedHashMap<String, FfiSignalContribution>(providerSignals.size)
        for ((prov, saved) in providerSignals) {
            if (!extOn && (prov == MetaBrainzProvider.PROVIDER_MUSICBRAINZ ||
                    prov == MetaBrainzProvider.PROVIDER_LISTENBRAINZ)) continue
            if (!saved.isEmpty) out[prov] = saved.toFfiContribution(prov, cat)
        }
        return out
    }

    /**
     * File the batch just built as a page and show it.
     *
     * The pages behind the one being shown are kept — that is what "go back and
     * forth" reads — and the pages ahead of it are dropped, because a newly
     * built batch is a new future. A batch the same as the one on screen is not
     * filed again: the engine is rebuilt after the library is read and after
     * every play, and filing each of those would fill the list with copies of
     * one batch. The list is capped, so a long session cannot pile pages up.
     */
    private fun pushPage() {
        val now = pages.getOrNull(pageIndex)
        val same = now != null &&
            now.tracks.size == suggestions.size &&
            now.albums.size == albumSuggestions.size &&
            now.tracks.map { it.songId } == suggestions.map { it.songId } &&
            now.albums.map { it.albumKey } == albumSuggestions.map { it.albumKey }
        if (same) return
        val kept = if (pageIndex + 1 < pages.size) pages.subList(0, pageIndex + 1).toList() else pages
        val next = kept + SuggestionPage(suggestions.toList(), albumSuggestions.toList(), shelfEntries.toList())
        pages = if (next.size > SUGGESTION_PAGES_KEPT) next.takeLast(SUGGESTION_PAGES_KEPT) else next
        pageIndex = pages.size - 1
    }

    /** Stand on the page at [index]: the batch built then is what the shelves
     *  draw again, unchanged. */
    fun showPage(index: Int) {
        if (pages.isEmpty()) return
        pageIndex = index.coerceIn(0, pages.size - 1)
        val p = pages[pageIndex]
        suggestions = p.tracks
        albumSuggestions = p.albums
        shelfEntries = p.shelf
    }

    /** Step one page back (`-1`) or forward (`+1`). False when there is nothing
     *  that way, so a screen can grey its own button out. */
    fun stepPage(by: Int): Boolean {
        if (pages.isEmpty()) return false
        val want = pageIndex + by
        if (want < 0 || want >= pages.size) return false
        showPage(want)
        return true
    }

    private val lock = Any()
    private var upstream: Catalog = Catalog()
    private var searchExtra: Catalog = Catalog()
    private var index: SearchIndex? = null
    private var indexStamp = 0
    private var indexBuiltFor = -1

    private var credentials: Credentials? = null
    private val urlCache = HashMap<String, Pair<Long, SignedTrack>>()

    /** Queries already asked of Qobuz, with the count each brought back. A
     *  repeated query is answered from here rather than asked again
     *  (`Brakes.REMOTE_CACHE_QUERIES` of them are kept). */
    private val remoteCache = LinkedHashMap<String, Int>()
    /** Full replies kept for this session, so a repeated query is answered
     *  without a call; the disk copy below survives a restart. */
    private val replyCache = LinkedHashMap<String, SearchReply>()
    internal val apiCache = ApiCache(ctx)
    private val searchCache = SearchCache(apiCache, "qobuz/search")
    private val albumCache = SearchCache(apiCache, "qobuz/album")
    private val artistCache = SearchCache(apiCache, "qobuz/artist")
    private val qobuzLimiter = HostLimiter(HostKind.QOBUZ_DISCOVERY)
    private val mbLimiter = HostLimiter(HostKind.MUSIC_BRAINZ)
    private val lbLimiter = HostLimiter(HostKind.LISTEN_BRAINZ)
    private val metaBrainzInFlight = java.util.concurrent.atomic.AtomicBoolean(false)
    @Volatile private var lastMetaBrainzTrickleAtS: Long = 0L
    private val enrichedTrackIds: MutableSet<String> = HashSet()
    private val enrichedArtistMbids: MutableSet<String> = HashSet()
    private val candidatePoolStore = CandidatePoolStore(ctx)
    internal val impressionStore = ImpressionStore(ctx)
    internal var impressions = ImpressionStore.Data(userId = "")
    private var lastRefreshAllMs: Long = Long.MIN_VALUE
    @Volatile private var lastTopUpAttemptAtS: Long = 0L
    private val topUpInFlight = java.util.concurrent.atomic.AtomicBoolean(false)
    private var genreParents: Map<Int, String> = emptyMap()
    private var providerSignals: MutableMap<String, SavedProviderSignals> = LinkedHashMap()
    private var trackAges: MutableMap<String, Pair<Long, Int>> = HashMap()
    private var albumAges: MutableMap<String, Pair<Long, Int>> = HashMap()

    // ── session ──────────────────────────────────────────────────────────────

    val isSignedIn: Boolean get() = store.isSignedIn

    fun api(): QobuzApi? {
        if (!store.isSignedIn) return null
        val creds = credentials ?: runCatching { credentials() }.getOrNull() ?: return null
        val secrets = LinkedHashSet<String>()
        if (store.signingSecret.isNotBlank()) secrets.add(store.signingSecret)
        secrets.addAll(creds.candidates())
        return QobuzApi(
            appId = creds.appId.ifBlank { store.appId },
            token = store.token,
            signingSecrets = secrets.toList()
        )
    }

    /** Reads the player bundle once per process (the signing secret and the
     *  sign-in `private_key` live there). Whatever it cannot read this time is
     *  filled from the copy kept from a run that could read it, so a phone that
     *  is offline — or a page that answered with its shell instead of its
     *  script — never loses the credentials it already had, and the app id is
     *  always the one the browser sign-in is registered against. */
    fun credentials(): Credentials {
        credentials?.let { return it }
        val fresh = Credentials.fetch()
        val merged = fresh.copy(
            appId = fresh.appId.ifBlank { WEB_APP_ID },
            appSecret = fresh.appSecret.ifBlank { store.appSecret },
            privateKey = fresh.privateKey.ifBlank { store.privateKey },
            signingSecrets = (fresh.signingSecrets + store.signingSecret)
                .filter { it.isNotBlank() }.distinct()
        )
        credentials = merged
        if (store.appId.isBlank()) store.appId = merged.appId
        if (store.privateKey.isBlank()) store.privateKey = merged.privateKey
        if (store.appSecret.isBlank()) store.appSecret = merged.appSecret
        if (store.signingSecret.isBlank()) store.signingSecret = merged.signingSecrets.firstOrNull().orEmpty()
        return merged
    }

    fun signOut() {
        val uid = store.userId
        store.clearSession()
        synchronized(lock) {
            upstream = Catalog()
            store.clearUpstream()
            candidatePoolStore.clear(uid)
            impressionStore.clear(uid)
            impressions = ImpressionStore.Data(userId = "")
            lastRefreshAllMs = Long.MIN_VALUE
            lastTopUpAttemptAtS = 0L
            pendingDiscoveries = 0
            topUpBanner = ""
            genreParents = emptyMap()
            providerSignals.clear()
            enrichedTrackIds.clear()
            enrichedArtistMbids.clear()
            lastMetaBrainzTrickleAtS = 0L
            trackAges.clear()
            albumAges.clear()
            searchExtra = Catalog()
            upstreamTracks = 0
            rebuild()
            loadDemoIfEmpty()
        }
    }

    // ── start-up ─────────────────────────────────────────────────────────────

    fun ensureLoaded() {
        wavedAway = store.wavedAwayAlbums()
        if (catalog.size > 0) return
        synchronized(lock) {
            if (catalog.size > 0) return
            val cached = store.loadLibrary()
            if (cached != null && cached.length() > 0) {
                library = Catalog()
                for (i in 0 until cached.length()) {
                    val o = cached.optJSONObject(i) ?: continue
                    library.put(
                        qid = o.optString("qid"),
                        title = o.optString("title"),
                        artist = o.optString("artist"),
                        album = o.optString("album"),
                        label = o.optString("label"),
                        genre = o.optString("genre"),
                        year = o.optInt("year"),
                        durationS = o.optInt("duration"),
                        plays = o.optInt("plays"),
                        hires = o.optBoolean("hires"),
                        cover = o.optString("cover").ifBlank { null },
                        inLibrary = true,
                        artistQid = o.optString("artistQid"),
                        albumQid = o.optString("albumQid"),
                        albumTracksCount = o.optInt("albumTracksCount", 0),
                        albumReleaseType = o.optString("albumReleaseType"),
                        albumProductType = o.optString("albumProductType"),
                        parentGenre = o.optString("parent")
                    )
                }
                // Restore saved albums (full metadata) & followed artists alongside tracks.
                store.loadLibraryExtras()?.let { extras ->
                    val extraCat = Catalog.fromJson(extras)
                    library.addAll(extraCat)
                }
                demo = false
                status = "${library.size} records from your saved library"
                impressions = impressionStore.load(store.userId, ApiCache.nowSeconds())
                seedProfileFromLibrary()
                restoreUpstream()
            } else {
                loadDemoIfEmpty()
            }
            rebuild()
        }
    }

    /** Restore the persistent aging candidate pool from
     *  `cacheDir/candidates-<user>.json` (migrating any legacy SharedPreferences
     *  bulk `upstream` blob out of XML on first read). The caller holds [lock]. */
    private fun restoreUpstream() {
        if (!store.isSignedIn) return
        val uid = store.userId
        val nowS = ApiCache.nowSeconds()
        val pooled = candidatePoolStore.load(uid, nowS)
        if (pooled != null) {
            upstream = pooled.catalog
            upstreamTracks = pooled.catalog.size
            genreParents = pooled.genreParents
            providerSignals = LinkedHashMap(pooled.providerSignals)
            trackAges = HashMap(pooled.trackAges)
            albumAges = HashMap(pooled.albumAges)
            enrichedTrackIds.clear()
            enrichedTrackIds.addAll(pooled.enrichedTrackIds)
            enrichedArtistMbids.clear()
            enrichedArtistMbids.addAll(pooled.enrichedArtistMbids)
            lastDiscoveryAt = if (pooled.updatedAtS > 0L) pooled.updatedAtS * 1000L else store.upstreamPulledAt()
            return
        }
        // One-time migration from legacy SharedPreferences XML into cacheDir/candidates-<user>.json.
        val legacy = store.takeLegacyUpstream() ?: return
        val cat = try {
            Catalog.fromJson(legacy.first)
        } catch (e: Exception) {
            Log.w("Resonance", "kept Qobuz pull unreadable", e)
            return
        }
        upstream = cat
        upstreamTracks = cat.size
        lastDiscoveryAt = legacy.second
        val updatedS = if (legacy.second > 0L) legacy.second / 1000L else nowS
        for (s in cat.songs) trackAges[s.qid] = updatedS to 0
        candidatePoolStore.save(
            CandidatePoolStore.PoolData(
                userId = uid,
                updatedAtS = updatedS,
                catalog = cat,
                genreParents = genreParents,
                providerSignals = providerSignals,
                trackAges = trackAges,
                albumAges = albumAges
            )
        )
    }

    /** True when there is no kept Qobuz pull, or it is older than
     *  [UPSTREAM_STALE_MS] — the app then pulls by itself on start. */
    fun upstreamIsStale(now: Long = System.currentTimeMillis()): Boolean =
        upstream.isEmpty || now - store.upstreamPulledAt() > UPSTREAM_STALE_MS

    private fun loadDemoIfEmpty() {
        if (library.size > 0) return
        val tracks = readAsset("sample_catalog.json") ?: return
        val arr = JSONObject(tracks).optJSONArray("tracks") ?: return
        val demoCat = Catalog()
        for (i in 0 until arr.length()) {
            val o = arr.optJSONObject(i) ?: continue
            demoCat.put(
                qid = o.optString("id"),
                title = o.optString("title"),
                artist = o.optString("artist"),
                album = o.optString("album"),
                label = o.optString("label"),
                genre = o.optString("genre"),
                year = o.optInt("year"),
                durationS = o.optInt("duration"),
                plays = o.optInt("plays"),
                hires = false,
                cover = null,
                inLibrary = true,
                artistQid = "",
                albumQid = ""
            )
        }
        library = demoCat
        demo = true
        status = "Sample library — sign in to use your own music"
        if (!store.demoSeeded) {
            seedDemoPlays(demoCat)
            store.demoSeeded = true
        }
        loadHistory()
    }

    /** Gives the sample library a listening history, so the suggestion engine has
     *  something to learn from on a fresh install. */
    private fun seedDemoPlays(cat: Catalog) {
        val picks = listOf(0, 1, 4, 9, 11, 14, 19, 22, 27, 31, 36, 40, 44, 47, 52, 56, 61, 65, 70, 74)
        val rows = ArrayList<Triple<String, Long, Pair<Boolean, PlaySource>>>()
        val now = System.currentTimeMillis()
        for ((i, idx) in picks.withIndex()) {
            val song = cat.songs.getOrNull(idx) ?: continue
            val ageH = (i * 9 + 3).toLong()
            val source = when (i % 4) {
                0 -> PlaySource.LIBRARY
                1 -> PlaySource.SEARCH
                2 -> PlaySource.SUGGESTION
                else -> PlaySource.LIBRARY
            }
            rows.add(Triple(song.qid, now - ageH * 3_600_000, (i % 5 != 0) to source))
        }
        store.saveHistory(rows)
    }

    /**
     * Earlier builds persisted up to 220 `LIBRARY_SEED` rows with fixed
     * wall-clock timestamps that decayed away after ~3–4 weeks. Library seeds
     * are now generated dynamically with flat weight inside [loadHistory], so
     * this simply strips any stale persisted `LIBRARY_SEED` rows from storage
     * while preserving every real play.
     */
    private fun seedProfileFromLibrary() {
        if (library.size == 0) return
        val existing = store.loadHistory()
        val hasPersistedSeeds = existing.any { it.optString("source") == PlaySource.LIBRARY_SEED.name }
        if (!hasPersistedSeeds) return
        val real = existing.filter { it.optString("source") != PlaySource.LIBRARY_SEED.name }
        store.saveHistoryRows(real)
    }

    private fun readAsset(name: String): String? = try {
        ctx.assets.open(name).use { BufferedReader(it.reader()).readText() }
    } catch (e: Exception) {
        null
    }

    // ── rebuilding the engines ───────────────────────────────────────────────

    fun rebuild() {
        synchronized(lock) {
            val cat = Catalog()
            cat.addAll(library)
            cat.addAll(upstream)
            catalog = cat
            merged = buildMerged()
            loadHistory()
            val set = store.settings()
            val sigs = boundProviderSignals(cat)
            profile = TasteProfile.build(cat, history, providerSignals = sigs)
            rankLists(set.tuning, set.tuning.share(), sigs)
            pushPage()
            index = null
            indexBuiltFor = -1
            indexStamp++
        }
    }

    private fun loadHistory() {
        val rows = store.loadHistory()
        val now = System.currentTimeMillis()
        val real = ArrayList<PlayEvent>(rows.size)
        val playedSongIds = HashSet<Int>()
        for (o in rows) {
            if (o.optString("source") == PlaySource.LIBRARY_SEED.name) continue
            val qid = o.optString("qid")
            val song = catalog.byQid(qid) ?: continue
            // skipped, and the local hour the play began at (2026-12-14)
            real.add(PlayLog.toEvent(o, song.id, now))
            playedSongIds.add(song.id)
        }
        // newest first, as the original's `ORDER BY pt.played_at DESC`
        real.sortBy { it.ageS }
        // Generate flat, non-rotting LIBRARY_SEED events dynamically from the
        // current signed-in library rather than persisting wall-clock timestamps.
        if (!demo && library.size > 0) {
            for (song in catalog.songs) {
                if (song.inLibrary && song.id !in playedSongIds) {
                    real.add(
                        PlayEvent(
                            songId = song.id,
                            ageS = 0L,
                            completed = false,
                            source = PlaySource.LIBRARY_SEED,
                            skipped = false,
                            localHour = null
                        )
                    )
                }
            }
        }
        history = real
    }

    fun refreshSuggestions(exploration: Float = store.exploration) {
        synchronized(lock) {
            val set = store.settings()
            val next = set.copy(tuning = set.tuning.copy(explorationShare = exploration))
            store.saveSettings(next)
            val sigs = boundProviderSignals(catalog)
            profile = TasteProfile.build(catalog, history, providerSignals = sigs)
            rankLists(next.tuning, next.tuning.share(), sigs)
            pushPage()
        }
    }

    /** The For-you track shelf, with a new discovery offered as the whole release
     *  it came from when the settings ask for that (the default). */
    @Volatile var shelfEntries: List<ShelfEntry> = emptyList()

    /** How many of the releases in the catalogue Qobuz has not described at all
     *  — held back from the album shelf rather than guessed at. */
    fun undescribedReleases(): Int = catalog.albumUndescribedReleases()

    /** Rebuild every ranked list after a setting changed, so a template switch
     *  or a moved slider is visible at once. */
    fun reRank() {
        synchronized(lock) {
            val set = store.settings()
            val sigs = boundProviderSignals(catalog)
            profile = TasteProfile.build(catalog, history, providerSignals = sigs)
            rankLists(set.tuning, set.tuning.share(), sigs)
            pushPage()
        }
    }

    /** Enable or disable external music metadata (MusicBrainz & ListenBrainz).
     *  Turning it off immediately removes `"musicbrainz"` and `"listenbrainz"`
     *  signals from the in-memory pool, persisted pool, and taste engine, then
     *  re-ranks shelves cleanly. */
    fun setExternalMetadataEnabled(enabled: Boolean) {
        synchronized(lock) {
            val current = store.settings()
            if (current.externalMetadata == enabled) return
            val next = current.copy(externalMetadata = enabled)
            store.saveSettings(next)
            if (!enabled) {
                providerSignals.remove(MetaBrainzProvider.PROVIDER_MUSICBRAINZ)
                providerSignals.remove(MetaBrainzProvider.PROVIDER_LISTENBRAINZ)
                enrichedTrackIds.clear()
                enrichedArtistMbids.clear()
                if (store.userId.isNotBlank()) {
                    candidatePoolStore.save(
                        CandidatePoolStore.PoolData(
                            userId = store.userId,
                            updatedAtS = if (lastDiscoveryAt > 0L) lastDiscoveryAt / 1000L else 0L,
                            catalog = upstream,
                            genreParents = genreParents,
                            providerSignals = providerSignals,
                            trackAges = trackAges,
                            albumAges = albumAges,
                            enrichedTrackIds = enrichedTrackIds,
                            enrichedArtistMbids = enrichedArtistMbids
                        )
                    )
                }
            } else {
                lastMetaBrainzTrickleAtS = 0L
            }
            val sigs = boundProviderSignals(catalog)
            profile = TasteProfile.build(catalog, history, providerSignals = sigs)
            rankLists(next.tuning, next.tuning.share(), sigs)
            pushPage()
        }
    }

    /**
     * A sleeve pushed off the wheel: the release is remembered as waved away and
     * the shelves are ranked again without it. The gesture is the person saying
     * no, so it is kept — not a setting, a memory. Its artist and genre drop
     * with it (see `Recommender.suggestAlbums`).
     */
    fun dismissAlbum(albumKey: Int) {
        store.waveAwayAlbum(albumKey)
        synchronized(lock) {
            wavedAway = store.wavedAwayAlbums()
            rankNow()
        }
    }

    /** Put a waved-away release back — for a swipe the person did not mean. */
    fun restoreAlbum(albumKey: Int) {
        store.unWaveAwayAlbum(albumKey)
        synchronized(lock) {
            wavedAway = store.wavedAwayAlbums()
            rankNow()
        }
    }

    /** Rank every list again from the current catalogue, history and waved-away
     *  set. The caller holds [lock]. */
    private fun rankNow() {
        val set = store.settings()
        rankLists(set.tuning, set.tuning.share())
    }

    fun suggestionSongs(): List<Pair<Song, Suggestion>> =
        suggestions.mapNotNull { s -> catalog.songs.getOrNull(s.songId)?.let { it to s } }

    /** One page of the For you playlist, as songs ready to queue — the whole
     *  batch on the page being shown. */
    fun pageSongs(): List<Song> =
        suggestions.mapNotNull { s -> catalog.songs.getOrNull(s.songId) }

    /** The whole-release shelf: the top [n] releases, best first. */
    fun albumShelf(n: Int = ALBUM_SUGGESTION_LIMIT): List<AlbumSuggestion> =
        albumSuggestions.take(n)

    /** The tracks of one suggested release, in catalogue order, ready to queue. */
    fun suggestedAlbumSongs(albumKey: Int): List<Song> {
        // the release's own order when its page has been opened (its tracks are
        // then read in full), else the tracks the catalogue happens to hold
        val ordered = albumSongsOrdered(albumKey)
        if (ordered.isNotEmpty()) return ordered
        return catalog.songs.filter { it.albumKey == albumKey }
    }

    /** The tracks the person has actually played, newest first (library seeds are
     *  not plays and are dropped). This is the taste engine's own input, exposed
     *  so the browse shelves and the car tree seed from the same thing. */
    fun playedSongs(): List<Song> =
        history.filter { !it.isLibrarySeed }
            .mapNotNull { catalog.songs.getOrNull(it.songId) }

    // ── browse shelves (the phone screens and the car tree share these) ───────

    /** "Made for you": mixes from the play history, the taste picks when there is
     *  no history yet. See [Browse.mixes]. */
    fun mixes(): List<Pair<String, List<Song>>> =
        Browse.mixes(catalog, history, suggestionSongs().map { it.first })

    /** Artist stations around the artists the person plays. See [Browse.radioStations]. */
    fun stations(): List<Station> = Browse.radioStations(catalog, profile, playedSongs())

    /** The tracks of one station, by the artist key it is named for. */
    fun stationSongs(artistKey: Int): List<Song> = Browse.stationFor(catalog, artistKey)

    /** Recent plays, newest first. */
    fun recentlyPlayed(): List<Song> = Browse.recentlyPlayed(catalog, history)

    /** Genre folders over everything known (library + upstream). */
    fun genreBuckets(): List<Pair<String, List<Song>>> = Browse.genreBuckets(merged)

    fun genreSongs(genre: String): List<Song> = merged.songs.filter { it.genre == genre }

    /** Album folders over everything known (library + upstream). */
    fun albumBuckets(): List<Pair<Int, List<Song>>> = Browse.albumBuckets(merged)

    fun albumSongs(albumKey: Int): List<Song> = merged.songs.filter { it.albumKey == albumKey }

    /** The tracks of one release, in the release's own order when it has been
     *  read from Qobuz, with anything else that shares the release appended so
     *  nothing on the release is ever hidden. */
    fun albumSongsOrdered(albumKey: Int): List<Song> =
        orderedAlbumSongs(albumOrder[albumKey], merged.songs, albumKey)

    /**
     * The tracks of one release, read in full from Qobuz. An album the app holds
     * only a track or two of — which a discovery pick usually is — opens with
     * every track it has rather than the few that happened to be filed: the
     * person opened the release, so the release is what they should see. The
     * tracks are filed into the session catalogue so they play and search like
     * any other, and the release's own order is kept so the page reads top to
     * bottom.
     */
    suspend fun loadAlbumTracks(albumKey: Int): Result<Int> = withContext(Dispatchers.IO) {
        val client = api() ?: return@withContext Result.failure(
            QobuzException("opening the whole release needs a signed-in Qobuz account")
        )
        // The release's own id first — a suggestion the picker called "10 tracks"
        // may be a record this app holds no track of at all, so there is no song
        // to read an album id off; the id was remembered beside the count.
        val albumId = merged.albumQobuzId(albumKey).ifBlank {
            (merged.songs.firstOrNull { it.albumKey == albumKey && it.albumQid.isNotBlank() }
                ?: library.songs.firstOrNull { it.albumKey == albumKey && it.albumQid.isNotBlank() }
                ?: upstream.songs.firstOrNull { it.albumKey == albumKey && it.albumQid.isNotBlank() })
                ?.albumQid.orEmpty()
        }
        if (albumId.isBlank()) return@withContext Result.failure(
            QobuzException("this release carries no Qobuz id to read")
        )
        try {
            val tracks = client.albumTracks(albumId)
            if (tracks.isEmpty()) return@withContext Result.success(0)
            var added = 0
            synchronized(lock) {
                val extra = Catalog()
                extra.addAll(searchExtra)
                for (t in tracks) {
                    if (extra.byQid(t.id) != null) continue
                    extra.put(
                        qid = t.id, title = t.title, artist = t.artist, album = t.album,
                        label = t.label, genre = t.genre, year = t.year,
                        durationS = t.durationS, plays = 0, hires = t.hires,
                        cover = t.cover, inLibrary = library.byQid(t.id) != null,
                        artistQid = t.artistId, albumQid = t.albumId,
                        albumTracksCount = t.albumTracksCount,
                        albumReleaseType = t.albumReleaseType,
                        albumProductType = t.albumProductType
                    )
                    added++
                }
                searchExtra = extra
                merged = buildMerged()
                index = null
                indexStamp++
                // the release's own order, so the opened page reads top to bottom
                albumOrder = albumOrder + (albumKey to tracks.map { it.id })
                status = "opened “${merged.albumTitle(albumKey)}” — ${tracks.size} tracks"
            }
            Result.success(added)
        } catch (e: Exception) {
            Log.e("Resonance", "album open failed", e)
            Result.failure(e)
        }
    }

    // ── playing ──────────────────────────────────────────────────────────────

    /** A play the engines can learn from. Library seeds are not plays.
     *
     *  The screens call this when they **start** a play (the For you page with
     *  `SUGGESTION`, an album or a playlist with `LIBRARY`); the play's outcome
     *  is written onto the same row when it ends ([recordListen]). A play
     *  started from anything but a taste surface also ends the taste queue
     *  ([noteTasteQueue]): what plays next is no longer the For you page. */
    fun recordPlay(qid: String, source: PlaySource, completed: Boolean) {
        if (qid.isBlank()) return
        if (source != PlaySource.SUGGESTION) endTasteQueue()
        val now = System.currentTimeMillis()
        val rows = store.loadHistory().toMutableList()
        rows.add(PlayLog.row(qid, now, completed, source))
        saveAndRank(rows)
    }

    /** Keep the log bounded and re-rank. Rows are written whole, so a row's
     *  `skipped` and `outcome` survive every rewrite. */
    private fun saveAndRank(rows: List<JSONObject>) {
        // keep the log bounded: the rating pass reads 250 rows at a time, and
        // nothing older than a year can change a suggestion
        store.saveHistoryRows(rows.takeLast(2000))
        synchronized(lock) {
            loadHistory()
            rankNow()
        }
    }

    /**
     * The tracks most recently queued from a **taste surface** (the For you
     * page, Autoplay, the album shelf, a whole release offered as a pick), by
     * Qobuz id. A play of one of them that ends is logged with
     * `PlaySource.SUGGESTION`, not `LIBRARY` — only the first track of such a
     * queue used to get a `SUGGESTION` row, and the rest counted as library
     * plays, so the engine could not see the taste playlist being played (the
     * person's goal of 2026-12-14: "the taste playlists played as often as
     * possible"). Bounded to the last [TASTE_QUEUE_CAP] ids.
     */
    private val tasteQueue = LinkedHashSet<String>()

    /** A queue that is not a taste surface's starts (a library row, an album,
     *  a playlist, a station, the car's other shelves): the taste queue ends,
     *  so a later play of one of its tracks from the library is a `LIBRARY`
     *  play. Review of 2026-12-14: only `recordPlay` cleared it, and the common
     *  library paths (`AppModel.playSong`, `playList`, the car's shelves) never
     *  call that, so a library track that had once been on a For you page was
     *  logged as a taste-playlist play for as long as it stayed in the set. */
    fun endTasteQueue() {
        synchronized(tasteQueue) { tasteQueue.clear() }
    }

    /** The taste queue as it stands, oldest first: a play that is taken back
     *  (the Undo on an album-shelf play, `AppModel.playUndoably`) puts it back
     *  with [restoreTasteQueue], so the queue that returns is filed as it was. */
    fun tasteQueueNow(): List<String> = synchronized(tasteQueue) { tasteQueue.toList() }

    /** Put back what [tasteQueueNow] read, in its order. */
    fun restoreTasteQueue(qids: List<String>) {
        synchronized(tasteQueue) {
            tasteQueue.clear()
            tasteQueue.addAll(qids)
        }
    }

    /** Where a play of [qid] that starts *now* came from: `SUGGESTION` while
     *  the track is in the taste queue, else `LIBRARY`. `PlaybackService` asks
     *  this when an item **starts** and keeps the answer for that item's
     *  outcome, so a new queue started meanwhile (which ends the taste queue
     *  before the player moves on) cannot re-file the play that was running. */
    fun sourceOf(qid: String): PlaySource =
        if (synchronized(tasteQueue) { qid in tasteQueue }) PlaySource.SUGGESTION else PlaySource.LIBRARY

    /** The screens call this with every track they queue from a taste surface. */
    fun noteTasteQueue(qids: Collection<String>) {
        synchronized(tasteQueue) {
            for (q in qids) {
                tasteQueue.remove(q)
                tasteQueue.add(q)
            }
            while (tasteQueue.size > TASTE_QUEUE_CAP) tasteQueue.remove(tasteQueue.first())
        }
    }

    /**
     * A play ended: [listenedS] seconds were heard of a [durationS]-second
     * track (0 = unknown). `PlaybackService` calls this when the player moves
     * on, reaches the end of the queue, or stops. The shared engine's rule
     * ([com.resonance.music.taste.classifyListen]) says completed, partial or
     * skipped, and [PlayLog.recordOutcome] writes it onto the play's start row
     * or a row of its own. A skip then pushes the track, its artist and its
     * genre down the next batch. [source] is where the play came from, as
     * [sourceOf] said when it started (the service keeps that); it defaults to
     * asking now.
     */
    fun recordListen(qid: String, listenedS: Int, durationS: Int, source: PlaySource = sourceOf(qid)) {
        if (qid.isBlank()) return
        val rows = store.loadHistory().toMutableList()
        PlayLog.recordOutcome(rows, qid, listenedS, durationS, System.currentTimeMillis(), source)
        saveAndRank(rows)
    }

    /** Signed, direct CDN URL for one track (the same `track/getFileUrl` the
     *  original asks for). Cached for four minutes; Qobuz's links expire. */
    fun streamUrl(qid: String, formatId: Int = store.formatId): String =
        streamSource(qid, formatId).url

    /**
     * Everything needed to play one track: the signed address, the quality Qobuz
     * really served, and the reply's own restriction code when the plan would not
     * serve what was asked for.
     *
     * The walk is [StreamLadder.of] — the chosen quality, then CD quality, then
     * MP3 320 — so a track that cannot be streamed at the quality that was chosen
     * still plays at the next one down instead of not playing at all. Every
     * answer is kept for four minutes (Qobuz's links carry their own expiry), and
     * the *reason* each step failed is kept, so when nothing works the person is
     * told what Qobuz said rather than "nothing plays".
     *
     * Called **one track at a time**, at the moment the player opens that track
     * (`play.MediaResolver`) — never for a whole queue in advance.
     */
    fun streamSource(qid: String, formatId: Int = store.formatId): SignedTrack {
        val client = api() ?: throw QobuzException("streaming needs a signed-in Qobuz account")
        var why = "Qobuz answered without a stream address for this track"
        for (fmt in StreamLadder.of(formatId)) {
            val key = "$qid:$fmt"
            val hit = urlCache[key]
            if (hit != null && System.currentTimeMillis() - hit.first < 4 * 60_000) {
                return hit.second
            }
            try {
                val file = client.trackFileUrl(qid, fmt)
                val signed = SignedTrack(
                    qid = qid,
                    url = file.url,
                    askedFormat = fmt,
                    servedFormat = file.servedFormat,
                    mimeType = file.mimeType,
                    restriction = file.restriction
                )
                urlCache[key] = System.currentTimeMillis() to signed
                return signed
            } catch (e: Exception) {
                // The next quality down may still be playable, so it is tried;
                // what this one said is kept in case none of them work.
                why = e.message?.takeIf { it.isNotBlank() } ?: why
            }
        }
        throw QobuzException(why)
    }

    /** Warm the four-minute cache for a track that is about to play, so the join
     *  between two queued tracks does not wait on a signing call. Best-effort:
     *  a failure here is reported by the resolver when the track is opened. */
    fun prefetchStream(qid: String) {
        if (qid.isBlank() || !isSignedIn) return
        runCatching { streamSource(qid) }
    }

    fun songByQid(qid: String): Song? = catalog.byQid(qid)

    // ── the account's library ────────────────────────────────────────────────

    /** Pulls the account's saved tracks, saved albums, followed artists (all
     *  paginated in 150-item pages), and count-keyed cached playlists, then
     *  rebuilds the engines from them. */
    suspend fun syncLibrary(maxPages: Int = 30): Result<Int> = withContext(Dispatchers.IO) {
        val client = api() ?: return@withContext Result.failure(QobuzException("not signed in"))
        try {
            val nowS = ApiCache.nowSeconds()
            // Warm localized genre/list (30d cache) via single-flight getOrFetch,
            // validating JSON before caching.
            val gp: Map<Int, String> = genreParents.ifEmpty {
                runCatching {
                    val res = apiCache.getOrFetch("qobuz/genre_list", "root", nowS) {
                        val raw = client.getRaw("genre/list")
                        JSONObject(raw) // validate before caching
                        raw
                    }
                    when (val lookup = res.lookup) {
                        is CacheLookup.Hit -> QobuzApi.parseGenreList(JSONObject(lookup.body))
                        else -> emptyMap()
                    }
                }.getOrDefault(emptyMap())
            }
            if (gp.isNotEmpty()) genreParents = gp

            val fresh = Catalog()
            val libSignals = SavedProviderSignals()

            fun addTrack(t: RemoteTrack) {
                val parent = Catalog.resolveParentGenre(t.genre, t.genrePath, gp)
                fresh.put(
                    qid = t.id,
                    title = t.title,
                    artist = t.artist,
                    album = t.album,
                    label = t.label,
                    genre = t.genre,
                    year = t.year,
                    durationS = t.durationS,
                    plays = 0,
                    hires = t.hires,
                    cover = t.cover,
                    inLibrary = true,
                    artistQid = t.artistId,
                    albumQid = t.albumId,
                    albumTracksCount = t.albumTracksCount,
                    albumReleaseType = t.albumReleaseType,
                    albumProductType = t.albumProductType,
                    parentGenre = parent,
                    isrc = t.isrc
                )
                if (t.label.isNotBlank()) {
                    libSignals.labels.add(
                        com.resonance.music.providers.SavedLabelMeta(
                            labelKey = t.label,
                            totalReleases = t.labelAlbumsCount.takeIf { it > 0 }
                        )
                    )
                }
                if (t.id.isNotBlank()) {
                    for ((person, role) in QobuzTasteProvider.parsePerformers(t.performers, t.composer)) {
                        libSignals.credits.add(
                            com.resonance.music.providers.SavedCredit(
                                target = com.resonance.music.providers.SavedEntityRef.Track(t.id),
                                personName = person,
                                role = role,
                                viaArtistName = t.artist.ifBlank { null }
                            )
                        )
                    }
                }
            }

            // 1. Full paginated favorite tracks.
            var offset = 0
            var pages = 0
            while (pages < maxPages) {
                val (page, total) = client.favoriteTracksPage(limit = 150, offset = offset)
                if (page.isEmpty()) break
                for (t in page) addTrack(t)
                offset += page.size
                pages++
                if (page.size < 150 || (total != null && offset >= total)) break
            }

            // 2. Full paginated favorite albums (carrying full metadata into noteAlbum).
            try {
                var aOff = 0
                var aPages = 0
                while (aPages < maxPages) {
                    val (page, total) = client.favoriteAlbumsPage(limit = 150, offset = aOff)
                    if (page.isEmpty()) break
                    for (a in page) {
                        val parent = Catalog.resolveParentGenre(a.genre, a.genrePath, gp)
                        fresh.noteAlbum(
                            title = a.title,
                            tracksCount = a.tracksCount,
                            releaseType = a.releaseType,
                            productType = a.productType,
                            albumId = a.id,
                            artist = a.artist,
                            artistQid = a.artistId,
                            genre = a.genre,
                            parentGenre = parent,
                            label = a.label,
                            year = a.year,
                            cover = a.cover,
                            hires = false,
                            inLibrary = true,
                            labelId = a.labelId,
                            labelAlbumsCount = a.labelAlbumsCount,
                            genrePath = a.genrePath
                        )
                        if (a.label.isNotBlank()) {
                            libSignals.labels.add(
                                com.resonance.music.providers.SavedLabelMeta(
                                    labelKey = a.label,
                                    totalReleases = a.labelAlbumsCount.takeIf { it > 0 }
                                )
                            )
                        }
                    }
                    aOff += page.size
                    aPages++
                    if (page.size < 150 || (total != null && aOff >= total)) break
                }
            } catch (e: Exception) {
                Log.w("Resonance", "saved albums not read: ${e.message}")
            }

            // 3. Full paginated followed artists.
            try {
                var arOff = 0
                var arPages = 0
                while (arPages < maxPages) {
                    val (page, total) = client.favoriteArtistsPage(limit = 150, offset = arOff)
                    if (page.isEmpty()) break
                    for (ar in page) {
                        fresh.noteArtist(
                            name = ar.name,
                            qid = ar.id,
                            albumsCount = ar.albumsCount,
                            cover = ar.cover,
                            followed = true
                        )
                    }
                    arOff += page.size
                    arPages++
                    if (page.size < 150 || (total != null && arOff >= total)) break
                }
            } catch (e: Exception) {
                Log.w("Resonance", "followed artists not read: ${e.message}")
            }

            // 4. User playlists + count-keyed cached expansion (`qobuz/playlist/{id}#{tracksCount}`).
            try {
                val lists = client.userPlaylists(limit = 100)
                synchronized(lock) { playlists = lists }
                for (pl in lists.filter { it.tracksCount > 0 }.take(25)) {
                    val ckey = "${pl.id}#${pl.tracksCount}"
                    val res = runCatching {
                        apiCache.getOrFetch("qobuz/playlist", ckey, nowS) {
                            try {
                                client.getRaw(
                                    "playlist/get",
                                    listOf("playlist_id" to pl.id, "extra" to "tracks", "limit" to "200", "offset" to "0")
                                )
                            } catch (e: QobuzException) {
                                if (e.statusCode == 404) null else throw e
                            }
                        }
                    }.getOrNull()
                    val body = (res?.lookup as? CacheLookup.Hit)?.body ?: continue
                    val tracks = runCatching {
                        QobuzApi.tracksIn(JSONObject(body).optJSONObject("tracks"))
                    }.getOrDefault(emptyList())
                    for (t in tracks) addTrack(t)
                }
                apiCache.flush()
            } catch (e: Exception) {
                Log.w("Resonance", "playlists not read: ${e.message}")
            }

            if (fresh.size == 0 && fresh.savedAlbumKeys().isEmpty() && fresh.followedArtistKeys().isEmpty()) {
                return@withContext Result.failure(QobuzException("the account's saved tracks came back empty"))
            }
            synchronized(lock) {
                library = fresh
                demo = false
                if (store.userId.isNotBlank() && impressions.userId != store.userId) {
                    impressions = impressionStore.load(store.userId, nowS)
                }
                if (!libSignals.isEmpty) {
                    val q = providerSignals.getOrPut(QobuzTasteProvider.PROVIDER_ID) { SavedProviderSignals() }
                    q.mergeFrom(libSignals)
                }
                store.saveLibrary(serialise(fresh))
                // Persist unexpanded saved albums & followed artists beside tracks.
                val extras = fresh.toJson().apply { put("songs", JSONArray()) }
                store.saveLibraryExtras(extras)
                // Persist updated library provider signals & genre map to candidates-<user>.json
                // so free library label/performer signals survive restart even before discover().
                if (store.userId.isNotBlank() && (!libSignals.isEmpty || gp.isNotEmpty())) {
                    candidatePoolStore.save(
                        CandidatePoolStore.PoolData(
                            userId = store.userId,
                            updatedAtS = nowS,
                            catalog = upstream,
                            genreParents = genreParents,
                            providerSignals = providerSignals,
                            trackAges = trackAges,
                            albumAges = albumAges
                        )
                    )
                }
                seedProfileFromLibrary()
                rebuild()
                status = "${fresh.size} records from your saved library" +
                    if (pages >= maxPages) " (first ${fresh.size} of the collection)" else ""
            }
            Result.success(fresh.size)
        } catch (e: Exception) {
            Log.e("Resonance", "library sync failed", e)
            Result.failure(e)
        }
    }

    private fun serialise(cat: Catalog): JSONArray {
        val arr = JSONArray()
        for (s in cat.songs) {
            arr.put(
                JSONObject()
                    .put("qid", s.qid).put("title", s.title).put("artist", s.artist)
                    .put("album", s.album).put("label", s.label).put("genre", s.genre)
                    .put("parent", s.parent)
                    .put("year", s.year).put("duration", s.durationS).put("plays", s.plays)
                    .put("hires", s.hires).put("cover", s.cover ?: "")
                    .put("artistQid", s.artistQid).put("albumQid", s.albumQid)
                    .put("albumTracksCount", s.albumTracksCount)
                    .put("albumReleaseType", s.albumReleaseType)
                    .put("albumProductType", s.albumProductType)
            )
        }
        return arr
    }

    // ── discovery: pluggable QobuzTasteProvider + ApiCache + HostLimiter ─────

    /**
     * Seeds from the listener's plays and full library, then runs
     * [QobuzTasteProvider] through the shared [ApiCache], [HostLimiter], and
     * [DiscoveryBudget] (<= 20 live cache misses per refresh). Persists the
     * aging candidate pool and provider signals to
     * `cacheDir/candidates-<user>.json`.
     */
    /** Budgeted, single-flight, non-yanking background top-up: runs only when
     *  unshown fresh candidates drop below floor or the last pull is older than
     *  6 h, respecting `UPSTREAM_MIN_GAP_S` (45 s). Never yanks an active screen. */
    suspend fun topUpInBackground(nowS: Long = ApiCache.nowSeconds()): Result<Int> =
        withContext(Dispatchers.IO) {
            if (!shouldBackgroundTopUp(nowS)) return@withContext Result.success(0)
            if (!topUpInFlight.compareAndSet(false, true)) return@withContext Result.success(0)
            try {
                lastTopUpAttemptAtS = nowS
                discoverInternal(nowS = nowS, yankScreen = false)
            } finally {
                topUpInFlight.set(false)
            }
        }

    suspend fun discover(): Result<Int> = withContext(Dispatchers.IO) {
        val nowS = ApiCache.nowSeconds()
        val since = if (lastDiscoveryAt > 0L) (System.currentTimeMillis() - lastDiscoveryAt) / 1000L else Long.MAX_VALUE
        if (lastDiscoveryAt > 0L && since < Brakes.UPSTREAM_MIN_GAP_S) {
            val wait = Brakes.UPSTREAM_MIN_GAP_S - since
            return@withContext Result.failure(
                QobuzException("just pulled — the next pull is in ${wait}s (one pull every ${Brakes.UPSTREAM_MIN_GAP_S}s)")
            )
        }
        if (!topUpInFlight.compareAndSet(false, true)) {
            return@withContext Result.success(0)
        }
        try {
            lastTopUpAttemptAtS = nowS
            discoverInternal(nowS = nowS, yankScreen = false)
        } finally {
            topUpInFlight.set(false)
        }
    }

    private fun discoverInternal(nowS: Long, yankScreen: Boolean): Result<Int> {
        val client = api() ?: return Result.failure(
            QobuzException("sign in to pull new music from Qobuz")
        )
        try {
            val pullSeed = kotlin.random.Random.nextLong()
            val played = upstreamSeedOrder(history, pullSeed)
                .mapNotNull { catalog.songs.getOrNull(it) }
            val albumIds = played.map { it.albumQid }.filter { it.isNotBlank() }
            val artistIds = played.map { it.artistQid }.filter { it.isNotBlank() }
            val trackIds = played.map { it.qid }.filter { it.isNotBlank() }

            val shuffledLibrary = library.songs.shuffled(kotlin.random.Random(pullSeed))
            val libAlbums = shuffledLibrary.map { it.albumQid }.filter { it.isNotBlank() } +
                library.savedAlbumKeys().map { library.albumQobuzId(it) }.filter { it.isNotBlank() }
            val libArtists = shuffledLibrary.map { it.artistQid }.filter { it.isNotBlank() } +
                library.followedArtistKeys().mapNotNull { library.artistMeta(it)?.qid?.takeIf { q -> q.isNotBlank() } }
            val libTracks = shuffledLibrary.map { it.qid }.filter { it.isNotBlank() }

            val (albumSeeds, artistSeeds) = radioSeedPlan(
                (albumIds + libAlbums).distinct(),
                (artistIds + libArtists).distinct()
            )
            val trackSeeds = (trackIds + libTracks).distinct().take(20)

            val likedGenres = profile.genre.entries.associate { it.key.trim().lowercase() to it.value }
            val likedLabels = profile.label.entries.associate { it.key.trim().lowercase() to it.value }

            // Niche label seeds & root genre IDs from saved album metadata,
            // prioritized by profile_affinity * label_specificity (conglomerate-dampened).
            val labelSeedMap = LinkedHashMap<String, LabelSeed>()
            val rootGenreCounts = HashMap<Int, Float>()
            for (key in library.savedAlbumKeys()) {
                val meta = library.albumMeta(key) ?: continue
                if (meta.labelId.isNotBlank() && meta.label.isNotBlank()) {
                    val aff = likedLabels[meta.label.trim().lowercase()] ?: 0.25f
                    val existing = labelSeedMap[meta.labelId]
                    val count = maxOf(meta.labelAlbumsCount, existing?.albumsCount ?: 0)
                    val spec = QobuzTasteProvider.labelSpecificity(meta.label, count)
                    labelSeedMap[meta.labelId] = LabelSeed(meta.labelId, meta.label, count, aff * spec)
                }
                meta.genrePath.firstOrNull()?.let { root ->
                    val w = likedGenres[meta.genre.trim().lowercase()] ?: 0.25f
                    rootGenreCounts[root] = (rootGenreCounts[root] ?: 0f) + 0.5f + w
                }
            }
            val nicheLabels = labelSeedMap.values.sortedByDescending { it.priority }
            val rootGenres = rootGenreCounts.entries.sortedByDescending { it.value }.map { it.key }

            val ownedTracks = library.songs.mapTo(HashSet()) { it.qid }
            val ownedAlbums = HashSet<String>().apply {
                for (s in library.songs) if (s.albumQid.isNotBlank()) add(s.albumQid)
                for (k in library.savedAlbumKeys()) library.albumQobuzId(k).takeIf { it.isNotBlank() }?.let(::add)
            }
            val ownedArtists = HashSet<String>().apply {
                for (s in library.songs) if (s.artistQid.isNotBlank()) add(s.artistQid)
                for (k in library.savedAlbumKeys()) library.albumMeta(k)?.artistQid?.takeIf { it.isNotBlank() }?.let(::add)
                for (k in library.followedArtistKeys()) library.artistMeta(k)?.qid?.takeIf { it.isNotBlank() }?.let(::add)
            }

            val seeds = SeedSnapshot(
                albumSeeds = albumSeeds,
                artistSeeds = artistSeeds,
                trackSeeds = trackSeeds,
                nicheLabelSeeds = nicheLabels,
                rootGenreIds = rootGenres,
                ownedTrackIds = ownedTracks,
                ownedAlbumIds = ownedAlbums,
                ownedArtistIds = ownedArtists,
                likedGenres = likedGenres,
                likedLabels = likedLabels,
                pullSeed = pullSeed
            )

            val provider = QobuzTasteProvider(client)
            val budget = DiscoveryBudget(politenessConstants().qobuzRefreshMissBudget)
            val output = provider.discover(seeds, apiCache, qobuzLimiter, budget, nowS)

            val added = applyDiscoveryOutput(output, nowS, yankScreen)
            return Result.success(added)
        } catch (e: Exception) {
            Log.e("Resonance", "discovery failed", e)
            return Result.failure(e)
        }
    }

    /** Merge a completed discovery pass into the persistent pool and catalogue.
     *  When [yankScreen] is false (the default for background top-ups), an
     *  already-populated screen is NEVER yanked mid-browse: instead a quiet
     *  banner announces how many new discoveries await the next Refresh all. */
    internal fun applyDiscoveryOutput(
        output: com.resonance.music.providers.ProviderOutput,
        nowS: Long = ApiCache.nowSeconds(),
        yankScreen: Boolean = false
    ): Int {
        val ownedAlbums = HashSet<String>().apply {
            for (s in library.songs) if (s.albumQid.isNotBlank()) add(s.albumQid)
            for (k in library.savedAlbumKeys()) library.albumQobuzId(k).takeIf { it.isNotBlank() }?.let(::add)
        }
        val mergedGenres = if (output.genreParents.isNotEmpty()) {
            genreParents + output.genreParents
        } else {
            genreParents
        }

        val next = Catalog()
        for (t in output.tracks) {
            if (library.byQid(t.id) != null) continue
            val parent = Catalog.resolveParentGenre(t.genre, t.genrePath, mergedGenres)
            next.put(
                qid = t.id, title = t.title, artist = t.artist, album = t.album,
                label = t.label, genre = t.genre, year = t.year,
                durationS = t.durationS, plays = 0, hires = t.hires,
                cover = t.cover, inLibrary = false,
                artistQid = t.artistId, albumQid = t.albumId,
                albumTracksCount = t.albumTracksCount,
                albumReleaseType = t.albumReleaseType,
                albumProductType = t.albumProductType,
                parentGenre = parent,
                isrc = t.isrc
            )
        }
        for (a in output.albums) {
            if (a.id in ownedAlbums) continue
            val parent = Catalog.resolveParentGenre(a.genre, a.genrePath, mergedGenres)
            next.noteAlbum(
                title = a.title,
                tracksCount = a.tracksCount,
                releaseType = a.releaseType,
                productType = a.productType,
                albumId = a.id,
                artist = a.artist,
                artistQid = a.artistId,
                genre = a.genre,
                parentGenre = parent,
                label = a.label,
                year = a.year,
                cover = a.cover,
                hires = false,
                inLibrary = false,
                labelId = a.labelId,
                labelAlbumsCount = a.labelAlbumsCount,
                genrePath = a.genrePath
            )
        }

        var addedTotal = 0
        synchronized(lock) {
            val prevTrackQids = upstream.songs.mapTo(HashSet()) { it.qid }
            val prevAlbumQids = upstream.albumTitles.indices.mapNotNullTo(HashSet()) { k ->
                upstream.albumQobuzId(k).takeIf { it.isNotBlank() }
            }
            val addedTracks = next.songs.count { it.qid !in prevTrackQids }
            val addedAlbums = output.albums
                .asSequence()
                .map { it.id }
                .filter { it.isNotBlank() && it !in ownedAlbums && it !in prevAlbumQids }
                .distinct()
                .count()
            addedTotal = addedTracks + addedAlbums

            genreParents = mergedGenres
            val freshCount = next.size
            val kept = Catalog()
            kept.addAll(next)
            for (s in next.songs) trackAges[s.qid] = nowS to 0
            for (a in output.albums) if (a.id.isNotBlank()) albumAges[a.id] = nowS to 0

            for (s in upstream.songs) {
                if (kept.size >= CandidatePoolStore.TRACK_POOL_CAP) break
                if (library.byQid(s.qid) != null) continue
                val age = trackAges[s.qid]
                if (age != null && (nowS - age.first > CandidatePoolStore.MAX_AGE_S ||
                        age.second >= CandidatePoolStore.MAX_UNPLAYED_SHOWS)) continue
                kept.put(
                    s.qid, s.title, s.artist, s.album, s.label, s.genre, s.year,
                    s.durationS, s.plays, s.hires, s.cover, false,
                    s.artistQid, s.albumQid, s.albumTracksCount, s.albumReleaseType,
                    s.albumProductType, s.parent, s.isrc
                )
            }
            var keptAlbumCount = kept.albumTitles.size
            for ((key, title) in upstream.albumTitles.withIndex()) {
                if (keptAlbumCount >= CandidatePoolStore.ALBUM_POOL_CAP) break
                val qid = upstream.albumQobuzId(key)
                if (qid.isNotBlank() && qid in ownedAlbums) continue
                val age = albumAges[qid]
                if (age != null && (nowS - age.first > CandidatePoolStore.MAX_AGE_S ||
                        age.second >= CandidatePoolStore.MAX_UNPLAYED_SHOWS)) continue
                val meta = upstream.albumMeta(key)
                val beforeAlbums = kept.albumTitles.size
                kept.noteAlbum(
                    title = title,
                    tracksCount = upstream.albumReleaseTracks(key),
                    releaseType = upstream.albumReleaseType(key),
                    productType = upstream.albumProductType(key),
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
                if (kept.albumTitles.size > beforeAlbums) keptAlbumCount++
            }

            if (!output.signals.isEmpty) {
                val extOn = store.settings().externalMetadata
                val isExt = output.providerId == MetaBrainzProvider.PROVIDER_MUSICBRAINZ ||
                    output.providerId == MetaBrainzProvider.PROVIDER_LISTENBRAINZ
                if (extOn || !isExt) {
                    val slot = providerSignals.getOrPut(output.providerId) { SavedProviderSignals() }
                    slot.mergeFrom(output.signals)
                }
            }
            for ((prov, sigs) in output.extraProviderSignals) {
                if (prov.isBlank() || sigs.isEmpty) continue
                val extOn = store.settings().externalMetadata
                val isExt = prov == MetaBrainzProvider.PROVIDER_MUSICBRAINZ ||
                    prov == MetaBrainzProvider.PROVIDER_LISTENBRAINZ
                if (!extOn && isExt) continue
                val slot = providerSignals.getOrPut(prov) { SavedProviderSignals() }
                slot.mergeFrom(sigs)
            }

            val isExternalEnrichment = output.providerId == MetaBrainzProvider.PROVIDER_LISTENBRAINZ ||
                output.providerId == MetaBrainzProvider.PROVIDER_MUSICBRAINZ
            upstream = kept
            upstreamTracks = kept.size
            if (!isExternalEnrichment) {
                upstreamNote = output.notes.distinct().take(2).joinToString("; ")
                lastDiscoveryAt = nowS * 1000L
                store.setUpstreamPulledAt(lastDiscoveryAt)
            }
            val poolUpdatedAtS = if (!isExternalEnrichment) {
                nowS
            } else if (lastDiscoveryAt > 0L) {
                lastDiscoveryAt / 1000L
            } else {
                0L
            }
            candidatePoolStore.save(
                CandidatePoolStore.PoolData(
                    userId = store.userId,
                    updatedAtS = poolUpdatedAtS,
                    catalog = kept,
                    genreParents = genreParents,
                    providerSignals = providerSignals,
                    trackAges = trackAges,
                    albumAges = albumAges,
                    enrichedTrackIds = HashSet(enrichedTrackIds),
                    enrichedArtistMbids = HashSet(enrichedArtistMbids)
                )
            )
            // Append newly discovered candidates onto an index-preserving copy
            // of the active catalogue so existing song IDs and album keys on
            // screen and in `pages` never shift mid-browse (even when
            // unexpanded saved albums precede upstream songs), while creating
            // a fresh Catalog instance so Taste's WeakHashMap picks up the new
            // tracks and albums on the next Refresh all.
            val cat = catalog.copy()
            cat.addAll(next)
            catalog = cat
            merged = buildMerged()
            loadHistory()
            val set = store.settings()
            val sigs = boundProviderSignals(cat)
            profile = TasteProfile.build(cat, history, providerSignals = sigs)
            index = null
            indexBuiltFor = -1
            indexStamp++

            if (yankScreen || suggestions.isEmpty() || albumSuggestions.isEmpty()) {
                rankLists(set.tuning, set.tuning.share(), sigs, nowS = nowS)
                pushPage()
            } else if (addedTotal > 0) {
                pendingDiscoveries += addedTotal
                topUpBanner = Brakes.formatTopUpReady(pendingDiscoveries)
            }
            if (!isExternalEnrichment) {
                status = "$freshCount new records & ${output.albums.size} releases cached " +
                    "(${kept.size} kept · ${output.cacheHits} cached, ${output.liveCalls} live)"
            }
        }
        return addedTotal
    }

    // ── search ───────────────────────────────────────────────────────────────

    private fun buildMerged(): Catalog {
        val m = catalog.copy()
        m.addAll(searchExtra)
        return m
    }

    private fun currentIndex(): SearchIndex {
        val stamp = indexStamp + searchExtra.size
        if (index == null || indexBuiltFor != stamp) {
            index = SearchIndex(merged)
            indexBuiltFor = stamp
        }
        return index!!
    }

    fun search(query: String, kind: Kind? = null, genre: String? = null): SearchResults {
        ensureLoaded()
        return currentIndex().search(query, kind, genre)
    }

    /** Qobuz's catalogue, ranked by the same local engine — so a query for
     *  something outside the library still comes back through the Meilisearch
     *  rules (typos, prefixes, field weights) rather than by the server's order.
     *
     *  On a leash, as the person asked ("use debounce everywhere and cache
     *  results"): a query shorter than `Brakes.MIN_REMOTE_QUERY` is answered
     *  locally only, a query already fetched is answered from what is already
     *  here, and a query that has just been answered is not asked again — the
     *  wait itself lives in the screen (`AppModel.onQueryChange`), which is
     *  where the typing is. */
    suspend fun searchRemote(query: String, limit: Int = 30): Result<Int> = withContext(Dispatchers.IO) {
        val q = query.trim()
        val client = api() ?: return@withContext Result.failure(QobuzException("not signed in"))
        if (q.length < Brakes.MIN_REMOTE_QUERY) return@withContext Result.success(0)
        synchronized(lock) {
            remoteCache[q]?.let { return@withContext Result.success(it) }
        }
        try {
            val found = client.searchTracks(q, limit)
            var added = 0
            synchronized(lock) {
                val extra = Catalog()
                extra.addAll(searchExtra)
                for (t in found) {
                    if (extra.byQid(t.id) != null) continue
                    extra.put(
                        qid = t.id, title = t.title, artist = t.artist, album = t.album,
                        label = t.label, genre = t.genre, year = t.year,
                        durationS = t.durationS, plays = 0, hires = t.hires,
                        cover = t.cover, inLibrary = false,
                        artistQid = t.artistId, albumQid = t.albumId,
                        albumTracksCount = t.albumTracksCount,
                        albumReleaseType = t.albumReleaseType,
                        albumProductType = t.albumProductType
                    )
                    added++
                }
                searchExtra = extra
                merged = buildMerged()
                index = null
                indexStamp++
                rememberRemote(q, added)
            }
            Result.success(added)
        } catch (e: Exception) {
            Log.e("Resonance", "remote search failed", e)
            Result.failure(e)
        }
    }

    /** Keep a query's result count, oldest first, capped at
     *  `Brakes.REMOTE_CACHE_QUERIES` — the desktop's own `REMOTE_CACHE_QUERIES`.
     *  The ordering is the insertion order of a `LinkedHashMap`, so the oldest
     *  query is the one that goes. */
    private fun rememberRemote(q: String, added: Int) {
        remoteCache[q] = added
        while (remoteCache.size > Brakes.REMOTE_CACHE_QUERIES) {
            val oldest = remoteCache.keys.firstOrNull() ?: break
            remoteCache.remove(oldest)
        }
    }

    /** How many queries are remembered right now. Shown on the storage card, so
     *  the brake is visible rather than merely claimed. */
    val remoteCacheSize: Int get() = synchronized(lock) { remoteCache.size }

    /** One playlist's tracks, filed into the catalogue the screens read from, so
     *  a playlist plays exactly like any other queue. */
    suspend fun playlistSongs(id: String): Result<List<Song>> = withContext(Dispatchers.IO) {
        val client = api() ?: return@withContext Result.failure(QobuzException("not signed in"))
        try {
            val tracked = client.playlistTracks(id)
            val extra = Catalog()
            extra.addAll(searchExtra)
            for (t in tracked) {
                if (extra.byQid(t.id) != null) continue
                extra.put(
                    qid = t.id, title = t.title, artist = t.artist, album = t.album,
                    label = t.label, genre = t.genre, year = t.year,
                    durationS = t.durationS, plays = 0, hires = t.hires,
                    cover = t.cover, inLibrary = false,
                    artistQid = t.artistId, albumQid = t.albumId,
                    albumTracksCount = t.albumTracksCount,
                    albumReleaseType = t.albumReleaseType,
                    albumProductType = t.albumProductType
                )
            }
            var songs: List<Song>
            synchronized(lock) {
                searchExtra = extra
                merged = buildMerged()
                index = null
                indexStamp++
                songs = tracked.mapNotNull { merged.byQid(it.id) }
            }
            Result.success(songs)
        } catch (e: Exception) {
            Log.e("Resonance", "playlist read failed", e)
            Result.failure(e)
        }
    }


    /** The whole `catalog/search` reply, from the session, the disk cache or the
     *  service — in that order. Nothing is asked twice inside the TTL. */
    suspend fun searchRemoteReply(query: String, limit: Int = 30): Result<SearchReply> =
        withContext(Dispatchers.IO) {
            val q = query.trim()
            if (q.length < Brakes.MIN_REMOTE_QUERY) return@withContext Result.success(SearchReply())
            synchronized(lock) { replyCache[q]?.let { return@withContext Result.success(it) } }
            searchCache.get(q)?.let { raw ->
                api()?.let { client ->
                    val reply = client.parseSearch(raw)
                    synchronized(lock) {
                        replyCache[q] = reply
                        while (replyCache.size > Brakes.REMOTE_CACHE_QUERIES) {
                            replyCache.remove(replyCache.keys.firstOrNull() ?: break)
                        }
                    }
                    return@withContext Result.success(reply)
                }
            }
            val client = api() ?: return@withContext Result.failure(QobuzException("not signed in"))
            try {
                val raw = client.get(
                    "catalog/search",
                    listOf("query" to q, "limit" to "$limit", "offset" to "0")
                )
                val reply = client.parseSearch(raw)
                searchCache.put(q, raw)
                synchronized(lock) {
                    replyCache[q] = reply
                    while (replyCache.size > Brakes.REMOTE_CACHE_QUERIES) {
                        replyCache.remove(replyCache.keys.firstOrNull() ?: break)
                    }
                    remoteCache[q] = reply.tracks.size
                }
                Result.success(reply)
            } catch (e: Exception) {
                Log.e("Resonance", "remote search failed", e)
                Result.failure(e)
            }
        }

    /** Drop the search, entity, and discovery caches. Called by "Clear all
     *  cached data" after the shared cache folder has been emptied, so the
     *  in-memory replies do not survive the clear either. */
    fun clearSearchCaches() {
        apiCache.clearAll()
        synchronized(lock) {
            candidatePoolStore.clear(store.userId)
            impressionStore.clear(store.userId)
            store.clearUpstream()
            replyCache.clear()
            remoteCache.clear()
            upstream = Catalog()
            upstreamTracks = 0
            lastDiscoveryAt = 0L
            lastTopUpAttemptAtS = 0L
            impressions.clear()
            pendingDiscoveries = 0
            topUpBanner = ""
            providerSignals.clear()
            enrichedTrackIds.clear()
            enrichedArtistMbids.clear()
            lastMetaBrainzTrickleAtS = 0L
            trackAges.clear()
            albumAges.clear()
            genreParents = emptyMap()
        }
    }

    /** Low-priority background MetaBrainz trickle worker (5–10 unenriched items
     *  per session, unmetered/Wi-Fi only via [ConnectivityManager], zero startup
     *  burst, periodic 30-min cadence). Hands at most 3–5 triangulated unowned
     *  artist leads to [QobuzTasteProvider.resolveArtistLeads] and merges
     *  quietly without yanking the screen. */
    suspend fun trickleMetaBrainzInBackground(
        nowS: Long = ApiCache.nowSeconds(),
        unmeteredCheck: () -> Boolean = { MetaBrainzProvider.isUnmeteredNetwork(ctx) }
    ): Result<Int> = withContext(Dispatchers.IO) {
        if (!store.settings().externalMetadata || !isSignedIn || demo) {
            return@withContext Result.success(0)
        }
        if (lastMetaBrainzTrickleAtS > 0L &&
            (nowS - lastMetaBrainzTrickleAtS) < MetaBrainzProvider.TRICKLE_INTERVAL_S
        ) {
            return@withContext Result.success(0)
        }
        if (!unmeteredCheck()) {
            return@withContext Result.success(0)
        }
        if (!metaBrainzInFlight.compareAndSet(false, true)) {
            return@withContext Result.success(0)
        }
        try {
            val client = api() ?: return@withContext Result.success(0)
            val (items, artists, ownedNames) = synchronized(lock) {
                MetaBrainzProvider.descriptorsFromCatalog(library)
            }
            if (items.isEmpty()) return@withContext Result.success(0)
            val corroborated = synchronized(lock) {
                buildSet {
                    for (s in upstream.songs) if (s.artist.isNotBlank()) add(s.artist)
                    for (k in upstream.albumTitles.indices) {
                        upstream.albumMeta(k)?.artist?.takeIf { it.isNotBlank() }?.let(::add)
                    }
                }
            }
            val alreadyTracks = synchronized(lock) { HashSet(enrichedTrackIds) }
            val alreadyArtists = synchronized(lock) { HashSet(enrichedArtistMbids) }
            val mb = MetaBrainzProvider(unmeteredCheck = unmeteredCheck)
            val mbBudget = DiscoveryBudget(10)
            val lbBudget = DiscoveryBudget(15)
            val enriched = mb.enrich(
                items = items,
                artists = artists,
                ownedArtistNames = ownedNames,
                corroboratedArtistNames = corroborated,
                alreadyEnrichedTracks = alreadyTracks,
                alreadyEnrichedArtistMbids = alreadyArtists,
                cache = apiCache,
                mbLimiter = mbLimiter,
                lbLimiter = lbLimiter,
                mbBudget = mbBudget,
                lbBudget = lbBudget,
                nowS = nowS
            )
            lastMetaBrainzTrickleAtS = nowS
            if (!store.settings().externalMetadata || enriched.skippedMetered) {
                return@withContext Result.success(0)
            }
            synchronized(lock) {
                enrichedTrackIds.addAll(enriched.enrichedTrackIds)
                enrichedArtistMbids.addAll(enriched.enrichedArtistMbids)
            }
            var combined = enriched.toProviderOutput()
            if (enriched.artistLeads.isNotEmpty()) {
                val ownedArtists = synchronized(lock) {
                    buildSet {
                        for (s in library.songs) if (s.artistQid.isNotBlank()) add(s.artistQid)
                        for (k in library.savedAlbumKeys()) {
                            library.albumMeta(k)?.artistQid?.takeIf { it.isNotBlank() }?.let(::add)
                        }
                        for (k in library.followedArtistKeys()) {
                            library.artistMeta(k)?.qid?.takeIf { it.isNotBlank() }?.let(::add)
                        }
                    }
                }
                val ownedAlbums = synchronized(lock) {
                    buildSet {
                        for (s in library.songs) if (s.albumQid.isNotBlank()) add(s.albumQid)
                        for (k in library.savedAlbumKeys()) {
                            library.albumQobuzId(k).takeIf { it.isNotBlank() }?.let(::add)
                        }
                    }
                }
                val ownedTracks = synchronized(lock) { library.songs.mapTo(HashSet()) { it.qid } }
                val seeds = SeedSnapshot(
                    ownedTrackIds = ownedTracks,
                    ownedAlbumIds = ownedAlbums,
                    ownedArtistIds = ownedArtists
                )
                val qobuz = QobuzTasteProvider(client)
                val resolved = qobuz.resolveArtistLeads(
                    leads = enriched.artistLeads,
                    seeds = seeds,
                    cache = apiCache,
                    limiter = qobuzLimiter,
                    budget = DiscoveryBudget(10),
                    nowS = nowS,
                    maxLeads = MetaBrainzProvider.MAX_ARTIST_LEADS_PER_REFRESH
                )
                val extra = LinkedHashMap<String, SavedProviderSignals>()
                for ((p, s) in combined.extraProviderSignals) {
                    extra.getOrPut(p) { SavedProviderSignals() }.mergeFrom(s)
                }
                if (!resolved.signals.isEmpty) {
                    extra.getOrPut(QobuzTasteProvider.PROVIDER_ID) { SavedProviderSignals() }
                        .mergeFrom(resolved.signals)
                }
                val lbMerged = SavedProviderSignals().apply { mergeFrom(combined.signals) }
                for ((p, s) in resolved.extraProviderSignals) {
                    if (p == combined.providerId) lbMerged.mergeFrom(s)
                    else extra.getOrPut(p) { SavedProviderSignals() }.mergeFrom(s)
                }
                combined = combined.copy(
                    tracks = resolved.tracks,
                    albums = resolved.albums,
                    signals = lbMerged,
                    extraProviderSignals = extra,
                    notes = combined.notes + resolved.notes,
                    cacheHits = combined.cacheHits + resolved.cacheHits,
                    liveCalls = combined.liveCalls + resolved.liveCalls
                )
            }
            val added = applyDiscoveryOutput(combined, nowS, yankScreen = false)
            Result.success(added)
        } catch (e: Exception) {
            Log.e("Resonance", "MetaBrainz trickle failed", e)
            Result.failure(e)
        } finally {
            metaBrainzInFlight.set(false)
        }
    }

    /** A session-only probe, so the throttle can tell "cached" from "ask". */
    fun hasCachedReply(query: String): Boolean {
        val q = query.trim()
        synchronized(lock) { if (replyCache.containsKey(q)) return true }
        return searchCache.contains(q)
    }

    /** `album/get` through the disk cache; the tracks are filed into the session
     *  catalogue only when the release is opened. */
    suspend fun remoteAlbumTracks(qid: String): Result<List<RemoteTrack>> =
        withContext(Dispatchers.IO) {
            val client = api() ?: return@withContext Result.failure(QobuzException("not signed in"))
            try {
                val raw = albumCache.get(qid)
                    ?: client.get("album/get", listOf("album_id" to qid)).also {
                        albumCache.put(qid, it)
                    }
                val tracks = client.parseAlbumTracks(raw)
                if (tracks.isEmpty()) {
                    return@withContext Result.failure(QobuzException("Qobuz returned no tracks"))
                }
                synchronized(lock) {
                    val extra = Catalog()
                    extra.addAll(searchExtra)
                    for (t in tracks) {
                        if (extra.byQid(t.id) != null) continue
                        extra.put(
                            qid = t.id, title = t.title, artist = t.artist, album = t.album,
                            label = t.label, genre = t.genre, year = t.year,
                            durationS = t.durationS, plays = 0, hires = t.hires,
                            cover = t.cover, inLibrary = false,
                            artistQid = t.artistId, albumQid = t.albumId,
                            albumTracksCount = t.albumTracksCount,
                            albumReleaseType = t.albumReleaseType,
                            albumProductType = t.albumProductType
                        )
                    }
                    searchExtra = extra
                    merged = buildMerged()
                    index = null
                    indexStamp++
                }
                Result.success(tracks)
            } catch (e: Exception) {
                Log.e("Resonance", "album read failed", e)
                Result.failure(e)
            }
        }

    /** `artist/get?extra=albums`, cached like the rest. */
    suspend fun remoteArtistPage(qid: String): Result<RemoteArtistPage> =
        withContext(Dispatchers.IO) {
            val client = api() ?: return@withContext Result.failure(QobuzException("not signed in"))
            try {
                val raw = artistCache.get(qid)
                    ?: client.artistGet(qid).also { artistCache.put(qid, it) }
                val albumsObj = raw.optJSONObject("albums")
                val items = albumsObj?.optJSONArray("items") ?: JSONArray()
                val albums = (0 until items.length()).mapNotNull { i ->
                    items.optJSONObject(i)?.let { QobuzApi.remoteAlbum(it) }
                }
                val page = RemoteArtistPage(
                    id = raw.optString("id").ifBlank { qid },
                    name = raw.optString("name"),
                    genre = raw.optJSONObject("genre")?.optString("name").orEmpty(),
                    cover = QobuzApi.coverUrl(raw),
                    albums = albums
                )
                Result.success(page)
            } catch (e: Exception) {
                Log.e("Resonance", "artist read failed", e)
                Result.failure(e)
            }
        }

    /** The album key a Qobuz release id maps to, once its tracks are filed. */
    fun albumKeyForQid(qid: String): Int? {
        ensureLoaded()
        return merged.songs.firstOrNull { it.albumQid == qid }?.albumKey
    }

    fun albumQidFor(key: Int): String =
        merged.songs.firstOrNull { it.albumKey == key && it.albumQid.isNotBlank() }?.albumQid.orEmpty()

    fun artistKeyForQid(qid: String): Int? {
        ensureLoaded()
        return merged.songs.firstOrNull { it.artistQid == qid }?.artistKey
    }

    /** Everything the engines can see right now, including remote search hits —
     *  the search screen resolves its hits against this. */
    fun mergedSongs(): List<Song> = merged.songs

    // ── favourites ───────────────────────────────────────────────────────────

    suspend fun toggleFavourite(song: Song, add: Boolean): Result<Unit> = toggleFavourite(song.qid, add)

    /** The same by Qobuz track id, for a track the catalogue may not hold
     *  (one started from a search hit, say). */
    suspend fun toggleFavourite(qid: String, add: Boolean): Result<Unit> = withContext(Dispatchers.IO) {
        val client = api() ?: return@withContext Result.failure(QobuzException("not signed in"))
        try {
            if (add) client.get(
                "favorite/create", listOf("track_ids" to qid)
            ) else client.get(
                "favorite/delete", listOf("track_ids" to qid)
            )
            Result.success(Unit)
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    companion object {
        @Volatile private var instance: Repository? = null

        /** How many taste-queued track ids are remembered: two of the For you
         *  playlist's pages (`SUGGESTION_LIMIT_MIX`), with room for an album
         *  shelf queue behind them. This rebuild's own choice, estimated. */
        const val TASTE_QUEUE_CAP = 500

        /** How many records from Qobuz pulls are kept, newest pull first. The
         *  desktop keeps more in memory (`UPSTREAM_ROWS_KEPT`, 4000); the phone
         *  keeps its pull in its preferences file, so it keeps fewer. */
        const val UPSTREAM_KEPT = 1500

        /** The most records one pull may bring (120 until 2026-12-20, then
         *  240; 600 since the second report of that day: "nog steeds voor 80%
         *  uit m'n bestaande library"). */
        const val UPSTREAM_PULL_CAP = 600

        /** How many of `album/suggest`'s releases one pull keeps as candidates
         *  (24 until 2026-12-20): every seed's eight, so the expanded ones are
         *  picked across all seeds rather than from the first three. */
        const val UPSTREAM_ALBUM_CANDIDATES = 160

        /** How many of `album/suggest`'s releases are expanded to their tracks
         *  in one pull (4 until 2026-12-20, then 8). Each is a release by its
         *  own artist, which is what fills a batch past the per-artist ceiling. */
        const val UPSTREAM_ALBUMS_EXPANDED = 24

        /** A kept pull older than this is refreshed by itself on start-up:
         *  six hours, one part of the day. */
        const val UPSTREAM_STALE_MS = 6L * 3_600_000L

        fun get(context: Context): Repository {
            instance?.let { return it }
            synchronized(Repository::class.java) {
                instance?.let { return it }
                return Repository(context.applicationContext).also { instance = it }
            }
        }
    }
}
