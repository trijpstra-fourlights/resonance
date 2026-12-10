package com.resonance.music.search

import com.resonance.music.model.Catalog
import com.resonance.music.model.Kind
import com.resonance.music.net.RemoteAlbum
import com.resonance.music.net.SearchReply
import com.resonance.music.taste.ffi.SearchCandidate
import com.resonance.music.taste.ffi.SearchKind
import com.resonance.music.taste.ffi.SearchPage as FfiSearchPage
import com.resonance.music.taste.ffi.SearchRanked
import com.resonance.music.taste.ffi.SearchRemoteGroups
import com.resonance.music.taste.ffi.SearchStory as FfiSearchStory
import com.resonance.music.taste.ffi.rankSearch

/** One row of the one results page, whether it came from the library or Qobuz. */
data class PageRow(
    val kind: Kind,
    val id: String,
    val title: String,
    val artist: String,
    val album: String,
    val albumId: String,
    val artistId: String,
    val label: String,
    val genre: String,
    val year: Int,
    val durationS: Int,
    val hires: Boolean,
    val cover: String?,
    val inLibrary: Boolean,
    val libraryId: Int?,
    val plays: Int,
    val groupPos: Int?,
    val topPos: Int?
)

data class PageStory(
    val id: String,
    val title: String,
    val description: String,
    val authors: String,
    val rubrics: String,
    val image: String?,
    val displayDate: String
)

data class ResultsPage(
    val top: PageRow? = null,
    val tracks: List<PageRow> = emptyList(),
    val albums: List<PageRow> = emptyList(),
    val artists: List<PageRow> = emptyList(),
    val playlists: List<PageRow> = emptyList(),
    val stories: List<PageStory> = emptyList()
) {
    val isEmpty: Boolean
        get() = top == null && tracks.isEmpty() && albums.isEmpty() &&
            artists.isEmpty() && playlists.isEmpty() && stories.isEmpty()
}

private fun Kind.toFfi(): SearchKind = when (this) {
    Kind.TRACK -> SearchKind.TRACK
    Kind.ALBUM -> SearchKind.ALBUM
    Kind.ARTIST -> SearchKind.ARTIST
    Kind.PLAYLIST -> SearchKind.PLAYLIST
}

private fun SearchKind.toModel(): Kind = when (this) {
    SearchKind.TRACK -> Kind.TRACK
    SearchKind.ALBUM -> Kind.ALBUM
    SearchKind.ARTIST -> Kind.ARTIST
    SearchKind.PLAYLIST -> Kind.PLAYLIST
}

private fun PageRow.toFfi(): SearchCandidate = SearchCandidate(
    kind = kind.toFfi(),
    id = id,
    title = title,
    artist = artist,
    album = album,
    albumId = albumId,
    artistId = artistId,
    label = label,
    genre = genre,
    year = year,
    durationS = durationS,
    hires = hires,
    cover = cover,
    inLibrary = inLibrary,
    libraryId = libraryId,
    plays = plays,
    groupPos = groupPos,
    topPos = topPos
)

private fun SearchCandidate.toPage(): PageRow = PageRow(
    kind = kind.toModel(),
    id = id,
    title = title,
    artist = artist,
    album = album,
    albumId = albumId,
    artistId = artistId,
    label = label,
    genre = genre,
    year = year,
    durationS = durationS,
    hires = hires,
    cover = cover,
    inLibrary = inLibrary,
    libraryId = libraryId,
    plays = plays,
    groupPos = groupPos,
    topPos = topPos
)

private fun SearchRanked.toPage(): PageRow = candidate.toPage()

private fun FfiSearchPage.toPage(): ResultsPage = ResultsPage(
    top = top?.toPage(),
    tracks = tracks.map { it.toPage() },
    albums = albums.map { it.toPage() },
    artists = artists.map { it.toPage() },
    playlists = playlists.map { it.toPage() },
    stories = stories.map {
        PageStory(
            it.id, it.title, it.description, it.authors, it.rubrics, it.image, it.displayDate
        )
    }
)

/** The live reply converted into the shared candidate records, with the group
 *  order and the `most_popular` order attached. */
