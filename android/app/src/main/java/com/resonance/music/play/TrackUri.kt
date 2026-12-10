package com.resonance.music.play

/**
 * The address a track has **inside this app's own player queue**.
 *
 * Nothing here is a Qobuz address: it is `qobuz-track://track/<id>?fmt=<quality>`,
 * the app's own placeholder for "the track with this id, at this quality". The
 * real, signed CDN address is fetched from Qobuz the moment the player opens the
 * track — see [MediaResolver].
 *
 * **Why this exists** (this is the fix for the reported failure: *"playback on
 * android is broken, nothing plays, keeps buffering or stops buffering but
 * nothing plays"*). The player used to sign a URL for **every row of the queue
 * before the first note**: pressing play on a For-you suggestion handed the
 * player its whole hundred-track page, and the service signed them one at a
 * time while the queue was being built, so the first track could not start until
 * the hundredth had been signed — and a row whose signing threw was handed over
 * with no address at all and no reason. Measured on the emulator with the
 * account signed in (2026-11-13): the hundred-track page left the player at
 * state `NONE` for over a minute with a hundred connections to `www.qobuz.com`
 * open at once, then the arc went away and nothing had played, while one release
 * (a small queue) started after 21 seconds.
 *
 * The original app never signs a page: it asks for a media file per track and
 * holds it in its own queue model. Its classes carry that shape —
 * `com.qobuz.android.data.remote.mediafile.dto.DashMediaFileDto` and
 * `com.qobuz.android.data.remote.track.dto.TrackFileUrlDto` (the answer for one
 * track), `com.qobuz.android.media.domain.model.player.state.queue.MediaQueueItem`
 * (the queue row), `androidx.media3.exoplayer.dash.DashMediaSource$Factory` and
 * `androidx.media3.datasource.cache.CacheDataSource` (the player and its stream
 * store) — all read out of the original's own `classes3.dex`.
 *
 * So the queue now carries this placeholder and costs no network at all, and the
 * signing call happens one track at a time, just in time.
 */
object TrackUri {

    /** The scheme of the app's own track addresses. */
    const val SCHEME = "qobuz-track"

    /** The quality the address asks for, as Qobuz's own `format_id`. */
    const val FORMAT_PARAM = "fmt"

    /** The quality a queue row asks for when it does not name one: CD-quality
     *  FLAC (`format_id` 6), the original's own streaming default. */
    const val DEFAULT_FORMAT = 6

    /** The address of one track at one quality. */
    fun of(qid: String, formatId: Int = DEFAULT_FORMAT): String =
        "$SCHEME://track/$qid?$FORMAT_PARAM=$formatId"

    /** A parsed address: which track, and which quality it asked for. */
    data class Parsed(val qid: String, val formatId: Int)

    /**
     * Read an address back. Returns null for anything that is not one of this
     * app's track addresses — a real signed URL, for instance, which must be
     * passed through untouched. A malformed quality falls back to
     * [DEFAULT_FORMAT] rather than dropping the track: a track that plays at the
     * wrong quality is better than a row that never plays, and the reply says
     * which quality was really served anyway.
     */
    fun parse(uri: String?): Parsed? {
        if (uri == null) return null
        if (!uri.startsWith("$SCHEME://")) return null
        val rest = uri.removePrefix("$SCHEME://")
        val qid = rest.substringAfter("track/", "").substringBefore('?').trim()
        if (qid.isEmpty()) return null
        val raw = rest.substringAfter("$FORMAT_PARAM=", "").takeWhile { it.isDigit() }
        val fmt = raw.toIntOrNull()?.takeIf { it > 0 } ?: DEFAULT_FORMAT
        return Parsed(qid, fmt)
    }

    /**
     * The key the audio cache files a track under: the track and the quality,
     * and **never the address**. Qobuz signs a fresh URL — with its own expiry —
     * for every request, so an address-keyed cache would never be a hit; and the
     * quality is part of the key so two qualities of one track are two files.
     */
    fun cacheKey(qid: String, formatId: Int): String = "$qid:$formatId"
}
