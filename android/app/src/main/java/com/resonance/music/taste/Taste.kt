package com.resonance.music.taste

import com.resonance.music.data.ImpressionStore
import com.resonance.music.model.Catalog
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.model.Song

import com.resonance.music.taste.ffi.Album as FfiAlbum
import com.resonance.music.taste.ffi.Artist as FfiArtist
import com.resonance.music.taste.ffi.CatalogData as FfiCatalogData
import com.resonance.music.taste.ffi.Constants as FfiConstants
import com.resonance.music.taste.ffi.Engine as FfiEngine
import com.resonance.music.taste.ffi.ImpressionEntry as FfiImpressionEntry
import com.resonance.music.taste.ffi.Impressions as FfiImpressions
import com.resonance.music.taste.ffi.LibrarySignals as FfiLibrarySignals
import com.resonance.music.taste.ffi.ListenOutcome
import com.resonance.music.taste.ffi.PlayEvent as FfiPlayEvent
import com.resonance.music.taste.ffi.PlaySource as FfiPlaySource
import com.resonance.music.taste.ffi.RatingSettings as FfiRatingSettings
import com.resonance.music.taste.ffi.Reason as FfiReason
import com.resonance.music.taste.ffi.ShelfEntry as FfiShelfEntry
import com.resonance.music.taste.ffi.SignalContribution as FfiSignalContribution
import com.resonance.music.taste.ffi.Suggestion as FfiSuggestion
import com.resonance.music.taste.ffi.Track as FfiTrack
import com.resonance.music.taste.ffi.Tuning as FfiTuning
import com.resonance.music.taste.ffi.classifyListen as ffiClassifyListen
import com.resonance.music.taste.ffi.constants as ffiConstants
import com.resonance.music.taste.ffi.itemRating as ffiItemRating
import com.resonance.music.taste.ffi.itemRatingBreakdown as ffiItemRatingBreakdown
import com.resonance.music.taste.ffi.radioSeedPlan as ffiRadioSeedPlan
import com.resonance.music.taste.ffi.seedTrackIds as ffiSeedTrackIds
import com.resonance.music.taste.ffi.suggestionWindow as ffiSuggestionWindow
import com.resonance.music.taste.ffi.timeOfDayFactor as ffiTimeOfDayFactor
import com.resonance.music.taste.ffi.upstreamSeedOrder as ffiUpstreamSeedOrder
import com.resonance.music.taste.ffi.varietySeed as ffiVarietySeed
import java.util.Calendar
import java.util.TimeZone

/**
 * The suggestion engine — the reason this rebuild exists.
 *
 * The original posts `DynamicSuggestionsRequest(limit, listenedTracksIds,
 * tracksToAnalyse)` to `dynamic/suggest` and shows whatever comes back; the
 * formula lives on Qobuz's server and the "related" data it keeps locally is a
 * `similar_album` join table — the top-50-of-similar-artists thing the person
 * did not want. This builds a taste profile from the listening history instead,
 * scores candidates against it with rarity weighting, and adds an exploration
 * slice and a diversity pass.
 *
 * Every constant is the one the desktop build carries; where a number came out
 * of the original APK, its locator is named.
 */

/** The 7-day window the original's ItemRatingSettings names (`rollingDayCount`). */
const val ROLLING_WINDOW_DAYS = 7

// class com.qobuz.android.domain.model.recommendation.ItemRatingSettings,
// classes3.dex: defaults 7, 7L, 5, 30, 4, 2, 3; the arithmetic is Lw27;->a.
const val LAUNCH_DECAY_DAYS = 7L
const val MAX_LAUNCHES = 5
const val MAX_PLAYS = 30
const val LAST_LAUNCH_WEIGHT = 4
const val LAUNCH_COUNT_WEIGHT = 2
const val PLAY_COUNT_WEIGHT = 3
const val RATING_CEILING = 900f

/**
 * `Lcx8;->f` (classes3.dex): `const/16 v6, 0x32` at code-unit `00a9` — the size
 * of the **history-seeded** request, the one whose tracking name is "Autoplay".
 * That is what Autoplay queues behind the track that is playing.
 */
const val SUGGESTION_LIMIT_HISTORY = 50

/**
 * `Ls6g;->c` (classes3.dex): `const/16 v6, 0x64` at code-unit `00a3` — the size
 * of the **mix** request, handed to the same `Lir4;-><init>(int, ArrayList,
 * List)`. `Ls6g` is the Mix repository (`Ls6g;->d` steps over `MixType$Welcome`
 * and calls `Lfx9;->a(MixType)`), so this hundred is the account's own For you
 * playlist: one page of the phone's For you shelf is this long.
 */
const val SUGGESTION_LIMIT_MIX = 100

/** One page of the For you playlist: the original's own mix size. */
const val SUGGESTION_BATCH = SUGGESTION_LIMIT_MIX

/** What Autoplay queues behind what is playing: the original's other request. */
const val AUTOPLAY_LIMIT = SUGGESTION_LIMIT_HISTORY

/** The Autoplay request's own limit, kept under its own name beside the page's. */
const val SUGGESTION_LIMIT = SUGGESTION_LIMIT_HISTORY

/** `Lcx8;->f` puts the queue's last five tracks in `tracksToAnalyse`. */
const val TRACKS_TO_ANALYSE = 5

/**
 * `Lcx8;->f` reads `listenedTracksIds` off the play queue: 300 entries ending
 * five before the end (the `-0x12c` and `5` literals in the same method).
 */
const val LISTENED_WINDOW = 300

/**
 * The original's own filter on a suggestion reply, `Lfr4;->a(Lir4; i63)`
 * (classes3.dex, code-units `00a1`–`00e3`): a returned track is kept only while
 * its id is **not** among the request's `listenedTracksIds` (code-units
 * `0067`–`007d`, filled from the play queue by `Lcx8;->f`) and **not** among the
 * `tracksToAnalyse` the request was seeded with (code-units `0094`–`00ca`). So
 * a track already in the play queue, or playing, is never offered back — the
 * page is filled with other music instead of being left short.
 */
const val EXCLUDE_QUEUED_TRACKS = true

/** The second half of the same filter: the tracks the batch was seeded with. */
const val EXCLUDE_SEED_TRACKS = true

/** How many built pages are kept behind the one on screen, so "go back and
 *  forth" cannot pile up for ever (the shared engine's own constant). */
const val SUGGESTION_PAGES_KEPT = 8

