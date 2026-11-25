package com.resonance.music.taste

import com.resonance.music.model.Catalog
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.model.Song
import kotlin.math.exp
import kotlin.math.ln
import kotlin.math.roundToInt
import kotlin.math.sqrt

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
 *  forth" cannot pile up for ever (`src/app.rs` SUGGESTION_PAGES_KEPT). */
const val SUGGESTION_PAGES_KEPT = 8

/**
 * The ids of the tracks a suggestion request is seeded with: the
 * [TRACKS_TO_ANALYSE] youngest distinct tracks of the listening history — the
 * same five the original takes off the tail of the play queue
 * (`Lcx8;->f`, `Ljo2;->d1(5, list)` at code-unit `0069`). They are removed from
 * the reply by the second half of `Lfr4;->a`.
 */
fun seedTrackIds(history: List<PlayEvent>): Set<Int> {
    val rows = history.sortedBy { it.ageS } // youngest first: age counts seconds back
    val ids = LinkedHashSet<Int>()
    for (e in rows) {
        ids.add(e.songId)
        if (ids.size == TRACKS_TO_ANALYSE) break
    }
    return ids
}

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

/** `Lw27;->a`: round(100·exp(−age/decay))·e + round(100·min(1,launches/5))·f
 *  + round(100·min(1,plays/30))·g. */
fun itemRatingTerms(ageS: Long, launches: Int, plays: Int): IntArray {
    val decayMs = LAUNCH_DECAY_DAYS * 86_400_000.0
    val recency = 100.0 * exp(-((ageS * 1000.0) / decayMs))
    val recTerm = recency.roundToInt() * LAST_LAUNCH_WEIGHT
    val launchTerm = (100.0 * minOf(1.0, launches / MAX_LAUNCHES.toDouble())).roundToInt() * LAUNCH_COUNT_WEIGHT
    val playTerm = (100.0 * minOf(1.0, plays / MAX_PLAYS.toDouble())).roundToInt() * PLAY_COUNT_WEIGHT
    return intArrayOf(recTerm, launchTerm, playTerm)
}

fun itemRating(ageS: Long, launches: Int, plays: Int): Float =
    itemRatingTerms(ageS, launches, plays).sum().toFloat()

fun itemRatingBreakdown(ageS: Long, launches: Int, plays: Int): String =
    itemRatingTerms(ageS, launches, plays).joinToString(" + ")

/** A track's launch count, play count and newest stamp, as `Lw27;->a`'s **two
 *  differently paged flows** produce them: launches over the newest
 *  RATING_HISTORY_PAGE (250) rows, plays over the newest PLAY_HISTORY_PAGE (24)
 *  *finished* rows of the same window (`Lq9a;-><init>(0x18)` @ 006e), and the
 *  stamp is the most recent row of all (`Ljm7;->d:J`). A library-seed row is not
 *  a `played_track` row, so it counts as neither. */
fun ratingCounts(history: List<PlayEvent>): HashMap<Int, Triple<Long, Int, Int>> {
    val page = if (history.size > RATING_HISTORY_PAGE) history.takeLast(RATING_HISTORY_PAGE) else history
    val finished = ArrayList<Int>()
    for (e in page) {
        if (!e.isLibrarySeed && e.completed) finished.add(e.songId)
    }
    val out = HashMap<Int, Triple<Long, Int, Int>>()
    for (e in page) {
        if (e.isLibrarySeed) continue
        val (age, launches, plays) = out[e.songId] ?: Triple(e.ageS, 0, 0)
        out[e.songId] = Triple(minOf(age, e.ageS), launches + 1, plays)
    }
    val playPageStart = (finished.size - PLAY_HISTORY_PAGE).coerceAtLeast(0)
    for (i in playPageStart until finished.size) {
        val id = finished[i]
        val c = out[id] ?: continue
        out[id] = Triple(c.first, c.second, c.third + 1)
    }
    return out
}

/** One entry of the original's ranked list: an item beside the rating
 *  `Lw27;->a` gave it and that rating's own working. */
data class RatedItem(val songId: Int, val rating: Int, val breakdown: String)

/** `Lw27;->a`'s return — the original's own **ranked user items**, the list its
 *  Lab screen labels *"Top rated items"* — rebuilt here: every distinct track of
 *  the rated history beside its rating and the rating's working, ordered
 *  **descending by the rating**. The order is read off the comparator, not
 *  assumed: `Ljo2;->a1` @ classes3.dex code-unit 0170 with a `Lsc6;` built at
 *  016b/016d from selector id 2 (`const/4 v5, 2` @ 0021); `Lsc6;->compare`'s
 *  selector-2 arm (0218–0234) calls `ng5.v` (compareValues) as
 *  compareValues(rating(second), rating(first)) — the reversed arguments of a
 *  compareByDescending selector. A library-seed row is not a played_track row, so
 *  it is not rated. `n` is the caller's cap; the original returns the whole list. */
