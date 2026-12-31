package com.resonance.music.ui

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.resonance.music.data.Repository
import com.resonance.music.data.Settings
import com.resonance.music.taste.ShelfEntry
import com.resonance.music.taste.Tuning
import com.resonance.music.model.Kind
import com.resonance.music.model.PlaySource
import com.resonance.music.model.Song
import com.resonance.music.net.Credentials
import com.resonance.music.net.OAuth
import com.resonance.music.net.QobuzApi
import com.resonance.music.net.RemoteArtistPage
import com.resonance.music.net.SearchReply
import com.resonance.music.search.ResultsPage
import com.resonance.music.search.SearchResults
import com.resonance.music.search.libraryRows
import com.resonance.music.search.rankQuery
import com.resonance.music.taste.ALBUM_DIAL_SIZE
import com.resonance.music.taste.AlbumSuggestion
import com.resonance.music.taste.ffi.SearchThrottle
import com.resonance.music.taste.ffi.searchConstants
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

enum class Tab { FOR_YOU, SEARCH, LIBRARY, PLAYLISTS, ACCOUNT }

sealed interface Route {
    data object Main : Route
    data class Album(val key: Int) : Route
    data class Artist(val key: Int) : Route
    /** An artist Qobuz knows but this account does not hold: `artist/get` with
     *  the releases, one call. */
    data class ArtistQ(
        val qid: String,
        val name: String = "",
        val genre: String = "",
        val cover: String? = null
    ) : Route
    data object Player : Route
    /** The queue, in the open: what is playing, what is coming, and what has
     *  already been played, with every row movable. */
    data object Queue : Route
    data object Settings : Route
    data object SignIn : Route
}

/** What a held-down row belongs to. The original's own long-press menus carry
 *  "Play", "Play next", "Add to play queue" and then either "See Release"
 *  (`track_option_seeAlbum`), "Go to artist page" (`library_go_to_artist_page`)
 *  or "See Artist" (`album_view_artist_button`) — the same entries, on the same
 *  rows, as the desktop copy's row menus. */
sealed interface MenuTarget {
    data class Track(val key: Int) : MenuTarget
    data class Album(val key: Int) : MenuTarget
    data class Artist(val key: Int) : MenuTarget
    /** A row of the play queue, by its place in it — the queue screen's rows
     *  carry the same menu as everywhere else. */
    data class Queued(val index: Int) : MenuTarget
}

/** The open row menu: what it is about, and the title it shows at the top. */
data class RowMenu(val target: MenuTarget, val title: String)

/** One place where the screens' state lives: what is on screen, what the
 *  search box holds, and the two long jobs (library sync, discovery) with their
 *  status lines. */
class AppModel(app: Application) : AndroidViewModel(app) {

    val repo = Repository.get(app)
    val playback = Playback(app)

    var tab by mutableStateOf(Tab.FOR_YOU)
    var route by mutableStateOf<Route>(Route.Main)

    var query by mutableStateOf("")
    var results by mutableStateOf(SearchResults())
    var kindFilter by mutableStateOf<Kind?>(null)
    var remoteSearching by mutableStateOf(false)
    /** The one merged results page: the library and every Qobuz group. */
    var page by mutableStateOf<ResultsPage?>(null)
    var remoteError by mutableStateOf<String?>(null)
    private var reply by mutableStateOf<SearchReply?>(null)
    /** A remote artist's page while it is being read. */
    var remoteArtist by mutableStateOf<RemoteArtistPage?>(null)
    var remoteArtistLoading by mutableStateOf(false)

    var exploration by mutableStateOf(0.5f)
    var version by mutableIntStateOf(0)
    var recent by mutableStateOf<List<String>>(emptyList())

    /** The search list is rebuilt when the query, the filter or the buttons
     *  change — never on every frame the screen draws. The count is kept so the
     *  difference is visible on the screen itself. */
    var searchRebuilds by mutableIntStateOf(0)

    /** The engine's settings in use, and the templates kept here. */
    val settings: Settings get() = repo.store.settings()

    /** A template being shared out, held between the chooser opening and the
     *  file being written. */
    var pendingExport by mutableStateOf<String?>(null)

    var busy by mutableStateOf<String?>(null)
    var notice by mutableStateOf<String?>(null)
    /** Quiet non-yanking banner announcing background discoveries ready for the next Refresh all. */
    var topUpBanner by mutableStateOf("")
    /** The action offered with [notice], if any — see [NoticeAction]. */
    var noticeAction by mutableStateOf<NoticeAction?>(null)

    var signInUrl by mutableStateOf<String?>(null)
    var signInError by mutableStateOf<String?>(null)
    private var pendingState: String? = null
    private var pendingCreds: Credentials? = null
    private var remoteJob: Job? = null
    private var metaBrainzJob: Job? = null
    private var pumpRunning = false
    private val throttle = SearchThrottle(
        searchConstants().debounceMs,
        searchConstants().minQuery
    )
    private val backStack = ArrayDeque<Route>()

    init {
        playback.connect()
        // Whatever the player holds is what the engine must not offer back —
        // the original's own filter, `Lfr4;->a`, fed from the play queue by
        // `Lcx8;->f`. Publishing it here (and never on the drawing thread) is
        // what keeps a fresh page from repeating the records already queued.
        playback.onQueueChanged = { ids -> publishQueue(ids) }
        viewModelScope.launch {
            withContext(Dispatchers.IO) { repo.ensureLoaded() }
            exploration = repo.store.exploration
            recent = repo.store.recentSearches()
            version++
            // a signed-in account with no cached library yet: read it now, so
            // the first screen is the person's own music rather than the sample
            if (repo.isSignedIn && repo.demo) syncLibrary()
            // and new music from Qobuz itself, by itself, when the kept pull is
            // missing or older than a part of the day (2026-12-20)
            else discoverInBackground()
            // Zero startup burst: trickle a small batch of MusicBrainz/ListenBrainz
            // metadata on Wi-Fi only after the app has settled.
            scheduleMetaBrainzTrickle()
        }
    }

