package com.resonance.music.model

/** What a search or browse row is. Mirrors the four document kinds the
 *  desktop build indexes (track, album, artist, playlist). */
enum class Kind(val label: String) {
    TRACK("Track"),
    ALBUM("Album"),
    ARTIST("Artist"),
    PLAYLIST("Playlist")
}

/** One record, flattened to the fields the search index and the taste engine
 *  read. The columns keep the original app's `played_track` shape: title,
 *  artist, album, genre (plus parent genre), label, release year, duration. */
data class Song(
    val id: Int,
    val qid: String,
    val title: String,
    val artistKey: Int,
    val artist: String,
    /** the real Qobuz artist id — what `radio/artist` is seeded with */
    val artistQid: String,
    val albumKey: Int,
    val album: String,
    /** the real Qobuz album id — what `album/suggest` is seeded with */
    val albumQid: String,
    val label: String,
    val genre: String,
    val parent: String,
    val year: Int,
    val durationS: Int,
    val plays: Int,
    val hires: Boolean,
    val cover: String?,
    /** True when the record is in the account's own library, false when it was
     *  pulled in from an upstream Qobuz source as a discovery candidate. */
    val inLibrary: Boolean,
    /** The release's own `tracks_count` as Qobuz reports it — not how many of
     *  its tracks this app holds. 0 when the reply carried none. */
    val albumTracksCount: Int = 0,
    /** Qobuz's own `release_type` for the record's album: `album`, `single`, … */
    val albumReleaseType: String = "",
    /** Qobuz's own `product_type` for the record's album: `album` or `single`.
     *  This is the field the original app's own two buckets are built from
     *  (`release_type_albums` beside `release_type_ep_single`, read out of the
     *  APK's resources), so it is the one that decides which shelf a release
     *  belongs on. Empty when the reply did not say. */
    val albumProductType: String = "",
    /** Track ISRC (free in-payload Qobuz metadata, used by MetaBrainzProvider
     *  for exact MusicBrainz MBID resolution when external metadata is on). */
    val isrc: String = ""
)

/** One row of the listening history — the rebuild's `played_track` table. */
enum class PlaySource { LIBRARY, SUGGESTION, SEARCH, LIBRARY_SEED }

data class PlayEvent(
    val songId: Int,
    /** seconds before "now"; the original stores `played_at` as a timestamp */
    val ageS: Long,
    val completed: Boolean,
    val source: PlaySource,
    /** The person moved on early — the shared engine's `classifyListen` said
     *  `SKIPPED` for this play (`PlaybackService`, through
     *  `Repository.recordListen`). A skipped row is never also `completed`. It
     *  adds nothing to the taste and teaches the engine an aversion against the
     *  track, its artist and its genre. Added 2026-12-14 for the person's
     *  report ("as few skips as possible"); defaulted, so every row and test
     *  written before it means "not skipped". */
    val skipped: Boolean = false,
    /** The local hour of day (0..23) the play started at, from the row's
     *  wall-clock `at` and this phone's time zone (`Repository.loadHistory`);
     *  `null` when unknown (a library seed, whose `at` is made up). Plays made
     *  around the current hour weigh more (the engine's `TIME_OF_DAY_WEIGHT`). */
    val localHour: Int? = null
) {
    val isLibrarySeed: Boolean get() = source == PlaySource.LIBRARY_SEED
}

/** The catalogue the engines work on: the account's library plus any upstream
 *  candidates pulled in for this session. Ids are indices into [songs]. */
