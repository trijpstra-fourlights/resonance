package com.resonance.music.play

import android.app.PendingIntent
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.view.KeyEvent
import androidx.core.content.IntentCompat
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
import android.os.Bundle
import androidx.media3.session.CommandButton
import androidx.media3.session.LibraryResult
import androidx.media3.session.MediaConstants
import androidx.media3.session.MediaLibraryService
import androidx.media3.session.MediaSession
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionError
import androidx.media3.session.SessionResult
import com.resonance.music.R
import com.google.common.collect.ImmutableList
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.resonance.music.MainActivity
import com.resonance.music.data.Repository
import com.resonance.music.data.Store
import com.resonance.music.model.Kind
import com.resonance.music.model.PlaySource
import com.resonance.music.model.Song
import com.resonance.music.update.UpdateSchedule
import com.resonance.music.update.Updater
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

    /** The list each track the car has been shown belongs to, so a track
     *  pressed in the car is queued with the rest of that list and the
     *  dashboard can skip to the next and previous one (`CarQueue`). */
    private val carQueue = CarQueue<MediaItem>()

    // ── what was heard of the item that is playing ──────────────────────────
    //
    // A play's outcome (completed / partial / skipped, the shared engine's
    // `classifyListen`) needs how far the person got into the track *that just
    // ended*. `onMediaItemTransition` arrives after the player has already
    // moved on, so `player.currentPosition` there is the **new** item's — the
    // old code read it, and nearly every row said `completed = false`; a skip
    // could not be seen at all (found 2026-12-14, for the person's report:
    // "as few skips as possible"). So the furthest position and the duration
    // of [lastMediaId] are kept here: refreshed every [SNAPSHOT_MS] by
    // [snapshotTick], and taken exactly from `onPositionDiscontinuity`'s old
    // position on a skip, a seek or an automatic move to the next track.

    /** The furthest point reached in [lastMediaId], in ms. */
    private var heardMs = 0L

    /** [lastMediaId]'s duration as the player knows it, in ms; 0 = unknown. */
    private var durationMs = 0L

    /** Where [lastMediaId]'s play came from, asked of the repository when the
     *  item **started** (`Repository.sourceOf`) and kept for its outcome. Read
     *  at the outcome instead, a new queue started in the meantime — which ends
     *  the taste queue before the player moves on — filed the taste-playlist
     *  play that was running as a library play (review of 2026-12-14). */
    private var lastSource: PlaySource = PlaySource.LIBRARY

    /** [lastMediaId]'s outcome is already written (the queue ended on it), so
     *  the next transition must not write it again. */
    private var outcomeWritten = false

    private val ticker = Handler(Looper.getMainLooper())

    private val snapshotTick = object : Runnable {
        override fun run() {
            snapshot()
            ticker.postDelayed(this, SNAPSHOT_MS)
        }
    }

    /** Read the player's position and duration into the snapshot, while the
     *  item playing is still [lastMediaId]. */
    private fun snapshot() {
        if (player.currentMediaItem?.mediaId != lastMediaId) return
        val pos = player.currentPosition
        if (pos > heardMs) heardMs = pos
        val d = player.duration
        if (d != C.TIME_UNSET && d > 0) durationMs = d
    }

    /** Write [lastMediaId]'s outcome (once). The duration is the player's own
     *  when it knew one, else the catalogue's. */
    private fun writeOutcome() {
        val previous = lastMediaId ?: return
        if (outcomeWritten || !previous.startsWith(TRACK_PREFIX)) return
        outcomeWritten = true
        val qid = previous.removePrefix(TRACK_PREFIX)
        val durationS = if (durationMs > 0) (durationMs / 1000).toInt() else (repo.songByQid(qid)?.durationS ?: 0)
        repo.recordListen(qid, (heardMs / 1000).toInt(), durationS, lastSource)
    }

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
            // the car's (and a headset's) jump back and forward: ten seconds
            // each way, the size the person names them by ("+10 / -10",
            // 2026-12-15) and the size the car's own buttons draw — the
            // player's defaults were 5 s back and 15 s forward
            .setSeekBackIncrementMs(SEEK_STEP_MS)
            .setSeekForwardIncrementMs(SEEK_STEP_MS)
            .build()

        // The player is allocated at the original's default gain and the saved
        // gain applied over it (nativeInit @ 0x49cc, nativeSetGain @ 0x60f4).
        player.volume = Gain.apply(Store(this).gain)

        player.addListener(object : Player.Listener {
            /** The exact point the old item was left at — a skip to the next
             *  track, a seek, or the automatic move at its end (where the old
             *  position is the end of the track). */
            override fun onPositionDiscontinuity(
                oldPosition: Player.PositionInfo,
                newPosition: Player.PositionInfo,
                reason: Int
            ) {
                // the queue had ended on this item and it is played again from
                // the top: a new play of it begins
                if (outcomeWritten && newPosition.mediaItem?.mediaId == lastMediaId &&
                    newPosition.positionMs < SNAPSHOT_MS
                ) {
                    outcomeWritten = false
                    heardMs = 0L
                    return
                }
                if (oldPosition.mediaItem?.mediaId == lastMediaId && oldPosition.positionMs > heardMs) {
                    heardMs = oldPosition.positionMs
                }
            }

            /** The player moved on: what was heard of the item it left is its
             *  outcome, classified by the shared engine and written onto the
             *  play log (`Repository.recordListen`). The source is the taste
             *  surface's when the item was queued from one. */
            override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
                writeOutcome()
                lastMediaId = mediaItem?.mediaId
                lastSource = mediaItem?.mediaId
                    ?.takeIf { it.startsWith(TRACK_PREFIX) }
                    ?.let { repo.sourceOf(it.removePrefix(TRACK_PREFIX)) }
                    ?: PlaySource.LIBRARY
                heardMs = 0L
                durationMs = 0L
                outcomeWritten = false
                snapshot()
            }

            /** The updater does not install itself while music plays, nor
             *  shortly after it stopped (`UpdatePolicy.quietEnough`). */
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                Updater.notePlaying(isPlaying)
            }

            /** The queue ran out on its last item: no transition follows, so
             *  that item's play is written here — heard to its end. */
            override fun onPlaybackStateChanged(playbackState: Int) {
                if (playbackState == Player.STATE_ENDED) {
                    snapshot()
                    if (durationMs > heardMs) heardMs = durationMs
                    writeOutcome()
                }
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
            .setCustomLayout(seekButtons())
            .build()
        // Set on the built session, not on the builder: in Media3 1.4.1 only
        // `MediaSession.setSessionExtras` reaches the platform session's
        // extras (through the legacy stub's broadcast callback,
        // `MediaSessionCompat.setExtras`), and those extras are what Android
        // Auto reads. See [skipSlotsReserved].
        session.setSessionExtras(skipSlotsReserved())

        ticker.post(snapshotTick)
        // The app updates itself in the background (update/Updater.kt); a car
        // or a headset may start only this service, never the activity.
        UpdateSchedule.ensure(this)
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaLibrarySession = session

    /** Runs a callback body off the main thread; Media3's futures take a Callable,
     *  which is what keeps the browse tree from blocking the UI while a signed
     *  stream URL is fetched. */
    private fun <T> bg(block: () -> T): ListenableFuture<T> = Futures.submit(Callable { block() }, io)

    override fun onDestroy() {
        ticker.removeCallbacks(snapshotTick)
        Updater.notePlaying(false)
        // the service is going away with a track loaded: that play ends here
        runCatching {
            snapshot()
            writeOutcome()
        }
        session.release()
        player.release()
        io.shutdownNow()
        super.onDestroy()
    }

    // ── the car's ±10 s buttons ─────────────────────────────────────────────
    //
    // Android Auto draws its transport row from the platform session: the
    // standard actions in its `PlaybackState`, the custom actions after them,
    // and the session extras. Its rules (developer.android.com, "Enable
    // playback controls" for cars): the two places beside play belong to
    // previous / next track; when either is missing, custom actions fill
    // those places; custom actions must not repeat a standard one.
    //
    // The person saw play/pause and the two jumps only, never the skips. Three
    // things together keep the skips in their places and the jumps beside
    // them, each once:
    //
    //  1. a track pressed in the car plays with its list (`CarQueue`), so
    //     there is a next and a previous track to skip to;
    //  2. both skip places are reserved in the session extras
    //     ([skipSlotsReserved]), so even a lone or last track (no next item)
    //     cannot let a jump button slide into the next-track place;
    //  3. the jumps reach the car only as the two buttons below (custom
    //     actions with the standard ±10 icons), not also as the platform's
    //     REWIND / FAST_FORWARD: those are taken away from the system's media
    //     controls only (`LibraryCallback.onConnect`, [systemPlayerCommands]).
    //
    // Nothing is taken away from the person: the jumps stay on the dashboard
    // as these two buttons, the phone's own player keeps every command, and a
    // headset's, a steering wheel's or a car stereo's rewind / fast-forward
    // key still jumps ten seconds. Media3 runs those keys as the very
    // controller that lost the jumps in 3., so they are answered before its
    // grant is checked (`LibraryCallback.onMediaButtonEvent`).

    /** The two jump buttons. Each names the standard Media3 icon (so a host
     *  that draws its own icon set, Android Auto among them, is told what the
     *  button is through `EXTRAS_KEY_COMMAND_BUTTON_ICON_COMPAT`) and keeps
     *  the app's own vector as the drawn icon for a host that does not. */
    private fun seekButtons(): List<CommandButton> = listOf(
        CommandButton.Builder(CommandButton.ICON_SKIP_BACK_10)
            .setDisplayName("Back 10 seconds")
            .setCustomIconResId(R.drawable.ic_car_replay_10)
            .setSessionCommand(SessionCommand(SEEK_BACK_COMMAND, Bundle.EMPTY))
            .build(),
        CommandButton.Builder(CommandButton.ICON_SKIP_FORWARD_10)
            .setDisplayName("Forward 10 seconds")
            .setCustomIconResId(R.drawable.ic_car_forward_10)
            .setSessionCommand(SessionCommand(SEEK_FORWARD_COMMAND, Bundle.EMPTY))
            .build(),
    )

    /** Session extras that keep the places beside play for previous and
     *  next track at all times (`MediaConstants.EXTRAS_KEY_SLOT_RESERVATION_*`,
     *  the platform keys `android.media.playback.ALWAYS_RESERVE_SPACE_FOR.
     *  ACTION_SKIP_TO_PREVIOUS` / `…_NEXT`). Without them a car gives an
     *  unused skip place to a custom action. */
    private fun skipSlotsReserved(): Bundle = Bundle().apply {
        putBoolean(MediaConstants.EXTRAS_KEY_SLOT_RESERVATION_SEEK_TO_PREV, true)
        putBoolean(MediaConstants.EXTRAS_KEY_SLOT_RESERVATION_SEEK_TO_NEXT, true)
    }

    private inner class LibraryCallback : MediaLibrarySession.Callback {

        /** Every controller may use the two jump buttons.
         *
         *  The system's media controls (Media3's media notification
         *  controller) also lose the player's own jump commands. Media3 1.4.1
         *  builds the platform session's `PlaybackState` from that one
         *  controller's commands (`MediaSessionImpl.onConnectOnHandler` →
         *  `setAvailableFrameworkControllerCommands`; `PlayerWrapper` maps
         *  `COMMAND_SEEK_BACK` / `_FORWARD` to `ACTION_REWIND` /
         *  `ACTION_FAST_FORWARD`), and that state is what Android Auto, the
         *  notification and the lock screen draw. Without the two there, the
         *  jumps reach them only once, as the custom buttons, whose handler
         *  ([onCustomCommand]) calls the player directly and so still works.
         *  Every other controller — the phone's own player first, and any
         *  platform `MediaController` whose `transportControls.rewind()` /
         *  `fastForward()` Media3 checks against that caller's own grant —
         *  keeps the full default set. Media keys are the exception: Media3
         *  runs them as this notification controller, so the two jump keys
         *  are answered in [onMediaButtonEvent] before its grant applies. */
        override fun onConnect(
            session: MediaSession,
            controller: MediaSession.ControllerInfo
        ): MediaSession.ConnectionResult {
            val commands = MediaSession.ConnectionResult.DEFAULT_SESSION_AND_LIBRARY_COMMANDS.buildUpon()
                .add(SessionCommand(SEEK_BACK_COMMAND, Bundle.EMPTY))
                .add(SessionCommand(SEEK_FORWARD_COMMAND, Bundle.EMPTY))
                .build()
            val result = MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                .setAvailableSessionCommands(commands)
            if (session.isMediaNotificationController(controller)) {
                result.setAvailablePlayerCommands(systemPlayerCommands())
            }
            return result.build()
        }

        override fun onCustomCommand(
            session: MediaSession,
            controller: MediaSession.ControllerInfo,
            customCommand: SessionCommand,
            args: Bundle
        ): ListenableFuture<SessionResult> {
            when (customCommand.customAction) {
                SEEK_BACK_COMMAND -> session.player.seekBack()
                SEEK_FORWARD_COMMAND -> session.player.seekForward()
                else -> return Futures.immediateFuture(SessionResult(SessionError.ERROR_NOT_SUPPORTED))
            }
            return Futures.immediateFuture(SessionResult(SessionResult.RESULT_SUCCESS))
        }

        /** A hardware media key's jump back or forward — a wired or
         *  Bluetooth headset, a steering-wheel button, a car stereo's AVRCP
         *  pass-through (`KEYCODE_MEDIA_REWIND` / `KEYCODE_MEDIA_FAST_FORWARD`)
         *  — jumps [SEEK_STEP_MS], one jump per press.
         *
         *  Media3 1.4.1 runs every media key as the media notification
         *  controller, whoever sent it (`MediaSessionImpl.onMediaButtonEvent`
         *  → `applyMediaButtonKeyEvent` → `seekBackForControllerInfo(
         *  getMediaNotificationControllerInfo(), …)`), and that controller no
         *  longer has `COMMAND_SEEK_BACK` / `_FORWARD` ([onConnect]), so
         *  Media3's own handling would refuse the two keys (permission
         *  denied; the verifier's finding on the first version of this
         *  change). This callback runs first — Media3 calls it for a key's
         *  `ACTION_DOWN` only, before `applyMediaButtonKeyEvent`, on both
         *  routes a key takes (the platform session's `onMediaButton` and the
         *  media-button receiver's `onStartCommand`) — and answers the two
         *  keys itself, by the same rule Media3 applies to the player: only
         *  when the player offers the jump (a seekable track). Every other key
         *  (play / pause, next / previous, stop) is left to Media3. */
        override fun onMediaButtonEvent(
            session: MediaSession,
            controllerInfo: MediaSession.ControllerInfo,
            intent: Intent
        ): Boolean {
            val key = mediaKeyOf(intent) ?: return false
            if (key.action != KeyEvent.ACTION_DOWN) return false
            val player = session.player
            when (key.keyCode) {
                KeyEvent.KEYCODE_MEDIA_REWIND ->
                    if (player.isCommandAvailable(Player.COMMAND_SEEK_BACK)) player.seekBack() else return false
                KeyEvent.KEYCODE_MEDIA_FAST_FORWARD ->
                    if (player.isCommandAvailable(Player.COMMAND_SEEK_FORWARD)) player.seekForward() else return false
                else -> return false
            }
            return true
        }

        /** A car pressing one track: queue the list it was pressed in, from
         *  that track, so there is a next and a previous track to skip to
         *  (`CarQueue`; the person's report of 2026-12-15). The phone's
         *  own player (connected with [PHONE_UI_HINT]) always hands over a whole
         *  queue and is left as it asks. */
        override fun onSetMediaItems(
            mediaSession: MediaSession,
            controller: MediaSession.ControllerInfo,
            mediaItems: MutableList<MediaItem>,
            startIndex: Int,
            startPositionMs: Long
        ): ListenableFuture<MediaSession.MediaItemsWithStartPosition> {
            val fromElsewhere = !controller.connectionHints.getBoolean(PHONE_UI_HINT, false)
            val widened = if (fromElsewhere) carQueue.expand(mediaItems, startIndex) { it.mediaId } else null
            if (widened?.fromParent == null) {
                return super.onSetMediaItems(mediaSession, controller, mediaItems, startIndex, startPositionMs)
            }
            return bg {
                val rows = widened.rows.map { queued(it, it.mediaId) }
                // the same rule as a whole shelf pressed in the car: the
                // car's For You is the taste playlist, any other list is not
                if (widened.fromParent == FOR_YOU) {
                    repo.noteTasteQueue(rows.map { it.mediaId.removePrefix(TRACK_PREFIX) })
                } else {
                    repo.endTasteQueue()
                }
                MediaSession.MediaItemsWithStartPosition(rows, widened.startIndex, startPositionMs)
            }
        }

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
            carQueue.remember(parentId, all.filter { it.mediaId.startsWith(TRACK_PREFIX) }) { it.mediaId }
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
            val found = hits.mapNotNull { merged.getOrNull(it.id) }.map { mediaItem(it) }
            // a hit pressed in the car plays on into the other hits
            carQueue.remember(SEARCH_PREFIX + query, found) { it.mediaId }
            val songs = found
                .drop(page * pageSize)
                .take(pageSize.coerceIn(1, 30))
            LibraryResult.ofItemList(ImmutableList.copyOf(songs), params)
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
                    val tracks = childrenOf(item.mediaId).filter { it.mediaId.startsWith(TRACK_PREFIX) }
                    for (child in tracks) out.add(queued(child, child.mediaId))
                    // the car's "For You" is the taste playlist: its plays are
                    // logged as SUGGESTION plays, like the phone's For you page
                    if (item.mediaId == FOR_YOU) {
                        repo.noteTasteQueue(tracks.map { it.mediaId.removePrefix(TRACK_PREFIX) })
                    } else {
                        // any other shelf is not the taste playlist: its plays
                        // are library plays (review of 2026-12-14)
                        repo.endTasteQueue()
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
        /** Names a car search's answer as the list its hits came from; never
         *  a folder of the tree. */
        const val SEARCH_PREFIX = "search:"

        /** The session's own jump commands, drawn by a car beside its
         *  transport controls. */
        const val SEEK_BACK_COMMAND = "com.resonance.music.SEEK_BACK"
        const val SEEK_FORWARD_COMMAND = "com.resonance.music.SEEK_FORWARD"

        /** The connection hint the phone's own player connects with
         *  (`ui/Playback.kt`): its lone tracks are not widened to a list. */
        const val PHONE_UI_HINT = "com.resonance.music.PHONE_UI"

        /** How far one jump goes, back or forward (ms). */
        const val SEEK_STEP_MS = 10_000L

        /** The `KeyEvent` a media-button intent carries, if any. AndroidX's
         *  `IntentCompat` uses the typed `getParcelableExtra` only from API 34,
         *  where the API 33 platform bug in that call is fixed, and the
         *  untyped one on older releases. */
        fun mediaKeyOf(intent: Intent): KeyEvent? =
            if (intent.action != Intent.ACTION_MEDIA_BUTTON) null
            else IntentCompat.getParcelableExtra(intent, Intent.EXTRA_KEY_EVENT, KeyEvent::class.java)

        /** The player commands of the system's media controls: the default
         *  set without the player's own jumps, which reach those controls as
         *  the two custom buttons instead (`LibraryCallback.onConnect`). A
         *  media key runs as this controller too; its two jump keys are
         *  answered before this set is checked
         *  (`LibraryCallback.onMediaButtonEvent`). */
        fun systemPlayerCommands(): Player.Commands =
            MediaSession.ConnectionResult.DEFAULT_PLAYER_COMMANDS.buildUpon()
                .remove(Player.COMMAND_SEEK_BACK)
                .remove(Player.COMMAND_SEEK_FORWARD)
                .build()

        /** The same prefix the queue plan writes (`QueuePlan.TRACK_PREFIX`), so
         *  a row is recognisably a track on both sides of the session. */
        const val TRACK_PREFIX = QueuePlan.TRACK_PREFIX

        /** How often the heard position of the playing item is read (ms). A
         *  second is finer than any outcome boundary (`SKIP_EARLY_S` is 30). */
        const val SNAPSHOT_MS = 1_000L
    }
}