package com.resonance.music

import com.resonance.music.model.Catalog
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.taste.Recommender
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.upstreamSeedOrder
import com.resonance.music.taste.varietySeed
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.TimeZone

/**
 * The report of 2026-12-20: "de suggestions zijn elke keer hetzelfde; er moet
 * een seed inzitten en misschien ook wel moment van de dag; … vooral eigen
 * account … en niet qobuz full". The phone's side of the shared engine's
 * variety seed, and the kept Qobuz pull.
 */
class VarietyTest {

    private fun catalog(): Catalog {
        val c = Catalog()
        for (i in 0 until 10) {
            c.put(
                qid = "lib$i", title = "Saved $i", artist = "Saved artist $i", album = "Saved album $i",
                label = "Label", genre = "Rock", year = 1990, durationS = 200, plays = 0,
                hires = false, cover = null, inLibrary = true,
                artistQid = "sa$i", albumQid = "sal$i"
            )
        }
        for (i in 0 until 80) {
            c.put(
                qid = "up$i", title = "New $i", artist = "Newcomer $i", album = "New album $i",
                label = "Other", genre = if (i % 2 == 0) "Rock" else "Jazz", year = 2020,
                durationS = 200, plays = 0, hires = false, cover = null, inLibrary = false,
                artistQid = "na$i", albumQid = "nal$i",
                albumTracksCount = 10, albumReleaseType = "album", albumProductType = "album"
            )
        }
        return c
    }

    private fun plays(): List<PlayEvent> = (0 until 10).map {
        PlayEvent(songId = it, ageS = it * 60L, completed = true, source = PlaySource.LIBRARY)
    }

    @Test
    fun the_seed_holds_within_a_part_of_the_day_and_moves_between_them() {
        val zone = TimeZone.getDefault()
        fun at(hour: Int): Long = java.util.Calendar.getInstance(zone).apply {
            clear(); set(2026, java.util.Calendar.DECEMBER, 20, hour, 0)
        }.timeInMillis
        // morning (08:00, 11:00) and afternoon (13:00), local time
        val eight = at(8)
        val eleven = at(11)
        val one = at(13)
        assertEquals(varietySeed(42, eight), varietySeed(42, eleven))
        assertNotEquals(varietySeed(42, eleven), varietySeed(42, one))
        assertNotEquals(varietySeed(42, eight), varietySeed(43, eight))
    }

    @Test
    fun two_seeds_give_two_batches_and_no_seed_one() {
        val cat = catalog()
        val history = plays()
        val profile = TasteProfile.build(cat, history, null)
        fun batch(seed: Long) = Recommender(cat, { null }, seed).suggest(profile, history, 20).map { it.songId }
        assertEquals(batch(0), batch(0))
        assertNotEquals(batch(varietySeed(1)), batch(varietySeed(2)))
        assertEquals(20, batch(varietySeed(1)).size)
    }

    @Test
    fun the_qobuz_pull_rotates_what_it_asks_about() {
        val history = (0 until 40).map {
            PlayEvent(songId = it, ageS = it * 3_600L, completed = true, source = PlaySource.SEARCH)
        }
        val a = upstreamSeedOrder(history, 1L, 9)
        val b = upstreamSeedOrder(history, 2L, 9)
        assertEquals(40, a.size)
        assertNotEquals(a.take(10), b.take(10))
    }

    @Test
    fun a_kept_pull_reads_back_whole() {
        val cat = catalog()
        cat.noteAlbum("Only described", 12, "album", "album", "q-only")
        val back = Catalog.fromJson(cat.toJson())
        assertEquals(cat.size, back.size)
        assertEquals(cat.songs.map { it.qid }, back.songs.map { it.qid })
        assertEquals(cat.songs.map { it.inLibrary }, back.songs.map { it.inLibrary })
        val key = back.albumKey("Only described")
        assertEquals(12, back.albumReleaseTracks(key))
        assertEquals("q-only", back.albumQobuzId(key))
        assertTrue(back.songs.first { it.qid == "up3" }.albumReleaseType == "album")
    }
}