    private fun scheduleMetaBrainzTrickle() {
        metaBrainzJob?.cancel()
        metaBrainzJob = null
        if (!repo.isSignedIn || repo.demo || !repo.store.settings().externalMetadata) return
        metaBrainzJob = viewModelScope.launch {
            delay(60_000L)
            if (!repo.isSignedIn || repo.demo || !repo.store.settings().externalMetadata) return@launch
            repo.trickleMetaBrainzInBackground()
            topUpBanner = repo.topUpBanner
            version++
        }
    }

    /**
     * The Qobuz pull without the busy banner: on start-up, and after the
     * library is read, the app asks Qobuz for new music by itself when the kept
     * pull is missing or stale (report of 2026-12-20: the suggestions leaned on
     * the account's own library because the phone only pulled from Qobuz when
     * "New from Qobuz" was pressed, and forgot the pull on every restart). A
     * failure stays quiet: the button still says what went wrong.
     */
    private fun discoverInBackground() {
        if (!repo.isSignedIn || repo.demo || !repo.shouldBackgroundTopUp()) return
        viewModelScope.launch {
            repo.topUpInBackground()
            topUpBanner = repo.topUpBanner
            version++
        }
    }

    /** Unified "Refresh all": 500 ms debounced, instant local rotation with 0%
     *  overlap and persistent impression logging, keeping Earlier page intact,
     *  followed by a budgeted non-yanking background top-up when unshown
     *  candidates drop below floor or are stale (>6h). */
    fun refreshAll() {
        viewModelScope.launch(Dispatchers.Default) {
            val res = repo.refreshAll()
            withContext(Dispatchers.Main) {
                if (res.debounced) return@withContext
                topUpBanner = repo.topUpBanner
                notice = if (!repo.isSignedIn) {
                    "Refreshed: For you page ${res.pageIndex + 1} of ${res.pageCount} — sign in to pull new releases from Qobuz."
                } else {
                    "Refreshed: For you page ${res.pageIndex + 1} of ${res.pageCount}"
                }
                version++
            }
            if (!res.debounced && res.shouldTopUp) {
                repo.topUpInBackground()
                withContext(Dispatchers.Main) {
                    topUpBanner = repo.topUpBanner
                    version++
                }
            }
        }
    }

    /** Legacy delegate kept for compatibility; routes through [refreshAll]. */
    fun newBatch() {
        refreshAll()
    }

    /** The engine's own re-rank is a real pass over the catalogue, so it is kept
     *  off the drawing thread; the screen is redrawn when it lands. */
    private var queuePublish: Job? = null

    private fun publishQueue(mediaIds: List<String>) {
        val songIds = mediaIds.mapNotNull { id ->
            repo.songByQid(id.removePrefix(com.resonance.music.play.PlaybackService.TRACK_PREFIX))?.id
        }.toSet()
        queuePublish?.cancel()
        queuePublish = viewModelScope.launch {
            withContext(Dispatchers.Default) { repo.setQueueExclusions(songIds) }
            version++
        }
    }

    fun bump() {
        version++
    }

    private fun refresh() {
        exploration = repo.store.exploration
        recent = repo.store.recentSearches()
        topUpBanner = repo.topUpBanner
        version++
    }

    // ── search ───────────────────────────────────────────────────────────────

    fun onQueryChange(q: String) {
        query = q
        runLocalSearch()
        if (q.trim().isEmpty()) {
            reply = null
            page = null
        }
        val now = System.currentTimeMillis().toULong()
        throttle.edited(now, q)
        if (repo.isSignedIn) pumpRemote(false)
    }

    private fun runLocalSearch() {
        results = repo.search(query, kindFilter)
        rebuildPage()
    }

    /** Re-rank the one page from the local hits and the last live reply. It runs
     *  when an input changes, never once per frame. */
    private fun rebuildPage() {
        val q = query.trim()
        page = if (q.isEmpty()) null else rankQuery(q, libraryRows(results, repo.merged), reply)
        searchRebuilds++
    }

    /**
     * The phone's copy of the shared brake: wait after the last edit, send once,
     * and if another query settles while a call is in flight send only the
     * latest one afterwards. A cached query is answered from the disk cache and
     * sends nothing.
     */
    private fun pumpRemote(force: Boolean) {
        val nowMs = { System.currentTimeMillis().toULong() }
        if (force) throttle.submit(nowMs(), query)
        if (pumpRunning) return
        pumpRunning = true
        remoteJob = viewModelScope.launch {
            try {
                while (true) {
                    val waiting = throttle.waiting() ?: break
                    val wait = throttle.waitMs(nowMs()) ?: 0uL
                    if (wait > 0uL) {
                        delay(wait.toLong())
                        continue
                    }
                    val cached = repo.hasCachedReply(waiting)
                    if (cached) {
                        repo.searchRemoteReply(waiting).onSuccess {
                            reply = it
                            rebuildPage()
                        }
                    }
                    val due = throttle.poll(nowMs(), cached)
                    if (due == null) {
                        if (!throttle.hasPending()) break
                        delay(20)
                        continue
                    }
                    remoteSearching = true
                    remoteError = null
                    val found = repo.searchRemoteReply(due)
                    throttle.finished()
                    remoteSearching = false
                    found.onSuccess {
                        reply = it
                        rebuildPage()
                    }.onFailure {
                        remoteError = it.message
                    }
                    if (!throttle.hasPending()) break
                }
            } finally {
                pumpRunning = false
            }
        }
    }

    fun chooseKind(k: Kind?) {
        kindFilter = k
        runLocalSearch()
    }

    fun submitSearch() {
        if (query.trim().length >= 2) {
            repo.store.addRecentSearch(query.trim())
            throttle.submit(System.currentTimeMillis().toULong(), query)
            pumpRemote(true)
        }
        refresh()
    }

