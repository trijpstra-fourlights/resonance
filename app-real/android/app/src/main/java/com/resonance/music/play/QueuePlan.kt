package com.resonance.music.play

/**
 * What the player is handed when a queue is built: one row per track, each row
 * carrying **this app's own address for the track**, never a signed Qobuz
 * address.
 *
 * This is one half of the fix for the reported failure — *"playback on android
 * is broken, nothing plays, keeps buffering or stops buffering but nothing
 * plays."* Reproduced on the emulator with the account signed in: a play of the
 * hundred-track For-you page opened a hundred connections to `www.qobuz.com`
 * before the first note (a hundred threads named after the host in the app's own
 * process), the player sat at state `NONE` for over a minute, then the buffering
 * arc went away and nothing had played; a play of a single release (a small
 * queue) started after 21 seconds. The queue was being signed while it was being
 * built, and any row whose signing threw was passed to the player with **no
 * address at all**, silently.
 *
 * So the queue costs no network here: [rows] takes the address function as an
 * argument and the one the player uses is [TrackUri.of], which is pure text. The
 * signing call happens later, for one track at a time, when the player opens
 * that track ([MediaResolver]). A track that cannot be signed then fails as one
 * track — said out loud on the screen — instead of taking the other ninety-nine
 * down with it.
 */
object QueuePlan {

    /** The prefix a queue row's media id carries, so a row is recognisably a
     *  track of this app rather than anything else in the tree. */
    const val TRACK_PREFIX = "track:"

    /** One row: which track, and the address the player will be given for it. */
    data class Row(val qid: String, val mediaId: String, val uri: String)

    /** The media id of a track's row. */
    fun mediaId(qid: String): String = TRACK_PREFIX + qid

    /** The Qobuz track id back out of a media id. */
    fun qidOf(mediaId: String): String = mediaId.removePrefix(TRACK_PREFIX)

    /**
     * One row per track at the chosen quality, built **without asking Qobuz
     * anything**. [address] exists so the rule can be watched by a test; the
     * player uses the default, which is the app's own address for the track.
     */
    fun rows(
        qids: List<String>,
        formatId: Int = TrackUri.DEFAULT_FORMAT,
        address: (qid: String, formatId: Int) -> String = { qid, fmt -> TrackUri.of(qid, fmt) }
    ): List<Row> = qids.map { qid ->
        Row(qid = qid, mediaId = mediaId(qid), uri = address(qid, formatId))
    }
}
