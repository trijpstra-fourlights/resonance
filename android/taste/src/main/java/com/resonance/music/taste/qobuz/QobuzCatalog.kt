package com.resonance.music.taste.qobuz

// The Qobuz-keyed face of the shared engine, for apps that take it as an AAR.
//
// The engine (`com.resonance.music.taste.ffi`) speaks in *positions*: a track's
// `albumId`/`artistId`, an album's `trackIds`, a `PlayEvent`'s `trackId`, the
// `skip` and `dismissed` lists and every answer are indexes into the three lists
// of one `CatalogData`. That is fast and exactly what the phone's own mapper
// (`app/.../taste/Taste.kt`, `buildEngineCatalog`) builds, but a host app keeps
// Qobuz ids, and a position is only valid for the catalogue it came from.
//
// This file is the mapping, written once:
//   * `QobuzCatalogBuilder` takes plain values (the host maps its own Qobuz
//     models onto them; nothing here parses JSON), de-duplicates by Qobuz id,
//     makes the album and artist rows a track names but nobody added, and
//     assigns dense positions;
//   * `QobuzCatalog` holds the engine's `CatalogData` and the maps both ways;
//   * `history` turns Qobuz-keyed play records into `PlayEvent`s *for this
//     catalogue*, dropping rows whose track it does not hold — the engine clamps
//     a negative id to 0, so a stale row would otherwise be credited to whatever
//     track sits at position 0 — and computing `ageS` at call time;
//   * `skip` / `dismissed` drop ids the catalogue does not hold, for the same
//     reason;
//   * the `toQobuz` extensions turn every answer back into Qobuz ids.
//
// No IO, no clock: the caller passes `nowEpochMs` (and, for the local hour of
// each play, the time zone — the phone's own by default).

import com.resonance.music.taste.ffi.Album
import com.resonance.music.taste.ffi.Artist
import com.resonance.music.taste.ffi.CatalogData
import com.resonance.music.taste.ffi.PlayEvent
import com.resonance.music.taste.ffi.PlaySource
import com.resonance.music.taste.ffi.Track
import java.util.Calendar
import java.util.TimeZone

/** One track as the host app knows it, e.g. from `favorite/getUserFavorites`,
 *  `album/get` or `radio/artist`. `inLibrary` is true for the account's own
 *  tracks (favourites, purchases) and false for an upstream candidate. */
data class QobuzTrackInput(
    val qobuzId: String,
    val title: String,
    val artistQobuzId: String,
    val artistName: String,
    val albumQobuzId: String,
    val albumTitle: String,
    val genre: String,
    val parentGenre: String = genre,
    val label: String,
    val year: Int,
    val durationS: Int,
    val hires: Boolean,
    val plays: Int = 0,
    val cover: String? = null,
    val inLibrary: Boolean
)

/** One release, with the fields of Qobuz's own album object the engine reads:
 *  `tracks_count`, `release_type` and `product_type` decide what is an album,
 *  an EP or a single; `popularity` breaks cold-start ties. */
data class QobuzAlbumInput(
    val qobuzId: String,
    val title: String,
    val artistQobuzId: String,
    val artistName: String,
    val genre: String,
    val parentGenre: String = genre,
    val label: String,
    val year: Int,
    val hires: Boolean,
    val tracksCount: Int,
    val releaseType: String,
    val productType: String,
    val plays: Int = 0,
    val popularity: Double = 0.0,
    val cover: String? = null
)

data class QobuzArtistInput(
    val qobuzId: String,
    val name: String,
    val mainGenre: String = ""
)

/** One play, stored by the host by Qobuz id and wall-clock time — never by an
 *  engine position, which changes whenever the catalogue is rebuilt.
 *
 *  [skipped] (added 2026-12-14) marks a play the listener moved on from early —
 *  decide it with the engine's own `classifyListen(listenedS, durationS)`, so
 *  every app that takes the engine calls a skip the same thing. A skip adds
 *  nothing to the taste and pushes the track, its artist and its genre down;
 *  a play with `completed = false` and `skipped = false` is a partial play.
 *  Defaulted, so a host written before it keeps compiling. */
data class PlayRecord(
    val trackQobuzId: String,
    val playedAtEpochMs: Long,
    val completed: Boolean,
    val source: PlaySource,
    val skipped: Boolean = false
)

/** Collects tracks, albums and artists by Qobuz id and builds one
 *  [QobuzCatalog]. Not thread-safe; build one per catalogue. */
class QobuzCatalogBuilder {
    private val tracks = LinkedHashMap<String, QobuzTrackInput>()
    private val albums = LinkedHashMap<String, QobuzAlbumInput>()
    private val artists = LinkedHashMap<String, QobuzArtistInput>()

    /** The first artist with a given id wins. */
    fun addArtist(artist: QobuzArtistInput): QobuzCatalogBuilder = apply {
        artists.putIfAbsent(artistKey(artist.qobuzId, artist.name), artist)
    }

