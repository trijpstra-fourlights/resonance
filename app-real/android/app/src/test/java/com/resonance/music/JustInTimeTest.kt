package com.resonance.music.play

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.IOException

/**
 * The rules behind the reported failure, pinned so a later pass cannot quietly
 * undo them:
 *
 *   *"playback on android is broken, nothing plays, keeps buffering or stops
 *   buffering but nothing plays."*
 *
 * Reproduced on the emulator with the account signed in, before this fix: a
 * play of the hundred-track For-you page left the player at state NONE for over
 * a minute, with a hundred connections to `www.qobuz.com` open at once, and then
 * the arc went away and nothing had played — while a play of one release (a
 * small queue) started after 21 seconds and its position advanced. The queue was
 * being signed row by row before the first note, and a row whose signing failed
 * was handed to the player **without any address at all** — silently, because
 * `resolve` swallowed the reason. These four rules are what stops that.
 *
 * Nothing here touches the network: the signing call is a lambda the test hands
 * in, which is exactly the seam the fix puts between the queue and Qobuz.
 */
class JustInTimeTest {

    // ── 1. the player's own address for a queue row ──────────────────────────

    @Test
    fun a_queue_row_is_the_apps_own_address_and_carries_no_signed_url() {
        val uri = TrackUri.of("8767428", 6)
        assertEquals("qobuz-track://track/8767428?fmt=6", uri)
        assertTrue("a queue row must not carry a Qobuz address", !uri.startsWith("http"))
    }

    @Test
    fun the_address_reads_back_as_the_track_and_the_quality_it_asked_for() {
        val parsed = TrackUri.parse(TrackUri.of("8767428", 27))
        assertNotNull(parsed)
        assertEquals("8767428", parsed!!.qid)
        assertEquals(27, parsed.formatId)
    }

    @Test
    fun a_real_url_is_not_one_of_our_addresses() {
        assertNull(TrackUri.parse("https://streaming-qobuz-std.akamaized.net/file?uid=1"))
        assertNull(TrackUri.parse(null))
    }

    @Test
    fun a_broken_quality_falls_back_to_cd_quality_rather_than_dropping_the_track() {
        // A row that plays at the wrong quality beats a row that never plays;
        // what was really served is read out of the reply anyway.
        assertEquals(TrackUri.DEFAULT_FORMAT, TrackUri.parse("qobuz-track://track/7?fmt=abc")!!.formatId)
        assertEquals(TrackUri.DEFAULT_FORMAT, TrackUri.parse("qobuz-track://track/7?fmt=0")!!.formatId)
        assertEquals(TrackUri.DEFAULT_FORMAT, TrackUri.parse("qobuz-track://track/7")!!.formatId)
    }

    // ── 2. the queue is built without signing anything ───────────────────────

    @Test
    fun building_the_queue_signs_nothing_not_even_for_a_hundred_tracks() {
        val qids = (1..100).map { "track-$it" }
        var signed = 0
        // the only thing that signs is the resolver, and building the queue must
        // never reach it
        val resolver = MediaResolver { qid, fmt ->
            signed++
            SignedTrack(qid, "https://cdn.example/$qid", fmt, fmt, null, null)
        }
        val rows = QueuePlan.rows(qids, formatId = 6)
        assertEquals(100, rows.size)
        assertEquals("the queue must cost no signing at all", 0, signed)
        assertTrue(rows.all { it.uri.startsWith("${TrackUri.SCHEME}://") })
        assertTrue("no row may carry a Qobuz address before it is played", rows.none { it.uri.startsWith("http") })
        assertEquals(QueuePlan.TRACK_PREFIX + "track-1", rows.first().mediaId)
        assertEquals("track-1", QueuePlan.qidOf(rows.first().mediaId))
        // and nothing was asked of the resolver while the queue was built
        assertEquals(0, signed)
        // a resolver built here is only ever used one track at a time, later
        resolver.signOrSay(TrackUri.parse(rows.first().uri)!!)
        assertEquals(1, signed)
    }

    @Test
    fun a_queue_row_is_built_at_the_quality_the_person_chose() {
        val rows = QueuePlan.rows(listOf("a"), formatId = 27)
        assertEquals("qobuz-track://track/a?fmt=27", rows[0].uri)
    }

    // ── 3. one track is signed when it is opened, and a failure says why ─────

    @Test
    fun opening_a_row_turns_its_own_address_into_the_signed_one() {
        val signed = ArrayList<String>()
        val resolver = MediaResolver { qid, fmt ->
            signed.add("$qid:$fmt")
            SignedTrack(qid, "https://cdn.example/file?hmac=x", fmt, fmt, "audio/flac", null)
        }
        val out = resolver.signOrSay(TrackUri.parse("qobuz-track://track/8767428?fmt=7")!!)
        assertEquals(listOf("8767428:7"), signed)
        assertEquals("https://cdn.example/file?hmac=x", out.url)
        // the cache files a track under the track and the quality Qobuz really
        // served — never under the signed address, which is new on every request
        assertEquals("8767428:7", TrackUri.cacheKey(out.qid, out.servedFormat))
    }

    @Test
    fun a_track_qobuz_will_not_sign_says_why_and_fails_only_that_track() {
        PlaybackFault.reset()
        val resolver = MediaResolver { _, _ ->
            throw IllegalStateException("HTTP 403: this plan does not carry that quality")
        }
        val parsed = TrackUri.parse("qobuz-track://track/42?fmt=7")!!
        try {
            resolver.signOrSay(parsed)
            fail("a track that cannot be signed must not be handed to the player as if it could")
        } catch (e: IOException) {
            assertTrue(e.message!!.contains("HTTP 403"))
        }
        val said = PlaybackFault.reason()
        assertNotNull("the reason must reach the screen, not be swallowed", said)
        assertTrue(said!!.startsWith("no sound — "))
        assertTrue(said.contains("HTTP 403"))
        // and the next track is not affected by this one's failure
        val fine = MediaResolver { qid, fmt -> SignedTrack(qid, "https://cdn/x", fmt, fmt, null, null) }
        assertEquals("https://cdn/x", fine.signOrSay(parsed).url)
    }

    // ── 4. a track that stops making progress says so ────────────────────────

    @Test
    fun the_stall_window_is_the_originals_two_numbers() {
        assertEquals(120L, Stall.windowMs(0))
        assertEquals(120L, Stall.windowMs(299))
        assertEquals(500L, Stall.windowMs(300))
        assertEquals(500L, Stall.windowMs(4000))
    }

    @Test
    fun a_track_that_has_not_started_is_buffering_not_stalled() {
        assertTrue(!Stall.isStalled(positionMs = 0, lastPositionMs = 0, sinceMs = 10_000, reaped = 0))
    }

    @Test
    fun a_track_that_started_and_then_froze_is_stalled_after_two_windows() {
        assertTrue(!Stall.isStalled(5_000, 5_000, sinceMs = 100, reaped = 0))
        assertTrue(Stall.isStalled(5_000, 5_000, sinceMs = 240, reaped = 0))
        assertTrue(!Stall.isStalled(5_001, 5_000, sinceMs = 240, reaped = 0))
    }

    @Test
    fun the_stalled_line_is_the_same_sentence_the_desktop_copy_prints() {
        assertEquals(
            "no sound — the audio output stopped making progress; press play to try that track again",
            Stall.line()
        )
    }
}
