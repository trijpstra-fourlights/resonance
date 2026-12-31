package com.resonance.music

import com.resonance.music.data.Brakes
import com.resonance.music.data.ImpressionStore
import com.resonance.music.model.Catalog
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.taste.Recommender
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.Tuning
import com.resonance.music.taste.buildFfiImpressions
import com.resonance.music.taste.ffi.Reason as FfiReason
import com.resonance.music.taste.reasonText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * Pure JVM tests (no Robolectric needed) for Phase 3: persistent
 * [ImpressionStore], [Brakes] top-up thresholds and banner copy,
 * FFI impression + 0%-overlap exclusion wiring in [Recommender], and rich
 * discovery reason formatting in [reasonText].
 */
class RefreshAllPureTest {

    @get:Rule
    val tmp = TemporaryFolder()

    @Test
    fun impressionStoreRoundTripsPrunesAgeAndCapAndHandlesCorruptFile() {
        val store = ImpressionStore(tmp.root)
        val nowS = 1_760_000_000L
        val data = ImpressionStore.Data(userId = "user-42")
        // Expired entry (14d + 1s) and exact boundary entry (14d)
        data.tracks["q:expired"] = nowS - ImpressionStore.IMPRESSIONS_MAX_AGE_S - 1L
        data.tracks["q:boundary"] = nowS - ImpressionStore.IMPRESSIONS_MAX_AGE_S
        // 2,100 fresh entries with increasing timestamps
        for (i in 0 until 2_100) {
            data.tracks["q:t-%04d".format(i)] = nowS - (2_100 - i)
        }
        data.albums["q:al-1"] = nowS - 10
        data.artists["q:ar-1"] = nowS - 10
        data.prune(nowS)

        assertEquals(ImpressionStore.IMPRESSIONS_CAP, data.tracks.size)
        assertFalse(data.tracks.containsKey("q:expired"))
        assertFalse(data.tracks.containsKey("q:boundary"))
        assertFalse(data.tracks.containsKey("q:t-0000"))
        assertTrue(data.tracks.containsKey("q:t-2099"))

        store.save(data)
        val file = store.fileFor("user-42")
        assertTrue(file.exists())

        val reloaded = store.load("user-42", nowS)
        assertEquals("user-42", reloaded.userId)
        assertEquals(ImpressionStore.IMPRESSIONS_CAP, reloaded.tracks.size)
        assertEquals(nowS - 10, reloaded.albums["q:al-1"])
        assertEquals(nowS - 10, reloaded.artists["q:ar-1"])

        // Corrupt JSON falls back cleanly to null on loadFrom / empty on load.
        file.writeText("{not valid json")
        assertNull(store.loadFrom(file, nowS))
        assertTrue(store.load("user-42", nowS).isEmpty)

        // Clear deletes the file.
        store.save(data)
        assertTrue(file.exists())
        store.clear("user-42")
        assertFalse(file.exists())
    }

    @Test
    fun backgroundTopUpBoundariesAndBannerWording() {
        assertFalse(Brakes.shouldBackgroundTopUp(250, 60, 3_600L, 120L, false))
        assertTrue(Brakes.shouldBackgroundTopUp(249, 60, 3_600L, 120L, false))
        assertTrue(Brakes.shouldBackgroundTopUp(250, 59, 3_600L, 120L, false))
        assertFalse(Brakes.shouldBackgroundTopUp(300, 80, Brakes.UPSTREAM_TOPUP_MAX_AGE_S, 120L, false))
        assertTrue(Brakes.shouldBackgroundTopUp(300, 80, Brakes.UPSTREAM_TOPUP_MAX_AGE_S + 1L, 120L, false))
        assertTrue(Brakes.shouldBackgroundTopUp(300, 80, null, null, false))
        // UPSTREAM_MIN_GAP_S = 45 s
        assertFalse(Brakes.shouldBackgroundTopUp(0, 0, null, 44L, false))
        assertTrue(Brakes.shouldBackgroundTopUp(0, 0, null, 45L, false))
        // Single-flight guard blocks concurrent pulls.
        assertFalse(Brakes.shouldBackgroundTopUp(0, 0, null, 600L, true))

        assertEquals("", Brakes.formatTopUpReady(0))
        assertEquals("1 new discovery ready for your next Refresh all", Brakes.formatTopUpReady(1))
        assertEquals("48 new discoveries ready for your next Refresh all", Brakes.formatTopUpReady(48))
    }

