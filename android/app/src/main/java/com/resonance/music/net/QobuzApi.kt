package com.resonance.music.net

import com.resonance.music.BUILD_VERSION

import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.net.URLEncoder
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

const val API_BASE = "https://www.qobuz.com/api.json/0.2"
const val WEB_PLAYER = "https://play.qobuz.com"
const val SIGNIN_OAUTH = "https://www.qobuz.com/signin/oauth"
const val OAUTH_CALLBACK = "$API_BASE/oauth/callback"

/** The web player's production `app_id` — the one a token is normally minted under. */
const val WEB_APP_ID = "798273057"

/** The original Android app's own credentials (see MECHANICS.md §27), used as
 *  the fallback when the web player's bundle cannot be read. */
const val NATIVE_APP_ID = "312369995"
const val NATIVE_APP_SECRET = "e79f8b9be485692b0e5f9dd895826368"
const val NATIVE_OAUTH_SECRET = "828193befd12dc579e9cc1d402d3be1e"

/** `favorite/getUserFavorites` page size, as the desktop build uses it. */
const val FAVORITE_PAGE = 150

data class RemoteTrack(
    val id: String,
    val title: String,
    val artist: String,
    val artistId: String,
    val album: String,
    val albumId: String,
    val genre: String,
    val label: String,
    val year: Int,
    val durationS: Int,
    val hires: Boolean,
    val streamable: Boolean,
    val cover: String?,
    /** `tracks_count` from this track's nested `album` object: the release's own
     *  size, which is not how many of its tracks this app happens to hold. */
    val albumTracksCount: Int = 0,
    /** `release_type` from the same album object: `album`, `single`, `ep`, … */
    val albumReleaseType: String = "",
    /** `product_type` from the same album object: `album` or `single`. Qobuz's
     *  own product kind, and the field the original app's two buckets are built
     *  from — so it, not the number of tracks held here, is what says whether a
     *  release may be offered as an album. */
    val albumProductType: String = "",
    // Free in-payload Qobuz metadata (0 extra API calls)
    val isrc: String = "",
    val performers: String = "",
    val composer: String = "",
    val genreId: Int = 0,
    val genrePath: List<Int> = emptyList(),
    val labelId: String = "",
    val labelAlbumsCount: Int = 0,
    val artistAlbumsCount: Int = 0
)

data class RemoteAlbum(
    val id: String,
    val title: String,
    val artist: String,
    val artistId: String,
    val genre: String,
    val label: String,
    val year: Int,
    val cover: String?,
    /** the release's own `tracks_count` */
    val tracksCount: Int = 0,
    /** Qobuz's own `release_type`: `album`, `single`, `ep`, … */
    val releaseType: String = "",
    /** Qobuz's own `product_type`: `album` or `single`. Empty when the reply
     *  did not carry it — the account's saved albums are the usual case, since
     *  `favorite/getUserFavorites` sends albums without either kind. */
    val productType: String = "",
    // Free in-payload Qobuz metadata (0 extra API calls)
    val upc: String = "",
    val genreId: Int = 0,
    val genrePath: List<Int> = emptyList(),
    val labelId: String = "",
    val labelAlbumsCount: Int = 0,
    val artistAlbumsCount: Int = 0
) {
    /** True when Qobuz itself calls this a single: `product_type = "single"` is
     *  its own product kind, `release_type = "single"` its finer word for it.
     *  Never decided from the track count. */
    val isSingle: Boolean
        get() = productType.trim().equals("single", ignoreCase = true) ||
            releaseType.trim().equals("single", ignoreCase = true)

    /** True when Qobuz's own `release_type` calls this an EP (`ep`/`epmini`). */
    val isEp: Boolean
        get() = releaseType.trim().lowercase() in setOf("ep", "epmini")

    /** True when Qobuz files this release with singles rather than albums — the
     *  same rule the model's `albumIsSingleOrEp` applies to a whole catalogue. */
    val isSingleOrEp: Boolean
        get() {
            if (productType.trim().equals("single", ignoreCase = true)) return true
            return when (releaseType.trim().lowercase()) {
                "single", "ep", "epmini" -> true
                "", "unknown" -> tracksCount == 1
                else -> false
            }
        }

    /** The word to show for this release. Qobuz calls a single a "release" too,
     *  so its own kinds decide first and the size only when it said nothing. */
    val kindLabel: String
        get() = when (releaseType.trim().lowercase()) {
            "single" -> "single"
            "ep", "epmini" -> "EP"
            "compilation" -> "compilation"
            "live" -> "live"
            "soundtrack" -> "soundtrack"
            else -> if (isSingleOrEp) "single" else "album"
        }
}

