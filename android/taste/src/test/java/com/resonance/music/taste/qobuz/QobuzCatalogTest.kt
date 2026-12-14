package com.resonance.music.taste.qobuz

import com.resonance.music.taste.ffi.Engine
import com.resonance.music.taste.ffi.PlaySource
import com.resonance.music.taste.ffi.ShelfEntry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.TimeZone

/** The Qobuz-keyed helper the AAR ships for other apps: it turns a host app's
 *  Qobuz ids into the engine's positional ids and back. These run on the JVM
 *  against the host build of the engine (`cargo build -p resonance_taste_ffi`);
 *  no device, no network, no Qobuz. */
class QobuzCatalogTest {

    private fun track(
        qid: String,
        artist: String = "ar-ada",
        album: String = "al-slow",
        genre: String = "Neo-Soul",
        label: String = "Northline",
        year: Int = 1998,
        inLibrary: Boolean = true
    ) = QobuzTrackInput(
        qobuzId = qid,
        title = "Track $qid",
        artistQobuzId = artist,
        artistName = "Artist $artist",
        albumQobuzId = album,
        albumTitle = "Album $album",
        genre = genre,
        label = label,
        year = year,
        durationS = 240,
        hires = false,
        inLibrary = inLibrary
    )

    private fun album(qid: String, artist: String = "ar-ada", title: String = "Album $qid") = QobuzAlbumInput(
        qobuzId = qid,
        title = title,
        artistQobuzId = artist,
        artistName = "Artist $artist",
        genre = "Neo-Soul",
        label = "Northline",
        year = 1998,
        hires = true,
        tracksCount = 12,
        releaseType = "album",
        productType = "album"
    )

    // ── dense ids, de-duplication ────────────────────────────────────────────

    @Test
    fun positionsAreDenseAndEveryIdPointsAtItsOwnRow() {
        val cat = QobuzCatalogBuilder()
            .addTrack(track("t1"))
            .addTrack(track("t2", album = "al-night"))
            .addTrack(track("t3", artist = "ar-quiet", album = "al-harbour"))
            .build()

        val d = cat.data
        assertEquals(3, d.tracks.size)
        assertEquals(3, d.albums.size)
        assertEquals(2, d.artists.size)
        d.tracks.forEachIndexed { i, t -> assertEquals(i, t.id) }
        d.albums.forEachIndexed { i, a -> assertEquals(i, a.id) }
        d.artists.forEachIndexed { i, a -> assertEquals(i, a.id) }
        // every positional reference lands on the row with the right Qobuz id
        for (t in d.tracks) {
            assertTrue(d.albums[t.albumId].trackIds.contains(t.id))
        }
        assertEquals(listOf(listOf(0), listOf(1), listOf(2)), d.albums.map { it.trackIds })
        assertEquals("al-harbour", d.albums[d.tracks[cat.trackIndex("t3")!!].albumId].qobuzId)
        assertEquals("ar-quiet", d.artists[d.tracks[cat.trackIndex("t3")!!].artistId].qobuzId)
        assertEquals("t2", cat.trackQobuzId(cat.trackIndex("t2")!!))
        assertEquals("al-night", cat.albumQobuzId(cat.albumIndex("al-night")!!))
        assertEquals("ar-quiet", cat.artistQobuzId(cat.artistIndex("ar-quiet")!!))
        assertNull(cat.trackIndex("nope"))
        assertNull(cat.albumIndex("nope"))
    }

    @Test
    fun duplicatesKeepTheFirstRow() {
        val cat = QobuzCatalogBuilder()
            .addTrack(track("t1", genre = "Neo-Soul"))
            .addTrack(track("t1", genre = "Trip-Hop"))
            .addAlbum(album("al-slow", title = "First"))
            .addAlbum(album("al-slow", title = "Second"))
            .addArtist(QobuzArtistInput("ar-ada", "Ada Larkin"))
            .addArtist(QobuzArtistInput("ar-ada", "Someone Else"))
            .build()

        assertEquals(1, cat.data.tracks.size)
        assertEquals("Neo-Soul", cat.data.tracks[0].genre)
        assertEquals(1, cat.data.albums.size)
        assertEquals("First", cat.data.albums[0].title)
        assertEquals(listOf(0), cat.data.albums[0].trackIds)
        assertEquals(1, cat.data.artists.size)
        assertEquals("Ada Larkin", cat.data.artists[0].name)
    }