    @Test
    fun recommenderWiresImpressionsAndZeroOverlapExclusionsThroughFfi() {
        val cat = Catalog()
        for (i in 0 until 80) {
            val inLib = i < 6
            cat.put(
                qid = "tr-$i",
                title = "Track $i",
                artist = "Artist $i",
                album = "Album $i",
                label = "Indie ${i % 10}",
                genre = if (i % 2 == 0) "Indie Rock" else "Jazz",
                year = 2016 + (i % 9),
                durationS = 200,
                plays = if (inLib) 4 else 0,
                hires = false,
                cover = null,
                inLibrary = inLib,
                artistQid = "ar-$i",
                albumQid = "al-$i",
                albumTracksCount = 10,
                albumReleaseType = "album",
                albumProductType = "album"
            )
        }
        val history = (0 until 6).map { i ->
            PlayEvent(i, (i + 1) * 3_600L, completed = true, source = PlaySource.LIBRARY)
        }
        val profile = TasteProfile.build(cat, history)
        val rec1 = Recommender(cat, seed = 11L, nowHour = { 20 })
        val batch1Tracks = rec1.suggest(profile, history, n = 20, tuning = Tuning())
        val batch1Albums = rec1.suggestAlbums(profile, history, n = 10, tuning = Tuning())
        val batch1Shelf = rec1.shelfEntries(profile, history, n = 20, tuning = Tuning())
        assertTrue(batch1Tracks.isNotEmpty())
        assertTrue(batch1Albums.isNotEmpty())
        assertTrue(batch1Shelf.isNotEmpty())

        // Record batch 1 into ImpressionStore and convert to FfiImpressions.
        val nowS = 1_760_000_000L
        val imp = ImpressionStore.Data(userId = "u1")
        val shownTrackIds = batch1Tracks.map { it.songId }.toSet()
        val shownAlbumKeys = batch1Albums.map { it.albumKey }.toSet()
        imp.recordFromCatalog(cat, shownTrackIds, shownAlbumKeys, nowS - 10)
        val ffiImp = buildFfiImpressions(cat, imp, nowS)
        assertEquals(shownTrackIds.size, ffiImp.tracks.size)
        assertTrue(ffiImp.albums.isNotEmpty())
        assertTrue(ffiImp.artists.isNotEmpty())

        val (unshownTracks, unshownAlbums) = imp.countUnshownUpstream(cat, emptySet(), false, nowS)
        assertTrue(unshownTracks < 74)
        assertTrue(unshownAlbums < 74)

        // Second batch excludes batch 1 tracks & albums -> strict 0% overlap!
        val rec2 = Recommender(cat, seed = 23L, impressions = ffiImp, nowHour = { 20 })
        val batch2Tracks = rec2.suggest(
            profile, history, n = 20, tuning = Tuning(), excludeTracks = shownTrackIds
        )
        val batch2Albums = rec2.suggestAlbums(
            profile, history, n = 10, tuning = Tuning(), excludeAlbums = shownAlbumKeys
        )
        val batch2Shelf = rec2.shelfEntries(
            profile,
            history,
            n = 20,
            tuning = Tuning(),
            excludeTracks = shownTrackIds,
            excludeAlbums = shownAlbumKeys
        )
        assertTrue(batch2Tracks.none { it.songId in shownTrackIds })
        assertTrue(batch2Albums.none { it.albumKey in shownAlbumKeys })
        assertTrue(batch2Shelf.isNotEmpty())
        assertTrue(
            batch2Shelf.none { entry ->
                when (entry) {
                    is com.resonance.music.taste.ShelfEntry.Track -> entry.song.id in shownTrackIds
                    is com.resonance.music.taste.ShelfEntry.Release -> entry.albumKey in shownAlbumKeys
                }
            }
        )
    }

