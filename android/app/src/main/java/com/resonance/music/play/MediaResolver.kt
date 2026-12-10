package com.resonance.music.play

import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.ResolvingDataSource
import java.io.IOException

/**
 * One signed piece of audio: the address Qobuz answered with, and what it says
 * about what it really served.
 */
data class SignedTrack(
    val qid: String,
    /** The signed CDN address — the one that must never be the cache key. */
    val url: String,
    /** The quality that was asked for. */
    val askedFormat: Int,
    /** The quality Qobuz actually served: asking for hi-res on a plan that does
     *  not carry it answers with CD quality and says so in `restrictions`. */
    val servedFormat: Int,
    val mimeType: String?,
    /** The reply's own restriction codes, joined for the screen — empty when
     *  Qobuz served exactly the quality that was asked for. */
    val restriction: String?
)

/**
 * **The fix for the reported failure.** The player's own address for a track
 * ([TrackUri]) is turned into a signed Qobuz address *at the moment the player
 * opens that track* — one track at a time, on the player's own loading thread.
 *
 * Media3 has this hook on purpose (`ResolvingDataSource` exists so a URI can be
 * resolved "just before opening it"), and it is what keeps the app from doing
 * what it used to do: signing every row of a hundred-track queue while the queue
 * was being built. Measured on the emulator (2026-11-13): that left the player
 * at state `NONE` for over a minute with a hundred connections to
 * `www.qobuz.com` open at once — that is what "keeps buffering but nothing
 * plays" was — and a row whose signing threw was handed to the player with no
 * address and no reason at all, which is what "stops buffering but nothing
 * plays" was.
 *
 * A failure here is *said*, not swallowed: the reason Qobuz gave is put where
 * the screen shows it ([PlaybackFault]) and is thrown on as an [IOException], so
 * the player reports it as an error for that one track instead of sitting on a
 * blank buffering arc.
 */
class MediaResolver(
    /** Sign one track at one quality. [Repository.streamSource] on the phone. */
    private val sign: (qid: String, formatId: Int) -> SignedTrack
) : ResolvingDataSource.Resolver {

    override fun resolveDataSpec(dataSpec: DataSpec): DataSpec {
        val parsed = TrackUri.parse(dataSpec.uri.toString())
            ?: return dataSpec // a real address: pass it through untouched
        val signed = signOrSay(parsed)
        // a track that got its address clears any reason left by an earlier one
        PlaybackFault.clear()
        return dataSpec.buildUpon()
            .setUri(signed.url)
            // The cache files the audio under the track and the quality, never
            // under the signed address: Qobuz signs a fresh one every time, so an
            // address-keyed cache could never be a hit. The key is the quality
            // Qobuz really served, which is the file that was really opened.
            .setKey(TrackUri.cacheKey(parsed.qid, signed.servedFormat))
            .build()
    }

    /**
     * Sign one track, **or say why not and fail**.
     *
     * This is the half of the resolver that can be checked without a device, and
     * the half the reported failure was missing: the old queue-building code
     * caught every exception and handed the player a row with no address, so the
     * person got silence with no reason anywhere. A failure here is recorded for
     * the screen ([PlaybackFault]) and thrown on as an [IOException], which
     * ExoPlayer reports as an error for **that one track** — the other rows of
     * the queue are untouched.
     */
    fun signOrSay(parsed: TrackUri.Parsed): SignedTrack {
        return try {
            sign(parsed.qid, parsed.formatId)
        } catch (e: Exception) {
            val why = e.message?.takeIf { it.isNotBlank() }
                ?: "Qobuz would not sign a stream address for this track"
            PlaybackFault.say(parsed.qid, why)
            throw IOException(why, e)
        }
    }
}

/**
 * What the player could not do, in the person's own words, so the screen can say
 * it. The service and the resolver write here; the player bar reads it. This is
 * the half of the reported failure that was silent: a track that never started
 * used to leave the app buffering, or leave the arc gone and nothing else.
 */
object PlaybackFault {

    @Volatile
    private var last: String? = null

    /** The reason a track did not play, if one is waiting to be shown. */
    fun reason(): String? = last

    /** Note why a track would not play. `track` is what the person pressed. */
    fun say(track: String?, why: String) {
        val what = track?.takeIf { it.isNotBlank() } ?: "this track"
        last = "no sound — $what: $why"
    }

    /** Note it with a track title instead of an id. */
    fun sayTitle(title: String?, why: String) {
        val what = title?.takeIf { it.isNotBlank() } ?: "this track"
        last = "no sound — $what: $why"
    }

    /** Taken by the screen once it has been shown. */
    fun clear() {
        last = null
    }

    /** For tests: forget everything. */
    fun reset() = clear()
}