    @Test
    fun aLibraryCopyUpgradesAnUpstreamOne() {
        val cat = QobuzCatalogBuilder()
            .addTrack(track("t1", inLibrary = false))
            .addTrack(track("t1", inLibrary = true))
            .addTrack(track("t2", inLibrary = true))
            .addTrack(track("t2", inLibrary = false))
            .build()

        assertTrue(cat.data.tracks[cat.trackIndex("t1")!!].inLibrary)
        // a later upstream copy never downgrades a library track
        assertTrue(cat.data.tracks[cat.trackIndex("t2")!!].inLibrary)
    }

    // ── stubs ────────────────────────────────────────────────────────────────

    @Test
    fun albumsAndArtistsNotAddedAreMadeFromTheirTracks() {
        val cat = QobuzCatalogBuilder()
            .addTrack(track("t1", artist = "ar-x", album = "al-x", genre = "Jazz", label = "Blue", year = 1965))
            .addTrack(track("t2", artist = "ar-x", album = "al-x", genre = "Jazz", label = "Blue", year = 1965))
            .build()

        val al = cat.data.albums.single()
        assertEquals("al-x", al.qobuzId)
        assertEquals("Album al-x", al.title)
        assertEquals("Jazz", al.genre)
        assertEquals("Blue", al.label)
        assertEquals(1965, al.year)
        assertEquals(listOf(0, 1), al.trackIds)
        assertEquals(cat.artistIndex("ar-x"), al.artistId)
        val ar = cat.data.artists.single()
        assertEquals("ar-x", ar.qobuzId)
        assertEquals("Artist ar-x", ar.name)
        assertEquals("Jazz", ar.mainGenre)
    }

    @Test
    fun anAddedAlbumWinsOverTheStubWhateverTheOrder() {
        val cat = QobuzCatalogBuilder()
            .addTrack(track("t1", album = "al-slow"))
            .addAlbum(album("al-slow", title = "Slow Light"))
            .build()

        val al = cat.data.albums.single()
        assertEquals("Slow Light", al.title)
        assertEquals(12, al.tracksCount)
        assertEquals("album", al.releaseType)
        assertEquals(listOf(0), al.trackIds)
    }

    @Test
    fun anAlbumWithoutTracksIsStillACandidateAndItsArtistExists() {
        val cat = QobuzCatalogBuilder()
            .addAlbum(album("al-only", artist = "ar-new"))
            .build()

        assertEquals(0, cat.data.tracks.size)
        assertEquals(emptyList<Int>(), cat.data.albums.single().trackIds)
        assertEquals("ar-new", cat.data.artists[cat.data.albums.single().artistId].qobuzId)
    }

    // ── history ──────────────────────────────────────────────────────────────

    @Test
    fun historyDropsUnknownTracksAndNeverCreditsTrackZero() {
        val cat = QobuzCatalogBuilder()
            .addTrack(track("t0"))
            .addTrack(track("t1"))
            .build()
        val now = 1_000_000_000L

        val events = cat.history(
            listOf(PlayRecord("gone-from-the-catalogue", now - 5_000, true, PlaySource.LIBRARY)),
            now
        )
        assertTrue(events.isEmpty())

        Engine(cat.data, defaultTuning(), defaultRatingSettings()).use { engine ->
            val profile = engine.profile(events)
            assertEquals(0, profile.plays)
            assertTrue(profile.artist.isEmpty())
        }
    }

    @Test
    fun historyAgesAreSecondsAndNeverNegative() {
        val cat = QobuzCatalogBuilder().addTrack(track("t1")).build()
        val now = 10_000_000L

        val events = cat.history(
            listOf(
                PlayRecord("t1", now - 90_500, true, PlaySource.SEARCH),
                PlayRecord("t1", now + 60_000, false, PlaySource.SUGGESTION)
            ),
            now
        )
        assertEquals(listOf(0L, 90L), events.map { it.ageS })
        assertEquals(listOf(false, true), events.map { it.completed })
        assertEquals(listOf(PlaySource.SUGGESTION, PlaySource.SEARCH), events.map { it.source })
    }