    /** The first album with a given id wins. Its artist row is made from it
     *  when no artist with that id is added. */
    fun addAlbum(album: QobuzAlbumInput): QobuzCatalogBuilder = apply {
        albums.putIfAbsent(albumKey(album.qobuzId, album.artistQobuzId, album.title), album)
    }

    /** The first track with a given id wins, except that a library copy
     *  (`inLibrary = true`) upgrades an upstream one: a track the account holds
     *  is never treated as a stranger because a candidate list named it first. */
    fun addTrack(track: QobuzTrackInput): QobuzCatalogBuilder = apply {
        val existing = tracks[track.qobuzId]
        if (existing == null) {
            tracks[track.qobuzId] = track
        } else if (track.inLibrary && !existing.inLibrary) {
            tracks[track.qobuzId] = existing.copy(inLibrary = true)
        }
    }

    fun addTracks(all: Iterable<QobuzTrackInput>): QobuzCatalogBuilder = apply { all.forEach { addTrack(it) } }
    fun addAlbums(all: Iterable<QobuzAlbumInput>): QobuzCatalogBuilder = apply { all.forEach { addAlbum(it) } }
    fun addArtists(all: Iterable<QobuzArtistInput>): QobuzCatalogBuilder = apply { all.forEach { addArtist(it) } }

    fun build(): QobuzCatalog {
        // Stub rows: an album a track names but nobody added is made from that
        // track's fields, and so is a missing artist (from an album or track).
        val albumRows = LinkedHashMap(albums)
        for (t in tracks.values) {
            albumRows.putIfAbsent(
                albumKey(t.albumQobuzId, t.artistQobuzId, t.albumTitle),
                QobuzAlbumInput(
                    qobuzId = t.albumQobuzId,
                    title = t.albumTitle,
                    artistQobuzId = t.artistQobuzId,
                    artistName = t.artistName,
                    genre = t.genre,
                    parentGenre = t.parentGenre,
                    label = t.label,
                    year = t.year,
                    hires = t.hires,
                    // unknown: the engine then reads the release from what it holds
                    tracksCount = 0,
                    releaseType = "",
                    productType = "",
                    cover = t.cover
                )
            )
        }
        val artistRows = LinkedHashMap(artists)
        for (t in tracks.values) {
            artistRows.putIfAbsent(
                artistKey(t.artistQobuzId, t.artistName),
                QobuzArtistInput(t.artistQobuzId, t.artistName, t.genre)
            )
        }
        for (a in albumRows.values) {
            artistRows.putIfAbsent(
                artistKey(a.artistQobuzId, a.artistName),
                QobuzArtistInput(a.artistQobuzId, a.artistName, a.genre)
            )
        }

        val artistPos = HashMap<String, Int>()
        val ffiArtists = ArrayList<Artist>(artistRows.size)
        for ((key, a) in artistRows) {
            val id = ffiArtists.size
            artistPos[key] = id
            ffiArtists.add(Artist(id, a.qobuzId, a.name, a.mainGenre, 0, null))
        }

        val albumPos = HashMap<String, Int>()
        val albumKeys = ArrayList<String>(albumRows.size)
        for (key in albumRows.keys) {
            albumPos[key] = albumKeys.size
            albumKeys.add(key)
        }

        val albumTracks = Array(albumKeys.size) { ArrayList<Int>() }
        val ffiTracks = ArrayList<Track>(tracks.size)
        for (t in tracks.values) {
            val id = ffiTracks.size
            val albumId = albumPos.getValue(albumKey(t.albumQobuzId, t.artistQobuzId, t.albumTitle))
            albumTracks[albumId].add(id)
            ffiTracks.add(
                Track(
                    id = id,
                    qobuzId = t.qobuzId,
                    title = t.title,
                    artistId = artistPos.getValue(artistKey(t.artistQobuzId, t.artistName)),
                    albumId = albumId,
                    genre = t.genre,
                    parentGenre = t.parentGenre,
                    label = t.label,
                    year = t.year,
                    durationS = t.durationS,
                    hires = t.hires,
                    plays = t.plays,
                    cover = t.cover,
                    inLibrary = t.inLibrary
                )
            )
        }

        val ffiAlbums = albumKeys.mapIndexed { id, key ->
            val a = albumRows.getValue(key)
            Album(
                id = id,
                qobuzId = a.qobuzId,
                title = a.title,
                artistId = artistPos.getValue(artistKey(a.artistQobuzId, a.artistName)),
                genre = a.genre,
                parentGenre = a.parentGenre,
                label = a.label,
                year = a.year,
                hires = a.hires,
                trackIds = albumTracks[id].toList(),
                plays = a.plays,
                popularity = a.popularity,
                cover = a.cover,
                tracksCount = a.tracksCount,
                releaseType = a.releaseType,
                productType = a.productType
            )
        }

        return QobuzCatalog(CatalogData(ffiTracks, ffiAlbums, ffiArtists))
    }