fun topRatedItems(history: List<PlayEvent>, n: Int): List<RatedItem> {
    val counts = ratingCounts(history)
    val page = if (history.size > RATING_HISTORY_PAGE) history.takeLast(RATING_HISTORY_PAGE) else history
    // first-seen order, so equal ratings keep a stable, reproducible order
    val order = LinkedHashSet<Int>()
    for (e in page) {
        if (!e.isLibrarySeed) order.add(e.songId)
    }
    val items = ArrayList<RatedItem>(order.size)
    for (id in order) {
        val c = counts[id] ?: continue
        items.add(RatedItem(id, itemRating(c.first, c.second, c.third).toInt(), itemRatingBreakdown(c.first, c.second, c.third)))
    }
    items.sortByDescending { it.rating }
    return if (items.size > n) items.take(n) else items
}

/** `Lcx8;->f`'s listened window over the play queue. */
fun suggestionWindow(queueLen: Int): IntRange {
    val end = (queueLen - TRACKS_TO_ANALYSE).coerceAtLeast(0)
    val start = (end - LISTENED_WINDOW).coerceAtLeast(0)
    return start until end
}

/** `Lthc;->k`'s seed list: at most 20 ids of each kind, empty and duplicate
 *  ids dropped, newest first. */
fun radioSeedPlan(albumIds: List<String>, artistIds: List<String>): Pair<List<String>, List<String>> {
    fun take(ids: List<String>): List<String> {
        val out = LinkedHashSet<String>()
        for (id in ids) {
            if (id.isBlank()) continue
            out.add(id)
            if (out.size >= RADIO_SEEDS_PER_KIND) break
        }
        return out.toList()
    }
    return take(albumIds) to take(artistIds)
}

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
        genre.entries.sortedByDescending { it.value }.take(n).map { it.key to it.value }

    fun topArtists(cat: Catalog, n: Int): List<Pair<String, Float>> =
        artist.entries.sortedByDescending { it.value }.take(n)
            .map { cat.artistName(it.key) to it.value }

    fun topLabels(n: Int): List<Pair<String, Float>> =
        label.entries.sortedByDescending { it.value }.take(n).map { it.key to it.value }

    fun topEra(): Pair<Int, Float>? =
        era.entries.maxByOrNull { it.value }?.let { it.key to it.value }

    companion object {
        private fun recency(ageS: Long): Float {
            val decay = (LAUNCH_DECAY_DAYS * 86_400).toFloat()
            return exp(-(ageS.toFloat()) / decay)
        }

        private fun l2(m: HashMap<String, Float>) {
            val norm = sqrt(m.values.sumOf { (it * it).toDouble() }).toFloat()
            if (norm > 0f) for (k in m.keys.toList()) m[k] = m[k]!! / norm
        }

        private fun l2ids(m: HashMap<Int, Float>) {
            val norm = sqrt(m.values.sumOf { (it * it).toDouble() }).toFloat()
            if (norm > 0f) for (k in m.keys.toList()) m[k] = m[k]!! / norm
        }

        /** Builds the profile from the play history. `LIBRARY_SEED` rows shape it
         *  but are never counted as plays (same rule as the desktop build). */
        fun build(cat: Catalog, history: List<PlayEvent>): TasteProfile {
            val genre = HashMap<String, Float>()
            val parent = HashMap<String, Float>()
            val artist = HashMap<Int, Float>()
            val label = HashMap<String, Float>()
            val era = HashMap<Int, Float>()
            var plays = 0
            var windowPlays = 0
            val window = ROLLING_WINDOW_DAYS * 86_400L

            val freq = HashMap<Int, Float>()
            for (e in history) {
                if (e.isLibrarySeed) continue
                freq[e.songId] = (freq[e.songId] ?: 0f) + 1f
            }

            for (e in history) {
                val t = cat.songs.getOrNull(e.songId) ?: continue
                val w: Float = if (e.isLibrarySeed) {
                    recency(e.ageS) * LIBRARY_SEED_WEIGHT
                } else {
                    val sourceWeight = when (e.source) {
                        PlaySource.LIBRARY -> 1.0f
                        PlaySource.SEARCH -> 0.85f
                        PlaySource.SUGGESTION -> 0.60f
                        PlaySource.LIBRARY_SEED -> LIBRARY_SEED_WEIGHT
                    }
                    val completed = if (e.completed) 1.0f else 0.55f
                    val f = 1.0f + ln(1.0 + (freq[e.songId] ?: 1f)).toFloat()
                    plays++
                    if (e.ageS <= window) windowPlays++
                    recency(e.ageS) * completed * sourceWeight * f
                }
                genre[t.genre] = (genre[t.genre] ?: 0f) + w
                parent[t.parent] = (parent[t.parent] ?: 0f) + w
                artist[t.artistKey] = (artist[t.artistKey] ?: 0f) + w
                label[t.label] = (label[t.label] ?: 0f) + w
                val decade = (t.year / 10) * 10
                era[decade] = (era[decade] ?: 0f) + w
            }

            l2(genre)
            l2(parent)
            l2(label)
            l2ids(artist)
            l2ids(era)
            return TasteProfile(genre, parent, artist, label, era, plays, windowPlays)
        }
    }
}

