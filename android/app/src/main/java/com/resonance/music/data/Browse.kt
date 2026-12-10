package com.resonance.music.data

import com.resonance.music.model.Catalog
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.Song
import com.resonance.music.taste.MIX_ARTIST_POOL
import com.resonance.music.taste.MIX_TRACKS_PER_ARTIST
import com.resonance.music.taste.PLAYED_TRACK_QUERY_CAP
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.mixFromHistory

/** One artist station: a list of *tracks* gathered around one artist — the shape
 *  of the original's `radio/artist` reply, which is a station of tracks rather
 *  than a list of other similar artists (the mechanism the person objected to). */
data class Station(val artistKey: Int, val name: String, val songs: List<Song>)

/**
 * The browse shelves the car tree and the phone screens both read from, built
 * once here so the two surfaces cannot drift apart. Everything is pure: no
 * Android, no network, no player — which is what lets the JVM unit tests pin it.
 *
 * The shelves are the feature set the person asked for on Android Auto, which
 * the original's own media library service never offered a car:
 *
 *  * [mixes]         — "made for you", from your own plays (the original's own
 *                      `Lllc;->b` mix builder: newest first, at most
 *                      [MIX_TRACKS_PER_ARTIST] from each of [MIX_ARTIST_POOL]
 *                      artists, out of the newest [PLAYED_TRACK_QUERY_CAP] rows).
 *  * [radioStations] — an artist station per artist you play, the `radio/artist`
 *                      shape, filled out with the same genre family.
 *  * [recentlyPlayed]— your own history, newest first.
 *  * [genreBuckets]  — browse by genre.
 *  * [albumBuckets]  — browse by release.
 */
object Browse {

    /** How many "made for you" mixes the shelf offers. */
    const val MIX_COUNT = 4

    /** How many tracks one mix holds. 30 is the station size the original's own
     *  `radio/artist` reply carries ("artist radio station tracks" = 30). */
    const val MIX_TARGET_TRACKS = 30

    /** A "mix" of one track is not a mix; shelves shorter than this are dropped. */
    const val MIN_MIX_TRACKS = 2

    /** How many artist stations the Radio shelf offers. */
    const val RADIO_STATION_COUNT = 8

    /** One station's size. The original's reply reported `track_count` 30 and did
     *  not honour `limit` (measured live, §31.4), so a station is 30 tracks. */
    const val RADIO_STATION_TRACKS = 30

    /** The recent-plays shelf is capped at the original's own recent-search-style
     *  window of 50 rows. */
    const val RECENT_PLAYED_CAP = 50

    /** Genres offered as folders, most-populated first. */
    const val GENRE_BUCKET_CAP = 24

    /** Tracks served from one genre folder. */
    const val GENRE_BUCKET_TRACKS = 200

    /** Albums offered as folders. */
    const val ALBUM_BUCKET_CAP = 60

    /** "Made for you": up to [count] mixes built by the original's own mix builder.
     *  [fallback] (the taste engine's picks) fills the shelf on a fresh install
     *  whose history is still empty, so it is never blank. */
    fun mixes(
        cat: Catalog,
        history: List<PlayEvent>,
        fallback: List<Song> = emptyList(),
        count: Int = MIX_COUNT,
        target: Int = MIX_TARGET_TRACKS,
    ): List<Pair<String, List<Song>>> {
        if (count <= 0 || target <= 0) return emptyList()
        val excluded = HashSet<Int>()
        val candidates = ArrayList<Pair<String, List<Song>>>(count)
        for (i in 0 until count) {
            // a fixed seed per mix, so a mix is reproducible within a session
            val ids = mixFromHistory(cat, history, excluded, target, seed = 7L + i * 1_000L)
            if (ids.isEmpty()) break
            excluded.addAll(ids)
            val songs = ids.mapNotNull { cat.songs.getOrNull(it) }
            if (songs.isEmpty()) break
            candidates.add("Mix ${i + 1} · ${songs.first().artist}" to songs)
        }
        // a one-track shelf reads like a bug, so drop those; if nothing survives,
        // build the shelf from the taste picks instead of a stub of one
        val real = candidates.filter { it.second.size >= MIN_MIX_TRACKS }
        if (real.isNotEmpty()) return real
        val fromPicks = chunkInto(fallback, count, target)
        if (fromPicks.isNotEmpty()) return fromPicks
        return candidates
    }