    private companion object {
        // A blank Qobuz id (rare: a hand-made row) falls back to a name/title
        // key, the same fallback the phone's own mapper uses.
        fun artistKey(qobuzId: String, name: String): String =
            if (qobuzId.isNotBlank()) "q:$qobuzId" else "n:${name.lowercase()}"

        fun albumKey(qobuzId: String, artistQobuzId: String, title: String): String =
            if (qobuzId.isNotBlank()) "q:$qobuzId" else "t:$artistQobuzId:${title.lowercase()}"
    }
}

/** One catalogue in the engine's terms ([data]) and the maps between its
 *  positions and Qobuz ids. Immutable; build a new one (and pass its `data` to
 *  `Engine.updateCatalog`) whenever the library or the candidates change, and
 *  recompute history, skips and dismissals against the new one. */
class QobuzCatalog internal constructor(val data: CatalogData) {
    private val trackPos: Map<String, Int> = indexOf(data.tracks.map { it.qobuzId })
    private val albumPos: Map<String, Int> = indexOf(data.albums.map { it.qobuzId })
    private val artistPos: Map<String, Int> = indexOf(data.artists.map { it.qobuzId })

    fun trackIndex(qobuzId: String): Int? = trackPos[qobuzId]
    fun albumIndex(qobuzId: String): Int? = albumPos[qobuzId]
    fun artistIndex(qobuzId: String): Int? = artistPos[qobuzId]

    fun trackQobuzId(index: Int): String = data.tracks[checkIndex(index, data.tracks.size, "track")].qobuzId
    fun albumQobuzId(index: Int): String = data.albums[checkIndex(index, data.albums.size, "album")].qobuzId
    fun artistQobuzId(index: Int): String = data.artists[checkIndex(index, data.artists.size, "artist")].qobuzId

    /** Track positions to leave out of a batch (`skip`, a mix's `excluded`).
     *  Ids this catalogue does not hold are dropped. */
    fun skip(trackQobuzIds: Iterable<String>): List<Int> = trackQobuzIds.mapNotNull { trackPos[it] }.distinct()

    /** Album positions of the releases the listener waved away. Ids this
     *  catalogue does not hold are dropped. */
    fun dismissed(albumQobuzIds: Iterable<String>): List<Int> = albumQobuzIds.mapNotNull { albumPos[it] }.distinct()

    /** Engine positions back to Qobuz track ids (a mix, a seed list). */
    fun trackQobuzIds(indexes: List<Int>): List<String> = indexes.map { trackQobuzId(it) }

    /** The play history in the engine's terms for *this* catalogue, newest
     *  first. Rows whose track the catalogue does not hold are dropped, and
     *  `ageS` is `max(0, (now − playedAt) / 1000)`, so a clock that moved
     *  backwards never yields a negative age.
     *
     *  Each event also carries the record's `skipped`, and the local hour of
     *  day (0..23) it was played at in [timeZone] — the listener's own by
     *  default; `null` leaves the hour out. Tell the engine the hour it is now
     *  with `Engine.setNowHour` and plays made around it weigh more. A
     *  `LIBRARY_SEED` row gets no hour (its time is made up). */
    fun history(
        records: Iterable<PlayRecord>,
        nowEpochMs: Long,
        timeZone: TimeZone? = TimeZone.getDefault()
    ): List<PlayEvent> =
        records.mapNotNull { r ->
            val id = trackPos[r.trackQobuzId] ?: return@mapNotNull null
            PlayEvent(
                trackId = id,
                ageS = ((nowEpochMs - r.playedAtEpochMs) / 1000L).coerceAtLeast(0L),
                completed = r.completed && !r.skipped,
                source = r.source,
                skipped = r.skipped,
                localHour = if (timeZone == null || r.source == PlaySource.LIBRARY_SEED) null
                else localHour(r.playedAtEpochMs, timeZone)
            )
        }.sortedBy { it.ageS }

    private companion object {
        /** `java.util.Calendar`, not `java.time`: the module's `minSdk` is 23. */
        fun localHour(epochMs: Long, zone: TimeZone): Int =
            Calendar.getInstance(zone).apply { timeInMillis = epochMs }.get(Calendar.HOUR_OF_DAY)

        fun indexOf(ids: List<String>): Map<String, Int> {
            val m = HashMap<String, Int>(ids.size * 2)
            ids.forEachIndexed { i, id -> if (id.isNotBlank()) m.putIfAbsent(id, i) }
            return m
        }

        fun checkIndex(index: Int, size: Int, what: String): Int {
            require(index in 0 until size) {
                "$what position $index is not in this catalogue (size $size); " +
                    "answers are only valid for the catalogue the engine was given"
            }
            return index
        }
    }
}
