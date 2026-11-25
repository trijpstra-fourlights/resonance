package com.resonance.music.play

import android.app.PendingIntent
import android.content.Intent
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.LibraryResult
import androidx.media3.session.MediaLibraryService
import androidx.media3.session.MediaSession
import androidx.media3.session.SessionError
import com.google.common.collect.ImmutableList
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.resonance.music.MainActivity
import com.resonance.music.data.Repository
import com.resonance.music.data.Store
import com.resonance.music.model.Kind
import com.resonance.music.model.PlaySource
import com.resonance.music.model.Song
import kotlinx.coroutines.runBlocking
import okhttp3.OkHttpClient
import java.util.concurrent.Callable
import java.util.concurrent.Executors

/**
 * The media service. Android Auto never draws this app's window: the car's
 * launcher browses the tree published here and plays what it is handed, so the
 * library service *is* the car product.
 *
 * The declaration is the same one the original app makes (see MECHANICS.md §29):
 * a `MediaLibraryService` (which also answers `android.media.browse.MediaBrowserService`),
 * a media-button receiver, the media-playback foreground-service permission and
 * the car descriptor in `res/xml/automotive_app_desc.xml`.
 *
 * The browse tree is fed by the same taste engine the phone screen uses, so
 * "For You" in the car is the taste profile's picks — not a similar-artist list.
 */
class PlaybackService : MediaLibraryService() {

    private lateinit var player: ExoPlayer
    private lateinit var session: MediaLibrarySession
    private val io = Executors.newSingleThreadExecutor()
    private lateinit var repo: Repository

    private var lastMediaId: String? = null