/** `Lthc;->k`: `const/16 v0, 0x14` — twenty seeds of each kind. */
const val RADIO_SEEDS_PER_KIND = 20

/** `Lw27;->a` reads its launch history 250 rows at a time. */
const val RATING_HISTORY_PAGE = 250

/** The **second** flow `Lw27;->a` reads is paged differently from the first:
 *  the play rows go through `Lq9a;-><init>(0x18)` (`const/16 v11, 0x18` at
 *  classes3.dex code-unit 006e) — **24** at a time — while the launch rows use
 *  the 250-row page above. So a track's play count is drawn from only the newest
 *  PLAY_HISTORY_PAGE finished rows, its launch count from the whole page. */
const val PLAY_HISTORY_PAGE = 24

/** `Lllc;->b`: an artist's newest 10 plays, of which at most 3 are taken. */
const val MIX_ARTIST_POOL = 10
const val MIX_TRACKS_PER_ARTIST = 3
const val PLAYED_TRACK_QUERY_CAP = 50

// Weights over the five taste dimensions. Designed for this rebuild; the
// original has no per-dimension weights of its own (its ranking is remote).
val TASTE_WEIGHTS = listOf(
    "genre" to 0.34f,
    "artist" to 0.30f,
    "label" to 0.14f,
    "parent genre" to 0.12f,
    "era" to 0.10f
)

/** The original's own item rating, divided by its ceiling, times this. */
const val ALREADY_PLAYED_PENALTY = 0.50f
const val NOVELTY_WEIGHT = 0.35f
const val DIVERSITY_WEIGHT = 0.60f
const val EXPLORATION_SHARE = 0.50f
const val MAX_EXPLORATION = 1.0f

/** A record pulled in from an upstream Qobuz source is music the person does
 *  not hold, so it carries a bonus — that is what makes the list worth reading. */
const val UPSTREAM_NOVELTY_WEIGHT = 0.60f
const val LIBRARY_SEED_WEIGHT = 0.70f
const val ARTIST_REPEAT_PENALTY = 1.0f
const val MAX_PER_ARTIST = 2

// ── the whole-release shelf ──────────────────────────────────────────────────
// Carried from the desktop build's album suggester (`taste.rs`, §39): the same
// profile, the same rarity weighting and the same numeric constants, scored over
// releases instead of single tracks. The desktop's `ALBUM_SUGGESTION_LIMIT` is
// 30; the phone's dial shows the best five at once, but the shelf below it has
// the whole batch to scroll.

/** How many releases one batch holds (the desktop build's own limit). */
const val ALBUM_SUGGESTION_LIMIT = 30

/** How many releases the iPod-style dial offers at once. */
const val ALBUM_DIAL_SIZE = 5

/** One release per artist, so a prolific name cannot fill the shelf. */
const val MAX_ALBUMS_PER_ARTIST = 1

const val ALBUM_ALREADY_PLAYED_PENALTY = 0.55f
const val ALBUM_DIVERSITY_WEIGHT = 0.60f
const val ALBUM_UPSTREAM_BONUS = 0.60f
const val ALBUM_UNPLAYABLE_PENALTY = 0.25f

/** How hard a release is pushed down once its artist has had a sleeve waved
 *  off the wheel, × how many of that artist's releases were waved away. The
 *  gesture is negative feedback: the record itself never comes back, and its
 *  artist drops for the shelves that follow. Not a setting — it is learned
 *  from what the person did, not chosen from a slider. */
const val WAVED_AWAY_ARTIST_PENALTY = 0.45f

/** How hard a release is pushed down when its genre is the genre of a release
 *  that was waved off the wheel — the softer half of the same learning. */
const val WAVED_AWAY_GENRE_PENALTY = 0.15f

/** The original's `artist_selection_discover_title`: "Follow 3+ artists to
 *  unlock your For You section". */
const val ARTISTS_TO_UNLOCK = 3

// ── skips, flow, the time of day and the library share (2026-12-14) ─────────
//
// The person's report of 2026-12-14 (translated from Dutch): "the taste
// recommender still seems to suggest a lot from my saved albums/tracks. I want
// it to have a better 'flow' and adapt better to the time of day. All in all,
// the goal is to get as few skips etc. from the user as possible, and to have
// the taste playlists played as often as possible." None of these numbers is
// read out of the original APK (its ranking is remote, `dynamic/suggest`, and
// it has no skip, flow or clock rule this rebuild could copy): every one is
// **this rebuild's own choice, estimated**, carried by the shared engine
// (`taste/src/engine.rs`) and pinned here, number for number, by
// `TasteConstantsTest`.

/** The most of a batch that may be music the account already holds: a quarter.
 *  The rest is music the person does not hold. `Tuning.libraryShare` carries
 *  it; the cap is lifted only when the catalogue has too little else. */
const val LIBRARY_SHARE = 0.25f

/** Maximum share of already-known artists on discovery shelves (ensuring ≥75%
 *  brand-new artists when candidates exist). `Tuning.knownArtistShare` carries
 *  it; the cap is lifted only when the pool has too few new artists. */
const val KNOWN_ARTIST_SHARE = 0.25f

/** How much a batch's order follows smooth transitions (same genre, era,
 *  label, length) against the raw score rank. `Tuning.flow` carries it. */
const val FLOW_WEIGHT = 0.6f

/** The flow pass picks the next track among the next eight in rank order, and
 *  never moves a pick more than seven places after its rank. */
const val FLOW_WINDOW = 8

/** A play made twelve hours away from now counts `1 − 0.6 = 0.4` of one made
 *  at this hour; the curve is a smooth cosine over the clock face. */
const val TIME_OF_DAY_WEIGHT = 0.6f

/** How hard a skipped track, its artist and its genre are pushed down, × the
 *  saturated skip aversion (0..1). The artist and genre numbers mirror the
 *  wheel's [WAVED_AWAY_ARTIST_PENALTY] / [WAVED_AWAY_GENRE_PENALTY], so a skip
 *  and a wave teach alike. */
const val SKIPPED_TRACK_PENALTY = 1.0f
const val SKIPPED_ARTIST_PENALTY = 0.45f
const val SKIPPED_GENRE_PENALTY = 0.15f

/** On the album shelf, a release carries half its worst track's skip penalty. */
const val ALBUM_SKIPPED_TRACK_SHARE = 0.5f

/** How much one play counts by where it was started. A play started from a
 *  taste surface (the For you page, the album shelf, Autoplay) now counts as
 *  much as a library play — it was 0.60. */