class Catalog {
    private val songList = ArrayList<Song>()
    private val artistList = ArrayList<String>()
    private val albumList = ArrayList<String>()
    private val byQid = HashMap<String, Int>()
    private val artistKeys = HashMap<String, Int>()
    private val albumKeys = HashMap<String, Int>()
    /** albumKey → the release's own `tracks_count` as Qobuz reports it */
    private val albumTracks = HashMap<Int, Int>()
    /** albumKey → Qobuz's own `release_type` (`album`, `single`, `ep`, …) */
    private val albumTypes = HashMap<Int, String>()
    /** albumKey → Qobuz's own `product_type` (`album` or `single`) */
    private val albumProducts = HashMap<Int, String>()
    /** albumKey → the release's own Qobuz album id. Kept beside the size and
     *  kinds so a release whose tracks this app does not hold can still be
     *  *opened*: without it the album page had no id to ask Qobuz for the whole
     *  release, and a suggestion the picker called "10 tracks" opened part-empty. */
    private val albumQobuzIds = HashMap<Int, String>()
    /** Full metadata for releases noted without expanded tracks (saved albums
     *  and unexpanded candidate albums), so `Taste.kt` sends real artist,
     *  genre, parent_genre, label, year, cover, and label catalog size into the
     *  taste engine. */
    data class NotedAlbumMeta(
        val artist: String = "",
        val artistQid: String = "",
        val genre: String = "",
        val parentGenre: String = "",
        val label: String = "",
        val year: Int = 0,
        val cover: String? = null,
        val hires: Boolean = false,
        val inLibrary: Boolean = false,
        val labelId: String = "",
        val labelAlbumsCount: Int = 0,
        val genrePath: List<Int> = emptyList()
    )
    private val albumDetails = HashMap<Int, NotedAlbumMeta>()

    /** Followed / known artists (including those with 0 loaded tracks). */
    data class NotedArtist(
        val name: String,
        val qid: String = "",
        val albumsCount: Int = 0,
        val cover: String? = null,
        val followed: Boolean = false
    )
    private val artistDetails = HashMap<Int, NotedArtist>()

    val songs: List<Song> get() = songList
    val artistNames: List<String> get() = artistList
    val albumTitles: List<String> get() = albumList
    val size: Int get() = songList.size
    val isEmpty: Boolean get() = songList.isEmpty()

    fun artistName(key: Int): String = artistList.getOrElse(key) { "" }
    fun albumTitle(key: Int): String = albumList.getOrElse(key) { "" }

    /** The release's real size: Qobuz's own count when it gave one, otherwise
     *  the tracks this app holds from it. Not simply how many were saved —
     *  an album of twelve whose one saved track is here is still twelve. */
    fun albumTracksCount(key: Int): Int {
        val known = albumTracks[key] ?: 0
        val held = songList.count { it.albumKey == key }
        return maxOf(known, held)
    }

    fun albumReleaseType(key: Int): String = albumTypes[key].orEmpty()

    fun albumProductType(key: Int): String = albumProducts[key].orEmpty()

    /** The release's own Qobuz album id, or blank when Qobuz never gave one to
     *  this app. This is what `album/get` is asked with when the release's page
     *  opens, so a suggestion the app holds no tracks of can still be read in
     *  full rather than opening part-empty. */
    fun albumQobuzId(key: Int): String = albumQobuzIds[key].orEmpty()

    /** Qobuz's own size for the release — the raw `tracks_count`, **not** the
     *  number of its tracks this app happens to hold. 0 when Qobuz never gave
     *  one. The handful of rules below that fall back to a size may only use
     *  this, never [albumTracksCount]. */
    fun albumReleaseTracks(key: Int): Int = albumTracks[key] ?: 0

    /** Full metadata noted for [key], if any. */
    fun albumMeta(key: Int): NotedAlbumMeta? = albumDetails[key]

    /** Metadata noted for artist [key], if any. */
    fun artistMeta(key: Int): NotedArtist? = artistDetails[key]

    /** Keys of albums explicitly saved (`noteAlbum(..., inLibrary = true)`,
     *  matching Desktop's `lib.albums` in `Catalog::library_signals`). */
    fun savedAlbumKeys(): List<Int> =
        albumDetails.entries.filter { it.value.inLibrary }.map { it.key }