    fun useRecent(q: String) {
        query = q
        onQueryChange(q)
    }

    fun clearRecent() {
        repo.store.clearRecentSearches()
        refresh()
    }

    // ── route stack ──────────────────────────────────────────────────────────

    fun push(route: Route) {
        backStack.addLast(this.route)
        if (backStack.size > 64) backStack.removeFirst()
        this.route = route
    }

    fun goBack() {
        route = backStack.removeLastOrNull() ?: Route.Main
    }

    fun openAlbumKey(key: Int) = push(Route.Album(key))

    fun openArtistKey(key: Int) = push(Route.Artist(key))

    /** Open a Qobuz release the catalogue does not hold: fetch its tracks once,
     *  file them into the session catalogue, then open the normal release page. */
    fun openAlbumQid(qid: String, title: String = "", artist: String = "") {
        if (qid.isBlank()) return
        val known = repo.albumKeyForQid(qid)
        if (known != null) {
            openAlbumKey(known)
            return
        }
        viewModelScope.launch {
            busy = "opening $title from Qobuz…"
            val found = withContext(Dispatchers.IO) { repo.remoteAlbumTracks(qid) }
            busy = null
            found.onSuccess {
                val key = repo.albumKeyForQid(qid)
                if (key != null) openAlbumKey(key)
                else notice = "The release came back without a track this app can open."
            }.onFailure {
                notice = "album/get failed: ${it.message}"
            }
        }
    }

    /** Open an artist Qobuz knows but the account does not hold. */
    fun openArtistQid(qid: String, name: String = "", genre: String = "", cover: String? = null) {
        if (qid.isBlank()) return
        val known = repo.artistKeyForQid(qid)
        if (known != null) {
            openArtistKey(known)
            return
        }
        push(Route.ArtistQ(qid, name, genre, cover))
        loadRemoteArtist(qid)
    }

    fun loadRemoteArtist(qid: String) {
        if (remoteArtist?.id == qid && !remoteArtistLoading) return
        remoteArtistLoading = true
        remoteArtist = null
        viewModelScope.launch {
            val found = withContext(Dispatchers.IO) { repo.remoteArtistPage(qid) }
            remoteArtistLoading = false
            found.onSuccess { remoteArtist = it }
                .onFailure { notice = "artist/get failed: ${it.message}" }
        }
    }

    // ── playback ─────────────────────────────────────────────────────────────

    /** Play a row by its catalogue index — the search page's local rows. */
    fun playSongById(id: Int) {
        repo.merged.songs.getOrNull(id)?.let { playSong(it) }
    }

    fun playSong(song: Song) {
        if (!canPlay()) return
        // a library queue: the taste queue ends here (review of 2026-12-14)
        repo.endTasteQueue()
        val list = resolvedSongsFor(song)
        val index = list.indexOfFirst { it.qid == song.qid }.coerceAtLeast(0)
        playback.play(list, index)
    }

    /**
     * A play from For you takes the rest of the batch with it.
     *
     * This is the person's own report turned into a rule ("the for you plays
     * don't seem to enqueue the rest at all suggestions"): pressing play on a
     * suggestion queues the whole page behind the track that was pressed, so
     * something always follows. The page is the original's own hundred
     * (`SUGGESTION_LIMIT_MIX`), which is what the desktop copy does too.
     */
    fun playSuggestions(startQid: String) {
        if (!canPlay()) return
        val list = repo.pageSongs()
        if (list.isEmpty()) {
            notice = "Nothing to play — the For you page is empty."
            return
        }
        val index = list.indexOfFirst { it.qid == startQid }.coerceIn(0, list.lastIndex)
        playback.play(list, index)
        repo.noteTasteQueue(list.map { it.qid })
        repo.recordPlay(list[index].qid, PlaySource.SUGGESTION, false)
        if (list.size > 1) {
            notice = "${list.size} tracks queued from this For you page (the whole batch, from #${index + 1} on)"
        }
    }

    /** Play the whole page from its top — the For you playlist's own Play. */
    fun playPage() {
        if (!canPlay()) return
        val list = repo.pageSongs()
        if (list.isEmpty()) {
            notice = "Nothing to play — the For you page is empty."
            return
        }
        playback.play(list, 0)
        repo.noteTasteQueue(list.map { it.qid })
        repo.recordPlay(list.first().qid, PlaySource.SUGGESTION, false)
    }

    /** Queue the page without starting it, so it is there when the current
     *  music ends. */
    fun queuePage() {
        val list = repo.pageSongs()
        if (list.isEmpty()) {
            notice = "Nothing to queue — the For you page is empty."
            return
        }
        playback.enqueue(list)
        repo.noteTasteQueue(list.map { it.qid })
        notice = "${list.size} tracks added to the queue (this For you page)"
    }

    /**
     * Autoplay: the original's own other suggestion request, whose switch reads
     * "Continue playing similar content at the end of the queue." Its size is
     * `AUTOPLAY_LIMIT` — the fifty of `Lcx8;->f` (`const/16 v6, 0x32`) — while
     * the page itself keeps its hundred.
     */
    fun autoplay() {
        if (!canPlay()) return
        val list = repo.suggestionSongs().map { it.first }.take(com.resonance.music.taste.AUTOPLAY_LIMIT)
        if (list.isEmpty()) {
            notice = "No autoplay tracks found. Try adding new tracks to your queue."
            return
        }
        playback.play(list, 0)
        repo.noteTasteQueue(list.map { it.qid })
        repo.recordPlay(list.first().qid, PlaySource.SUGGESTION, false)
        notice = "Autoplay: ${list.size} tracks queued — similar content at the end of the queue."
    }