const val SOURCE_WEIGHT_LIBRARY = 1.0f
const val SOURCE_WEIGHT_SEARCH = 0.85f
const val SOURCE_WEIGHT_SUGGESTION = 1.0f

/** A play heard in part (neither completed nor skipped). A skip counts zero. */
const val PARTIAL_PLAY_WEIGHT = 0.55f

/** Library seeds fade as real listening grows: a seed weighs
 *  `LIBRARY_SEED_WEIGHT · 40 / (40 + real plays)`. */
const val SEED_FADE_PLAYS = 40f

/** [classifyListen]'s rule: under thirty seconds, or under half the track, is a
 *  skip; 85 % of the track, or within ten seconds of its end, is completed;
 *  with no duration known, four minutes is completed. */
const val SKIP_EARLY_S = 30
const val SKIP_FRACTION = 0.5f
const val COMPLETED_FRACTION = 0.85f
const val COMPLETED_TAIL_S = 10
const val UNKNOWN_DURATION_COMPLETED_S = 240

// ── the shared engine ───────────────────────────────────────────────────────
//
// Everything above this line is the phone's own wording of the numbers; the
// scoring itself now runs in `resonance-taste`, reached through the generated
// UniFFI bindings in the `:taste` library module (android/taste/, package
// `com.resonance.music.taste.ffi`). This file converts the phone's model into
// the engine's records and the answers back.

private val FFI_CONSTANTS = ffiConstants()

private val DEFAULT_RATING = FfiRatingSettings(
    rollingDayCount = FFI_CONSTANTS.rollingWindowDays.toInt(),
    launchedAtDecayDayCount = FFI_CONSTANTS.launchDecayDays,
    maxLaunches = FFI_CONSTANTS.maxLaunches,
    maxPlays = FFI_CONSTANTS.maxPlays,
    lastLaunchWeight = FFI_CONSTANTS.lastLaunchWeight,
    launchCountWeight = FFI_CONSTANTS.launchCountWeight,
    playCountWeight = FFI_CONSTANTS.playCountWeight
)

private fun PlaySource.toFfi(): FfiPlaySource = when (this) {
    PlaySource.LIBRARY -> FfiPlaySource.LIBRARY
    PlaySource.SUGGESTION -> FfiPlaySource.SUGGESTION
    PlaySource.SEARCH -> FfiPlaySource.SEARCH
    PlaySource.LIBRARY_SEED -> FfiPlaySource.LIBRARY_SEED
}

private fun PlayEvent.toFfi(): FfiPlayEvent =
    FfiPlayEvent(songId, ageS, completed, source.toFfi(), skipped, localHour)

private fun Tuning.toFfi(): FfiTuning = FfiTuning(
    explorationShare = explorationShare,
    alreadyPlayedPenalty = alreadyPlayedPenalty,
    noveltyWeight = noveltyWeight,
    diversityWeight = diversityWeight,
    upstreamTrackBonus = upstreamTrackBonus,
    maxPerArtist = maxPerArtist,
    albumAlreadyPlayedPenalty = albumAlreadyPlayedPenalty,
    albumUpstreamBonus = albumUpstreamBonus,
    maxAlbumsPerArtist = maxAlbumsPerArtist,
    includeEpsInAlbums = includeEpsInAlbums,
    albumLevelNewDiscoveries = albumLevelNewDiscoveries,
    libraryShare = libraryShare,
    flow = flow,
    knownArtistShare = knownArtistShare
)

/** What one play turned out to be — completed, partial or skipped — from how
 *  many seconds were heard and how long the track is (0 = unknown). The shared
 *  engine's own rule ([SKIP_EARLY_S], [SKIP_FRACTION], [COMPLETED_FRACTION],
 *  [COMPLETED_TAIL_S], [UNKNOWN_DURATION_COMPLETED_S]), so a skip on the phone
 *  and a skip on the desktop teach the engine the same thing. */
fun classifyListen(listenedS: Int, durationS: Int): ListenOutcome =
    ffiClassifyListen(listenedS, durationS)

/** The word a play-log row stores for an outcome: `completed`, `partial` or
 *  `skipped` — the same words the desktop's play log writes. */
fun ListenOutcome.key(): String = name.lowercase()

/** The engine's time-of-day multiplier for a play made at [eventHour] when it
 *  is now [nowHour] (both 0..23, read modulo 24). */
fun timeOfDayFactor(eventHour: Int, nowHour: Int): Float = ffiTimeOfDayFactor(eventHour, nowHour)

/** The local hour of day (0..23) of a wall-clock instant, in [zone].
 *  `java.util.Calendar` rather than `java.time`: the app's `minSdk` is 23 and
 *  `java.time` needs 26 without desugaring. */
fun localHourOf(epochMs: Long, zone: TimeZone = TimeZone.getDefault()): Int =
    Calendar.getInstance(zone).apply { timeInMillis = epochMs }.get(Calendar.HOUR_OF_DAY)

/** This phone's local hour of day right now — what the engine is told before
 *  each ranking (`Engine.setNowHour`), so the taste list leans towards what the
 *  person plays around this hour. The engine itself has no clock. */
fun currentLocalHour(): Int = localHourOf(System.currentTimeMillis())

/** The local day number (days since the epoch, in [zone]) of an instant. */
fun localDayOf(epochMs: Long, zone: TimeZone = TimeZone.getDefault()): Long =
    Math.floorDiv(epochMs + zone.getOffset(epochMs), 86_400_000L)

/** The variety seed of a batch (report of 2026-12-20: "de suggestions zijn elke
 *  keer hetzelfde"): the [salt] the repository rolls at start-up and on a new
 *  batch, mixed with the local day and the part of the day (night, morning,
 *  afternoon, evening). It holds while the part of the day does, so re-ranking
 *  after each play does not churn the page, and moves when it changes. */
fun varietySeed(salt: Long, epochMs: Long = System.currentTimeMillis()): Long =
    ffiVarietySeed(salt, localDayOf(epochMs), localHourOf(epochMs))

/** The song ids the Qobuz pull should be seeded from, best first: a seeded,
 *  weighted draw over the history that leans on recent plays and on plays made
 *  around [nowHour], so each pull asks Qobuz about a different slice. */
fun upstreamSeedOrder(history: List<PlayEvent>, seed: Long, nowHour: Int? = currentLocalHour()): List<Int> =
    ffiUpstreamSeedOrder(history.map { it.toFfi() }, nowHour, seed)