    /** Keys of followed artists (including those with 0 loaded tracks). */
    fun followedArtistKeys(): List<Int> =
        artistDetails.entries.filter { it.value.followed }.map { it.key }

    /** Records an artist (including followed artists with 0 loaded tracks). */
    fun noteArtist(
        name: String,
        qid: String = "",
        albumsCount: Int = 0,
        cover: String? = null,
        followed: Boolean = false
    ): Int {
        val key = artistKey(name)
        val prev = artistDetails[key]
        artistDetails[key] = NotedArtist(
            name = artistList[key],
            qid = qid.ifBlank { prev?.qid.orEmpty() },
            albumsCount = maxOf(albumsCount, prev?.albumsCount ?: 0),
            cover = cover ?: prev?.cover,
            followed = followed || (prev?.followed == true)
        )
        return key
    }

    /** Records a release's own size, kinds, Qobuz id and full metadata without
     *  needing any of its tracks to be loaded — so saved albums and unexpanded
     *  candidate albums carry full artist, genre, parent genre, label, year and
     *  label-catalog-size signals into `Taste.kt`. */
    fun noteAlbum(
        title: String,
        tracksCount: Int,
        releaseType: String,
        productType: String = "",
        albumId: String = "",
        artist: String = "",
        artistQid: String = "",
        genre: String = "",
        parentGenre: String = "",
        label: String = "",
        year: Int = 0,
        cover: String? = null,
        hires: Boolean = false,
        inLibrary: Boolean = false,
        labelId: String = "",
        labelAlbumsCount: Int = 0,
        genrePath: List<Int> = emptyList()
    ) {
        if (title.isBlank()) return
        val key = albumKey(title)
        if (tracksCount > 0) albumTracks[key] = maxOf(albumTracks[key] ?: 0, tracksCount)
        if (releaseType.isNotBlank()) albumTypes[key] = releaseType.trim()
        if (productType.isNotBlank()) albumProducts[key] = productType.trim()
        if (albumId.isNotBlank() && albumQobuzIds[key].isNullOrBlank()) {
            albumQobuzIds[key] = albumId.trim()
        }
        if (artist.isNotBlank() || genre.isNotBlank() || label.isNotBlank() || year > 0 ||
            cover != null || hires || inLibrary || labelAlbumsCount > 0 || genrePath.isNotEmpty()
        ) {
            val prev = albumDetails[key]
            val mergedGenre = genre.ifBlank { prev?.genre.orEmpty() }
            val mergedParent = parentGenre.ifBlank {
                prev?.parentGenre.orEmpty().ifBlank {
                    if (mergedGenre.isNotBlank()) parentGenreOf(mergedGenre) else ""
                }
            }
            albumDetails[key] = NotedAlbumMeta(
                artist = artist.ifBlank { prev?.artist.orEmpty() },
                artistQid = artistQid.ifBlank { prev?.artistQid.orEmpty() },
                genre = mergedGenre,
                parentGenre = mergedParent,
                label = label.ifBlank { prev?.label.orEmpty() },
                year = if (year > 0) year else (prev?.year ?: 0),
                cover = cover ?: prev?.cover,
                hires = hires || (prev?.hires == true),
                inLibrary = inLibrary || (prev?.inLibrary == true),
                labelId = labelId.ifBlank { prev?.labelId.orEmpty() },
                labelAlbumsCount = maxOf(labelAlbumsCount, prev?.labelAlbumsCount ?: 0),
                genrePath = genrePath.ifEmpty { prev?.genrePath.orEmpty() }
            )
            if (artist.isNotBlank()) {
                noteArtist(artist, artistQid)
            }
        }
    }