/** Inverse document frequency of each value in the catalogue, so a rare taste
 *  counts far more than a common one — where this differs from a
 *  `similar_album` hop and from a fixed top-50 of related artists. */
class Idf(private val cat: Catalog) {
    private val genre = HashMap<String, Float>()
    private val parent = HashMap<String, Float>()
    private val artist = HashMap<Int, Float>()
    private val label = HashMap<String, Float>()

    init {
        val n = cat.songs.size.toFloat().coerceAtLeast(1f)
        for (t in cat.songs) {
            genre[t.genre] = (genre[t.genre] ?: 0f) + 1f
            parent[t.parent] = (parent[t.parent] ?: 0f) + 1f
            artist[t.artistKey] = (artist[t.artistKey] ?: 0f) + 1f
            label[t.label] = (label[t.label] ?: 0f) + 1f
        }
        for ((k, v) in genre) genre[k] = ln(n / (1.0 + v)).toFloat().coerceAtLeast(0.05f)
        for ((k, v) in parent) parent[k] = ln(n / (1.0 + v)).toFloat().coerceAtLeast(0.05f)
        for ((k, v) in artist) artist[k] = ln(n / (1.0 + v)).toFloat().coerceAtLeast(0.05f)
        for ((k, v) in label) label[k] = ln(n / (1.0 + v)).toFloat().coerceAtLeast(0.05f)
    }

    fun genreOf(t: Song): Float = genre[t.genre] ?: 0.05f
    fun parentOf(t: Song): Float = parent[t.parent] ?: 0.05f
    fun artistOf(t: Song): Float = artist[t.artistKey] ?: 0.05f
    fun labelOf(t: Song): Float = label[t.label] ?: 0.05f

    // The same rarity weights, looked up by the value itself, so a whole release
    // can be scored from its own metadata — including a saved album whose tracks
    // the app has not expanded.
    fun genreValue(g: String): Float = genre[g] ?: 0.05f
    fun parentValue(g: String): Float = parent[g] ?: 0.05f
    fun artistValue(key: Int): Float = artist[key] ?: 0.05f
    fun labelValue(l: String): Float = label[l] ?: 0.05f
}

