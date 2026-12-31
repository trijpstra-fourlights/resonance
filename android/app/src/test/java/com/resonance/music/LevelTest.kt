package com.resonance.music

import com.resonance.music.data.Brakes
import com.resonance.music.model.Catalog
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.play.SongCache
import com.resonance.music.taste.AUTOPLAY_LIMIT
import com.resonance.music.taste.EXCLUDE_QUEUED_TRACKS
import com.resonance.music.taste.EXCLUDE_SEED_TRACKS
import com.resonance.music.taste.LISTENED_WINDOW
import com.resonance.music.taste.Recommender
import com.resonance.music.taste.SUGGESTION_BATCH
import com.resonance.music.taste.SUGGESTION_LIMIT_HISTORY
import com.resonance.music.taste.SUGGESTION_LIMIT_MIX
import com.resonance.music.taste.SUGGESTION_PAGES_KEPT
import com.resonance.music.taste.TRACKS_TO_ANALYSE
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.Tuning
import com.resonance.music.taste.seedTrackIds
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Every copy states the same numbers, and the phone's own half of the suggestion
 * rules is pinned here so a later pass cannot quietly go back to the desktop
 * being the only copy that carries them.
 *
 * The person asked for exactly that on 2026-11-13: "bring the phone up to latest
 * version and make sure all builds always are at the latest version. All builds
 * should have feature parity always."
 *
 * The figures themselves are the original app's own, read out of its code: the
 * mixed page is `Ls6g;->c`'s `const/16 v6, 0x64` (100), the history-seeded
 * request — the one whose tracking name is "Autoplay" — is `Lcx8;->f`'s
 * `const/16 v6, 0x32` (50), the analysed window is that method's `-0x12c` (300)
 * and its five-entry tail, and the filter that drops what is already queued or
 * seeded is `Lfr4;->a`.
 */
class LevelTest {

    private fun catalog(n: Int = 40): Catalog {
        val c = Catalog()
        for (i in 1..n) {
            c.put(
                qid = i.toString(),
                title = "Track $i",
                // one artist per track, so the engine's own "at most 2 per
                // artist" cap does not decide how long a page can be
                artist = "Artist $i",
                album = "Album ${1 + i / 3}",
                label = "Label ${i % 3}",
                genre = if (i % 2 == 0) "Neo-Soul" else "Trip-Hop",
                year = 1990 + (i % 30),
                durationS = 200,
                plays = 10,
                hires = false,
                cover = null,
                inLibrary = true
            )
        }
        return c
    }

    private fun history(n: Int = 20, songs: Int = 40): List<PlayEvent> =
        (1..n).map {
            PlayEvent(it % songs + 1, it.toLong() * 60, completed = true, source = PlaySource.SUGGESTION)
        }

    @Test
    fun the_two_sizes_are_the_originals_own() {
        // Ls6g;->c const/16 v6, 0x64 — the mix behind the For you screen
        assertEquals(100, SUGGESTION_LIMIT_MIX)
        assertEquals(SUGGESTION_LIMIT_MIX, SUGGESTION_BATCH)
        // Lcx8;->f const/16 v6, 0x32 — the request it calls Autoplay
        assertEquals(50, SUGGESTION_LIMIT_HISTORY)
        assertEquals(SUGGESTION_LIMIT_HISTORY, AUTOPLAY_LIMIT)
        assertTrue("the page is bigger than the autoplay fill", SUGGESTION_BATCH > AUTOPLAY_LIMIT)
        assertEquals(5, TRACKS_TO_ANALYSE)
        assertEquals(300, LISTENED_WINDOW)
        assertEquals(8, SUGGESTION_PAGES_KEPT)
        assertTrue(EXCLUDE_QUEUED_TRACKS)
        assertTrue(EXCLUDE_SEED_TRACKS)
    }

    /** A page is the original's own hundred when the catalogue can fill it, and
     *  everything the catalogue holds when it cannot — never more. */
    @Test
    fun a_page_holds_the_originals_hundred() {
        val big = catalog(160)
        val h = history(20, 160)
        val picks = Recommender(big).suggest(TasteProfile.build(big, h), h, SUGGESTION_BATCH)
        assertEquals(SUGGESTION_BATCH, picks.size)

        val small = catalog(12)
        val hs = history(6, 12)
        val few = Recommender(small).suggest(TasteProfile.build(small, hs), hs, SUGGESTION_BATCH)
        assertTrue("a small catalogue at least offers what it has", few.isNotEmpty())
        assertTrue("never more than the batch", few.size <= SUGGESTION_BATCH)
        assertTrue("never more tracks than the catalogue holds", few.size <= small.size)
    }