    /**
     * True when Qobuz calls this release a **single or an EP** — the bucket the
     * original app keeps beside its albums (`release_type_ep_single` = "EPs &
     * Singles", out of the APK's own string resources). Decided from Qobuz's own
     * metadata first, because counting the tracks this app holds is exactly the
     * mistake that made whole albums read as one-track releases:
     *
     *  * `product_type = "single"` is a single — Qobuz's own product kind, and
     *    the field the original's two buckets are actually built from;
     *  * `release_type = "single" | "ep" | "epmini"` is one too, in Qobuz's finer
     *    vocabulary (a five-track `epmini` is an EP, and the original files EPs
     *    with singles);
     *  * with **no** kind at all, only Qobuz's own size of the *release* decides,
     *    and only an exact **1** makes a single. A size Qobuz never gave (0) is
     *    never treated as one. What this app happens to hold is never consulted.
     */
    fun albumIsSingleOrEp(key: Int): Boolean {
        if (albumProductType(key).trim().equals("single", ignoreCase = true)) return true
        return when (albumReleaseType(key).trim().lowercase()) {
            "single", "ep", "epmini" -> true
            "", "unknown" -> albumReleaseTracks(key) == 1
            else -> false
        }
    }

    /**
     * True when this release may be offered on the **album** shelf. Decided
     * entirely from Qobuz's own description of the release, never from how many
     * of its tracks this app happens to hold:
     *
     *  * a single or an EP is never offered ([albumIsSingleOrEp]);
     *  * a release Qobuz **names** a kind for, and that is not a single or an EP,
     *    is offered — including a genuine album carrying one track;
     *  * a release Qobuz has **not** described at all is offered only when its
     *    own size says more than a single. A size Qobuz never gave is held back
     *    rather than guessed at — that guess is what put cards reading "1 track"
     *    on the shelf, because the artist-radio half of the engine answers with
     *    tracks whose nested album carries no `release_type` and no
     *    `tracks_count` at all (measured live on the desktop build, 2026-11-10).
     */
    fun albumIsReleasedAlbum(key: Int): Boolean {
        if (albumIsSingleOrEp(key)) return false
        val rt = albumReleaseType(key).trim().lowercase()
        if ((rt.isNotEmpty() && rt != "unknown") || albumProductType(key).isNotBlank()) return true
        return albumReleaseTracks(key) > 1
    }

    /** True when Qobuz's own `release_type` calls this an **EP** (`ep` or
     *  `epmini`). Qobuz files EPs with singles in its own two buckets, so this
     *  is what keeps an EP apart from a single. Never decided from the number of
     *  tracks loaded here. */
    fun albumIsEp(key: Int): Boolean =
        albumReleaseType(key).trim().lowercase() in setOf("ep", "epmini")

    /** True when this release belongs on the album shelf, given whether EPs are
     *  wanted there: an album always, an EP only when asked for, a single never. */
    fun albumOffersOnAlbumShelf(key: Int, includeEps: Boolean): Boolean =
        albumIsReleasedAlbum(key) || (includeEps && albumIsEp(key))

    /** How many of the releases in this catalogue Qobuz has not described at all
     *  — no kind and no size. They are held back from the album shelf rather
     *  than guessed at, and this is the number a screen can report. */
    fun albumUndescribedReleases(): Int {
        val keys = songList.map { it.albumKey }.toHashSet()
        return keys.count {
            albumReleaseType(it).isBlank() && albumProductType(it).isBlank()
        }
    }

    /** `single`, `EP` or `album`, for the row that names the release. */
    fun albumKindLabel(key: Int): String {
        val t = albumReleaseType(key).trim().lowercase()
        return when (t) {
            "single" -> "single"
            "ep", "epmini" -> "EP"
            "compilation" -> "compilation"
            "live" -> "live"
            "soundtrack" -> "soundtrack"
            "", "unknown" -> if (albumIsSingleOrEp(key)) "single" else "album"
            else -> "album"
        }
    }

    fun artistKey(name: String): Int {
        val n = name.ifBlank { "Unknown artist" }
        return artistKeys.getOrPut(n) {
            artistList.add(n)
            artistList.size - 1
        }
    }