data class Vec5(
    val genre: Float = 0f,
    val artist: Float = 0f,
    val label: Float = 0f,
    val parent: Float = 0f,
    val era: Float = 0f
) {
    fun cosine(o: Vec5): Float {
        val dot = genre * o.genre + artist * o.artist + label * o.label + parent * o.parent + era * o.era
        val na = sqrt((genre * genre + artist * artist + label * label + parent * parent + era * era).toDouble())
        val nb = sqrt((o.genre * o.genre + o.artist * o.artist + o.label * o.label + o.parent * o.parent + o.era * o.era).toDouble())
        if (na == 0.0 || nb == 0.0) return 0f
        return (dot / (na * nb)).toFloat()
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
    /** The release's own `tracks_count` as Qobuz reports it — not how many of
     *  its tracks are loaded here. 0 when the API did not say. */
    val releaseTracks: Int = 0,
    /** Qobuz files a single in the same "release" lists as its albums */
    val single: Boolean = false,
    /** Qobuz's own `release_type` calls this an EP (`ep` / `epmini`) */
    val ep: Boolean = false,
    /** Qobuz describes this as a released album — what the album shelf wants.
     *  False for a single, an EP, and for a release Qobuz never described. */
    val releasedAlbum: Boolean = false,
    val kind: String = "album"
) {
    /** The tracks this app actually holds from the release. */
    val held: Int get() = songs.size
    /** What a card shows: the release's real size. */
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

/**
 * Groups the catalogue into releases the way every other screen groups it — by
 * `albumKey` — so a card opened from the dial lands on the same album screen a
 * search hit does. A release's cover is the first cover any of its tracks
 * carries, and it counts as held when any of its tracks came from the library.
 */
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

class Recommender(val cat: Catalog) {
    val idf = Idf(cat)

    private fun trackVec(profile: TasteProfile, t: Song): Vec5 {
        val g = (profile.genre[t.genre] ?: 0f) * idf.genreOf(t)
        val a = (profile.artist[t.artistKey] ?: 0f) * idf.artistOf(t)
        val l = (profile.label[t.label] ?: 0f) * idf.labelOf(t)
        val p = (profile.parent[t.parent] ?: 0f) * idf.parentOf(t)
        val e = profile.era[(t.year / 10) * 10] ?: 0f
        return Vec5(g, a, l, p, e)
    }

    /** No history yet: lead with what the catalogue itself carries most. The
     *  same exclusion rule applies — nothing queued or seeded is offered. */
    fun coldStart(n: Int, dismissed: Set<Int> = emptySet(), skip: Set<Int> = emptySet()): List<Suggestion> =
        cat.songs.filter { it.albumKey !in dismissed && !(EXCLUDE_QUEUED_TRACKS && it.id in skip) }
            .sortedByDescending { it.plays }.take(n).map {
            Suggestion(
                it.id, 0f,
                listOf("popular in the catalogue — play something and this list re-ranks"),
                false
            )
        }

    fun suggest(
        profile: TasteProfile,
        history: List<PlayEvent>,
        n: Int = SUGGESTION_BATCH,
        tuning: Tuning = Tuning(),
        // Release keys whose sleeve has been waved off the wheel. Their tracks
        // are not offered again — the gesture is the person saying no.
        dismissed: Set<Int> = emptySet(),
        // The tracks the caller must not offer back: what is already in the play
        // queue or playing, and the seeds the batch was read from. This is the
        // original's own filter, `Lfr4;->a` — see [EXCLUDE_QUEUED_TRACKS] and
        // [EXCLUDE_SEED_TRACKS]. They are dropped *before* anything is scored, so
        // the batch is filled with other records rather than left short.
        skip: Set<Int> = emptySet()
    ): List<Suggestion> {
        if (dismissed.isNotEmpty() && cat.songs.all { it.albumKey in dismissed }) return emptyList()
        if (profile.isEmpty) return coldStart(n, dismissed, skip)

        val playedRecent = HashMap<Int, Int>()
        val page = if (history.size > RATING_HISTORY_PAGE) history.takeLast(RATING_HISTORY_PAGE) else history
        for (e in page) {
            if (e.isLibrarySeed) continue
            if (e.ageS <= ROLLING_WINDOW_DAYS * 86_400L) {
                playedRecent[e.songId] = (playedRecent[e.songId] ?: 0) + 1
            }
        }
        // the original's two paged flows: launches over the 250-row page, plays
        // over its newest PLAY_HISTORY_PAGE (24) finished rows
        val seen = ratingCounts(history)

        val scored = ArrayList<Suggestion>(cat.songs.size)
        for (t in cat.songs) {
            if (t.albumKey in dismissed) continue
            // The original's own rule, before any scoring: a track it was told
            // the person has listened to never comes back (`Lfr4;->a`).
            if (EXCLUDE_QUEUED_TRACKS && t.id in skip) continue
            val v = trackVec(profile, t)
            var score = TASTE_WEIGHTS[0].second * v.genre +
                TASTE_WEIGHTS[1].second * v.artist +
                TASTE_WEIGHTS[2].second * v.label +
                TASTE_WEIGHTS[3].second * v.parent +
                TASTE_WEIGHTS[4].second * v.era

            val reasons = ArrayList<String>()
            if (v.genre > 0f) reasons.add("you listen to ${t.genre}")
            if ((profile.artist[t.artistKey] ?: 0f) > 0f) reasons.add("an artist you play")
            if ((profile.label[t.label] ?: 0f) > 0f) reasons.add("label ${t.label} you keep returning to")
            if ((profile.era[(t.year / 10) * 10] ?: 0f) > 0f && t.year > 0) {
                reasons.add("a ${(t.year / 10) * 10}s record")
            }

            val s = seen[t.id]
            val familiarity = if (s != null) {
                (itemRating(s.first, s.second, s.third) / RATING_CEILING).coerceIn(0f, 1f)
            } else 0f
            if (familiarity > 0f) score -= tuning.alreadyPlayedPenalty * familiarity

            val novelty = (1f - maxOf(v.artist, v.genre)).coerceIn(0f, 1f)
            score += tuning.noveltyWeight * novelty

            if (!t.inLibrary) {
                score += tuning.upstreamTrackBonus
                reasons.add("new to you — a Qobuz record like the ones you play")
            }
            scored.add(
                Suggestion(
                    t.id, score,
                    reasons.ifEmpty { listOf("outside your usual listening") },
                    // "A deliberate stretch" is a claim about the person's own
                    // listening, never about the score: it is made only for music
                    // their history has not touched at all.
                    exploratory = seen[t.id] == null && artistOutsideListening(profile, t.artistKey)
                )
            )
        }
        scored.sortByDescending { it.score }

        val exploreN = (n * tuning.share()).roundToInt()
        val keepN = n - exploreN

        val chosen = ArrayList<Suggestion>()
        val chosenVecs = ArrayList<Vec5>()
        val pool = ArrayList(scored.take(600))
        while (chosen.size < keepN && pool.isNotEmpty()) {
            var bestI = -1
            var best = Float.NEGATIVE_INFINITY
            for ((i, s) in pool.withIndex()) {
                val artist = cat.songs[s.songId].artistKey
                val same = chosen.count { cat.songs[it.songId].artistKey == artist }
                if (same >= tuning.maxPerArtist) continue
                val v = trackVec(profile, cat.songs[s.songId])
                val redundancy = chosenVecs.maxOfOrNull { it.cosine(v) } ?: 0f
                val mmr = s.score - tuning.diversityWeight * redundancy - ARTIST_REPEAT_PENALTY * minOf(same, 2)
                if (mmr > best) {
                    best = mmr
                    bestI = i
                }
            }
            if (bestI < 0) break
            val s = pool.removeAt(bestI)
            chosen.add(s.copy(score = best))
            chosenVecs.add(trackVec(profile, cat.songs[s.songId]))
        }

        // The stretch slice: drawn from *outside* the person's own listening —
        // a track they have never launched, by an artist their history has never
        // played (see artistOutsideListening). It used to be the far end of a
        // ranking by rarity-weighted distance, whose ties fell back to the score
        // order — the engine's own favourites — which is why the albums somebody
        // played most came back as "stretches" (the report of 2026-11-13).
        if (exploreN > 0) {
            val stretch = ArrayList<Pair<Float, Suggestion>>()
            for (s in scored) {
                if (chosen.any { it.songId == s.songId }) continue
                if (seen[s.songId] != null) continue
                val t = cat.songs[s.songId]
                if (!artistOutsideListening(profile, t.artistKey)) continue
                val v = trackVec(profile, t)
                val near = maxOf(v.artist, v.genre, v.label, v.parent)
                val outside = if (t.inLibrary) 0f else 1f
                stretch.add(((1f - near) + tuning.upstreamTrackBonus * outside) to s)
            }
            stretch.sortByDescending { it.first }
            val artists = HashSet<Int>()
            for ((_, s0) in stretch) {
                if (chosen.size >= n) break
                val t = cat.songs[s0.songId]
                if (!artists.add(t.artistKey)) continue
                val reason = if (t.inLibrary) {
                    "outside your usual listening — a deliberate stretch"
                } else {
                    "new to you — picked from a Qobuz record like the ones you play"
                }
                chosen.add(s0.copy(exploratory = true, reasons = listOf(reason)))
            }
        }

        // Whatever the stretch pool could not fill comes from the near list and
        // is left unmarked: the batch is never handed over short, and a record the
        // person plays is never dressed up with the word "stretch".
        if (chosen.size < n) {
            val perArtist = HashMap<Int, Int>()
            for (c in chosen) {
                val a = cat.songs[c.songId].artistKey
                perArtist[a] = (perArtist[a] ?: 0) + 1
            }
            for (s in scored) {
                if (chosen.size >= n) break
                if (chosen.any { it.songId == s.songId }) continue
                val a = cat.songs[s.songId].artistKey
                if ((perArtist[a] ?: 0) >= tuning.maxPerArtist) continue
                perArtist[a] = (perArtist[a] ?: 0) + 1
                chosen.add(s)
            }
        }
        return chosen.take(n)
    }

    // ── the whole-release shelf ──────────────────────────────────────────────

    /** The catalogue grouped into releases once per recommender, so scoring a
     *  shelf does not regroup every album for every card. */
    private val albums: List<AlbumGroup> = albumsOf(cat)

    /** Every release the catalogue holds, in catalogue order. */
    fun albumGroups(): List<AlbumGroup> = albums

    /** The original's own launch/play counts, the input of its item rating. */
    private fun seenCounts(history: List<PlayEvent>): HashMap<Int, Triple<Long, Int, Int>> =
        ratingCounts(history)

    /**
     * A release's five taste dimensions: the **strongest** of its tracks per
     * dimension (a record with one track that fits is offered even when its
     * filler does not), merged with the release's own metadata so a saved album
     * whose tracks were never expanded still scores.
     */
    private fun albumVec(profile: TasteProfile, a: AlbumGroup): Vec5 {
        val meta = Vec5(
            genre = (profile.genre[a.genre] ?: 0f) * idf.genreValue(a.genre),
            artist = (profile.artist[a.artistKey] ?: 0f) * idf.artistValue(a.artistKey),
            label = (profile.label[a.label] ?: 0f) * idf.labelValue(a.label),
            parent = (profile.parent[a.parent] ?: 0f) * idf.parentValue(a.parent),
            era = profile.era[(a.year / 10) * 10] ?: 0f
        )
        if (a.songs.isEmpty()) return meta
        var genre = meta.genre
        var artist = meta.artist
        var label = meta.label
        var parent = meta.parent
        var era = meta.era
        for (s in a.songs) {
            val v = trackVec(profile, s)
            genre = maxOf(genre, v.genre)
            artist = maxOf(artist, v.artist)
            label = maxOf(label, v.label)
            parent = maxOf(parent, v.parent)
            era = maxOf(era, v.era)
        }
        return Vec5(genre, artist, label, parent, era)
    }

    /**
     * Has the person's own listening ever touched this artist? The one rule the
     * word **stretch** rests on: neither shelf calls a record a stretch, and
     * neither stretch pass offers one, by an artist their history has already
     * played.
     *
     * This is the desktop copy's `taste::artist_outside_the_listening`, and it is
     * the fix for the person's own report of 2026-11-13 — *"I'm getting
     * suggestions as 'stretch' that are from albums that I played the most of
     * almost all so not sure what is happening there"*. The distance from the
     * profile used to be measured with the search index's **rarity** weight
     * (`Idf`'s `ln(n / (1 + df))`), and rarity is counted over the catalogue: an
     * artist whose records all sit in it has the biggest `df`, hence the smallest
     * possible weight, so the records of the artist somebody plays most scored as
     * the *most unusual* music in the catalogue. Familiarity is the person's own,
     * so it is asked of the person's own history and never of a rarity count.
     */
    fun artistOutsideListening(profile: TasteProfile, artistId: Int): Boolean =
        !profile.artist.containsKey(artistId)

    /** The original's item rating / 900, taken over the release's most
     *  played-through track. Zero for a release none of its tracks has been
     *  played. */
    private fun albumFamiliarity(
        a: AlbumGroup,
        seen: Map<Int, Triple<Long, Int, Int>>
    ): Float {
        var f = 0f
        for (s in a.songs) {
            val c = seen[s.id] ?: continue
            val r = (itemRating(c.first, c.second, c.third) / RATING_CEILING).coerceIn(0f, 1f)
            if (r > f) f = r
        }
        return f
    }

    /**
     * The album suggester: the same profile, the same rarity weighting and the
     * same exploration/diversity passes as [suggest], but scored over *whole
     * releases* instead of single tracks. Every release the catalogue holds is
     * scored — the account's own saved albums and the ones Qobuz's own
     * `album/suggest` pulled in — and the shelf is ordered so a release the
     * person does not hold can outrank one they do.
     */
    fun suggestAlbums(
        profile: TasteProfile,
        history: List<PlayEvent>,
        n: Int = ALBUM_SUGGESTION_LIMIT,
        tuning: Tuning = Tuning(),
        // Release keys whose sleeve has been waved off the wheel. The record
        // itself never comes back, and its artist and genre are nudged down —
        // the wheel learns from the gesture rather than only hiding the one
        // card.
        dismissed: Set<Int> = emptySet()
    ): List<AlbumSuggestion> {
        if (n <= 0 || albums.isEmpty()) return emptyList()
        val byKey = albums.associateBy { it.key }
        // What was waved away, counted by the artist and the genre the gesture
        // was aimed at, so the learning reaches releases the sleeve did not name.
        val wavedArtists = HashMap<Int, Int>()
        val wavedGenres = HashMap<String, Int>()
        if (dismissed.isNotEmpty()) {
            for (g in albums) {
                if (g.key !in dismissed) continue
                wavedArtists[g.artistKey] = (wavedArtists[g.artistKey] ?: 0) + 1
                if (g.genre.isNotBlank()) wavedGenres[g.genre] = (wavedGenres[g.genre] ?: 0) + 1
            }
        }
        // Qobuz calls a one-track release a "release" too, so a shelf built over
        // every release fills up with singles. This is the *album* shelf, and
        // the release's own kind decides: a released album always, an EP only
        // when it is asked for (`includeEpsInAlbums`), a single never. A release
        // Qobuz never described at all is held back rather than guessed at.
        val releases = albums.filter {
            it.key !in dismissed && (it.releasedAlbum || (tuning.includeEpsInAlbums && it.ep))
        }
        if (releases.isEmpty()) return emptyList()

        // Cold start: no taste yet, so lead with the releases the catalogue
        // carries — and put the ones the account does not hold first, because
        // that is what a discovery shelf is for.
        if (profile.isEmpty) {
            return releases
                .sortedWith(
                    compareByDescending<AlbumGroup> { if (it.inLibrary) 0 else 1 }
                        .thenByDescending { it.trackCount }
                )
                .take(n)
                .map {
                    AlbumSuggestion(
                        albumKey = it.key,
                        title = it.title,
                        artist = it.artist,
                        cover = it.cover,
                        genre = it.genre,
                        label = it.label,
                        year = it.year,
                        trackCount = it.trackCount,
                        inLibrary = it.inLibrary,
                        score = 0f,
                        reasons = listOf("a release in the catalogue — play something and this re-ranks"),
                        exploratory = false
                    )
                }
        }

        val playedRecent = HashMap<Int, Int>()
        val page = if (history.size > RATING_HISTORY_PAGE) history.takeLast(RATING_HISTORY_PAGE) else history
        for (e in page) {
            if (e.isLibrarySeed) continue
            if (e.ageS <= ROLLING_WINDOW_DAYS * 86_400L) {
                playedRecent[e.songId] = (playedRecent[e.songId] ?: 0) + 1
            }
        }
        val seen = seenCounts(history)
        val vecCache = HashMap<Int, Vec5>()

        fun vecOf(key: Int): Vec5 = vecCache.getOrPut(key) {
            byKey[key]?.let { albumVec(profile, it) } ?: Vec5()
        }

        val scored = ArrayList<AlbumSuggestion>(releases.size)
        for (a in releases) {
            val v = albumVec(profile, a)
            var score = TASTE_WEIGHTS[0].second * v.genre +
                TASTE_WEIGHTS[1].second * v.artist +
                TASTE_WEIGHTS[2].second * v.label +
                TASTE_WEIGHTS[3].second * v.parent +
                TASTE_WEIGHTS[4].second * v.era

            val upstream = !a.inLibrary
            val reasons = ArrayList<String>()
            if (upstream) reasons.add("new to you — a whole release from Qobuz, not in your library")
            if (profile.label.containsKey(a.label)) {
                reasons.add("label ${a.label} you keep returning to")
            }
            if (profile.artist.containsKey(a.artistKey)) {
                reasons.add("an artist you play (${a.artist})")
            }
            if (a.year > 0 && profile.era.containsKey((a.year / 10) * 10)) {
                reasons.add("a ${(a.year / 10) * 10}s release")
            }
            if (v.genre > 0f) {
                val w = profile.genre[a.genre]
                if (w != null) reasons.add("you listen to ${a.genre} (affinity %.2f)".format(w))
            }
            if (a.trackCount > 1) reasons.add("${a.trackCount} tracks to explore")

            val familiarity = albumFamiliarity(a, seen)
            if (familiarity > 0f) score -= tuning.albumAlreadyPlayedPenalty * familiarity
            val novelty = (1f - maxOf(v.artist, v.genre)).coerceIn(0f, 1f)
            score += tuning.noveltyWeight * novelty
            if (upstream) score += tuning.albumUpstreamBonus
            // What the person waved away: a sleeve pushed off the wheel is the
            // person saying no. The record itself is never offered again, and
            // its artist and genre drop with it — the gesture teaches the shelf.
            val wavedArtist = wavedArtists[a.artistKey] ?: 0
            val wavedGenre = wavedGenres[a.genre] ?: 0
            if (wavedArtist > 0) {
                score -= WAVED_AWAY_ARTIST_PENALTY * wavedArtist
                reasons.add("less like the release you waved away")
            }
            if (wavedGenre > 0) score -= WAVED_AWAY_GENRE_PENALTY * wavedGenre
            // a release whose tracks are not in the catalogue cannot be played
            // from here, so it is pushed down: the shelf is for listening to
            if (a.songs.isEmpty()) score -= ALBUM_UNPLAYABLE_PENALTY

            scored.add(
                AlbumSuggestion(
                    albumKey = a.key,
                    title = a.title,
                    artist = a.artist,
                    cover = a.cover,
                    genre = a.genre,
                    label = a.label,
                    year = a.year,
                    trackCount = a.trackCount,
                    inLibrary = a.inLibrary,
                    score = score,
                    reasons = reasons.ifEmpty { listOf("outside your usual listening") },
                    // The same rule as the track shelf: a release your history has
                    // not touched, by an artist it has never played.
                    exploratory = albumFamiliarity(a, seen) <= 0f &&
                        artistOutsideListening(profile, a.artistKey)
                )
            )
        }
        scored.sortByDescending { it.score }

        val exploreN = (n * tuning.share()).roundToInt()
        val keepN = n - exploreN

        val chosen = ArrayList<AlbumSuggestion>()
        val chosenVecs = ArrayList<Vec5>()
        val pool = scored.take(400).toMutableList()
        while (chosen.size < keepN && pool.isNotEmpty()) {
            var bestI = -1
            var best = Float.NEGATIVE_INFINITY
            for ((i, s) in pool.withIndex()) {
                val artist = byKey[s.albumKey]?.artistKey
                val same = chosen.count { byKey[it.albumKey]?.artistKey == artist }
                if (same >= tuning.maxAlbumsPerArtist) continue
                val v = vecOf(s.albumKey)
                val redundancy = chosenVecs.maxOfOrNull { it.cosine(v) } ?: 0f
                val mmr = s.score - tuning.diversityWeight * redundancy -
                    ARTIST_REPEAT_PENALTY * minOf(same, 2).toFloat()
                if (mmr > best) {
                    best = mmr
                    bestI = i
                }
            }
            if (bestI < 0) break
            val s = pool.removeAt(bestI)
            chosen.add(s.copy(score = best))
            chosenVecs.add(vecOf(s.albumKey))
        }

        // The stretch slice, as on the track side: a release the person has
        // never played a track of, by an artist their history has never played.
        if (exploreN > 0) {
            val stretch = ArrayList<Pair<Float, AlbumSuggestion>>()
            for (s in scored) {
                if (chosen.any { it.albumKey == s.albumKey }) continue
                val g = byKey[s.albumKey] ?: continue
                if (albumFamiliarity(g, seen) > 0f) continue
                if (!artistOutsideListening(profile, g.artistKey)) continue
                val v = vecOf(s.albumKey)
                val near = maxOf(v.artist, v.genre, v.label, v.parent)
                val outside = if (g.inLibrary) 0f else 1f
                stretch.add(((1f - near) + tuning.albumUpstreamBonus * outside) to s)
            }
            stretch.sortByDescending { it.first }
            val artists = HashSet<Int>()
            for ((_, s0) in stretch) {
                if (chosen.size >= n) break
                val g = byKey[s0.albumKey] ?: continue
                if (!artists.add(g.artistKey)) continue
                val reason = if (g.inLibrary) {
                    "outside your usual listening — a deliberate stretch"
                } else {
                    "new to you — a whole release picked from a Qobuz record like the ones you play"
                }
                chosen.add(s0.copy(exploratory = true, reasons = listOf(reason)))
            }
        }

        // The rest of the shelf comes from the near list and is left unmarked,
        // exactly as on the track side.
        if (chosen.size < n) {
            val perArtist = HashMap<Int, Int>()
            for (c in chosen) {
                val a = byKey[c.albumKey]?.artistKey ?: -1
                perArtist[a] = (perArtist[a] ?: 0) + 1
            }
            for (s in scored) {
                if (chosen.size >= n) break
                if (chosen.any { it.albumKey == s.albumKey }) continue
                val a = byKey[s.albumKey]?.artistKey ?: -1
                if ((perArtist[a] ?: 0) >= tuning.maxAlbumsPerArtist) continue
                perArtist[a] = (perArtist[a] ?: 0) + 1
                chosen.add(s)
            }
        }
        return chosen.take(n)
    }

    // ── the track shelf, with whole-release new discoveries ──────────────────

    /**
     * The *track* shelf as the screen shows it: each pick of a batch, with a
     * new-discovery pick (a record the account does not hold) offered as the
     * whole release it came from when `tuning.albumLevelNewDiscoveries` is on —
     * so one suggestion is something to listen to for an hour rather than one
     * song. A track the account **does** hold stays a track: the person already
     * has it, and the shelf is for finding things they do not.
     *
     * Two picks from the same release collapse into one entry, and the release
     * keeps the higher-ranked of the two, so the shelf never offers the same
     * record twice.
     */
    fun shelfEntries(
        profile: TasteProfile,
        history: List<PlayEvent>,
        n: Int = SUGGESTION_BATCH,
        tuning: Tuning = Tuning(),
        // Release keys waved off the wheel — their tracks are not offered here
        // either, so the gesture holds across the whole For-you screen.
        dismissed: Set<Int> = emptySet(),
        // The tracks the caller must not offer back (see [suggest]).
        skip: Set<Int> = emptySet()
    ): List<ShelfEntry> {
        val picks = suggest(profile, history, n, tuning, dismissed, skip)
        if (!tuning.albumLevelNewDiscoveries) {
            return picks.mapNotNull { s ->
                val song = cat.songs.getOrNull(s.songId) ?: return@mapNotNull null
                ShelfEntry.Track(song, s)
            }
        }
        val releases = albums.associateBy { it.key }
        val out = ArrayList<ShelfEntry>(picks.size)
        val seenReleases = HashSet<Int>()
        for (s in picks) {
            val song = cat.songs.getOrNull(s.songId) ?: continue
            if (song.inLibrary) {
                out.add(ShelfEntry.Track(song, s))
                continue
            }
            val group = releases[song.albumKey]
            if (group == null) {
                out.add(ShelfEntry.Track(song, s))
                continue
            }
            if (!seenReleases.add(group.key)) continue
            out.add(
                ShelfEntry.Release(
                    albumKey = group.key,
                    title = group.title,
                    artist = group.artist,
                    cover = group.cover,
                    trackCount = group.trackCount,
                    held = group.held,
                    songs = group.songs,
                    reason = "new to you — the whole release this track came from",
                    exploratory = true,
                    firstQid = song.qid
                )
            )
        }
        return out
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
        /** Qobuz's own size for the release, never the tracks held here. */
        val trackCount: Int,
        val held: Int,
        val songs: List<Song>,
        val reason: String,
        val exploratory: Boolean,
        /** The track the pick actually landed on, so playing the release can
         *  start there. */
        val firstQid: String
    ) : ShelfEntry
}

/** `Lllc;->b`'s mix builder: newest first, capped at 50 rows, grouped by artist,
 *  each artist contributing at most [MIX_TRACKS_PER_ARTIST] of its newest
 *  [MIX_ARTIST_POOL], shuffled by a fixed seed so a mix is reproducible. */
fun mixFromHistory(
    cat: Catalog,
    history: List<PlayEvent>,
    excluded: Set<Int>,
    target: Int,
    seed: Long = 7L
): List<Int> {
    if (target <= 0) return emptyList()
    val rows = history.filter { !it.isLibrarySeed }.map { it.songId }
        .filter { it in cat.songs.indices }
        .take(PLAYED_TRACK_QUERY_CAP)
        .filter { it !in excluded }

    val groups = LinkedHashMap<Int, MutableList<Int>>()
    for (t in rows) groups.getOrPut(cat.songs[t].artistKey) { ArrayList() }.add(t)

    val out = ArrayList<Int>()
    var state = seed or 1L
    fun next(): Long {
        state += -0x61c8864680b583ebL // 0x9E3779B97F4A7C15
        var z = state
        z = (z xor (z ushr 30)) * -0x40a7b892e31b1a47L
        z = (z xor (z ushr 27)) * -0x6b2fb644ecceee15L
        return z xor (z ushr 31)
    }
    for ((_, ids0) in groups) {
        val ids = ids0.take(MIX_ARTIST_POOL).toMutableList()
        for (i in ids.indices.reversed()) {
            if (i == 0) break
            val j = ((next() ushr 1) % (i + 1)).toInt()
            val tmp = ids[i]; ids[i] = ids[j]; ids[j] = tmp
        }
        out.addAll(ids.take(MIX_TRACKS_PER_ARTIST))
        if (out.size >= target) break
    }
    return out.take(target)
}