/** `Lw27;->a`: round(100·exp(−age/decay))·e + round(100·min(1,launches/5))·f
 *  + round(100·min(1,plays/30))·g, as the shared engine computes it. */
fun itemRating(ageS: Long, launches: Int, plays: Int): Float =
    ffiItemRating(DEFAULT_RATING, ageS, launches, plays)

fun itemRatingBreakdown(ageS: Long, launches: Int, plays: Int): String =
    ffiItemRatingBreakdown(DEFAULT_RATING, ageS, launches, plays)

/** The ids of the tracks a suggestion request is seeded with: the
 *  [TRACKS_TO_ANALYSE] youngest distinct tracks of the listening history — the
 *  same five the original takes off the tail of the play queue (`Lcx8;->f`,
 *  `Ljo2;->d1(5, list)` at code-unit `0069`). They are removed from the reply by
 *  the second half of `Lfr4;->a`. */
fun seedTrackIds(history: List<PlayEvent>): Set<Int> =
    ffiSeedTrackIds(history.map { it.toFfi() }).toSet()

/** `Lcx8;->f`'s listened window over the play queue. */
fun suggestionWindow(queueLen: Int): IntRange {
    val w = ffiSuggestionWindow(queueLen)
    return w.start until w.end
}

/** `Lthc;->k`'s seed list: at most twenty ids of each kind. */
fun radioSeedPlan(
    albumIds: List<String>,
    artistIds: List<String>
): Pair<List<String>, List<String>> {
    val plan = ffiRadioSeedPlan(albumIds, artistIds)
    return plan.albums to plan.artists
}

/** A catalogue converted once for the engine, with the maps that turn the
 *  engine's own ids back into the keys the rest of the phone uses. Albums are
 *  keyed by the release's Qobuz id (falling back to the catalogue's title key),
 *  artists by their Qobuz id (falling back to the name). */
private class EngineCatalog(
    val data: FfiCatalogData,
    /** engine album id → the catalogue's own album key */
    val albumKeyOf: Map<Int, Int>,
    /** the catalogue's album key → engine album id */
    val ffiAlbumOf: Map<Int, Int>,
    /** engine artist id → the catalogue's own artist key */
    val artistKeyOf: Map<Int, Int>,
    /** the catalogue's artist key → engine artist id */
    val ffiArtistOf: Map<Int, Int>,
    val trackIdByQid: Map<String, Int>,
    val albumIdByQid: Map<String, Int>,
    val artistIdByQid: Map<String, Int>
)

private fun buildEngineCatalog(cat: Catalog): EngineCatalog {
    val artistByKey = LinkedHashMap<String, Int>()
    val ffiArtists = ArrayList<FfiArtist>()
    val artistKeyOf = HashMap<Int, Int>()
    val ffiArtistOf = HashMap<Int, Int>()
    val artistIdByQid = HashMap<String, Int>()
    // Read-only lookup of existing artist keys so buildEngineCatalog never mutates `cat`.
    val existingArtistKeyByName = HashMap<String, Int>(cat.artistNames.size)
    cat.artistNames.forEachIndexed { idx, name ->
        existingArtistKeyByName.putIfAbsent(name.lowercase(), idx)
    }
    var syntheticArtistKey = -1

    fun ensureArtist(artistKey: Int, name: String, qid: String, genre: String, cover: String? = null): Int {
        val key = if (qid.isNotBlank()) "q:$qid" else "n:${name.lowercase()}"
        artistByKey[key]?.let { existing ->
            ffiArtistOf.putIfAbsent(artistKey, existing)
            if (qid.isNotBlank()) artistIdByQid.putIfAbsent(qid, existing)
            return existing
        }
        val id = ffiArtists.size
        artistByKey[key] = id
        artistKeyOf[id] = artistKey
        ffiArtistOf[artistKey] = id
        if (qid.isNotBlank()) artistIdByQid[qid] = id
        ffiArtists.add(
            FfiArtist(
                id = id,
                qobuzId = qid,
                name = name,
                mainGenre = genre,
                plays = 0,
                cover = cover
            )
        )
        return id
    }

    fun artistOf(s: Song): Int = ensureArtist(s.artistKey, s.artist, s.artistQid, s.genre)

    // Include followed artists even when they have 0 loaded tracks.
    for (aKey in cat.followedArtistKeys()) {
        val meta = cat.artistMeta(aKey) ?: continue
        ensureArtist(aKey, meta.name, meta.qid, "", meta.cover)
    }

    val albumByKey = LinkedHashMap<String, Int>()
    val albumSongs = ArrayList<MutableList<Song>>()
    val albumKeyOf = HashMap<Int, Int>()
    val ffiAlbumOf = HashMap<Int, Int>()
    val trackIdByQid = HashMap<String, Int>()
    val albumIdByQid = HashMap<String, Int>()

    fun albumOf(s: Song): Int {
        val key = if (s.albumQid.isNotBlank()) "q:${s.albumQid}" else "t:${s.albumKey}"
        val existing = albumByKey[key]
        if (existing != null) {
            albumSongs[existing].add(s)
            return existing
        }
        val id = albumSongs.size
        albumByKey[key] = id
        albumSongs.add(arrayListOf(s))
        albumKeyOf[id] = s.albumKey
        ffiAlbumOf.putIfAbsent(s.albumKey, id)
        if (s.albumQid.isNotBlank()) albumIdByQid[s.albumQid] = id
        return id
    }

    val ffiTracks = ArrayList<FfiTrack>(cat.songs.size)
    for (s in cat.songs) {
        val artistId = artistOf(s)
        val albumId = albumOf(s)
        if (s.qid.isNotBlank()) trackIdByQid[s.qid] = s.id
        ffiTracks.add(
            FfiTrack(
                id = s.id,
                qobuzId = s.qid,
                title = s.title,
                artistId = artistId,
                albumId = albumId,
                genre = s.genre,
                parentGenre = s.parent,
                label = s.label,
                year = s.year,
                durationS = s.durationS,
                hires = s.hires,
                plays = s.plays,
                cover = s.cover,
                inLibrary = s.inLibrary
            )
        )
    }

    val ffiAlbums = ArrayList<FfiAlbum>(albumSongs.size)
    albumSongs.forEachIndexed { id, songs ->
        val first = songs.first()
        val key = albumKeyOf.getValue(id)
        val meta = cat.albumMeta(key)
        ffiAlbums.add(
            FfiAlbum(
                id = id,
                qobuzId = first.albumQid.ifBlank { cat.albumQobuzId(key) },
                title = cat.albumTitle(key),
                artistId = ffiArtistOf[first.artistKey] ?: 0,
                genre = first.genre.ifBlank { meta?.genre.orEmpty() },
                parentGenre = first.parent.ifBlank { meta?.parentGenre.orEmpty() },
                label = first.label.ifBlank { meta?.label.orEmpty() },
                year = if (first.year > 0) first.year else (meta?.year ?: 0),
                hires = songs.any { it.hires } || (meta?.hires == true),
                trackIds = songs.map { it.id },
                plays = cat.albumTracksCount(key),
                popularity = cat.albumTracksCount(key).toDouble(),
                cover = songs.firstNotNullOfOrNull { it.cover?.takeIf { c -> c.isNotBlank() } } ?: meta?.cover,
                tracksCount = cat.albumReleaseTracks(key),
                releaseType = cat.albumReleaseType(key),
                productType = cat.albumProductType(key)
            )
        )
    }

    // Include every noted album with 0 loaded tracks (unexpanded saved albums
    // and unexpanded candidate albums) with its FULL artist/genre/label/year metadata.
    for ((key, title) in cat.albumTitles.withIndex()) {
        if (key in ffiAlbumOf) continue
        val qid = cat.albumQobuzId(key)
        val releaseTracks = cat.albumReleaseTracks(key)
        val releaseType = cat.albumReleaseType(key)
        val productType = cat.albumProductType(key)
        val meta = cat.albumMeta(key)
        if (qid.isBlank() && releaseTracks == 0 && releaseType.isBlank() &&
            productType.isBlank() && meta == null
        ) {
            continue
        }
        val artistId = if (meta != null && (meta.artist.isNotBlank() || meta.artistQid.isNotBlank())) {
            val aName = meta.artist.ifBlank { "Unknown artist" }
            val aKey = existingArtistKeyByName[aName.lowercase()] ?: (syntheticArtistKey--)
            ensureArtist(aKey, aName, meta.artistQid, meta.genre)
        } else {
            val placeholderArtistId = ffiArtists.size
            ffiArtists.add(
                FfiArtist(
                    id = placeholderArtistId,
                    qobuzId = "",
                    name = "",
                    mainGenre = "",
                    plays = 0,
                    cover = null
                )
            )
            placeholderArtistId
        }
        val id = ffiAlbums.size
        albumKeyOf[id] = key
        ffiAlbumOf[key] = id
        if (qid.isNotBlank()) albumIdByQid[qid] = id
        ffiAlbums.add(
            FfiAlbum(
                id = id,
                qobuzId = qid,
                title = title,
                artistId = artistId,
                genre = meta?.genre.orEmpty(),
                parentGenre = meta?.parentGenre.orEmpty().ifBlank { meta?.genre.orEmpty() },
                label = meta?.label.orEmpty(),
                year = meta?.year ?: 0,
                hires = meta?.hires ?: false,
                trackIds = emptyList(),
                plays = releaseTracks,
                popularity = releaseTracks.toDouble(),
                cover = meta?.cover,
                tracksCount = releaseTracks,
                releaseType = releaseType,
                productType = productType
            )
        )
    }

    return EngineCatalog(
        FfiCatalogData(ffiTracks, ffiAlbums, ffiArtists),
        albumKeyOf,
        ffiAlbumOf,
        artistKeyOf,
        ffiArtistOf,
        trackIdByQid,
        albumIdByQid,
        artistIdByQid
    )
}