    fun albumKey(title: String): Int {
        val n = title.ifBlank { "Unknown album" }
        return albumKeys.getOrPut(n) {
            albumList.add(n)
            albumList.size - 1
        }
    }

    fun byQid(qid: String): Song? = byQid[qid]?.let { songList[it] }

    /** Adds or updates a record, keyed by its real Qobuz id, so a candidate that
     *  later turns up in the library is not duplicated. */
    fun put(
        qid: String,
        title: String,
        artist: String,
        album: String,
        label: String,
        genre: String,
        year: Int,
        durationS: Int,
        plays: Int,
        hires: Boolean,
        cover: String?,
        inLibrary: Boolean,
        artistQid: String = "",
        albumQid: String = "",
        albumTracksCount: Int = 0,
        albumReleaseType: String = "",
        albumProductType: String = "",
        parentGenre: String = "",
        isrc: String = ""
    ): Int {
        val g = genre.ifBlank { "Unknown genre" }
        val resolvedParent = parentGenre.ifBlank { parentGenreOf(g) }
        val aKey = artistKey(artist)
        val alKey = albumKey(album)
        if (artistQid.isNotBlank()) noteArtist(artist, artistQid)
        // The release's own size and kinds, recorded beside the album key. They
        // are kept even for a track already in the catalogue: a later reply may
        // be the one that carries them.
        if (albumTracksCount > 0) {
            albumTracks[alKey] = maxOf(albumTracks[alKey] ?: 0, albumTracksCount)
        }
        if (albumReleaseType.isNotBlank()) albumTypes[alKey] = albumReleaseType.trim()
        if (albumProductType.isNotBlank()) albumProducts[alKey] = albumProductType.trim()
        // The release's own Qobuz id, so its page can ask Qobuz for the whole
        // release even when this app holds none of its tracks. First non-blank
        // wins, so a stray later record cannot repoint a shared album title.
        if (albumQid.isNotBlank() && albumQobuzIds[alKey].isNullOrBlank()) {
            albumQobuzIds[alKey] = albumQid
        }
        val existing = byQid[qid]
        if (existing != null) {
            val old = songList[existing]
            var next = old
            if (inLibrary && !old.inLibrary) next = next.copy(inLibrary = true)
            if (next.albumTracksCount == 0 && albumTracksCount > 0) {
                next = next.copy(albumTracksCount = albumTracksCount)
            }
            if (next.albumReleaseType.isBlank() && albumReleaseType.isNotBlank()) {
                next = next.copy(albumReleaseType = albumReleaseType.trim())
            }
            if (next.albumProductType.isBlank() && albumProductType.isNotBlank()) {
                next = next.copy(albumProductType = albumProductType.trim())
            }
            if (next.isrc.isBlank() && isrc.isNotBlank()) {
                next = next.copy(isrc = isrc.trim())
            }
            if (next != old) songList[existing] = next
            return existing
        }
        val song = Song(
            id = songList.size,
            qid = qid,
            title = title.ifBlank { "Untitled" },
            artistKey = aKey,
            artist = artistList[aKey],
            artistQid = artistQid,
            albumKey = alKey,
            album = albumList[alKey],
            albumQid = albumQid,
            label = label.ifBlank { "Unknown label" },
            genre = g,
            parent = resolvedParent,
            year = year,
            durationS = durationS,
            plays = plays,
            hires = hires,
            cover = cover,
            inLibrary = inLibrary,
            albumTracksCount = albumTracksCount,
            albumReleaseType = albumReleaseType.trim(),
            albumProductType = albumProductType.trim(),
            isrc = isrc.trim()
        )
        songList.add(song)
        byQid[qid] = song.id
        return song.id
    }