    /** A play from the album shelf takes the releases behind it along, so the
     *  session does not end with the one record. */
    fun playAlbumShelfFrom(albumKey: Int) {
        if (!canPlay()) return
        val shelf = repo.albumShelf()
        val start = shelf.indexOfFirst { it.albumKey == albumKey }.coerceIn(0, (shelf.size - 1).coerceAtLeast(0))
        val songs = ArrayList<Song>()
        for (i in start until shelf.size) songs.addAll(repo.suggestedAlbumSongs(shelf[i].albumKey))
        if (songs.isEmpty()) {
            notice = "That release has no tracks the app can queue yet."
            return
        }
        val behind = (shelf.size - start - 1).coerceAtLeast(0)
        // with Undo on its notice (playUndoably): one tap on the wheel's
        // middle replaces the whole queue
        playUndoably(songs, 0, "${songs.size} tracks queued: this release and the $behind behind it on the album shelf")
        repo.noteTasteQueue(songs.map { it.qid })
        repo.recordPlay(songs.first().qid, PlaySource.SUGGESTION, false)
    }

    /**
     * Start [songs] at [start] in place of the queue, and say [said] with an
     * **Undo** that puts the queue that was there back ([undoPlay]).
     *
     * The album shelf's plays come through here — the wheel's middle, Play
     * album, a shelf card's Play — because one of them replaces the whole queue
     * with a release and every release behind it, and "starting an album by
     * accident" was one of the three things about the dial Thomas named
     * (2026-12-15). The wheel itself only plays when it has been still for a
     * moment (`Dial.kt` DIAL_SETTLE_MS); this is the way back for a play that
     * gets through anyway.
     *
     * Undo also puts back the repository's taste queue (`Repository.tasteQueueNow`
     * / `restoreTasteQueue`): the shelf's play adds its tracks to it, and left
     * there they would file later plays wrongly — a restored library queue's
     * track that is also on the shelf as a taste-playlist play, and a long
     * shelf could push a restored For you queue's tracks out of the bounded set
     * (verifier finding on the dial-at-the-top round). What the engines already
     * learned from the play (its play row, and the listen outcome the player
     * writes when it leaves a track) stands: Undo puts the music back, and how
     * it will be filed, not the history already written.
     */
    internal fun playUndoably(songs: List<Song>, start: Int, said: String) {
        val before = playback.snapshot()
        val tasteBefore = repo.tasteQueueNow()
        playback.play(songs, start)
        notice = said
        if (before != null) noticeAction = NoticeAction(said, "Undo") { undoPlay(before, tasteBefore) }
    }

    /** The play notice's Undo: the queue, the track, the place in it, whether
     *  it was playing, and the taste queue, as they were. */
    private fun undoPlay(before: QueueSnapshot, tasteBefore: List<String>) {
        playback.restore(before)
        repo.restoreTasteQueue(tasteBefore)
        notice = PLAY_UNDONE
    }

    /** The batch's own pages: step back and forth through the batches already
     *  built instead of losing the one that was on screen. */
    fun stepPage(by: Int) {
        if (repo.stepPage(by)) {
            notice = "For you page ${repo.pageIndex + 1} of ${repo.pageCount}"
            version++
        } else {
            notice = if (by < 0) "This is the first For you page built." else "This is the newest For you page."
        }
    }

    /** A list that is not a taste surface (a release, an artist, a station, a
     *  mix): playing it ends the taste queue first (review of 2026-12-14). */
    fun playList(songs: List<Song>, index: Int = 0) {
        if (!canPlay()) return
        repo.endTasteQueue()
        playback.play(songs, index)
    }

    // ── a row's own menu ─────────────────────────────────────────────────────
    //
    // The original opens these on a long press (its rows carry `onTrackLongClick`
    // and `onAlbumLongClick`); a phone's long press is the same gesture, so the
    // entries are the original's own and the gesture is the original's own.

    /** The row menu that is open, if any. */
    var menu by mutableStateOf<RowMenu?>(null)

    fun openMenu(target: MenuTarget, title: String) {
        menu = RowMenu(target, title)
    }

    fun closeMenu() {
        menu = null
    }

    /** "Play" on a row: for a suggestion it takes its whole page; for anything
     *  else, the release or the artist it belongs to. */
    fun menuPlay(target: MenuTarget) {
        closeMenu()
        when (target) {
            is MenuTarget.Queued -> playback.jumpTo(target.index)
            is MenuTarget.Track -> {
                val song = trackFor(target) ?: return
                if (repo.suggestions.any { it.songId == song.id }) playSuggestions(song.qid)
                else playSong(song)
            }
            is MenuTarget.Album -> {
                val songs = repo.albumSongsOrdered(target.key)
                playList(songs)
                if (songs.isNotEmpty()) repo.recordPlay(songs.first().qid, PlaySource.LIBRARY, false)
            }
            is MenuTarget.Artist -> {
                val songs = artistSongs(target.key)
                playList(songs)
                if (songs.isNotEmpty()) repo.recordPlay(songs.first().qid, PlaySource.LIBRARY, false)
            }
        }
    }

    /** "Play next" — `options_action_readAfter`, next after what is playing. */
    fun menuPlayNext(target: MenuTarget) {
        closeMenu()
        val songs = songsFor(target)
        if (songs.isEmpty()) return
        playback.playNext(songs)
        notice = "Playing next… ${songs.first().title}"
    }

    /** "Add to play queue" — `options_action_addToQueue`. */
    fun menuEnqueue(target: MenuTarget) {
        closeMenu()
        val songs = songsFor(target)
        if (songs.isEmpty()) return
        playback.enqueue(songs)
        notice = if (songs.size == 1) "Added to queue." else "Added to queue. (${songs.size} tracks)"
    }

    /** "See Release" (`track_option_seeAlbum`) on a track; on an album it opens
     *  the release itself; on an artist, the first release of theirs. */
    fun menuSeeRelease(target: MenuTarget) {
        closeMenu()
        val key = when (target) {
            is MenuTarget.Track -> trackFor(target)?.albumKey
            is MenuTarget.Album -> target.key
            is MenuTarget.Artist -> repo.catalog.songs.firstOrNull { it.artistKey == target.key }?.albumKey
            is MenuTarget.Queued -> queuedSong(target.index)?.albumKey
        } ?: return
        route = Route.Album(key)
    }