private val engineCatalogCache = java.util.WeakHashMap<Catalog, EngineCatalog>()

private fun engineCatalog(cat: Catalog): EngineCatalog = synchronized(engineCatalogCache) {
    engineCatalogCache[cat] ?: buildEngineCatalog(cat).also { engineCatalogCache[cat] = it }
}

/** The same catalogue record the taste engine uses, for the shared search index. */
internal fun searchCatalogData(cat: Catalog): FfiCatalogData = engineCatalog(cat).data

/** Resolve catalog indices for external Qobuz IDs so provider signals bind cleanly. */
internal class EngineIndexMap(
    val trackIdByQid: Map<String, Int>,
    val albumIdByQid: Map<String, Int>,
    val artistIdByQid: Map<String, Int>
)

internal fun engineIndexMap(cat: Catalog): EngineIndexMap {
    val ec = engineCatalog(cat)
    return EngineIndexMap(ec.trackIdByQid, ec.albumIdByQid, ec.artistIdByQid)
}

private fun buildLibrarySignals(cat: Catalog, ec: EngineCatalog): FfiLibrarySignals {
    val savedAlbums = cat.savedAlbumKeys().mapNotNull { ec.ffiAlbumOf[it] }.distinct()
    val followedArtists = cat.followedArtistKeys().mapNotNull { ec.ffiArtistOf[it] }.distinct()
    return FfiLibrarySignals(
        savedAlbumIds = savedAlbums,
        followedArtistIds = followedArtists,
        playlistTrackCounts = emptyList()
    )
}

private fun engineFor(
    cat: Catalog,
    tuning: Tuning = Tuning(),
    nowHour: Int? = null,
    providerSignals: Map<String, FfiSignalContribution> = emptyMap()
): Pair<FfiEngine, EngineCatalog> {
    val ec = engineCatalog(cat)
    val engine = FfiEngine(ec.data, tuning.toFfi(), DEFAULT_RATING)
    engine.setNowHour(nowHour)
    val libSignals = buildLibrarySignals(cat, ec)
    if (libSignals.savedAlbumIds.isNotEmpty() || libSignals.followedArtistIds.isNotEmpty()) {
        engine.setLibrarySignals(libSignals)
    }
    for ((provider, contrib) in providerSignals) {
        engine.setSignals(provider, contrib)
    }
    return engine to ec
}

/** One entry of the original's ranked list: an item beside the rating
 *  `Lw27;->a` gave it and that rating's own working. */
data class RatedItem(val songId: Int, val rating: Int, val breakdown: String)