data class RemotePlaylist(
    val id: String,
    val title: String,
    val tracksCount: Int,
    val owner: String,
    val cover: String?
)

/** One artist result: `artist`/`artists` group of `catalog/search`. */
data class RemoteArtist(
    val id: String,
    val name: String,
    val albumsCount: Int,
    val cover: String?
)

/** Label summary returned by `label/get`. */
data class RemoteLabel(
    val id: String,
    val name: String,
    val albumsCount: Int
)

/** One Magazine article: the reply's `stories` group (`SearchStoryDto`). */
data class RemoteStory(
    val id: String,
    val title: String,
    val description: String,
    val authors: String,
    val rubrics: String,
    val image: String?,
    val displayDate: String
)

/** One "Top Results" entry: the reply's `most_popular` group (`type`,`content`). */
data class RemotePopular(
    val kind: String,
    val id: String,
    val title: String,
    val subtitle: String
)

/** An artist's own page: one `artist/get?extra=albums` reply. */
data class RemoteArtistPage(
    val id: String,
    val name: String,
    val genre: String,
    val cover: String?,
    val albums: List<RemoteAlbum>
)

/** Every group a `catalog/search` reply carries. The rebuilt parser reads all
 *  six the original's `SearchCatalogDtoJsonAdapter` names, not tracks alone. */
data class SearchReply(
    val tracks: List<RemoteTrack> = emptyList(),
    val albums: List<RemoteAlbum> = emptyList(),
    val artists: List<RemoteArtist> = emptyList(),
    val playlists: List<RemotePlaylist> = emptyList(),
    val stories: List<RemoteStory> = emptyList(),
    val mostPopular: List<RemotePopular> = emptyList()
)

/**
 * One signed piece of audio, as `track/getFileUrl` answers it — the address plus
 * what Qobuz says it really served.
 *
 * The reply does not always carry the quality that was asked for: `format_id=7`
 * on a `streaming-studio` plan is answered with format **6** and
 * `restrictions: [{"code": "FormatRestrictedByFormatAvailability"}]` (measured
 * live against this account on 2026-11-13). The original app names the same
 * thing in its own DTO (`MediaFileRestrictionDto(code=…)`, classes3.dex), so the
 * phone keeps it too and the player bar can say which quality was really played.
 */
data class MediaFile(
    val url: String,
    val askedFormat: Int,
    val servedFormat: Int,
    val mimeType: String?,
    val bitDepth: String?,
    val samplingRate: String?,
    /** The reply's own restriction codes, joined — null when there were none. */
    val restriction: String?
) {
    /** True when Qobuz served a lower quality than the one that was asked for. */
    val downgraded: Boolean get() = servedFormat < askedFormat

    /** What to show for this track: the quality actually served, and — when the
     *  plan would not serve the one that was asked for — the reason Qobuz gave,
     *  in its own words. The same sentence the desktop copy's status line uses. */
    fun qualityLabel(): String {
        val q = when (servedFormat) {
            5 -> "MP3 320"
            6 -> "CD quality (16-bit/44.1 kHz)"
            7 -> "hi-res (24-bit/96 kHz)"
            27 -> "hi-res (24-bit/192 kHz)"
            else -> "format $servedFormat"
        }
        if (!downgraded) return q
        val code = restriction ?: "no code given"
        return "$q · Qobuz served format $servedFormat instead of $askedFormat ($code)"
    }
}

/**
 * The qualities this app asks Qobuz for, in order: the one that was asked for
 * first, then CD-quality FLAC (`format_id` 6 — the original's own streaming
 * default), then MP3 320 (`format_id` 5) last.
 *
 * The same walk as the desktop copy's `qobuz::stream_format_ladder` (pinned by a
 * test on both sides), and for the same measured reason: Qobuz will not always
 * serve what it is asked for, and a track that cannot be streamed at the chosen
 * quality should still play at the next one down rather than not at all.
 */
object StreamLadder {
    val DEFAULT: List<Int> = listOf(6, 5)

    /** The qualities to try for [wanted], only ever stepping *down*: a fallback
     *  above the quality that was asked for would turn "MP3 320" into "CD
     *  quality" behind the person's back. */
    fun of(wanted: Int): List<Int> {
        if (wanted <= 0) return DEFAULT
        val out = LinkedHashSet<Int>()
        out.add(wanted)
        for (f in DEFAULT) if (f < wanted) out.add(f)
        return out.toList()
    }
}