    override fun onCreate() {
        super.onCreate()
        repo = Repository.get(this)
        repo.ensureLoaded()

        val http = OkHttpDataSource.Factory(OkHttpClient())
        val upstream = DefaultDataSource.Factory(this, http)
        // **Just in time, one track at a time.** The player's own address for a
        // track (`QueuePlan` / `TrackUri`) is turned into a signed Qobuz address
        // at the moment that track is opened, on the player's own loading thread
        // — never for a whole queue in advance. That is what the reported
        // failure was: a hundred-track page signed while it was being built.
        val justInTime = ResolvingDataSource.Factory(
            upstream,
            MediaResolver { qid, formatId -> repo.streamSource(qid, formatId) }
        )
        // The songs this app has already streamed are read back off the card the
        // next time, instead of being signed and downloaded again — the
        // original's own 5,000,000,000-byte stream cache, evicting the oldest
        // files first (`SongCache`, `play/SongCache.kt`). The cache sits *over*
        // the signing, so a song already on the card needs no signature at all;
        // and its key is the app's own track address, which is the track and the
        // quality and never the signed URL — Qobuz signs a fresh one every time,
        // so an address-keyed cache could never be a hit.
        val cached = CacheDataSource.Factory()
            .setCache(SongCache.open(this))
            .setUpstreamDataSourceFactory(justInTime)
            .setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR)
        player = ExoPlayer.Builder(this)
            .setMediaSourceFactory(DefaultMediaSourceFactory(cached))
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
                    .setUsage(C.USAGE_MEDIA)
                    .build(),
                true
            )
            .setHandleAudioBecomingNoisy(true)
            .build()

        // The player is allocated at the original's default gain and the saved
        // gain applied over it (nativeInit @ 0x49cc, nativeSetGain @ 0x60f4).
        player.volume = Gain.apply(Store(this).gain)

        player.addListener(object : Player.Listener {
            override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
                val previous = lastMediaId
                if (previous != null && previous.startsWith(TRACK_PREFIX)) {
                    val qid = previous.removePrefix(TRACK_PREFIX)
                    val completed = player.currentPosition > 0 &&
                        player.duration > 0 &&
                        player.currentPosition >= player.duration - 10_000
                    repo.recordPlay(qid, PlaySource.LIBRARY, completed)
                }
                lastMediaId = mediaItem?.mediaId
            }

            /** A track the player could not start is **said**, not swallowed.
             *  The old queue-building path caught every failure and handed the
             *  player a row with no address, so the person read "buffering" and
             *  then nothing at all with no reason anywhere — the other half of
             *  the report. The reason goes where the player bar shows it. */
            override fun onPlayerError(error: androidx.media3.common.PlaybackException) {
                val title = player.currentMediaItem?.mediaMetadata?.title?.toString()
                val why = error.message?.takeIf { it.isNotBlank() }
                    ?: "the player stopped before this track began"
                PlaybackFault.sayTitle(title, why)
            }
        })

        val sessionActivity = PendingIntent.getActivity(
            this, 0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )

        session = MediaLibrarySession.Builder(this, player, LibraryCallback())
            .setSessionActivity(sessionActivity)
            .build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaLibrarySession = session

    /** Runs a callback body off the main thread; Media3's futures take a Callable,
     *  which is what keeps the browse tree from blocking the UI while a signed
     *  stream URL is fetched. */
    private fun <T> bg(block: () -> T): ListenableFuture<T> = Futures.submit(Callable { block() }, io)

    override fun onDestroy() {
        session.release()
        player.release()
        io.shutdownNow()
        super.onDestroy()
    }

    private inner class LibraryCallback : MediaLibrarySession.Callback {

        override fun onGetLibraryRoot(
            session: MediaLibrarySession,
            browser: MediaSession.ControllerInfo,
            params: MediaLibraryService.LibraryParams?
        ): ListenableFuture<LibraryResult<MediaItem>> =
            Futures.immediateFuture(LibraryResult.ofItem(rootItem(), params))

        override fun onGetChildren(
            session: MediaLibrarySession,
            browser: MediaSession.ControllerInfo,
            parentId: String,
            page: Int,
            pageSize: Int,
            params: MediaLibraryService.LibraryParams?
        ): ListenableFuture<LibraryResult<ImmutableList<MediaItem>>> = bg {
            // The framework rejects a reply longer than the page it asked for
            // ("Invalid size=38, pageSize=10"), so every folder is served page
            // by page. A car asks for small pages, the phone's browser for
            // larger ones; both get a slice of the same list.
            val all = childrenOf(parentId)
            val size = pageSize.coerceIn(1, 100)
            val from = page.coerceAtLeast(0) * size
            val slice = if (from >= all.size) {
                emptyList()
            } else {
                all.subList(from, minOf(from + size, all.size))
            }
            LibraryResult.ofItemList(ImmutableList.copyOf(slice), params)
        }

        override fun onGetItem(
            session: MediaLibrarySession,
            browser: MediaSession.ControllerInfo,
            mediaId: String
        ): ListenableFuture<LibraryResult<MediaItem>> = bg {
            val item = itemFor(mediaId)
            if (item == null) LibraryResult.ofError(SessionError.ERROR_BAD_VALUE)
            else LibraryResult.ofItem(item, null)
        }

        /** Announced as supported; the items themselves come from
         *  [onGetSearchResult]. Both are asked for by the car's search box. */
        override fun onSearch(
            session: MediaLibrarySession,
            browser: MediaSession.ControllerInfo,
            query: String,
            params: MediaLibraryService.LibraryParams?
        ): ListenableFuture<LibraryResult<Void>> =
            Futures.immediateFuture(LibraryResult.ofVoid(params))

        override fun onGetSearchResult(
            session: MediaLibrarySession,
            browser: MediaSession.ControllerInfo,
            query: String,
            page: Int,
            pageSize: Int,
            params: MediaLibraryService.LibraryParams?
        ): ListenableFuture<LibraryResult<ImmutableList<MediaItem>>> = bg {
            // rank locally first; ask Qobuz for what the library lacks
            if (repo.isSignedIn) runCatching { runBlocking { repo.searchRemote(query) } }
            val hits = repo.search(query).hits.filter { it.kind == Kind.TRACK }
            val merged = repo.mergedSongs()
            val songs = hits.mapNotNull { merged.getOrNull(it.id) }
                .drop(page * pageSize)
                .take(pageSize.coerceIn(1, 30))
            LibraryResult.ofItemList(ImmutableList.copyOf(songs.map { mediaItem(it) }), params)
        }

        /** Turns the items the car hands the player into the app's own addresses
         *  for those tracks. Two shapes arrive here: a single `track:<id>` (the
         *  common case), and a *folder* — when a car presses play on "Radio",
         *  "Mix 1" or a genre, Media3 hands the browsable item over and expects
         *  its tracks back, so a station plays end to end instead of one silent
         *  row.
         *
         *  **No track is signed here.** A queue of a hundred rows costs a hundred
         *  lines of text and no network at all; Qobuz is asked for one signed
         *  address when the player opens that one track (`MediaResolver`). This
         *  is the fix for the reported failure — the queue used to be signed row
         *  by row before the first note. */
        override fun onAddMediaItems(
            mediaSession: MediaSession,
            controller: MediaSession.ControllerInfo,
            mediaItems: List<MediaItem>
        ): ListenableFuture<List<MediaItem>> = bg {
            val out = ArrayList<MediaItem>(mediaItems.size)
            for (item in mediaItems) {
                if (item.mediaId.startsWith(TRACK_PREFIX)) {
                    out.add(queued(item, item.mediaId))
                } else {
                    // a shelf was asked to play: queue what it holds
                    for (child in childrenOf(item.mediaId)) {
                        if (child.mediaId.startsWith(TRACK_PREFIX)) out.add(queued(child, child.mediaId))
                    }
                }
            }
            out
        }
    }

    /** One queue row, carrying this app's own address for the track.
     *
     *  The address comes from the queue plan (`QueuePlan.rows`), which is the
     *  track and the quality and nothing else: the signed Qobuz address does not
     *  exist yet, and is fetched the moment this row is opened. */
    private fun queued(item: MediaItem, mediaId: String): MediaItem {
        val row = QueuePlan.rows(listOf(QueuePlan.qidOf(mediaId)), repo.store.formatId).first()
        return item.buildUpon().setUri(row.uri).build()
    }

    // ── the tree ─────────────────────────────────────────────────────────────

    private fun rootItem(): MediaItem = browsable(ROOT_ID, "Resonance")

    private fun browsable(id: String, title: String, subtitle: String? = null): MediaItem {
        val meta = MediaMetadata.Builder()
            .setTitle(title)
            .setIsBrowsable(true)
            .setIsPlayable(false)
            .apply { if (subtitle != null) setSubtitle(subtitle) }
            .build()
        return MediaItem.Builder().setMediaId(id).setMediaMetadata(meta).build()
    }

    private fun mediaItem(song: Song): MediaItem {
        val meta = MediaMetadata.Builder()
            .setTitle(song.title)
            .setArtist(song.artist)
            .setAlbumTitle(song.album)
            .setIsBrowsable(false)
            .setIsPlayable(true)
            .apply { song.cover?.let { setArtworkUri(android.net.Uri.parse(it)) } }
            .build()
        return MediaItem.Builder()
            .setMediaId(TRACK_PREFIX + song.qid)
            .setMediaMetadata(meta)
            .build()
    }

    private fun childrenOf(parentId: String): MutableList<MediaItem> {
        val out = ArrayList<MediaItem>()
        when {
            parentId == ROOT_ID -> {
                // The car's own home screen. Every shelf the phone has, in the
                // order a driver reaches for them: what to play, then what is new,
                // then the library, then ways to browse it.
                out.add(browsable(FOR_YOU, "For You", "picked by your taste profile"))
                out.add(browsable(RADIO, "Radio", "stations around artists you play"))
                out.add(browsable(MIXES, "Made for you", "mixes from your own plays"))
                out.add(browsable(DISCOVER, "New for you", "pulled from Qobuz"))
                out.add(browsable(RECENT, "Recently played", null))
                out.add(browsable(LIBRARY, "Your library", "${repo.library.size} recordings"))
                out.add(browsable(GENRES, "Genres", null))
                out.add(browsable(ALBUMS, "Albums", null))
                out.add(browsable(ARTISTS, "Artists", null))
            }
            parentId == FOR_YOU -> {
                for ((song, s) in repo.suggestionSongs().take(40)) {
                    out.add(mediaItemWithHint(song, s.reasons.firstOrNull()))
                }
            }
            parentId == RADIO -> {
                for (st in repo.stations().take(40)) {
                    out.add(browsable(RADIO_PREFIX + st.artistKey, st.name, "${st.songs.size} tracks"))
                }
            }
            parentId.startsWith(RADIO_PREFIX) -> {
                stationKey(parentId)?.let { key ->
                    for (song in repo.stationSongs(key).take(40)) out.add(mediaItem(song))
                }
            }
            parentId == MIXES -> {
                for ((i, mix) in repo.mixes().withIndex()) {
                    out.add(browsable(MIX_PREFIX + i, mix.first, "${mix.second.size} tracks"))
                }
            }
            parentId.startsWith(MIX_PREFIX) -> {
                mixIndex(parentId)?.let { i ->
                    val mix = repo.mixes().getOrNull(i)
                    if (mix != null) for (song in mix.second.take(40)) out.add(mediaItem(song))
                }
            }
            parentId == DISCOVER -> {
                for (song in repo.catalog.songs.filter { !it.inLibrary }.take(40)) out.add(mediaItem(song))
            }
            parentId == RECENT -> {
                for (song in repo.recentlyPlayed().take(40)) out.add(mediaItem(song))
            }
            parentId == LIBRARY -> for (song in repo.library.songs.take(500)) out.add(mediaItem(song))
            parentId == GENRES -> {
                for ((genre, songs) in repo.genreBuckets()) {
                    out.add(browsable(GENRE_PREFIX + genre, genre, "${songs.size} tracks"))
                }
            }
            parentId.startsWith(GENRE_PREFIX) -> {
                val genre = parentId.removePrefix(GENRE_PREFIX)
                for (song in repo.genreSongs(genre).take(200)) out.add(mediaItem(song))
            }
            parentId == ALBUMS -> {
                for ((key, songs) in repo.albumBuckets()) {
                    val title = repo.merged.albumTitle(key).ifBlank { "Album" }
                    out.add(browsable(ALBUM_PREFIX + key, title, songs.firstOrNull()?.artist ?: "${songs.size} tracks"))
                }
            }
            parentId.startsWith(ALBUM_PREFIX) -> {
                val key = parentId.removePrefix(ALBUM_PREFIX).toIntOrNull() ?: -1
                for (song in repo.albumSongs(key).take(200)) out.add(mediaItem(song))
            }
            parentId == ARTISTS -> {
                for ((key, name) in repo.library.artistNames.withIndex()) {
                    val count = repo.library.songs.count { it.artistKey == key }
                    if (count > 0) out.add(browsable(ARTIST_PREFIX + key, name, "$count tracks"))
                }
            }
            parentId.startsWith(ARTIST_PREFIX) -> {
                val key = parentId.removePrefix(ARTIST_PREFIX).toIntOrNull() ?: -1
                for (song in repo.library.songs.filter { it.artistKey == key }) out.add(mediaItem(song))
            }
        }
        return out
    }

    private fun stationKey(mediaId: String): Int? = mediaId.removePrefix(RADIO_PREFIX).toIntOrNull()

    /** Mix ids are positional; the mix builder is seeded per index, so the same
     *  index always names the same mix within a session. */
    private fun mixIndex(mediaId: String): Int? = mediaId.removePrefix(MIX_PREFIX).toIntOrNull()

    private fun mediaItemWithHint(song: Song, hint: String?): MediaItem {
        val base = mediaItem(song)
        if (hint == null) return base
        val meta = base.mediaMetadata.buildUpon().setSubtitle(hint).build()
        return base.buildUpon().setMediaMetadata(meta).build()
    }

    private fun itemFor(mediaId: String): MediaItem? = when {
        mediaId == ROOT_ID -> rootItem()
        mediaId == FOR_YOU -> browsable(FOR_YOU, "For You")
        mediaId == RADIO -> browsable(RADIO, "Radio")
        mediaId == MIXES -> browsable(MIXES, "Made for you")
        mediaId == DISCOVER -> browsable(DISCOVER, "New for you")
        mediaId == RECENT -> browsable(RECENT, "Recently played")
        mediaId == LIBRARY -> browsable(LIBRARY, "Your library")
        mediaId == GENRES -> browsable(GENRES, "Genres")
        mediaId == ALBUMS -> browsable(ALBUMS, "Albums")
        mediaId == ARTISTS -> browsable(ARTISTS, "Artists")
        mediaId.startsWith(RADIO_PREFIX) -> {
            val key = stationKey(mediaId)
            if (key != null) browsable(mediaId, repo.catalog.artistName(key)) else null
        }
        mediaId.startsWith(MIX_PREFIX) -> {
            val i = mixIndex(mediaId)
            repo.mixes().getOrNull(i ?: -1)?.let { browsable(mediaId, it.first) }
        }
        mediaId.startsWith(GENRE_PREFIX) ->
            browsable(mediaId, mediaId.removePrefix(GENRE_PREFIX))
        mediaId.startsWith(ALBUM_PREFIX) -> {
            val key = mediaId.removePrefix(ALBUM_PREFIX).toIntOrNull()
            if (key != null) browsable(mediaId, repo.merged.albumTitle(key).ifBlank { "Album" }) else null
        }
        mediaId.startsWith(ARTIST_PREFIX) -> {
            val key = mediaId.removePrefix(ARTIST_PREFIX).toIntOrNull()
            val name = if (key != null) repo.library.artistName(key) else "Artist"
            browsable(mediaId, name)
        }
        mediaId.startsWith(TRACK_PREFIX) ->
            repo.songByQid(mediaId.removePrefix(TRACK_PREFIX))?.let { mediaItem(it) }
        else -> null
    }

    companion object {
        const val ROOT_ID = "root"
        const val FOR_YOU = "foryou"
        const val RADIO = "radio"
        const val MIXES = "mixes"
        const val DISCOVER = "discover"
        const val RECENT = "recent"
        const val LIBRARY = "library"
        const val GENRES = "genres"
        const val ALBUMS = "albums"
        const val ARTISTS = "artists"
        const val RADIO_PREFIX = "radio:"
        const val MIX_PREFIX = "mix:"
        const val GENRE_PREFIX = "genre:"
        const val ALBUM_PREFIX = "album:"
        const val ARTIST_PREFIX = "artist:"
        /** The same prefix the queue plan writes (`QueuePlan.TRACK_PREFIX`), so
         *  a row is recognisably a track on both sides of the session. */
        const val TRACK_PREFIX = QueuePlan.TRACK_PREFIX
    }
}