class TasteProfile(
    val genre: Map<String, Float> = emptyMap(),
    val parent: Map<String, Float> = emptyMap(),
    val artist: Map<Int, Float> = emptyMap(),
    val label: Map<String, Float> = emptyMap(),
    val era: Map<Int, Float> = emptyMap(),
    val plays: Int = 0,
    val windowPlays: Int = 0
) {
    val isEmpty: Boolean get() = plays == 0 && genre.isEmpty() && artist.isEmpty()

    fun topGenres(n: Int): List<Pair<String, Float>> =
        genre.entries.sortedWith(compareByDescending<Map.Entry<String, Float>> { it.value }.thenBy { it.key })
            .take(n).map { it.key to it.value }

    fun topArtists(cat: Catalog, n: Int): List<Pair<String, Float>> =
        artist.entries.sortedWith(compareByDescending<Map.Entry<Int, Float>> { it.value }.thenBy { it.key })
            .take(n).map { cat.artistName(it.key) to it.value }

    fun topLabels(n: Int): List<Pair<String, Float>> =
        label.entries.sortedWith(compareByDescending<Map.Entry<String, Float>> { it.value }.thenBy { it.key })
            .take(n).map { it.key to it.value }

    fun topEra(): Pair<Int, Float>? =
        era.entries.sortedWith(compareByDescending<Map.Entry<Int, Float>> { it.value }.thenBy { it.key })
            .firstOrNull()?.let { it.key to it.value }

    companion object {
        /** Builds the profile in the shared engine. `LIBRARY_SEED` rows shape it
         *  but are never counted as plays; skipped rows add nothing to it. Plays
         *  made around [nowHour] (the local hour, 0..23; `null` = ignore the
         *  clock) weigh more — by default the phone's own hour right now. */
        fun build(
            cat: Catalog,
            history: List<PlayEvent>,
            nowHour: Int? = currentLocalHour(),
            providerSignals: Map<String, FfiSignalContribution> = emptyMap()
        ): TasteProfile {
            val (engine, map) = engineFor(cat, nowHour = nowHour, providerSignals = providerSignals)
            return engine.use {
                val p = it.profile(history.map { e -> e.toFfi() })
                TasteProfile(
                    genre = p.genre.associate { w -> w.key to w.value },
                    parent = p.parent.associate { w -> w.key to w.value },
                    artist = p.artist.associate { w ->
                        (map.artistKeyOf[w.artistId] ?: w.artistId) to w.value
                    },
                    label = p.label.associate { w -> w.key to w.value },
                    era = p.era.associate { w -> w.decade to w.value },
                    plays = p.plays,
                    windowPlays = p.windowPlays
                )
            }
        }
    }
}

data class Suggestion(
    val songId: Int,
    val score: Float,
    val reasons: List<String>,
    val exploratory: Boolean
)

/** One release, as the shelf and the dial see it: the identity the rest of the
 *  app already uses (the catalogue's album key), its cover and the tracks the
 *  player can queue. */
data class AlbumGroup(
    val key: Int,
    val title: String,
    val artistKey: Int,
    val artist: String,
    val songs: List<Song>,
    val cover: String?,
    val genre: String,
    val parent: String,
    val label: String,
    val year: Int,
    val inLibrary: Boolean,
    val releaseTracks: Int = 0,
    val single: Boolean = false,
    val ep: Boolean = false,
    val releasedAlbum: Boolean = false,
    val kind: String = "album"
) {
    val held: Int get() = songs.size
    val trackCount: Int get() = maxOf(releaseTracks, held)
}

/** One suggested *release* — a whole album rather than a single track. */
data class AlbumSuggestion(
    val albumKey: Int,
    val title: String,
    val artist: String,
    val cover: String?,
    val genre: String,
    val label: String,
    val year: Int,
    val trackCount: Int,
    val inLibrary: Boolean,
    val score: Float,
    val reasons: List<String>,
    val exploratory: Boolean
)

/** Groups the catalogue into releases the way every other screen groups it — by
 *  `albumKey` — so a card opened from the dial lands on the same album screen a
 *  search hit does. */
fun albumsOf(cat: Catalog): List<AlbumGroup> {
    val byKey = LinkedHashMap<Int, MutableList<Song>>()
    for (s in cat.songs) byKey.getOrPut(s.albumKey) { ArrayList() }.add(s)
    val out = ArrayList<AlbumGroup>(byKey.size)
    for ((key, songs) in byKey) {
        if (songs.isEmpty()) continue
        val first = songs.first()
        out.add(
            AlbumGroup(
                key = key,
                title = cat.albumTitle(key),
                artistKey = first.artistKey,
                artist = first.artist,
                songs = songs,
                cover = songs.firstNotNullOfOrNull { s -> s.cover?.takeIf { it.isNotBlank() } },
                genre = first.genre,
                parent = first.parent,
                label = first.label,
                year = first.year,
                inLibrary = songs.any { it.inLibrary },
                releaseTracks = cat.albumTracksCount(key),
                single = cat.albumIsSingleOrEp(key),
                ep = cat.albumIsEp(key),
                releasedAlbum = cat.albumIsReleasedAlbum(key),
                kind = cat.albumKindLabel(key)
            )
        )
    }
    return out
}

/** Build clock-free FFI impressions (ages in seconds) indexed against [cat]. */
internal fun buildFfiImpressions(
    cat: Catalog,
    data: ImpressionStore.Data,
    nowS: Long
): FfiImpressions {
    if (data.isEmpty) return FfiImpressions(emptyList(), emptyList(), emptyList())
    val ec = engineCatalog(cat)
    val tracks = ArrayList<FfiImpressionEntry>()
    for (s in cat.songs) {
        val ts = data.tracks[ImpressionStore.trackKey(s)] ?: continue
        val age = (nowS - ts).coerceAtLeast(0L)
        if (age <= ImpressionStore.IMPRESSIONS_MAX_AGE_S) {
            tracks.add(FfiImpressionEntry(id = s.id, ageS = age))
        }
    }
    val albums = ArrayList<FfiImpressionEntry>()
    for ((albumKey, ffiAlbumId) in ec.ffiAlbumOf) {
        val k = ImpressionStore.albumKey(cat, albumKey) ?: continue
        val ts = data.albums[k] ?: continue
        val age = (nowS - ts).coerceAtLeast(0L)
        if (age <= ImpressionStore.IMPRESSIONS_MAX_AGE_S) {
            albums.add(FfiImpressionEntry(id = ffiAlbumId, ageS = age))
        }
    }
    val artists = ArrayList<FfiImpressionEntry>()
    for (ar in ec.data.artists) {
        val k = ImpressionStore.artistKey(ar.qobuzId, ar.name) ?: continue
        val ts = data.artists[k] ?: continue
        val age = (nowS - ts).coerceAtLeast(0L)
        if (age <= ImpressionStore.IMPRESSIONS_MAX_AGE_S) {
            artists.add(FfiImpressionEntry(id = ar.id, ageS = age))
        }
    }
    return FfiImpressions(tracks = tracks, albums = albums, artists = artists)
}