/**
 * Every `code` in a reply's `restrictions` array, in the reply's own order. An
 * entry without a code is still counted (as an empty string), so the count the
 * screen shows cannot quietly disagree with the reply.
 */
fun restrictionCodes(v: JSONObject): List<String> {
    val arr = v.optJSONArray("restrictions") ?: return emptyList()
    val out = ArrayList<String>(arr.length())
    for (i in 0 until arr.length()) {
        out.add(arr.optJSONObject(i)?.optString("code").orEmpty())
    }
    return out
}

/** Qobuz's own `message` out of an error body, or the body itself when it is not
 *  JSON — the sentence worth showing a person. */
fun apiMessage(body: String): String {
    val trimmed = body.trim()
    if (!trimmed.startsWith("{")) return trimmed
    return try {
        JSONObject(trimmed).optString("message").ifBlank { trimmed }
    } catch (e: Exception) {
        trimmed
    }
}

class QobuzException(
    message: String,
    val statusCode: Int = 0
) : Exception(message)

/** A client for the same `api.json/0.2` surface the original app calls, with
 *  the same two headers every authenticated call carries. */
class QobuzApi(
    val appId: String,
    private val token: String?,
    private val signingSecrets: List<String>,
    private val baseUrl: String = API_BASE
) {
    private val client = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .build()

    val isAuthenticated: Boolean get() = !token.isNullOrBlank()

    fun getRaw(path: String, params: List<Pair<String, String>> = emptyList()): String {
        val sb = StringBuilder("$baseUrl/$path?app_id=").append(enc(appId))
        for ((k, v) in params) sb.append('&').append(enc(k)).append('=').append(enc(v))
        val req = Request.Builder()
            .url(sb.toString())
            .header("X-App-Id", appId)
            .apply { if (!token.isNullOrBlank()) header("X-User-Auth-Token", token) }
            .header("User-Agent", "Resonance/$BUILD_VERSION (Android)")
            .get()
            .build()
        client.newCall(req).execute().use { resp ->
            val body = resp.body?.string().orEmpty()
            if (!resp.isSuccessful) {
                throw QobuzException(
                    brief("$path: HTTP ${resp.code} ${apiMessage(body)}"),
                    statusCode = resp.code
                )
            }
            return body
        }
    }

    fun get(path: String, params: List<Pair<String, String>> = emptyList()): JSONObject {
        val body = getRaw(path, params)
        return try {
            JSONObject(body)
        } catch (e: Exception) {
            throw QobuzException(brief("$path: not JSON: $body"))
        }
    }

    // ── catalogue ────────────────────────────────────────────────────────────

    fun searchTracks(query: String, limit: Int = 30, offset: Int = 0): List<RemoteTrack> =
        searchCatalog(query, limit, offset).tracks

    /** The whole reply, every group the original's `SearchCatalogDto` carries. */
    fun searchCatalog(query: String, limit: Int = 30, offset: Int = 0): SearchReply =
        parseSearch(
            get(
                "catalog/search",
                listOf("query" to query, "limit" to "$limit", "offset" to "$offset")
            )
        )

    /** Parse one `catalog/search` body. Public so a cached reply is read by the
     *  same code a live one is. */
    fun parseSearch(v: JSONObject): SearchReply {
        return SearchReply(
            tracks = tracksIn(v.optJSONObject("tracks")),
            albums = items(v.optJSONObject("albums")).mapNotNull { it?.let(::remoteAlbum) },
            artists = items(v.optJSONObject("artists")).mapNotNull { a ->
                a?.let {
                    RemoteArtist(
                        id = it.optString("id"),
                        name = it.optString("name"),
                        albumsCount = it.optInt("albums_count", 0),
                        cover = coverUrl(it)
                    )
                }
            },
            playlists = items(v.optJSONObject("playlists")).mapNotNull { p ->
                p?.let {
                    RemotePlaylist(
                        id = it.optString("id"),
                        title = it.optString("name").ifBlank { it.optString("title") },
                        tracksCount = it.optInt("tracks_count", 0),
                        owner = it.optJSONObject("owner")?.optString("name").orEmpty(),
                        cover = coverUrl(it)
                    )
                }
            },
            stories = items(v.optJSONObject("stories")).mapNotNull { st ->
                st?.let {
                    RemoteStory(
                        id = it.optString("id"),
                        title = it.optString("title"),
                        description = it.optString("description_short"),
                        authors = names(it.optJSONArray("authors")),
                        rubrics = names(it.optJSONArray("section_slugs")),
                        image = it.optString("image").takeIf { i -> i.startsWith("http") },
                        displayDate = it.optString("display_date")
                    )
                }
            },
            mostPopular = items(v.optJSONObject("most_popular")).mapNotNull { m ->
                m?.let {
                    val c = it.optJSONObject("content")
                    val performer = c?.optJSONObject("performer") ?: c?.optJSONObject("artist")
                    RemotePopular(
                        kind = it.optString("type"),
                        id = c?.optString("id").orEmpty(),
                        title = c?.optString("title").orEmpty()
                            .ifBlank { c?.optString("name").orEmpty() },
                        subtitle = performer?.optString("name").orEmpty()
                            .ifBlank {
                                c?.optInt("albums_count", 0)?.takeIf { n -> n > 0 }
                                    ?.let { n -> "$n albums" }.orEmpty()
                            }
                    )
                }
            }
        )
    }

    /** `artist/get` with the release list — the one call a remote artist page
     *  makes. The original's own DTO reads `extra=albums`. */
    fun artistGet(artistId: String): JSONObject =
        get("artist/get", listOf("artist_id" to artistId, "extra" to "albums"))

    fun albumGet(albumId: String): JSONObject = get("album/get", listOf("album_id" to albumId))

    /** The album object alone: its own `tracks_count`, `release_type` and
     *  `product_type`, without fetching the tracks with it. This is what settles
     *  what an artist-radio release actually is, when its nested album carried
     *  none of them. */
    fun albumInfo(albumId: String): RemoteAlbum = remoteAlbum(albumGet(albumId))

    fun albumTracks(albumId: String): List<RemoteTrack> = parseAlbumTracks(albumGet(albumId))

    /** Parse one `album/get` body, with the album's own genre/label/year filled
     *  into each track. Public so a cached release is read by the same code. */
    fun parseAlbumTracks(v: JSONObject): List<RemoteTrack> {
        val album = remoteAlbum(v)
        return tracksIn(v.optJSONObject("tracks")).map { t ->
            t.copy(
                album = t.album.ifBlank { album.title },
                albumId = t.albumId.ifBlank { album.id },
                genre = t.genre.ifBlank { album.genre },
                label = t.label.ifBlank { album.label },
                year = if (t.year > 0) t.year else album.year,
                cover = t.cover ?: album.cover,
                artist = t.artist.ifBlank { album.artist },
                artistId = t.artistId.ifBlank { album.artistId },
                // the release's own size and kinds sit on the album object, and
                // an `album/get` track carries no album to read them from
                albumTracksCount = if (t.albumTracksCount > 0) t.albumTracksCount else album.tracksCount,
                albumReleaseType = t.albumReleaseType.ifBlank { album.releaseType },
                albumProductType = t.albumProductType.ifBlank { album.productType },
                genreId = if (t.genreId > 0) t.genreId else album.genreId,
                genrePath = t.genrePath.ifEmpty { album.genrePath },
                labelId = t.labelId.ifBlank { album.labelId },
                labelAlbumsCount = if (t.labelAlbumsCount > 0) t.labelAlbumsCount else album.labelAlbumsCount,
                artistAlbumsCount = if (t.artistAlbumsCount > 0) t.artistAlbumsCount else album.artistAlbumsCount
            )
        }
    }

    /** `album/suggest` — Qobuz's "more like this" for one album. */
    fun albumSuggest(albumId: String, limit: Int): List<RemoteAlbum> =
        parseAlbumsList(get("album/suggest", listOf("album_id" to albumId, "limit" to "$limit")))

    /** `radio/artist` — Qobuz's artist station: tracks built around one artist. */
    fun radioArtist(artistId: String, limit: Int): List<RemoteTrack> =
        parseRadioTracks(get("radio/artist", listOf("artist_id" to artistId, "limit" to "$limit")))

    /** `radio/album` — Qobuz's album radio station. */
    fun radioAlbum(albumId: String): List<RemoteTrack> =
        parseRadioTracks(get("radio/album", listOf("album_id" to albumId)))

    /** `radio/track` — Qobuz's track radio station. */
    fun radioTrack(trackId: String): List<RemoteTrack> =
        parseRadioTracks(get("radio/track", listOf("track_id" to trackId)))

    /** `genre/list` — root genres (`id -> localized name`). */
    fun genreList(): Map<Int, String> = parseGenreList(get("genre/list"))

    /** `label/get?label_id=...&extra=albums&limit=...` */
    fun labelAlbums(labelId: String, limit: Int = 30): Pair<RemoteLabel, List<RemoteAlbum>> =
        parseLabelGet(
            get("label/get", listOf("label_id" to labelId, "extra" to "albums", "limit" to "$limit"))
        )

    /** `artist/getSimilarArtists?artist_id=...&limit=...` */
    fun artistSimilar(artistId: String, limit: Int = 20): List<RemoteArtist> =
        parseArtistSimilar(
            get("artist/getSimilarArtists", listOf("artist_id" to artistId, "limit" to "$limit"))
        )

    /** `album/getFeatured?type=...&genre_id=...&limit=...` */
    fun albumFeatured(featuredType: String, genreId: Int?, limit: Int = 15): List<RemoteAlbum> {
        val params = ArrayList<Pair<String, String>>(3)
        params.add("type" to featuredType)
        if (genreId != null && genreId > 0) params.add("genre_id" to "$genreId")
        params.add("limit" to "$limit")
        return parseAlbumsList(get("album/getFeatured", params))
    }

    fun trackGet(trackId: String): JSONObject = get("track/get", listOf("track_id" to trackId))

    // ── account ──────────────────────────────────────────────────────────────

    fun favorites(type: String, limit: Int = FAVORITE_PAGE, offset: Int = 0): JSONObject {
        if (!isAuthenticated) throw QobuzException("the library needs a signed-in account")
        return get(
            "favorite/getUserFavorites",
            listOf("type" to type, "limit" to "$limit", "offset" to "$offset")
        )
    }

    fun favoriteTracks(limit: Int = FAVORITE_PAGE, offset: Int = 0): List<RemoteTrack> =
        tracksIn(favorites("tracks", limit, offset).optJSONObject("tracks"))

    fun favoriteTracksPage(limit: Int = FAVORITE_PAGE, offset: Int = 0): Pair<List<RemoteTrack>, Int?> {
        val sec = favorites("tracks", limit, offset).optJSONObject("tracks") ?: return emptyList<RemoteTrack>() to 0
        val total = if (sec.has("total")) sec.optInt("total", -1).takeIf { it >= 0 } else null
        return tracksIn(sec) to total
    }

    fun favoriteAlbums(limit: Int = FAVORITE_PAGE, offset: Int = 0): List<RemoteAlbum> =
        favoriteAlbumsPage(limit, offset).first

    fun favoriteAlbumsPage(limit: Int = FAVORITE_PAGE, offset: Int = 0): Pair<List<RemoteAlbum>, Int?> {
        val obj = favorites("albums", limit, offset).optJSONObject("albums")
            ?: return emptyList<RemoteAlbum>() to 0
        val total = if (obj.has("total")) obj.optInt("total", -1).takeIf { it >= 0 } else null
        val items = obj.optJSONArray("items") ?: return emptyList<RemoteAlbum>() to total
        val list = (0 until items.length()).mapNotNull { i -> items.optJSONObject(i)?.let { remoteAlbum(it) } }
        return list to total
    }

    fun favoriteArtists(limit: Int = FAVORITE_PAGE, offset: Int = 0): List<RemoteArtist> =
        favoriteArtistsPage(limit, offset).first

    fun favoriteArtistsPage(limit: Int = FAVORITE_PAGE, offset: Int = 0): Pair<List<RemoteArtist>, Int?> {
        val obj = favorites("artists", limit, offset).optJSONObject("artists")
            ?: return emptyList<RemoteArtist>() to 0
        val total = if (obj.has("total")) obj.optInt("total", -1).takeIf { it >= 0 } else null
        val items = obj.optJSONArray("items") ?: return emptyList<RemoteArtist>() to total
        val list = (0 until items.length()).mapNotNull { i -> items.optJSONObject(i)?.let { remoteArtist(it) } }
        return list to total
    }

    fun userPlaylists(limit: Int = 100, offset: Int = 0): List<RemotePlaylist> {
        val v = get("playlist/getUserPlaylists", listOf("limit" to "$limit", "offset" to "$offset"))
        val items = v.optJSONObject("playlists")?.optJSONArray("items") ?: return emptyList()
        return (0 until items.length()).mapNotNull { i ->
            val o = items.optJSONObject(i) ?: return@mapNotNull null
            RemotePlaylist(
                id = o.optString("id"),
                title = o.optString("name").ifBlank { o.optString("title") },
                tracksCount = o.optInt("tracks_count"),
                owner = o.optJSONObject("owner")?.optString("name").orEmpty(),
                cover = coverUrl(o)
            )
        }
    }

    fun playlistTracks(playlistId: String): List<RemoteTrack> {
        val v = get("playlist/get", listOf("playlist_id" to playlistId, "extra" to "tracks"))
        return tracksIn(v.optJSONObject("tracks"))
    }

    fun account(): Triple<String, String?, String?> {
        val v = get("user/get")
        val name = v.optString("display_name").ifBlank { v.optString("login") }
        val id = v.optString("id").ifBlank { null }
        val plan = v.optJSONObject("credential")?.optString("label")?.ifBlank { null }
            ?: v.optJSONObject("subscription")?.optJSONObject("offer")?.optString("label")?.ifBlank { null }
        return Triple(name, id, plan)
    }

    // ── playback ─────────────────────────────────────────────────────────────

    /** `track/getFileUrl`, signed the way the player signs it:
     *  md5("track" + "getFileUrl" + params + request_ts + secret), params being
     *  their names and values in alphabetical order. Format ids: 5 = MP3 320,
     *  6 = FLAC 16/44.1, 7 = FLAC 24/96, 27 = FLAC 24/192. */
    fun trackFileUrl(trackId: String, formatId: Int = 6, intent: String = "stream"): MediaFile {
        if (!isAuthenticated) throw QobuzException("streaming needs a signed-in account")
        var lastError: QobuzException? = null
        for (secret in signingSecrets.filter { it.isNotBlank() }.distinct()) {
            val ts = System.currentTimeMillis() / 1000
            val toSign = "trackgetFileUrlformat_id$formatId" +
                "intent$intent" + "track_id$trackId" + ts + secret
            val sig = md5Hex(toSign)
            try {
                val v = get(
                    "track/getFileUrl",
                    listOf(
                        "track_id" to trackId,
                        "format_id" to "$formatId",
                        "intent" to intent,
                        "request_ts" to "$ts",
                        "request_sig" to sig
                    )
                )
                val url = v.optString("url")
                if (url.isBlank()) {
                    throw QobuzException(
                        "Qobuz answered without a stream address for this track (" +
                            v.keys().asSequence().joinToString(", ") + ")"
                    )
                }
                // What came back is not always what was asked for: on this
                // account's `streaming-studio` plan, `format_id=7` is answered
                // with format 6 plus `[{"code":
                // "FormatRestrictedByFormatAvailability"}]` (measured live
                // 2026-11-13). The reply is playable and the reason is recorded
                // here, so the player bar can say which quality was really served.
                val served = v.optString("format_id").toIntOrNull() ?: formatId
                return MediaFile(
                    url = url,
                    askedFormat = formatId,
                    servedFormat = served,
                    mimeType = v.optString("mime_type").ifBlank { null },
                    bitDepth = v.optString("bit_depth").ifBlank { null },
                    samplingRate = v.optString("sampling_rate").ifBlank { null },
                    restriction = restrictionCodes(v).joinToString(", ").ifBlank { null }
                )
            } catch (e: QobuzException) {
                // only a refused signature is worth another secret; anything
                // else is the same answer whoever signs it
                if (!e.message.orEmpty().contains("Signature", ignoreCase = true)) throw e
                lastError = e
            }
        }
        throw lastError ?: QobuzException("no signing secret available")
    }

    companion object {
        fun md5Hex(s: String): String {
            val d = MessageDigest.getInstance("MD5").digest(s.toByteArray(Charsets.UTF_8))
            return d.joinToString("") { "%02x".format(it) }
        }

        fun enc(s: String): String = URLEncoder.encode(s, "UTF-8")

        fun brief(s: String, max: Int = 300): String =
            if (s.length <= max) s else s.take(max) + "…"

        fun coverUrl(v: JSONObject): String? {
            val img = v.optJSONObject("image") ?: return null
            for (k in listOf("large", "extralarge", "small", "thumbnail", "back")) {
                val u = img.optString(k)
                if (u.startsWith("http")) return u
            }
            return null
        }

        fun intList(arr: JSONArray?): List<Int> {
            if (arr == null) return emptyList()
            val out = ArrayList<Int>(arr.length())
            for (i in 0 until arr.length()) {
                val n = arr.optInt(i, -1)
                if (n >= 0) out.add(n)
            }
            return out
        }

        fun remoteArtist(a: JSONObject): RemoteArtist = RemoteArtist(
            id = a.optString("id"),
            name = a.optString("name"),
            albumsCount = a.optInt("albums_count", 0),
            cover = coverUrl(a)
        )

        fun parseGenreList(v: JSONObject): Map<Int, String> {
            val items = v.optJSONObject("genres")?.optJSONArray("items") ?: return emptyMap()
            val out = LinkedHashMap<Int, String>()
            for (i in 0 until items.length()) {
                val g = items.optJSONObject(i) ?: continue
                val id = g.optInt("id", 0)
                val name = g.optString("name").trim()
                if (id > 0 && name.isNotEmpty()) out[id] = name
            }
            return out
        }

        fun parseLabelGet(v: JSONObject): Pair<RemoteLabel, List<RemoteAlbum>> {
            val albumsObj = v.optJSONObject("albums")
            val count = v.optInt("albums_count", 0).takeIf { it > 0 }
                ?: albumsObj?.optInt("total", 0) ?: 0
            val label = RemoteLabel(
                id = v.optString("id"),
                name = v.optString("name"),
                albumsCount = count
            )
            val arr = albumsObj?.optJSONArray("items") ?: JSONArray()
            val albums = (0 until arr.length()).mapNotNull { i ->
                arr.optJSONObject(i)?.let { o ->
                    val al = remoteAlbum(o)
                    al.copy(
                        label = al.label.ifBlank { label.name },
                        labelId = al.labelId.ifBlank { label.id },
                        labelAlbumsCount = if (al.labelAlbumsCount > 0) al.labelAlbumsCount else label.albumsCount
                    )
                }
            }
            return label to albums
        }

        fun parseArtistSimilar(v: JSONObject): List<RemoteArtist> {
            val arr = v.optJSONObject("artists")?.optJSONArray("items") ?: return emptyList()
            return (0 until arr.length()).mapNotNull { i -> arr.optJSONObject(i)?.let(::remoteArtist) }
        }

        fun parseArtistAlbums(v: JSONObject): List<RemoteAlbum> {
            val artistId = v.optString("id")
            val artistName = v.optString("name")
            val artistCount = v.optInt("albums_count", 0)
            val arr = v.optJSONObject("albums")?.optJSONArray("items") ?: return emptyList()
            return (0 until arr.length()).mapNotNull { i ->
                arr.optJSONObject(i)?.let { o ->
                    val al = remoteAlbum(o)
                    al.copy(
                        artistId = al.artistId.ifBlank { artistId },
                        artist = al.artist.ifBlank { artistName },
                        artistAlbumsCount = if (al.artistAlbumsCount > 0) al.artistAlbumsCount else artistCount
                    )
                }
            }
        }

        fun parseAlbumsList(v: JSONObject): List<RemoteAlbum> {
            val items = v.optJSONObject("albums")?.optJSONArray("items")
                ?: v.optJSONArray("albums")
                ?: v.optJSONArray("items")
                ?: JSONArray()
            return (0 until items.length()).mapNotNull { i ->
                items.optJSONObject(i)?.let { remoteAlbum(it) }
            }
        }

        fun parseRadioTracks(v: JSONObject): List<RemoteTrack> {
            val items = v.optJSONObject("tracks")?.optJSONArray("items")
                ?: v.optJSONArray("tracks")
                ?: v.optJSONArray("items")
                ?: JSONArray()
            val stationCover = v.optJSONObject("images")?.optString("large")
                ?.takeIf { it.startsWith("http") }
            return (0 until items.length()).mapNotNull { i ->
                val o = items.optJSONObject(i) ?: return@mapNotNull null
                var t = remoteTrack(o)
                if (t.artist.isBlank()) {
                    val a = o.optJSONArray("artists")?.optJSONObject(0)
                    if (a != null) t = t.copy(artist = a.optString("name"), artistId = a.optString("id"))
                }
                if (!o.has("streamable")) {
                    val rights = o.optJSONObject("rights")
                    val canStream = if (rights != null && rights.has("streamable")) {
                        rights.optBoolean("streamable", true)
                    } else true
                    t = t.copy(streamable = canStream)
                }
                if (!t.hires) {
                    val rightsHires = o.optJSONObject("rights")?.optBoolean("hires_streamable", false) == true
                    val bitDepth = o.optJSONObject("audio_info")?.optInt("maximum_bit_depth", 0) ?: 0
                    if (rightsHires || bitDepth >= 24) t = t.copy(hires = true)
                }
                if (t.cover == null) t = t.copy(cover = stationCover)
                t
            }
        }

        fun remoteTrack(t: JSONObject): RemoteTrack {
            val album = t.optJSONObject("album")
            val performer = t.optJSONObject("performer") ?: t.optJSONObject("artist")
            val genreObj = album?.optJSONObject("genre") ?: t.optJSONObject("genre")
            val labelObj = album?.optJSONObject("label") ?: t.optJSONObject("label")
            val composerStr = t.optJSONObject("composer")?.optString("name")
                ?.takeIf { it.isNotBlank() }
                ?: t.optString("composer").takeIf { it.isNotBlank() && !it.startsWith("{") }
                ?: ""
            val artistCount = album?.optJSONObject("artist")?.optInt("albums_count", 0)
                ?.takeIf { it > 0 }
                ?: performer?.optInt("albums_count", 0) ?: 0
            return RemoteTrack(
                id = t.optString("id"),
                title = t.optString("title"),
                artist = performer?.optString("name").orEmpty(),
                artistId = performer?.optString("id").orEmpty(),
                album = album?.optString("title").orEmpty(),
                albumId = album?.optString("id").orEmpty(),
                genre = genreObj?.optString("name").orEmpty(),
                label = labelObj?.optString("name").orEmpty(),
                year = yearOf(
                    album?.optString("release_date_original")
                        ?: t.optString("release_date_original")
                        ?: t.optString("release_date_stream")
                ),
                durationS = t.optInt("duration"),
                hires = t.optBoolean("hires", false),
                streamable = t.optBoolean("streamable", false),
                cover = coverUrl(t) ?: album?.let { coverUrl(it) },
                albumTracksCount = album?.optInt("tracks_count", 0) ?: 0,
                albumReleaseType = album?.optString("release_type").orEmpty(),
                albumProductType = album?.optString("product_type").orEmpty(),
                isrc = t.optString("isrc"),
                performers = t.optString("performers"),
                composer = composerStr,
                genreId = genreObj?.optInt("id", 0) ?: 0,
                genrePath = intList(genreObj?.optJSONArray("path")),
                labelId = labelObj?.optString("id").orEmpty(),
                labelAlbumsCount = labelObj?.optInt("albums_count", 0) ?: 0,
                artistAlbumsCount = artistCount
            )
        }

        fun remoteAlbum(a: JSONObject): RemoteAlbum {
            val artist = a.optJSONObject("artist") ?: a.optJSONArray("artists")?.optJSONObject(0)
            val genreObj = a.optJSONObject("genre")
            val labelObj = a.optJSONObject("label")
            return RemoteAlbum(
                id = a.optString("id"),
                title = a.optString("title"),
                artist = artist?.optString("name").orEmpty(),
                artistId = artist?.optString("id").orEmpty(),
                genre = genreObj?.optString("name").orEmpty(),
                label = labelObj?.optString("name").orEmpty(),
                year = yearOf(a.optString("release_date_original")),
                cover = coverUrl(a),
                // `album/suggest` names it `track_count`, the album endpoints
                // `tracks_count`; both are the release's own size.
                tracksCount = if (a.has("tracks_count")) a.optInt("tracks_count", 0)
                    else a.optInt("track_count", 0),
                releaseType = a.optString("release_type"),
                productType = a.optString("product_type"),
                upc = a.optString("upc"),
                genreId = genreObj?.optInt("id", 0) ?: 0,
                genrePath = intList(genreObj?.optJSONArray("path")),
                labelId = labelObj?.optString("id").orEmpty(),
                labelAlbumsCount = labelObj?.optInt("albums_count", 0) ?: 0,
                artistAlbumsCount = artist?.optInt("albums_count", 0) ?: 0
            )
        }

        fun items(obj: JSONObject?): List<JSONObject?> {
            val arr = obj?.optJSONArray("items") ?: return emptyList()
            return (0 until arr.length()).map { arr.optJSONObject(it) }
        }

        fun names(arr: JSONArray?): String {
            if (arr == null) return ""
            return (0 until arr.length()).mapNotNull { i ->
                val o = arr.optJSONObject(i)
                o?.optString("name")?.takeIf { it.isNotBlank() } ?: arr.optString(i).takeIf { it.isNotBlank() }
            }.joinToString(", ")
        }

        fun tracksIn(obj: JSONObject?): List<RemoteTrack> {
            if (obj == null) return emptyList()
            val items = obj.optJSONArray("items") ?: return emptyList()
            return (0 until items.length()).mapNotNull { i ->
                items.optJSONObject(i)?.let { remoteTrack(it) }
            }
        }

        fun yearOf(date: String?): Int =
            date?.take(4)?.toIntOrNull()?.takeIf { it in 1900..2100 } ?: 0
    }
}
