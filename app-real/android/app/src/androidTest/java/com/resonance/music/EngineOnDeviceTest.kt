package com.resonance.music

import com.resonance.music.model.Catalog
import com.resonance.music.taste.Recommender
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.itemRating
import com.resonance.music.taste.ffi.constants
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Runs the shared engine **on the device**, through JNA → UniFFI → Rust.
 *
 * The JVM unit tests load the host build of the engine; this is the one check
 * that the `arm64-v8a`/`x86_64` `.so` the APK packages actually loads and scores
 * on Android. No account or network is needed: the catalogue is built here.
 */
class EngineOnDeviceTest {

    private fun catalog(): Catalog {
        val cat = Catalog()
        for (i in 0 until 6) {
            cat.put(
                qid = "q$i",
                title = "Track $i",
                artist = if (i < 4) "Ada" else "Bo",
                album = if (i < 4) "Ada Album" else "Bo Album",
                label = "Northline",
                genre = "Neo-Soul",
                year = 2000 + i,
                durationS = 200,
                plays = 5,
                hires = false,
                cover = null,
                inLibrary = true,
                albumTracksCount = 3,
                albumReleaseType = "album",
                albumProductType = "album",
            )
        }
        return cat
    }

    @Test
    fun theSharedEngineScoresOnThisDevice() {
        // the crate's own constants, read across the FFI
        val c = constants()
        assertEquals(100, c.suggestionLimitMix)
        assertTrue(c.ratingCeiling > 0f)

        // the original's item rating, computed by the Rust engine
        val rating = itemRating(0L, 5, 30)
        assertEquals(900f, rating, 0.01f)

        // a full suggestion batch through the engine
        val cat = catalog()
        val rec = Recommender(cat)
        val profile = TasteProfile.build(cat, emptyList())
        val picks = rec.suggest(profile, emptyList(), 4)
        assertEquals(4, picks.size)
        assertTrue("every pick names a catalogue track", picks.all { it.songId in 0 until cat.songs.size })

        // and the album shelf too
        val shelf = rec.suggestAlbums(profile, emptyList(), 2)
        assertTrue("the shelf is filled on-device", shelf.isNotEmpty())
    }
}