    /** "Go to artist page" / "See Artist" (`album_view_artist_button`). */
    fun menuGoArtist(target: MenuTarget) {
        closeMenu()
        val key = when (target) {
            is MenuTarget.Track -> trackFor(target)?.artistKey
            is MenuTarget.Album -> repo.catalog.songs.firstOrNull { it.albumKey == target.key }?.artistKey
            is MenuTarget.Artist -> target.key
            is MenuTarget.Queued -> queuedSong(target.index)?.artistKey
        } ?: return
        route = Route.Artist(key)
    }

    /** "Add to favorite" / "Remove from favorites" — the account's own saved
     *  music, through `favorite/create` and `favorite/delete`. */
    fun menuFavourite(target: MenuTarget, add: Boolean) {
        closeMenu()
        val songs = songsFor(target)
        if (songs.isEmpty()) return
        val song = songs.first()
        viewModelScope.launch {
            val r = repo.toggleFavourite(song, add)
            if (r.isSuccess) favouriteChanges[song.qid] = add
            notice = r.fold(
                { if (add) "Added to favorites." else "Removed from favorites." },
                { e -> "Qobuz refused that: ${e.message}" }
            )
        }
    }

    /** Tracks saved to or taken out of the account's Qobuz favourites in this
     *  run, by Qobuz track id: what the last library sync has not seen yet. */
    private val favouriteChanges = mutableStateMapOf<String, Boolean>()

    /** Whether the track with Qobuz id [qid] is in the account's favourites:
     *  a change made in this run first, else whether the synced library holds it. */
    fun isFavourite(qid: String?): Boolean {
        if (qid.isNullOrBlank()) return false
        favouriteChanges[qid]?.let { return it }
        return repo.library.byQid(qid)?.inLibrary == true
    }

    /** The heart on the player and the mini player: saves what is playing now
     *  to the account's Qobuz favourites (`favorite/create`), or takes it out
     *  again (`favorite/delete`). The heart turns at once; when Qobuz refuses,
     *  it turns back and the notice says why. */
    fun toggleNowPlayingFavourite() {
        val qid = playback.currentQid?.takeIf { it.isNotBlank() } ?: return
        if (!repo.isSignedIn) {
            notice = "Sign in to Qobuz to save tracks to your favorites."
            return
        }
        val add = !isFavourite(qid)
        val title = playback.currentTitle
        favouriteChanges[qid] = add
        viewModelScope.launch {
            val r = repo.toggleFavourite(qid, add)
            if (r.isFailure) favouriteChanges[qid] = !add
            notice = r.fold(
                {
                    val what = title?.let { "“$it”" } ?: "The track"
                    if (add) "$what added to your Qobuz favorites." else "$what removed from your Qobuz favorites."
                },
                { e -> "Qobuz refused that: ${e.message}" }
            )
        }
    }

    /**
     * The record a track row's menu is about. Read from the session catalogue
     * (`Repository.merged`), the one the release and artist pages list their
     * rows from and `playSongById` resolves against: a release opened in full
     * from Qobuz files its other tracks there only, so reading `catalog` (as
     * this did when only For you rows had a menu) left those rows' entries doing
     * nothing. `catalog` is the first part of `merged`, id for id, so every
     * track that resolved before resolves to the same record now.
     */
    private fun trackFor(target: MenuTarget.Track): Song? = repo.merged.songs.getOrNull(target.key)

    private fun songsFor(target: MenuTarget): List<Song> = when (target) {
        is MenuTarget.Track -> trackFor(target)?.let { listOf(it) } ?: emptyList()
        is MenuTarget.Album -> repo.albumSongsOrdered(target.key)
        is MenuTarget.Artist -> artistSongs(target.key)
        is MenuTarget.Queued -> queuedSong(target.index)?.let { listOf(it) } ?: emptyList()
    }

    /** The catalogue's own record of a queued row, when it is one the app knows
     *  (a track added straight from a search may not be). */
    private fun queuedSong(index: Int): Song? =
        playback.rowAt(index)?.let { row -> repo.songByQid(row.qid) }

    // ── the queue, in the open ───────────────────────────────────────────────

    fun queueJump(index: Int) {
        playback.jumpTo(index)
    }

    fun queueMove(index: Int, by: Int) {
        if (!playback.moveItem(index, by)) {
            notice = if (by < 0) "That is the top of the queue." else "That is the end of the queue."
        }
    }

    fun queueRemove(index: Int) {
        val row = playback.rowAt(index)
        if (playback.removeItem(index)) {
            notice = if (row != null) "“${row.title}” taken out of the queue." else "Taken out of the queue."
        }
    }

    /** "Clear queue?" — `player_queue_clear_title`, whose own warning reads
     *  "This will empty your queue, stop playback, and close the player."
     *  The queue page calls this once that question is answered "Clear queue"
     *  ([ClearQueueDialog]). */
    fun queueClear() {
        playback.clearQueue()
        notice = "Queue emptied — nothing else is queued up."
    }

    // ── what is kept on the card ─────────────────────────────────────────────

    /** The streamed songs kept on the card, and how much room they take. */
    fun songCacheUsage(): Pair<Int, Long> =
        com.resonance.music.play.SongCache.usage(getApplication())

    fun allCacheUsage(): Pair<Int, Long> =
        com.resonance.music.play.SongCache.allUsage(getApplication())

    /** "Clear cache" — the songs only: the downloads and the library copy are
     *  not touched, as the original's own screen promises. */
    fun clearSongCache() {
        val (files, bytes) = com.resonance.music.play.SongCache.clearSongs(getApplication())
        notice = "Cleared the song cache: $files files, ${com.resonance.music.play.SongCache.humanBytes(bytes)} freed."
        version++
    }