    /** Return a fresh [Catalog] instance with identical song IDs, artist keys,
     *  album keys, and metadata maps — unlike `Catalog().apply { addAll(old) }`,
     *  which reorders album keys whenever unexpanded albums precede songs. */
    fun copy(): Catalog {
        val out = Catalog()
        out.songList.addAll(songList)
        out.artistList.addAll(artistList)
        out.albumList.addAll(albumList)
        out.byQid.putAll(byQid)
        out.artistKeys.putAll(artistKeys)
        out.albumKeys.putAll(albumKeys)
        out.albumTracks.putAll(albumTracks)
        out.albumTypes.putAll(albumTypes)
        out.albumProducts.putAll(albumProducts)
        out.albumQobuzIds.putAll(albumQobuzIds)
        out.albumDetails.putAll(albumDetails)
        out.artistDetails.putAll(artistDetails)
        return out
    }

    fun addAll(other: Catalog) {
        for (s in other.songList) {
            put(
                s.qid, s.title, s.artist, s.album, s.label, s.genre, s.year,
                s.durationS, s.plays, s.hires, s.cover, s.inLibrary,
                s.artistQid, s.albumQid, s.albumTracksCount, s.albumReleaseType,
                s.albumProductType, s.parent, s.isrc
            )
        }
        for ((key, title) in other.albumList.withIndex()) {
            val id = other.albumQobuzIds[key].orEmpty()
            val size = other.albumTracks[key] ?: 0
            val rt = other.albumTypes[key].orEmpty()
            val pt = other.albumProducts[key].orEmpty()
            val meta = other.albumDetails[key]
            if (id.isNotBlank() || size > 0 || rt.isNotBlank() || pt.isNotBlank() || meta != null) {
                noteAlbum(
                    title = title,
                    tracksCount = size,
                    releaseType = rt,
                    productType = pt,
                    albumId = id,
                    artist = meta?.artist.orEmpty(),
                    artistQid = meta?.artistQid.orEmpty(),
                    genre = meta?.genre.orEmpty(),
                    parentGenre = meta?.parentGenre.orEmpty(),
                    label = meta?.label.orEmpty(),
                    year = meta?.year ?: 0,
                    cover = meta?.cover,
                    hires = meta?.hires ?: false,
                    inLibrary = meta?.inLibrary ?: false,
                    labelId = meta?.labelId.orEmpty(),
                    labelAlbumsCount = meta?.labelAlbumsCount ?: 0,
                    genrePath = meta?.genrePath.orEmpty()
                )
            }
        }
        for ((_, ar) in other.artistDetails) {
            noteArtist(ar.name, ar.qid, ar.albumsCount, ar.cover, ar.followed)
        }
    }

    /** The catalogue as JSON — every song, every release Qobuz described (with
     *  full metadata), and every followed artist — so the library and discovery
     *  pool survive a restart. [fromJson] reads it back. */
    fun toJson(): org.json.JSONObject {
        val songs = org.json.JSONArray()
        for (s in songList) {
            songs.put(
                org.json.JSONObject()
                    .put("qid", s.qid).put("title", s.title).put("artist", s.artist)
                    .put("album", s.album).put("label", s.label).put("genre", s.genre)
                    .put("parent", s.parent)
                    .put("year", s.year).put("duration", s.durationS).put("plays", s.plays)
                    .put("hires", s.hires).put("cover", s.cover.orEmpty())
                    .put("inLibrary", s.inLibrary)
                    .put("artistQid", s.artistQid).put("albumQid", s.albumQid)
                    .put("albumTracksCount", s.albumTracksCount)
                    .put("albumReleaseType", s.albumReleaseType)
                    .put("albumProductType", s.albumProductType)
                    .put("isrc", s.isrc)
            )
        }
        val albums = org.json.JSONArray()
        for ((key, title) in albumList.withIndex()) {
            val meta = albumDetails[key]
            val o = org.json.JSONObject()
                .put("title", title)
                .put("tracks", albumTracks[key] ?: 0)
                .put("releaseType", albumTypes[key].orEmpty())
                .put("productType", albumProducts[key].orEmpty())
                .put("id", albumQobuzIds[key].orEmpty())
            if (meta != null) {
                o.put("artist", meta.artist)
                    .put("artistQid", meta.artistQid)
                    .put("genre", meta.genre)
                    .put("parentGenre", meta.parentGenre)
                    .put("label", meta.label)
                    .put("year", meta.year)
                    .put("cover", meta.cover.orEmpty())
                    .put("hires", meta.hires)
                    .put("inLibrary", meta.inLibrary)
                    .put("labelId", meta.labelId)
                    .put("labelAlbumsCount", meta.labelAlbumsCount)
                if (meta.genrePath.isNotEmpty()) {
                    val gp = org.json.JSONArray()
                    for (g in meta.genrePath) gp.put(g)
                    o.put("genrePath", gp)
                }
            }
            albums.put(o)
        }
        val artists = org.json.JSONArray()
        for ((_, ar) in artistDetails) {
            if (!ar.followed && ar.qid.isBlank()) continue
            artists.put(
                org.json.JSONObject()
                    .put("name", ar.name)
                    .put("qid", ar.qid)
                    .put("albumsCount", ar.albumsCount)
                    .put("cover", ar.cover.orEmpty())
                    .put("followed", ar.followed)
            )
        }
        return org.json.JSONObject()
            .put("songs", songs)
            .put("albums", albums)
            .put("artists", artists)
    }