    /** 2026-12-14: a record's skip and the local hour it was played at reach
     *  the engine; a library seed gets no hour, and a null zone leaves the
     *  hour out. */
    @Test
    fun historyCarriesSkipsAndTheLocalHour() {
        val cat = QobuzCatalogBuilder().addTrack(track("t1")).addTrack(track("t2")).build()
        val utc = TimeZone.getTimeZone("UTC")
        val now = 1_797_237_000_000L // 2026-12-14 08:30 UTC
        val records = listOf(
            PlayRecord("t1", now - 60_000, true, PlaySource.SUGGESTION, skipped = true),
            PlayRecord("t2", now - 7_200_000, true, PlaySource.LIBRARY),
            PlayRecord("t2", now - 3_600_000, false, PlaySource.LIBRARY_SEED)
        )
        val events = cat.history(records, now, utc)
        assertEquals(listOf(true, false, false), events.map { it.skipped })
        assertEquals("a skip is never completed", listOf(false, false, true), events.map { it.completed })
        assertEquals(listOf(8, null, 6), events.map { it.localHour })
        assertTrue(cat.history(records, now, null).all { it.localHour == null })
    }

    @Test
    fun historyIsNewestFirst() {
        val cat = QobuzCatalogBuilder()
            .addTrack(track("a"))
            .addTrack(track("b"))
            .addTrack(track("c"))
            .build()
        val now = 50_000_000L

        val events = cat.history(
            listOf(
                PlayRecord("a", now - 30_000, true, PlaySource.LIBRARY),
                PlayRecord("b", now - 10_000, true, PlaySource.LIBRARY),
                PlayRecord("c", now - 20_000, true, PlaySource.LIBRARY)
            ),
            now
        )
        assertEquals(listOf("b", "c", "a"), events.map { cat.trackQobuzId(it.trackId) })
    }

    @Test
    fun rebuildingInAnotherOrderStillMapsTheSameHistory() {
        val tracks = listOf(
            track("t1", artist = "ar-a", album = "al-a", genre = "Neo-Soul"),
            track("t2", artist = "ar-b", album = "al-b", genre = "Trip-Hop"),
            track("t3", artist = "ar-c", album = "al-c", genre = "Modern Jazz")
        )
        val now = 2_000_000_000L
        val records = listOf(
            PlayRecord("t2", now - 60_000, true, PlaySource.LIBRARY),
            PlayRecord("t3", now - 120_000, true, PlaySource.LIBRARY),
            PlayRecord("t3", now - 180_000, false, PlaySource.LIBRARY)
        )

        val forward = QobuzCatalogBuilder().apply { tracks.forEach { addTrack(it) } }.build()
        val backward = QobuzCatalogBuilder().apply { tracks.reversed().forEach { addTrack(it) } }.build()
        assertFalse(forward.trackIndex("t1") == backward.trackIndex("t1"))

        val hf = forward.history(records, now)
        val hb = backward.history(records, now)
        assertEquals(records.map { it.trackQobuzId }, hf.map { forward.trackQobuzId(it.trackId) })
        assertEquals(records.map { it.trackQobuzId }, hb.map { backward.trackQobuzId(it.trackId) })

        val pf = Engine(forward.data, defaultTuning(), defaultRatingSettings()).use { it.profile(hf) }
        val pb = Engine(backward.data, defaultTuning(), defaultRatingSettings()).use { it.profile(hb) }
        assertEquals(pf.genre, pb.genre)
        assertEquals(pf.label, pb.label)
        assertEquals(pf.plays, pb.plays)
        assertEquals(
            pf.artist.associate { forward.artistQobuzId(it.artistId) to it.value },
            pb.artist.associate { backward.artistQobuzId(it.artistId) to it.value }
        )
    }

    // ── skips and dismissals ─────────────────────────────────────────────────

    @Test
    fun unknownSkipsAndDismissalsAreDropped() {
        val cat = QobuzCatalogBuilder()
            .addTrack(track("t1", album = "al-1"))
            .addTrack(track("t2", album = "al-2"))
            .build()

        assertEquals(listOf(cat.trackIndex("t2")!!), cat.skip(listOf("nope", "t2")))
        assertEquals(listOf(cat.albumIndex("al-1")!!), cat.dismissed(listOf("al-1", "gone")))
        assertTrue(cat.dismissed(listOf("gone")).isEmpty())
    }

    // ── end to end ───────────────────────────────────────────────────────────