    /** "Clear app cache?" — every cached copy, and still not the sign-in: the
     *  token is not in the cache folder at all. */
    fun clearAllCached() {
        repo.clearSearchCaches()
        val (files, bytes) = com.resonance.music.play.SongCache.clearAll(getApplication())
        topUpBanner = repo.topUpBanner
        notice = "Cleared all cached data: $files files, ${com.resonance.music.play.SongCache.humanBytes(bytes)} freed. You are still signed in."
        version++
    }

    /** Queue a whole suggested release and start it — what the dial's centre
     *  button and a card's "Play album" both do. The releases behind it on the
     *  shelf come along, so the session does not end with the one record. */
    fun playAlbum(suggestion: AlbumSuggestion) {
        if (!canPlay()) return
        playAlbumShelfFrom(suggestion.albumKey)
    }

    /** One playlist, played as a queue: the screen hands the id, the repository
     *  files its tracks and the player starts at the top. The desktop copy's
     *  Playlists screen does the same thing with the same list. */
    fun playPlaylist(id: String, title: String) {
        if (!canPlay()) return
        busy = "Reading \u201c$title\u201d\u2026"
        viewModelScope.launch {
            val tracks = repo.playlistSongs(id)
            busy = null
            tracks.fold(
                { songs ->
                    if (songs.isEmpty()) {
                        notice = "\u201c$title\u201d has no tracks the app can queue yet."
                    } else {
                        playback.play(songs, 0)
                        repo.recordPlay(songs.first().qid, PlaySource.LIBRARY, false)
                    }
                },
                { e -> notice = "Could not read \u201c$title\u201d: ${e.message}" }
            )
        }
    }

    /** Queue a whole release a *track* pick was offered as, starting on the
     *  track the pick actually landed on. */
    fun playRelease(entry: ShelfEntry.Release) {
        if (!canPlay()) return
        if (entry.songs.isEmpty()) {
            notice = "“${entry.title}” has no tracks the app can queue yet."
            return
        }
        val start = entry.songs.indexOfFirst { it.qid == entry.firstQid }.coerceAtLeast(0)
        playback.play(entry.songs, start)
        repo.noteTasteQueue(entry.songs.map { it.qid })
        repo.recordPlay(entry.songs[start].qid, PlaySource.SUGGESTION, false)
    }

    /** The sample library has no audio behind it: Qobuz only hands out a signed
     *  stream URL to a signed-in account, so say that rather than failing
     *  silently halfway through a track. */
    private fun canPlay(): Boolean {
        if (repo.isSignedIn) return true
        notice = "Sign in on the Account tab to play music — the sample library carries no audio."
        return false
    }

    /** The queue a row belongs to: its album when the app knows one, else the
     *  whole visible library. */
    private fun resolvedSongsFor(song: Song): List<Song> {
        val album = albumSongs(song.albumKey)
        return if (album.size > 1) album else repo.library.songs
    }

    fun albumSongs(key: Int): List<Song> = repo.albumSongsOrdered(key)
    fun artistSongs(key: Int): List<Song> = repo.merged.songs.filter { it.artistKey == key }
    fun albumTitle(key: Int): String = repo.merged.albumTitle(key)
    fun artistName(key: Int): String = repo.merged.artistName(key)

    // ── the wheel's own learning ─────────────────────────────────────────────

    /** A sleeve pushed off the wheel. The release is remembered as waved away
     *  and the shelves are ranked again without it, so a fresh suggestion takes
     *  its place; its artist and genre drop with it, so the wheel learns rather
     *  than merely forgetting one card.
     *
     *  The notice it leaves says what happened ([replacedNotice]) and carries
     *  **Undo** ([unWaveAway]): one mis-tap on Replace suggestion used to throw
     *  a record away for good and lower its artist and genre with it, while
     *  the undo below had no caller. Added in the dial UX round of 2026-12-15. */
    fun waveAway(album: AlbumSuggestion) {
        val before = repo.albumShelf().map { it.albumKey }
        repo.dismissAlbum(album.albumKey)
        val after = repo.albumShelf().map { it.albumKey }
        val said = replacedNotice(album.title, album.albumKey, before, after)
        notice = said
        noticeAction = NoticeAction(said, "Undo") { unWaveAway(album) }
        bump()
    }

    /** Put a waved-away release back on the wheel, for a tap not meant — the
     *  replace notice's Undo. */
    fun unWaveAway(album: AlbumSuggestion) {
        repo.restoreAlbum(album.albumKey)
        notice = "“${album.title}” is back on the wheel."
        bump()
    }

    /** True while a release's own page is having its tracks read in full. */
    var albumLoading by mutableStateOf(false)

    /** Reads a release from Qobuz in full as its page opens: an album a
     *  suggestion only carried a track or two of is shown with every track it
     *  has, not the part that happened to be filed. */
    fun loadAlbum(key: Int) {
        if (!repo.isSignedIn || albumLoading) return
        albumLoading = true
        viewModelScope.launch {
            val r = repo.loadAlbumTracks(key)
            albumLoading = false
            val msg = r.exceptionOrNull()?.message
            if (msg != null && !msg.contains("no Qobuz id")) notice = msg
            bump()
        }
    }

    // ── long jobs ────────────────────────────────────────────────────────────

    fun syncLibrary() {
        if (busy != null) return
        busy = "Reading your saved music from Qobuz…"
        viewModelScope.launch {
            val r = repo.syncLibrary()
            busy = null
            notice = r.fold(
                { n -> "Library synced: $n recordings" },
                { e -> "Could not sync: ${e.message}" }
            )
            refresh()
            if (r.isSuccess) discoverInBackground()
        }
    }

    fun discover() {
        if (busy != null) return
        if (!repo.isSignedIn) {
            notice = "Sign in first — discovery pulls new releases from Qobuz."
            return
        }
        busy = "Asking Qobuz for records like the ones you play…"
        viewModelScope.launch {
            val albumJob = repo.discover()
            busy = null
            notice = albumJob.fold(
                { n -> "Found $n new records; the taste engine re-ranked them" },
                { e -> "Discovery stopped: ${e.message}" }
            )
            refresh()
        }
    }