private fun formatProviderName(raw: String): String {
    val trimmed = raw.trim()
    return when (trimmed.lowercase()) {
        "" -> ""
        "qobuz" -> "Qobuz"
        "listenbrainz" -> "ListenBrainz"
        "musicbrainz" -> "MusicBrainz"
        else -> trimmed
    }
}

/** The phone's wording for the engine's reasons. Each UI renders its own; these
 *  are the strings the phone's screens have always carried. */
internal fun reasonText(reason: FfiReason): String = when (reason) {
    FfiReason.UpstreamTrack -> "new to you — from Qobuz, not in your library"
    is FfiReason.LabelReturning -> "label ${reason.label} you keep returning to"
    is FfiReason.ArtistPlayed -> "an artist you play"
    is FfiReason.Era -> "a ${reason.decade}s record"
    is FfiReason.GenreAffinity -> "you listen to ${reason.genre}"
    FfiReason.OutsideUsual -> "outside your usual listening"
    FfiReason.PopularInCatalogue -> "popular in the catalogue — play something and this list re-ranks"
    FfiReason.CatalogueRelease -> "a release in the catalogue — play something and this re-ranks"
    FfiReason.StretchOutside -> "outside your usual listening — a deliberate stretch"
    FfiReason.StretchFromQobuzTrack -> "new to you — picked from a Qobuz record like the ones you play"
    FfiReason.UpstreamRelease -> "new to you — a whole release from Qobuz, not in your library"
    is FfiReason.ReleaseLabelReturning -> "label ${reason.label} you keep returning to"
    is FfiReason.ReleaseArtistPlayed -> "an artist you play (${reason.artist})"
    is FfiReason.ReleaseEra -> "a ${reason.decade}s release"
    is FfiReason.ReleaseGenreAffinity ->
        "you listen to ${reason.genre} (affinity %.2f)".format(reason.affinity)
    is FfiReason.ReleaseTracksToExplore -> "${reason.count} tracks to explore"
    FfiReason.LessLikeWavedAway -> "less like the release you waved away"
    FfiReason.StretchFromQobuzRelease ->
        "new to you — a whole release picked from a Qobuz record like the ones you play"
    FfiReason.WholeReleaseOfTrack -> "new to you — the whole release this track came from"
    is FfiReason.NicheLabel -> {
        val label = reason.label.trim()
        val count = reason.releasesCount
        when {
            label.isEmpty() -> "independent label matching your taste"
            count == 1 -> "small label $label (1 release) matching your taste"
            count != null && count > 1 -> "small label $label ($count releases) matching your taste"
            else -> "independent label $label matching your taste"
        }
    }
    is FfiReason.SharedCollaborator -> {
        val name = reason.name.trim()
        val role = reason.role.trim().ifEmpty { "collaborator" }
        val via = reason.viaArtist.trim()
        when {
            name.isEmpty() -> "shared $role with artists you play"
            via.isEmpty() -> "shared $role $name"
            else -> "shared $role $name (with $via)"
        }
    }
    is FfiReason.BandConnection -> {
        val member = reason.member.trim()
        val via = reason.viaArtist.trim()
        when {
            member.isEmpty() && via.isEmpty() -> "band connection to an artist you play"
            member.isEmpty() -> "band connection to $via"
            via.isEmpty() -> "band connection via $member"
            else -> "band connection: $member (from $via)"
        }
    }
    is FfiReason.CoListenedWith -> {
        val names = reason.viaArtists.map { it.trim() }.filter { it.isNotEmpty() }
        val prov = formatProviderName(reason.provider)
        val suffix = if (prov.isEmpty()) "" else " ($prov)"
        when (names.size) {
            0 -> "fans of your artists also listen to this$suffix"
            1 -> "fans of ${names[0]} also listen to this$suffix"
            2 -> "fans of ${names[0]} and ${names[1]} also listen to this$suffix"
            3 -> "fans of ${names[0]}, ${names[1]} and ${names[2]} also listen to this$suffix"
            else -> "fans of ${names[0]}, ${names[1]} and ${names.size - 2} more also listen to this$suffix"
        }
    }
    is FfiReason.TagMatch -> {
        val clean = reason.tags.map { it.trim() }.filter { it.isNotEmpty() }.take(3)
        when (clean.size) {
            0 -> "matches your subgenre tags"
            1 -> "matches your tag: ${clean[0]}"
            else -> "matches your tags: ${clean.joinToString(", ")}"
        }
    }
    is FfiReason.EditorialPick -> {
        val shelf = reason.shelf.trim().ifEmpty { "editorial pick" }
        val genre = reason.genre.trim()
        val g = if (genre.isEmpty()) "" else " ($genre)"
        val prov = formatProviderName(reason.provider)
        if (prov.isEmpty()) "$shelf$g" else "$shelf$g · $prov"
    }
}

fun artistOutsideListening(profile: TasteProfile, artistId: Int): Boolean =
    !profile.artist.containsKey(artistId)

/** The phone's face of the engine's rankings. [nowHour] is asked before every
 *  ranking and handed to the engine (`setNowHour`), so a long-lived recommender
 *  follows the clock; by default it is the phone's own local hour. A test
 *  passes `{ null }` to leave the clock out. */