    @Test
    fun catalogCopyPreservesAlbumKeysWhenUnexpandedAlbumsPrecedeUpstreamSongs() {
        val cat = Catalog()
        cat.put(
            qid = "lib-tr-1", title = "Lib Song", artist = "Lib Artist", album = "Lib Album",
            label = "Indie", genre = "Rock", year = 2020, durationS = 200, plays = 3,
            hires = false, cover = null, inLibrary = true, artistQid = "ar-lib", albumQid = "al-lib",
            albumTracksCount = 10, albumReleaseType = "album", albumProductType = "album"
        )
        // Unexpanded saved album (0 tracks) inserted BEFORE upstream songs — real libraries have ~85% of these.
        cat.noteAlbum(
            title = "Unexpanded Saved LP", tracksCount = 9, releaseType = "album",
            productType = "album", albumId = "al-saved-unexpanded", artist = "Saved Artist",
            artistQid = "ar-saved", genre = "Ambient", label = "Warp", year = 2022, inLibrary = true
        )
        cat.noteArtist("Followed Only", qid = "ar-followed", followed = true)
        cat.put(
            qid = "up-tr-1", title = "Up Song", artist = "Up Artist", album = "Up Album",
            label = "Micro", genre = "Jazz", year = 2024, durationS = 210, plays = 0,
            hires = false, cover = null, inLibrary = false, artistQid = "ar-up", albumQid = "al-up",
            albumTracksCount = 8, albumReleaseType = "album", albumProductType = "album"
        )

        val unexpandedKey = cat.albumKey("Unexpanded Saved LP")
        val upAlbumKey = cat.albumKey("Up Album")
        assertEquals(1, unexpandedKey)
        assertEquals(2, upAlbumKey)

        // Append new background discovery onto catalog.copy(): existing keys MUST NOT shift!
        val next = Catalog()
        next.put(
            qid = "up-tr-2", title = "New BG Song", artist = "BG Artist", album = "BG Album",
            label = "Micro", genre = "Jazz", year = 2025, durationS = 190, plays = 0,
            hires = false, cover = null, inLibrary = false, artistQid = "ar-bg", albumQid = "al-bg",
            albumTracksCount = 10, albumReleaseType = "album", albumProductType = "album"
        )
        val merged = cat.copy()
        merged.addAll(next)

        assertTrue(merged !== cat)
        assertEquals("Unexpanded Saved LP", merged.albumTitle(unexpandedKey))
        assertEquals("al-saved-unexpanded", merged.albumQobuzId(unexpandedKey))
        assertEquals("Up Album", merged.albumTitle(upAlbumKey))
        assertEquals("al-up", merged.albumQobuzId(upAlbumKey))
        assertEquals(cat.savedAlbumKeys(), merged.savedAlbumKeys())
        assertEquals(cat.followedArtistKeys(), merged.followedArtistKeys())
        assertEquals(3, merged.size)
        assertEquals("BG Album", merged.albumTitle(3))
    }

    @Test
    fun fallbackTrackKeyIsStableAcrossAlbumKeyChanges() {
        val s1 = com.resonance.music.model.Song(
            id = 0, qid = "", title = "Untitled", artistKey = 0, artist = "Artist A", artistQid = "",
            albumKey = 1, album = "Album X", albumQid = "", label = "L", genre = "G", parent = "G",
            year = 2020, durationS = 180, plays = 0, hires = false, cover = null, inLibrary = false
        )
        val s2 = s1.copy(id = 42, albumKey = 99)
        assertEquals(ImpressionStore.trackKey(s1), ImpressionStore.trackKey(s2))
    }

    @Test
    fun richDiscoveryReasonsRenderNaturallyWithEdgeCases() {
        assertEquals(
            "small label Upset The Rhythm (25 releases) matching your taste",
            reasonText(FfiReason.NicheLabel("Upset The Rhythm", 25))
        )
        assertEquals(
            "small label Tiny Press (1 release) matching your taste",
            reasonText(FfiReason.NicheLabel("Tiny Press", 1))
        )
        assertEquals(
            "independent label Warp matching your taste",
            reasonText(FfiReason.NicheLabel("Warp", null))
        )
        assertEquals(
            "independent label Warp matching your taste",
            reasonText(FfiReason.NicheLabel("Warp", 0))
        )

        assertEquals(
            "shared producer Conny Plank (with Neu!)",
            reasonText(FfiReason.SharedCollaborator("Conny Plank", "producer", "Neu!"))
        )
        assertEquals(
            "shared collaborator Brian Eno",
            reasonText(FfiReason.SharedCollaborator("Brian Eno", "", ""))
        )

        assertEquals(
            "band connection: Alice Coltrane (from John Coltrane)",
            reasonText(FfiReason.BandConnection("Alice Coltrane", "John Coltrane"))
        )
        assertEquals(
            "band connection via Thom Yorke",
            reasonText(FfiReason.BandConnection("Thom Yorke", ""))
        )

        assertEquals(
            "fans of Can and Neu! also listen to this (ListenBrainz)",
            reasonText(FfiReason.CoListenedWith(listOf("Can", "Neu!"), "listenbrainz"))
        )
        assertEquals(
            "fans of Can also listen to this (Qobuz)",
            reasonText(FfiReason.CoListenedWith(listOf("Can"), "qobuz"))
        )
        assertEquals(
            "fans of your artists also listen to this (Qobuz)",
            reasonText(FfiReason.CoListenedWith(emptyList(), "qobuz"))
        )

        assertEquals(
            "matches your tags: krautrock, motorik",
            reasonText(FfiReason.TagMatch(listOf("krautrock", "motorik")))
        )
        assertEquals(
            "matches your tag: dub-techno",
            reasonText(FfiReason.TagMatch(listOf("dub-techno")))
        )
        assertEquals(
            "matches your subgenre tags",
            reasonText(FfiReason.TagMatch(emptyList()))
        )

        assertEquals(
            "Press Awards (Jazz) · Qobuz",
            reasonText(FfiReason.EditorialPick("Press Awards", "Jazz", "qobuz"))
        )
        assertEquals(
            "Qobuzissims",
            reasonText(FfiReason.EditorialPick("Qobuzissims", "", ""))
        )
    }
}