    @Test
    fun the_seeds_are_the_five_youngest_distinct_tracks() {
        val h = listOf(
            PlayEvent(7, 5_000, completed = true, source = PlaySource.LIBRARY),
            PlayEvent(7, 4_000, completed = true, source = PlaySource.LIBRARY), // the same track, older
            PlayEvent(3, 300, completed = true, source = PlaySource.LIBRARY),
            PlayEvent(9, 200, completed = true, source = PlaySource.LIBRARY),
            PlayEvent(4, 100, completed = true, source = PlaySource.LIBRARY),
            PlayEvent(5, 50, completed = true, source = PlaySource.LIBRARY),
            PlayEvent(6, 10, completed = true, source = PlaySource.LIBRARY)
        )
        val seeds = seedTrackIds(h)
        assertEquals(TRACKS_TO_ANALYSE, seeds.size)
        // age counts seconds back, so the smallest ages are the youngest
        assertEquals(setOf(6, 5, 4, 9, 3), seeds)
    }

    /** The person's own rule, and the original's: a track that is already in the
     *  play queue, or playing, is never offered back — and the page is filled
     *  with other music rather than left short. */
    @Test
    fun a_track_already_queued_is_never_offered_back() {
        val c = catalog(160)
        val h = history(20, 160)
        val profile = TasteProfile.build(c, h)
        val rec = Recommender(c)
        val plain = rec.suggest(profile, h, SUGGESTION_BATCH, Tuning(explorationShare = 0f))
        assertEquals(SUGGESTION_BATCH, plain.size)

        val queued = setOf(plain[0].songId, plain[1].songId, plain[2].songId)
        val skipped = rec.suggest(profile, h, SUGGESTION_BATCH, Tuning(explorationShare = 0f), emptySet(), queued)
        assertTrue(skipped.isNotEmpty())
        for (s in skipped) {
            assertFalse("a queued track came back", s.songId in queued)
        }
        // the batch is filled with other music rather than left short
        assertEquals(plain.size, skipped.size)
    }

    @Test
    fun the_seeded_tracks_are_not_offered_back_either() {
        val c = catalog()
        val h = history()
        val profile = TasteProfile.build(c, h)
        val seeds = seedTrackIds(h)
        val picks = Recommender(c)
            .suggest(profile, h, SUGGESTION_BATCH, Tuning(explorationShare = 0f), emptySet(), seeds)
        for (s in picks) {
            assertFalse("a track the batch was seeded with came back", s.songId in seeds)
        }
    }

    @Test
    fun the_cache_ceiling_is_the_players_own_figure() {
        // DEX: InternalStream(defaultMaxSpace=5000000000)
        assertEquals(5_000_000_000L, SongCache.CACHE_BYTES)
        assertEquals("0 B", SongCache.humanBytes(0))
        assertEquals("12.5 MB", SongCache.humanBytes(12_500_000))
        assertEquals("1.40 GB", SongCache.humanBytes(1_400_000_000))
    }

    @Test
    fun the_api_brakes_are_the_numbers_the_desktop_copy_states() {
        // the desktop's SEARCH_DEBOUNCE_S, MIN_REMOTE_QUERY, REMOTE_CACHE_QUERIES
        // and UPSTREAM_MIN_GAP_S
        assertEquals(0.3, Brakes.SEARCH_DEBOUNCE_S, 1e-9)
        assertEquals(300L, Brakes.SEARCH_DEBOUNCE_MS)
        assertEquals(2, Brakes.MIN_REMOTE_QUERY)
        assertEquals(32, Brakes.REMOTE_CACHE_QUERIES)
        assertEquals(45L, Brakes.UPSTREAM_MIN_GAP_S)
        assertEquals(500L, Brakes.REFRESH_DEBOUNCE_MS)
        assertEquals(250, Brakes.UNSHOWN_TRACK_FLOOR)
        assertEquals(60, Brakes.UNSHOWN_ALBUM_FLOOR)
        assertEquals(6L * 3_600L, Brakes.UPSTREAM_TOPUP_MAX_AGE_S)
    }
}