    /** An artist station per artist you play (newest first), then by taste weight. */
    fun radioStations(
        cat: Catalog,
        profile: TasteProfile,
        played: List<Song> = emptyList(),
        count: Int = RADIO_STATION_COUNT,
        target: Int = RADIO_STATION_TRACKS,
    ): List<Station> {
        val seeds = LinkedHashSet<Int>()
        for (s in played) seeds.add(s.artistKey)
        for (e in profile.artist.entries.sortedByDescending { it.value }) seeds.add(e.key)
        val out = ArrayList<Station>(count)
        for (key in seeds) {
            if (out.size >= count) break
            val station = stationFor(cat, key, target)
            // a real station has something to say beyond the one record
            if (station.size >= 2) out.add(Station(key, cat.artistName(key), station))
        }
        return out
    }

    /** One artist station: the artist's own tracks first, then records from the
     *  same genre family, then the same leaf genre, capped at [target]. */
    fun stationFor(cat: Catalog, artistKey: Int, target: Int = RADIO_STATION_TRACKS): List<Song> {
        if (target <= 0) return emptyList()
        val own = cat.songs.filter { it.artistKey == artistKey }
        if (own.isEmpty()) return emptyList()
        val parent = own.first().parent
        val genre = own.first().genre
        val out = ArrayList<Song>(target)
        val seen = HashSet<String>()
        for (s in own) if (seen.add(s.qid)) out.add(s)
        for (s in cat.songs) {
            if (out.size >= target) break
            if (s.artistKey == artistKey || s.parent != parent) continue
            if (seen.add(s.qid)) out.add(s)
        }
        for (s in cat.songs) {
            if (out.size >= target) break
            if (s.artistKey == artistKey || s.genre != genre) continue
            if (seen.add(s.qid)) out.add(s)
        }
        return out
    }

    /** Your own history, newest first, one row per track. */
    fun recentlyPlayed(
        cat: Catalog,
        history: List<PlayEvent>,
        limit: Int = RECENT_PLAYED_CAP,
    ): List<Song> {
        val out = ArrayList<Song>()
        val seen = HashSet<Int>()
        for (e in history) {
            if (!seen.add(e.songId)) continue
            val song = cat.songs.getOrNull(e.songId) ?: continue
            out.add(song)
            if (out.size >= limit) break
        }
        return out
    }

    /** Folders by genre, the most-populated genre first. */
    fun genreBuckets(
        cat: Catalog,
        limit: Int = GENRE_BUCKET_CAP,
        perBucket: Int = GENRE_BUCKET_TRACKS,
    ): List<Pair<String, List<Song>>> {
        val byGenre = LinkedHashMap<String, MutableList<Song>>()
        for (s in cat.songs) byGenre.getOrPut(s.genre) { ArrayList() }.add(s)
        return byGenre.entries
            .sortedByDescending { it.value.size }
            .take(limit)
            .map { it.key to it.value.take(perBucket).toList() }
    }

    /** Folders by release, keeping the order the catalogue was built in. */
    fun albumBuckets(
        cat: Catalog,
        limit: Int = ALBUM_BUCKET_CAP,
    ): List<Pair<Int, List<Song>>> {
        val byAlbum = LinkedHashMap<Int, MutableList<Song>>()
        for (s in cat.songs) byAlbum.getOrPut(s.albumKey) { ArrayList() }.add(s)
        return byAlbum.entries.take(limit).map { it.key to it.value.toList() }
    }

    private fun chunkInto(
        songs: List<Song>,
        count: Int,
        target: Int,
    ): List<Pair<String, List<Song>>> {
        if (songs.isEmpty()) return emptyList()
        val out = ArrayList<Pair<String, List<Song>>>(count)
        val per = maxOf(1, minOf(target, (songs.size + count - 1) / count))
        for (i in 0 until count) {
            val slice = songs.drop(i * per).take(per)
            if (slice.isEmpty()) break
            out.add("Mix ${i + 1} · ${slice.first().artist}" to slice)
        }
        return out
    }
}