    private fun discoveryCatalog(): QobuzCatalog {
        val b = QobuzCatalogBuilder()
        // the account's library: Neo-Soul on Northline
        for (i in 1..6) {
            b.addTrack(track("lib$i", artist = "ar-ada", album = "al-lib${i % 2}", inLibrary = true))
        }
        // upstream candidates (album/suggest, radio): some close, some far
        for (i in 1..8) {
            b.addTrack(
                track(
                    "up$i",
                    artist = "ar-up${i % 4}",
                    album = "al-up$i",
                    genre = if (i % 2 == 0) "Neo-Soul" else "Trip-Hop",
                    label = if (i % 2 == 0) "Northline" else "Kestrel",
                    inLibrary = false
                )
            )
            b.addAlbum(album("al-up$i", artist = "ar-up${i % 4}"))
        }
        return b.build()
    }

    @Test
    fun suggestAnswersInQobuzIdsAndHonoursSkip() {
        val cat = discoveryCatalog()
        val now = 1_800_000_000_000L
        val history = cat.history(
            (1..6).map { PlayRecord("lib$it", now - it * 3_600_000L, true, PlaySource.LIBRARY) },
            now
        )
        val skipped = listOf("up2", "up4")

        Engine(cat.data, defaultTuning(), defaultRatingSettings()).use { engine ->
            val out = engine.suggest(history, 10, cat.skip(skipped), cat.dismissed(emptyList()))
                .map { it.toQobuz(cat) }
            assertTrue(out.isNotEmpty())
            val known = cat.data.tracks.map { it.qobuzId }.toSet()
            assertTrue(out.all { it.trackQobuzId in known })
            assertTrue(out.none { it.trackQobuzId in skipped })

            val albums = engine.suggestAlbums(history, 5, cat.dismissed(listOf("al-up1")))
                .map { it.toQobuz(cat) }
            assertTrue(albums.none { it.albumQobuzId == "al-up1" })
            assertTrue(albums.all { cat.albumIndex(it.albumQobuzId) != null })

            val shelf = engine.shelfEntries(history, 6, cat.skip(skipped), emptyList())
            assertTrue(shelf.isNotEmpty())
            for (e in shelf) {
                when (val q = e.toQobuz(cat)) {
                    is QobuzShelfEntry.Track -> {
                        assertEquals(q.trackQobuzId, q.suggestion.trackQobuzId)
                        assertFalse(q.trackQobuzId in skipped)
                    }
                    is QobuzShelfEntry.Release -> {
                        assertTrue(q.firstTrackQobuzId in q.trackQobuzIds)
                        assertTrue(cat.albumIndex(q.albumQobuzId) != null)
                    }
                }
                // the raw entry and the mapped one name the same rows
                if (e is ShelfEntry.Track) assertEquals(cat.trackQobuzId(e.trackId), (e.toQobuz(cat) as QobuzShelfEntry.Track).trackQobuzId)
            }

            val mix = cat.trackQobuzIds(engine.mix(history, cat.skip(listOf("lib1")), 5, 42L))
            assertFalse("lib1" in mix)
            assertTrue(mix.all { it in known })

            val top = engine.topRated(history, 3).map { it.toQobuz(cat) }
            assertTrue(top.isNotEmpty())
            assertTrue(top.all { it.trackQobuzId.startsWith("lib") })

            val cold = engine.coldStart(5, cat.skip(skipped), emptyList()).map { it.toQobuz(cat) }
            assertTrue(cold.none { it.trackQobuzId in skipped })
        }
    }

    @Test
    fun defaultsAreTheEnginesOwnConstants() {
        val c = com.resonance.music.taste.ffi.constants()
        val t = defaultTuning()
        assertEquals(c.explorationShare, t.explorationShare)
        assertEquals(c.upstreamNoveltyWeight, t.upstreamTrackBonus)
        assertEquals(c.maxPerArtist, t.maxPerArtist)
        assertFalse(t.includeEpsInAlbums)
        assertTrue(t.albumLevelNewDiscoveries)
        assertEquals(c.libraryShare, t.libraryShare)
        assertEquals(c.flowWeight, t.flow)
        val r = defaultRatingSettings()
        assertEquals(c.rollingWindowDays.toInt(), r.rollingDayCount)
        assertEquals(c.launchDecayDays, r.launchedAtDecayDayCount)
        assertEquals(c.playCountWeight, r.playCountWeight)
    }
}