    fun updateStretch(v: Float) {
        exploration = v
        viewModelScope.launch(Dispatchers.Default) {
            repo.refreshSuggestions(v)
            withContext(Dispatchers.Main) { version++ }
        }
    }

    // ── the engine's settings and templates ──────────────────────────────────

    /** A setting changed by hand is kept on disk at once and applied to the next
     *  batch, so the app opens on the way of listening last chosen. */
    fun setTuning(t: Tuning) {
        val s = repo.store.settings()
        repo.store.saveSettings(s.copy(tuning = t, active = ""))
        exploration = t.share()
        viewModelScope.launch(Dispatchers.Default) {
            repo.reRank()
            withContext(Dispatchers.Main) { version++ }
        }
    }

    /** Enable or disable external music metadata (MusicBrainz & ListenBrainz).
     *  Turning it off removes those signals immediately and re-ranks shelves. */
    fun setExternalMetadata(enabled: Boolean) {
        if (!enabled) {
            metaBrainzJob?.cancel()
            metaBrainzJob = null
        }
        viewModelScope.launch(Dispatchers.Default) {
            repo.setExternalMetadataEnabled(enabled)
            withContext(Dispatchers.Main) {
                notice = if (enabled) {
                    "External music metadata (MusicBrainz & ListenBrainz) enabled."
                } else {
                    "External music metadata disabled — MusicBrainz & ListenBrainz signals removed."
                }
                version++
                if (enabled) scheduleMetaBrainzTrickle()
            }
        }
    }

    fun applyTemplate(name: String) {
        val s = repo.store.settings()
        val next = repo.store.settingsStore.apply(s, name)
        if (next === s) {
            notice = "There is no template called \"$name\"."
            return
        }
        repo.store.saveSettings(next)
        exploration = next.tuning.share()
        notice = "Using \"$name\" — the next batch follows it."
        viewModelScope.launch(Dispatchers.Default) {
            repo.reRank()
            withContext(Dispatchers.Main) { version++ }
        }
    }

    /** Keeps the settings in use right now under a name. False when there was no
     *  name to keep them under. */
    fun saveCurrentAs(name: String, note: String): Boolean {
        if (name.trim().isEmpty()) {
            notice = "Give the template a name first."
            return false
        }
        val s = repo.store.settings()
        repo.store.saveSettings(repo.store.settingsStore.saveCurrentAs(s, name, note))
        notice = "Saved as \"${name.trim()}\"."
        version++
        return true
    }

    fun deleteTemplate(name: String) {
        val s = repo.store.settings()
        repo.store.saveSettings(repo.store.settingsStore.remove(s, name))
        notice = "\"$name\" removed."
        version++
    }

    /** The small JSON file one template travels as. */
    fun templateText(name: String): String {
        val s = repo.store.settings()
        val t = s.template(name)
            ?: return repo.store.settingsStore.exportBundle(s.tuning, s.active.ifBlank { "Current" }, "")
        return repo.store.settingsStore.exportBundle(t.tuning, t.name, t.note)
    }

    fun exportTemplate(name: String) {
        pendingExport = templateText(name)
        notice = "Choose where to put the template file."
    }

    /** Reads a shared template back in, keeping it beside the ones already here. */
    fun importTemplate(text: String): Boolean {
        if (text.isBlank()) {
            notice = "Nothing to read in — paste a template or pick a file."
            return false
        }
        val result = repo.store.settingsStore.importBundle(text)
        val t = result.getOrNull()
        if (t == null) {
            notice = "That does not read as a template: ${result.exceptionOrNull()?.message}"
            return false
        }
        val s = repo.store.settings()
        val rest = s.templates.filterNot { it.name.equals(t.name, ignoreCase = true) }
        repo.store.saveSettings(s.copy(templates = rest + t))
        notice = "\"${t.name}\" read in — tap Use to apply it."
        version++
        return true
    }

    fun notify(message: String) {
        notice = message
    }

    // ── sign-in ──────────────────────────────────────────────────────────────

    fun startSignIn() {
        signInError = null
        busy = "Reading Qobuz's sign-in settings…"
        viewModelScope.launch {
            val creds = withContext(Dispatchers.IO) { runCatching { repo.credentials() }.getOrNull() }
            busy = null
            if (creds == null) {
                signInError = "Could not read the Qobuz player settings."
                return@launch
            }
            val state = randomState()
            pendingState = state
            pendingCreds = creds
            signInUrl = OAuth.authorizeUrl(creds.appId, REDIRECT_URI, state)
            route = Route.SignIn
        }
    }

    /** Finish a sign-in from an address instead of from a URL callback: the
     *  pasted link, or the redirect the WebView could not follow. */
    fun completeFromAddress(raw: String) {
        val r = OAuth.parseRedirect(raw)
        if (r == null) {
            signInError = "That address has no sign-in code in it — copy the whole " +
                "address the browser ends on, once Qobuz has sent you back."
            return
        }
        if (r.error != null) {
            signInError = "Qobuz refused the sign-in: ${r.error}"
            return
        }
        val code = r.code
        if (code.isNullOrBlank()) {
            signInError = "That address carried no code — Qobuz appends one as ?code=…"
            return
        }
        completeSignIn(code, r.state)
    }