    fun withUpstream(other: List<Song>): Catalog {
        val c = Catalog()
        c.addAll(this)
        for (s in other) {
            c.put(
                s.qid, s.title, s.artist, s.album, s.label, s.genre, s.year,
                s.durationS, s.plays, s.hires, s.cover, false,
                s.artistQid, s.albumQid, s.albumTracksCount, s.albumReleaseType,
                s.albumProductType, s.parent, s.isrc
            )
        }
        return c
    }

    companion object {
        /** Reads back what [toJson] wrote; anything unreadable is left out. */
        fun fromJson(o: org.json.JSONObject): Catalog {
            val c = Catalog()
            val artists = o.optJSONArray("artists")
            if (artists != null) for (i in 0 until artists.length()) {
                val ar = artists.optJSONObject(i) ?: continue
                val name = ar.optString("name")
                if (name.isBlank()) continue
                c.noteArtist(
                    name = name,
                    qid = ar.optString("qid"),
                    albumsCount = ar.optInt("albumsCount", 0),
                    cover = ar.optString("cover").ifBlank { null },
                    followed = ar.optBoolean("followed", false)
                )
            }
            val albums = o.optJSONArray("albums")
            // releases first, so album keys come back in the order they were kept
            if (albums != null) for (i in 0 until albums.length()) {
                val a = albums.optJSONObject(i) ?: continue
                val title = a.optString("title")
                if (title.isBlank()) continue
                c.albumKey(title)
                val gpArr = a.optJSONArray("genrePath")
                val gp = if (gpArr != null) {
                    (0 until gpArr.length()).mapNotNull { idx -> gpArr.optInt(idx, -1).takeIf { it >= 0 } }
                } else emptyList()
                c.noteAlbum(
                    title = title,
                    tracksCount = a.optInt("tracks"),
                    releaseType = a.optString("releaseType"),
                    productType = a.optString("productType"),
                    albumId = a.optString("id"),
                    artist = a.optString("artist"),
                    artistQid = a.optString("artistQid"),
                    genre = a.optString("genre"),
                    parentGenre = a.optString("parentGenre"),
                    label = a.optString("label"),
                    year = a.optInt("year", 0),
                    cover = a.optString("cover").ifBlank { null },
                    hires = a.optBoolean("hires", false),
                    inLibrary = a.optBoolean("inLibrary", false),
                    labelId = a.optString("labelId"),
                    labelAlbumsCount = a.optInt("labelAlbumsCount", 0),
                    genrePath = gp
                )
            }
            val songs = o.optJSONArray("songs")
            if (songs != null) for (i in 0 until songs.length()) {
                val s = songs.optJSONObject(i) ?: continue
                val qid = s.optString("qid")
                if (qid.isBlank()) continue
                c.put(
                    qid = qid, title = s.optString("title"), artist = s.optString("artist"),
                    album = s.optString("album"), label = s.optString("label"),
                    genre = s.optString("genre"), year = s.optInt("year"),
                    durationS = s.optInt("duration"), plays = s.optInt("plays"),
                    hires = s.optBoolean("hires"),
                    cover = s.optString("cover").ifBlank { null },
                    inLibrary = s.optBoolean("inLibrary"),
                    artistQid = s.optString("artistQid"), albumQid = s.optString("albumQid"),
                    albumTracksCount = s.optInt("albumTracksCount"),
                    albumReleaseType = s.optString("albumReleaseType"),
                    albumProductType = s.optString("albumProductType"),
                    parentGenre = s.optString("parent"),
                    isrc = s.optString("isrc")
                )
            }
            return c
        }

        /** Resolve a localized parent genre using Qobuz's `genre.path[0]` and
         *  the cached `genre/list` root map, falling back to [parentGenreOf]. */
        fun resolveParentGenre(
            genre: String,
            genrePath: List<Int>,
            genreParents: Map<Int, String>
        ): String {
            val rootId = genrePath.firstOrNull()
            if (rootId != null) {
                val mapped = genreParents[rootId]
                if (!mapped.isNullOrBlank()) return mapped
            }
            return parentGenreOf(genre)
        }

        /** Qobuz names a genre and, for the music the original's `played_track`
         *  keeps, a parent genre too. The public API only names the leaf, so the
         *  family is folded back here; a genre with no family stands for itself. */
        private val PARENTS: Map<String, String> = mapOf(
            "Trip-Hop" to "Electronic",
            "Ambient" to "Electronic",
            "Downtempo" to "Electronic",
            "House" to "Electronic",
            "Techno" to "Electronic",
            "Drum & Bass" to "Electronic",
            "Electro" to "Electronic",
            "IDM" to "Electronic",
            "Neo-Soul" to "Soul",
            "Soul" to "Soul",
            "Funk" to "Soul",
            "Afrobeat" to "World",
            "Latin" to "World",
            "Folk" to "Folk",
            "Jazz-Funk" to "Jazz",
            "Jazz" to "Jazz",
            "Modern Jazz" to "Jazz",
            "Classical" to "Classical",
            "Rock" to "Rock",
            "Indie Rock" to "Rock",
            "Pop" to "Pop",
            "Hip-Hop" to "Hip-Hop",
            "Rap" to "Hip-Hop",
            "Blues" to "Blues",
            "Reggae" to "World",
            "Soundtrack" to "Soundtrack",
            "Experimental" to "Experimental"
        )

        fun parentGenreOf(genre: String): String = PARENTS[genre] ?: genre
    }
}

/**
 * The tracks of one release, ready to show on the release's own page.
 *
 * The order Qobuz gave the release is used when it is known — an album that has
 * been *opened* (read in full from `album/get`) is listed top to bottom as the
 * record is, not in whatever order its tracks happened to be filed in. Anything
 * else sharing the release is appended after it, so a track that arrived with a
 * library sync and was not in Qobuz's own track list is never hidden. With no
 * known order the plain catalogue order is used.
 */
fun orderedAlbumSongs(
    order: List<String>?,
    songs: List<Song>,
    albumKey: Int
): List<Song> {
    if (order == null) return songs.filter { it.albumKey == albumKey }
    val byQid = HashMap<String, Song>(songs.size)
    for (s in songs) byQid[s.qid] = s
    val out = ArrayList<Song>(order.size)
    val seen = HashSet<Int>()
    for (qid in order) {
        val song = byQid[qid] ?: continue
        if (seen.add(song.id)) out.add(song)
    }
    for (song in songs) {
        if (song.albumKey == albumKey && song.id !in seen) out.add(song)
    }
    return out
}
