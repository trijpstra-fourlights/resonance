package com.resonance.music.ui

import android.content.ComponentName
import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.resonance.music.data.Store
import com.resonance.music.model.Song
import com.resonance.music.play.Gain
import com.resonance.music.play.PlaybackFault
import com.resonance.music.play.PlaybackService
import com.resonance.music.play.Stall

/**
 * The phone's window onto the one player. Both the screen and Android Auto talk
 * to the same [PlaybackService], so a track started in the car shows up in the
 * app and vice versa — and there is only ever one sound output.
 */
class Playback(private val context: Context) {

    /** Where the gain is kept between runs, as the desktop copy keeps its own. */
    private val store = Store(context)

    var controller: MediaController? by mutableStateOf(null)
        private set
    var connected by mutableStateOf(false)
        private set

    var currentTitle by mutableStateOf<String?>(null)
        private set
    var currentArtist by mutableStateOf("")
        private set
    var currentAlbum by mutableStateOf("")
        private set
    var currentCover by mutableStateOf<String?>(null)
        private set
    var currentQid by mutableStateOf<String?>(null)
        private set
    var isPlaying by mutableStateOf(false)
        private set
    /** Whether the player is waiting for data — the original's own
     *  `isBuffering` state (`tracking_player_issue_player_status_buffering`). A
     *  row or a button shows a turning arc while this is true, instead of a play
     *  icon that means nothing is happening. */
    var buffering by mutableStateOf(false)
        private set
    /** The whole queue, as the player holds it: what is playing and what is
     *  coming. The queue screen draws it, and the suggestion engine is told what
     *  is in it so it never offers those tracks back (`Lfr4;->a`). */
    var queue by mutableStateOf<List<MediaItem>>(emptyList())
        private set
    var currentIndex by mutableStateOf(0)
        private set
    var positionMs by mutableLongStateOf(0L)
        private set
    var durationMs by mutableLongStateOf(0L)
        private set
    var error by mutableStateOf<String?>(null)
        private set

    /** Why a track made no sound, in the person's own words — the reason the
     *  signing call gave (`play.PlaybackFault`) or the original's own stalled
     *  line (`play.Stall`). A track that never starts used to leave the app
     *  buffering, or leave the arc gone and nothing else, with no reason
     *  anywhere: that is the half of the report this state answers. */
    var fault by mutableStateOf<String?>(null)
        private set

    /** Where the track being watched had got to, and when it last moved, so a
     *  track that has started and then frozen can be told apart from one that is
     *  still loading. */
    private var lastPosition = 0L
    private var lastMoveAt = 0L
    private var watchedItem = -1

    /** The output gain, with the original's own rule applied (see [Gain]). */
    var gain by mutableStateOf(Gain.DEFAULT)
        private set

    private var future: com.google.common.util.concurrent.ListenableFuture<MediaController>? = null