    fun completeSignIn(code: String, state: String?) {
        if (state != null && pendingState != null && state != pendingState) {
            signInError = "The redirect's state did not match this sign-in."
            return
        }
        if (code.isBlank()) {
            signInError = "Qobuz sent no code back."
            return
        }
        busy = "Signing in…"
        viewModelScope.launch {
            val creds = pendingCreds ?: withContext(Dispatchers.IO) { repo.credentials() }
            val result = withContext(Dispatchers.IO) {
                runCatching { OAuth.exchange(creds.appId, creds.privateKey, code) }
            }
            result.onSuccess { (token, userId) ->
                repo.store.saveSession(
                    token = token,
                    appId = creds.appId,
                    appSecret = creds.appSecret,
                    privateKey = creds.privateKey,
                    signingSecret = creds.signingSecrets.firstOrNull().orEmpty(),
                    name = "",
                    plan = "",
                    userId = userId.orEmpty()
                )
                signInUrl = null
                route = Route.Main
                busy = "Reading your Qobuz profile…"
                withContext(Dispatchers.IO) {
                    runCatching {
                        val api = repo.api()
                        if (api != null) {
                            val (name, _, plan) = api.account()
                            repo.store.displayName = name
                            repo.store.plan = plan.orEmpty()
                        }
                    }
                }
                val synced = withContext(Dispatchers.IO) { repo.syncLibrary() }
                busy = null
                notice = synced.fold(
                    { n -> "Signed in${if (repo.store.displayName.isNotBlank()) " as ${repo.store.displayName}" else ""} — $n recordings" },
                    { e -> "Signed in, but the library did not load: ${e.message}" }
                )
                refresh()
                // a fresh sign-in (a reinstall) has no Qobuz pull yet: start one
                // now rather than at the next start (report of 2026-12-20)
                if (synced.isSuccess) discoverInBackground()
            }.onFailure { e ->
                busy = null
                signInError = e.message
            }
        }
    }

    /** Fallback for a phone where the browser round-trip is awkward: paste a
     *  token minted elsewhere on the same account. */
    fun useExistingToken(token: String) {
        val t = token.trim()
        if (t.length < 20) {
            signInError = "That does not look like a Qobuz token."
            return
        }
        busy = "Checking the token…"
        viewModelScope.launch {
            val creds = withContext(Dispatchers.IO) { runCatching { repo.credentials() }.getOrNull() }
            if (creds == null) {
                busy = null
                signInError = "Could not read the Qobuz player settings."
                return@launch
            }
            repo.store.saveSession(
                t, creds.appId, creds.appSecret, creds.privateKey,
                creds.signingSecrets.firstOrNull().orEmpty(), "", "", ""
            )
            val ok = withContext(Dispatchers.IO) {
                runCatching {
                    val api = repo.api() ?: error("client could not be built")
                    val (name, _, plan) = api.account()
                    repo.store.displayName = name
                    repo.store.plan = plan.orEmpty()
                }
            }
            if (ok.isFailure) {
                repo.store.clearSession()
                busy = null
                signInError = "Qobuz refused that token: ${ok.exceptionOrNull()?.message}"
                return@launch
            }
            val synced = withContext(Dispatchers.IO) { repo.syncLibrary() }
            busy = null
            route = Route.Main
            notice = synced.fold({ n -> "Signed in — $n recordings" }, { e -> "Signed in; library: ${e.message}" })
            refresh()
            if (synced.isSuccess) discoverInBackground()
        }
    }

    fun signOut() {
        repo.signOut()
        notice = "Signed out — the sample library is back"
        refresh()
    }

    private fun randomState(): String {
        val bytes = ByteArray(8)
        java.security.SecureRandom().nextBytes(bytes)
        return bytes.joinToString("") { "%02x".format(it) }
    }

    override fun onCleared() {
        playback.release()
        super.onCleared()
    }

    companion object {
        const val REDIRECT_URI = "resonance://oauth"
    }
}

/** The account's display name, kept out of [AppModel] so a screen can print it
 *  without reaching into the store. */
fun AppModel.displayName(): String =
    repo.store.displayName.ifBlank { repo.store.userId.ifBlank { "" } }

fun qobuzApiFor(repo: Repository): QobuzApi? = repo.api()

/** What the notice says once a play's Undo has put the queue back. */
internal const val PLAY_UNDONE = "Undone \u2014 the queue is back as it was."

/**
 * The one action a notice can carry, drawn as a text button inside it (Undo,
 * after Replace suggestion and after a play from the album shelf,
 * [AppModel.playUndoably]). It belongs to the [notice] text it was made with:
 * the shell shows it only while that exact notice is up, so any later notice —
 * every other `notice = …` in this model — drops it without having to know it
 * exists, and a dismissed or timed-out notice takes it away with it.
 */
class NoticeAction(val notice: String, val label: String, val run: () -> Unit)

/**
 * What the notice says after Replace suggestion on [title] (album [key]), from
 * the album shelf's keys [before] and [after] the shelf was ranked again.
 *
 * It used to be "“X” waved away — another suggestion takes its place" every
 * time. Both halves were wrong: "waved away" named the swipe-off gesture that
 * went on 2026-11-13 (FEATURES.md row 40), and when the shelf had nothing left
 * to offer nothing took the record's place — the wheel simply had one record
 * fewer. So it says the button's own word, and which of the two happened *where
 * the record was shown*: something took its place when a record is now shown
 * there that was not before — on the wheel (the top [ALBUM_DIAL_SIZE] of the
 * shelf; `Screens.kt` hands the wheel `albumPicks.take(ALBUM_DIAL_SIZE)`) for a
 * record that was on it, where the next release on the shelf moving up counts,
 * as that is what the person sees; on the whole shelf for a card further down.
 * An empty shelf (the sample library ranks no whole release) has nothing to
 * offer, and says so.
 *
 * Added in the dial UX round of 2026-12-15 (Thomas: "improve it as such; its UX
 * is not very good at the moment"), with the Undo the notice now carries.
 */
internal fun replacedNotice(title: String, key: Int, before: List<Int>, after: List<Int>): String {
    val window = if (key in before.take(ALBUM_DIAL_SIZE)) ALBUM_DIAL_SIZE else Int.MAX_VALUE
    val wasShown = before.take(window).toSet()
    val filled = after.take(window).any { it !in wasShown }
    return if (filled) "“$title” replaced — another suggestion takes its place"
    else "“$title” replaced — no other suggestion yet"
}