class Recommender(
    val cat: Catalog,
    /** The variety seed (see [varietySeed]); 0 keeps the old, fixed ranking. */
    seed: Long = 0L,
    providerSignals: Map<String, FfiSignalContribution> = emptyMap(),
    impressions: FfiImpressions = FfiImpressions(emptyList(), emptyList(), emptyList()),
    private val nowHour: () -> Int? = { currentLocalHour() }
) {
    private val engine: FfiEngine
    private val map: EngineCatalog

    init {
        val (e, m) = engineFor(cat, providerSignals = providerSignals)
        engine = e
        map = m
        engine.setVarietySeed(seed)
        if (impressions.tracks.isNotEmpty() ||
            impressions.albums.isNotEmpty() ||
            impressions.artists.isNotEmpty()
        ) {
            engine.setImpressions(impressions)
        }
    }

    /** Remove all signals previously supplied by [provider] from this engine. */
    fun removeSignals(provider: String) {
        engine.removeSignals(provider)
    }

    /** Every release the catalogue carries, grouped the way the screens do. */
    fun albumGroups(): List<AlbumGroup> = albumsOf(cat)

    private fun suggestions(picks: List<FfiSuggestion>): List<Suggestion> =
        picks.map { s ->
            Suggestion(
                songId = s.trackId,
                score = s.score,
                reasons = s.reasons.map { reasonText(it) },
                exploratory = s.exploratory
            )
        }

    fun suggest(
        profile: TasteProfile,
        history: List<PlayEvent>,
        n: Int = SUGGESTION_BATCH,
        tuning: Tuning = Tuning(),
        dismissed: Set<Int> = emptySet(),
        skip: Set<Int> = emptySet(),
        excludeTracks: Set<Int> = emptySet()
    ): List<Suggestion> {
        engine.setTuning(tuning.toFfi())
        engine.setNowHour(nowHour())
        val dismissedIds = dismissed.mapNotNull { map.ffiAlbumOf[it] }
        return suggestions(
            engine.suggestExcluding(
                history.map { it.toFfi() },
                n,
                skip.toList(),
                dismissedIds,
                excludeTracks.toList()
            )
        )
    }

    fun suggestAlbums(
        profile: TasteProfile,
        history: List<PlayEvent>,
        n: Int = ALBUM_SUGGESTION_LIMIT,
        tuning: Tuning = Tuning(),
        dismissed: Set<Int> = emptySet(),
        excludeAlbums: Set<Int> = emptySet()
    ): List<AlbumSuggestion> {
        engine.setTuning(tuning.toFfi())
        engine.setNowHour(nowHour())
        val groups = albumsOf(cat).associateBy { it.key }
        val dismissedIds = dismissed.mapNotNull { map.ffiAlbumOf[it] }
        val excludedIds = excludeAlbums.mapNotNull { map.ffiAlbumOf[it] }
        return engine.suggestAlbumsExcluding(
            history.map { it.toFfi() },
            n,
            dismissedIds,
            excludedIds
        ).mapNotNull { a ->
            val key = map.albumKeyOf[a.albumId] ?: return@mapNotNull null
            val g = groups[key]
            if (g != null) {
                AlbumSuggestion(
                    albumKey = g.key,
                    title = g.title,
                    artist = g.artist,
                    cover = g.cover,
                    genre = g.genre,
                    label = g.label,
                    year = g.year,
                    trackCount = g.trackCount,
                    inLibrary = g.inLibrary,
                    score = a.score,
                    reasons = a.reasons.map { reasonText(it) },
                    exploratory = a.exploratory
                )
            } else {
                val meta = cat.albumMeta(key)
                AlbumSuggestion(
                    albumKey = key,
                    title = cat.albumTitle(key),
                    artist = meta?.artist.orEmpty(),
                    cover = meta?.cover,
                    genre = meta?.genre.orEmpty(),
                    label = meta?.label.orEmpty(),
                    year = meta?.year ?: 0,
                    trackCount = cat.albumTracksCount(key).takeIf { it > 0 } ?: cat.albumReleaseTracks(key),
                    inLibrary = meta?.inLibrary ?: false,
                    score = a.score,
                    reasons = a.reasons.map { reasonText(it) },
                    exploratory = a.exploratory
                )
            }
        }
    }

    fun shelfEntries(
        profile: TasteProfile,
        history: List<PlayEvent>,
        n: Int = SUGGESTION_BATCH,
        tuning: Tuning = Tuning(),
        dismissed: Set<Int> = emptySet(),
        skip: Set<Int> = emptySet(),
        excludeTracks: Set<Int> = emptySet(),
        excludeAlbums: Set<Int> = emptySet()
    ): List<ShelfEntry> {
        engine.setTuning(tuning.toFfi())
        engine.setNowHour(nowHour())
        val groups = albumsOf(cat).associateBy { it.key }
        val songs = cat.songs.associateBy { it.id }
        val dismissedIds = dismissed.mapNotNull { map.ffiAlbumOf[it] }
        val excludedAlbumIds = excludeAlbums.mapNotNull { map.ffiAlbumOf[it] }
        return engine.shelfEntriesExcluding(
            history.map { it.toFfi() },
            n,
            skip.toList(),
            dismissedIds,
            excludeTracks.toList(),
            excludedAlbumIds
        )
            .mapNotNull { entry ->
                when (entry) {
                    is FfiShelfEntry.Track -> {
                        val song = songs[entry.trackId] ?: return@mapNotNull null
                        ShelfEntry.Track(song, suggestions(listOf(entry.suggestion)).first())
                    }
                    is FfiShelfEntry.Release -> {
                        val key = map.albumKeyOf[entry.albumId] ?: return@mapNotNull null
                        val g = groups[key] ?: return@mapNotNull null
                        ShelfEntry.Release(
                            albumKey = g.key,
                            title = g.title,
                            artist = g.artist,
                            cover = g.cover,
                            trackCount = g.trackCount,
                            held = g.held,
                            songs = g.songs,
                            reason = reasonText(entry.reason),
                            exploratory = entry.exploratory,
                            firstQid = songs[entry.firstTrackId]?.qid.orEmpty()
                        )
                    }
                }
            }
    }
}

/** One row of the For-you track shelf: either a single track, or — for a
 *  new-discovery pick — the whole release it came from. */
sealed interface ShelfEntry {
    data class Track(val song: Song, val suggestion: Suggestion) : ShelfEntry
    data class Release(
        val albumKey: Int,
        val title: String,
        val artist: String,
        val cover: String?,
        val trackCount: Int,
        val held: Int,
        val songs: List<Song>,
        val reason: String,
        val exploratory: Boolean,
        val firstQid: String
    ) : ShelfEntry
}

/** `Lllc;->b`'s mix builder, run by the shared engine. */
fun mixFromHistory(
    cat: Catalog,
    history: List<PlayEvent>,
    excluded: Set<Int>,
    target: Int,
    seed: Long = 7L
): List<Int> {
    if (target <= 0) return emptyList()
    val (engine, _) = engineFor(cat)
    return engine.use { it.mix(history.map { e -> e.toFfi() }, excluded.toList(), target, seed) }
}

/** `Lw27;->a`'s ranked user items, ordered descending by rating. The track ids
 *  must name catalogue records (an out-of-range row is skipped). */
fun topRatedItems(cat: Catalog, history: List<PlayEvent>, n: Int): List<RatedItem> {
    val (engine, _) = engineFor(cat)
    return engine.use { e ->
        e.topRated(history.map { it.toFfi() }, n).map { RatedItem(it.trackId, it.rating, it.breakdown) }
    }
}