    fun connect() {
        if (future != null) return
        val token = SessionToken(context, ComponentName(context, PlaybackService::class.java))
        // Says "this is the phone's own player" to the service: its screens
        // always hand over a whole queue, so a lone track from here is meant
        // to play alone. Anything else — a car above all — that hands over one
        // track gets the rest of its list with it (`PlaybackService.onSetMediaItems`).
        val f = MediaController.Builder(context, token)
            .setConnectionHints(android.os.Bundle().apply { putBoolean(PlaybackService.PHONE_UI_HINT, true) })
            .buildAsync()
        future = f
        f.addListener(
            {
                try {
                    val c = f.get()
                    controller = c
                    connected = true
                    c.addListener(object : Player.Listener {
                        override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
                            readItem(mediaItem)
                            readQueue()
                        }

                        override fun onIsPlayingChanged(playing: Boolean) {
                            isPlaying = playing
                        }

                        override fun onPlaybackStateChanged(state: Int) {
                            buffering = state == Player.STATE_BUFFERING
                            if (state == Player.STATE_READY) {
                                durationMs = c.duration.coerceAtLeast(0)
                                readItem(c.currentMediaItem)
                            }
                            if (state == Player.STATE_ENDED) {
                                isPlaying = false
                            }
                        }

                        override fun onTimelineChanged(timeline: androidx.media3.common.Timeline, reason: Int) {
                            readQueue()
                        }

                        override fun onPlayerError(e: androidx.media3.common.PlaybackException) {
                            error = e.message?.take(180)
                        }
                    })
                    readItem(c.currentMediaItem)
                    readQueue()
                    // the pipeline is allocated at the default gain and the
                    // person's own gain applied over it, exactly as the original
                    // module does (nativeInit 0x49cc, nativeSetGain 0x60f4)
                    setVolume(store.gain)
                } catch (e: Exception) {
                    error = e.message
                }
            },
            ContextCompat.getMainExecutor(context)
        )
    }

    private fun readItem(item: MediaItem?) {
        val meta = item?.mediaMetadata
        currentTitle = meta?.title?.toString()
        currentArtist = meta?.artist?.toString().orEmpty()
        currentAlbum = meta?.albumTitle?.toString().orEmpty()
        currentCover = meta?.artworkUri?.toString()
        currentQid = item?.mediaId?.removePrefix(PlaybackService.TRACK_PREFIX)
        durationMs = controller?.duration?.coerceAtLeast(0L) ?: 0L
    }

    /** Read the player's own queue back into the state the screens draw, and
     *  tell whoever is listening what is in it (the suggestion engine must not
     *  offer those tracks back — the original's own filter, `Lfr4;->a`). */
    private fun readQueue() {
        val c = controller ?: return
        val items = ArrayList<MediaItem>(c.mediaItemCount)
        for (i in 0 until c.mediaItemCount) items.add(c.getMediaItemAt(i))
        queue = items
        currentIndex = c.currentMediaItemIndex.coerceAtLeast(0)
        onQueueChanged?.invoke(items.mapNotNull { it.mediaId })
    }

    /** Told what the queue holds whenever it changes. The app turns the track
     *  ids into the engine's exclusions. */
    var onQueueChanged: ((List<String>) -> Unit)? = null

    /** One row of the queue as the player itself holds it: title, artist, album,
     *  cover and the Qobuz track id. Read off the media item, so a row is shown
     *  even when the track is not in the catalogue (a search hit added straight
     *  to the queue, say). */
    data class QueueRow(
        val qid: String,
        val title: String,
        val artist: String,
        val album: String,
        val cover: String?
    )

    fun rowAt(index: Int): QueueRow? {
        val item = queue.getOrNull(index) ?: return null
        val meta = item.mediaMetadata
        return QueueRow(
            qid = item.mediaId.removePrefix(PlaybackService.TRACK_PREFIX),
            title = meta.title?.toString().orEmpty(),
            artist = meta.artist?.toString().orEmpty(),
            album = meta.albumTitle?.toString().orEmpty(),
            cover = meta.artworkUri?.toString()
        )
    }

    /** The item one `Song` becomes: the media id carries the Qobuz track id, so
     *  the same track added twice is recognisably the same track. */
    fun itemFor(s: Song): MediaItem =
        MediaItem.Builder()
            .setMediaId(PlaybackService.TRACK_PREFIX + s.qid)
            .setMediaMetadata(
                MediaMetadata.Builder()
                    .setTitle(s.title)
                    .setArtist(s.artist)
                    .setAlbumTitle(s.album)
                    .apply { s.cover?.let { setArtworkUri(android.net.Uri.parse(it)) } }
                    .build()
            )
            .build()

    fun play(songs: List<Song>, startIndex: Int) {
        val c = controller ?: return
        if (songs.isEmpty()) return
        error = null
        // a fresh play starts with a clean slate: the last track's reason is not
        // this track's reason
        PlaybackFault.reset()
        fault = null
        val items = songs.map { itemFor(it) }
        c.setMediaItems(items, startIndex.coerceIn(0, items.lastIndex), 0L)
        c.prepare()
        c.play()
    }

    /**
     * What the player holds right now — every queued item, the one it is on,
     * how far into it, and whether it is meant to be playing — so a play can be
     * taken back ([restore]). Null before the player has connected.
     */
    fun snapshot(): QueueSnapshot? {
        val c = controller ?: return null
        val items = ArrayList<MediaItem>(c.mediaItemCount)
        for (i in 0 until c.mediaItemCount) items.add(c.getMediaItemAt(i))
        return QueueSnapshot(
            items = items,
            index = c.currentMediaItemIndex.coerceAtLeast(0),
            positionMs = c.currentPosition.coerceAtLeast(0L),
            playing = c.playWhenReady
        )
    }

    /**
     * Put back what [snapshot] read: the same items, on the same one, at the
     * same place, playing or paused as it was. An empty queue is put back as
     * an empty, stopped player, as Clear queue leaves it. The items go through
     * the service's `onAddMediaItems` again, which gives each its unsigned
     * `track:` address back, exactly as a fresh [play] would.
     */
    fun restore(s: QueueSnapshot) {
        val c = controller ?: return
        error = null
        PlaybackFault.reset()
        fault = null
        if (s.items.isEmpty()) {
            clearQueue()
            // stop() leaves playWhenReady set: the next queue would start by itself
            c.playWhenReady = s.playing
            return
        }
        c.setMediaItems(s.items, s.index.coerceIn(0, s.items.lastIndex), s.positionMs)
        c.prepare()
        c.playWhenReady = s.playing
        readQueue()
    }

    /** Jump straight to a place in the queue and play it — pressing a row on the
     *  queue screen, or clicking one in the open on the desktop copy. */
    fun jumpTo(index: Int) {
        val c = controller ?: return
        if (index !in 0 until c.mediaItemCount) return
        c.seekTo(index, 0L)
        c.play()
    }

    /** Move a queue row up (`-1`) or down (`+1`). The original drags a row to
     *  reorder it (`player_content_desc_drag` = "Drag queue item"); this is the
     *  same move, reachable with a thumb. */
    fun moveItem(index: Int, by: Int): Boolean {
        val c = controller ?: return false
        val to = index + by
        if (index !in 0 until c.mediaItemCount) return false
        if (to < 0 || to >= c.mediaItemCount) return false
        c.moveMediaItem(index, to)
        readQueue()
        return true
    }

    fun removeItem(index: Int): Boolean {
        val c = controller ?: return false
        if (index !in 0 until c.mediaItemCount) return false
        c.removeMediaItem(index)
        readQueue()
        return true
    }

    /** Empty the queue and stop — the original's own "Clear queue?", whose
     *  warning reads "This will empty your queue, stop playback, and close the
     *  player." */
    fun clearQueue() {
        val c = controller ?: return
        c.stop()
        c.clearMediaItems()
        readQueue()
    }

    /** Add to the end of the queue — the original's "Add to play queue"
     *  (`options_action_addToQueue`). */
    fun enqueue(songs: List<Song>): Int {
        val c = controller ?: return 0
        if (songs.isEmpty()) return 0
        c.addMediaItems(songs.map { itemFor(it) })
        readQueue()
        return songs.size
    }

    /** Put a track next, right after what is playing — the original's "Play
     *  next" (`options_action_readAfter`). */
    fun playNext(songs: List<Song>): Int {
        val c = controller ?: return 0
        if (songs.isEmpty()) return 0
        val at = if (c.mediaItemCount == 0) 0 else (c.currentMediaItemIndex + 1).coerceAtMost(c.mediaItemCount)
        c.addMediaItems(at, songs.map { itemFor(it) })
        readQueue()
        return songs.size
    }

    /** Where the track being played stands in the queue, if it is in it at all.
     *  The queue screen marks that row "Current", the original's own word
     *  (`player_queue_current_item`). */
    fun queuePosition(): Int? {
        val c = controller ?: return null
        val i = c.currentMediaItemIndex
        return if (i in 0 until c.mediaItemCount) i else null
    }

    fun toggle() {
        val c = controller ?: return
        if (c.isPlaying) c.pause() else c.play()
    }

    fun next() {
        controller?.seekToNextMediaItem()
    }

    fun previous() {
        val c = controller ?: return
        if (c.currentPosition > 4_000) c.seekTo(0) else c.seekToPreviousMediaItem()
    }

    fun seekTo(ms: Long) {
        controller?.seekTo(ms)
    }

    /** Sets the output gain through the original's own rule, keeps it, and shows
     *  what actually reached the sound card rather than what was asked for. */
    fun setVolume(v: Float) {
        val applied = Gain.apply(v)
        gain = applied
        store.gain = applied
        controller?.volume = applied
    }

    fun tick() {
        val c = controller ?: return
        positionMs = c.currentPosition.coerceAtLeast(0)
        durationMs = c.duration.coerceAtLeast(0)
        isPlaying = c.isPlaying
        watchForStall(c)
        // a track that is really making progress clears any reason left behind
        if (positionMs > 0) fault = null
        // the reason a track did not play, as the player itself wrote it
        PlaybackFault.reason()?.let { fault = it }
    }

    /**
     * The original's own stall rule, on the phone.
     *
     * The desktop copy has carried this since the report *"no sound — the audio
     * output stopped making progress"*; the phone never had it, which is why a
     * track that reached the player, stopped asking for data and made no sound
     * read on a phone as *"stops buffering but nothing plays"* — the arc went
     * away and nothing took its place.
     *
     * The numbers are the original's audio thread (`libusbaudio.so`,
     * `FUN_00105150` @ `0x5150`): 120 ms, lengthened to 500 ms once 300 buffers
     * have been reaped — `play/Stall.kt`. A track that *has started*
     * (`position > 0`) and has then moved no further for two windows is stalled;
     * a track that has not started yet is buffering, not stalled, and is left
     * alone. It is only read while the player says it is playing and is not
     * buffering, so a normal re-buffer is never reported as a stall.
     */
    private fun watchForStall(c: MediaController) {
        val now = android.os.SystemClock.elapsedRealtime()
        val position = c.currentPosition.coerceAtLeast(0)
        if (c.currentMediaItemIndex != watchedItem || position != lastPosition) {
            watchedItem = c.currentMediaItemIndex
            lastPosition = position
            lastMoveAt = now
            return
        }
        if (lastMoveAt == 0L) lastMoveAt = now
        val still = now - lastMoveAt
        if (c.isPlaying && !buffering &&
            Stall.isStalled(position, lastPosition, still, reaped = 0)
        ) {
            fault = Stall.line()
        }
    }

    fun release() {
        future?.let { MediaController.releaseFuture(it) }
        future = null
        controller = null
        connected = false
    }
}

/** The player's queue as [Playback.snapshot] read it, for [Playback.restore]. */
class QueueSnapshot(
    val items: List<MediaItem>,
    val index: Int,
    val positionMs: Long,
    val playing: Boolean
)