fun remoteGroups(reply: SearchReply): SearchRemoteGroups {
    val top = HashMap<String, Int>()
    // Qobuz writes "albums"/"tracks"/"artists" here; the singular is our key.
    reply.mostPopular.forEachIndexed { i, m ->
        top["${m.kind.lowercase().trimEnd('s')}:${m.id}"] = i
    }
    fun topOf(kind: String, id: String): Int? = top["$kind:$id"]

    val tracks = reply.tracks.mapIndexed { i, t ->
        PageRow(
            Kind.TRACK, t.id, t.title, t.artist, t.album, t.albumId, t.artistId,
            t.label, t.genre, t.year, t.durationS, t.hires, t.cover, false, null, 0,
            i, topOf("track", t.id)
        ).toFfi()
    }
    val albums = reply.albums.mapIndexed { i, a ->
        PageRow(
            Kind.ALBUM, a.id, a.title, a.artist, a.title, a.id, a.artistId,
            a.label, a.genre, a.year, 0, false, a.cover, false, null, 0,
            i, topOf("album", a.id)
        ).toFfi()
    }
    val artists = reply.artists.mapIndexed { i, a ->
        PageRow(
            Kind.ARTIST, a.id, a.name, a.name, "", "", a.id,
            "", "", 0, 0, false, a.cover, false, null, 0,
            i, topOf("artist", a.id)
        ).toFfi()
    }
    val playlists = reply.playlists.mapIndexed { i, p ->
        PageRow(
            Kind.PLAYLIST, p.id, p.title, p.owner, "", "", "",
            "", "", 0, 0, false, p.cover, false, null, 0,
            i, topOf("playlist", p.id)
        ).toFfi()
    }
    val mostPopular = reply.mostPopular.mapNotNull { m ->
        val kind = when (m.kind.lowercase().trimEnd('s')) {
            "track" -> Kind.TRACK
            "album" -> Kind.ALBUM
            "artist" -> Kind.ARTIST
            "playlist" -> Kind.PLAYLIST
            else -> return@mapNotNull null
        }
        PageRow(kind, m.id, m.title, m.subtitle, "", "", "", "", "", 0, 0, false, null, false, null, 0, null, null).toFfi()
    }
    return SearchRemoteGroups(
        tracks = tracks,
        albums = albums,
        artists = artists,
        playlists = playlists,
        stories = reply.stories.map {
            FfiSearchStory(
                it.id, it.title, it.description, it.authors, it.rubrics, it.image, it.displayDate
            )
        },
        top = mostPopular
    )
}

/** The library's matching rows, ready for the same ranker. */
fun libraryRows(results: SearchResults, cat: Catalog): List<PageRow> =
    results.hits.mapNotNull { h ->
        when (h.kind) {
            Kind.TRACK -> {
                val s = cat.songs.getOrNull(h.id) ?: return@mapNotNull null
                PageRow(
                    Kind.TRACK, s.qid, s.title, s.artist, s.album, s.albumQid, s.artistQid,
                    s.label, s.genre, s.year, s.durationS, s.hires, s.cover, s.inLibrary,
                    s.id, s.plays, null, null
                )
            }
            Kind.ALBUM -> {
                val first = cat.songs.firstOrNull { it.albumKey == h.id } ?: return@mapNotNull null
                PageRow(
                    Kind.ALBUM, cat.albumQobuzId(h.id), cat.albumTitle(h.id),
                    cat.artistName(first.artistKey), cat.albumTitle(h.id),
                    cat.albumQobuzId(h.id), first.artistQid, first.label, first.genre,
                    first.year, 0, first.hires, first.cover, true, h.id, 0, null, null
                )
            }
            Kind.ARTIST -> {
                val first = cat.songs.firstOrNull { it.artistKey == h.id } ?: return@mapNotNull null
                PageRow(
                    Kind.ARTIST, first.artistQid, cat.artistName(h.id), cat.artistName(h.id),
                    "", "", first.artistQid, "", first.genre, 0, 0, false,
                    first.cover, true, h.id, 0, null, null
                )
            }
            Kind.PLAYLIST -> null
        }
    }

/** The one page: library rows and the live reply through the shared ranker. */
fun rankQuery(query: String, library: List<PageRow>, reply: SearchReply?): ResultsPage {
    val remote = reply?.let(::remoteGroups)
        ?: SearchRemoteGroups(emptyList(), emptyList(), emptyList(), emptyList(), emptyList(), emptyList())
    return rankSearch(query, library.map { it.toFfi() }, remote).toPage()
}

/** A candidate the row can open directly (a remote album from an artist page). */
fun albumRow(a: RemoteAlbum, artistQid: String): PageRow = PageRow(
    Kind.ALBUM, a.id, a.title, a.artist, a.title, a.id, artistQid,
    a.label, a.genre, a.year, 0, false, a.cover, false, null, 0, null, null
)
