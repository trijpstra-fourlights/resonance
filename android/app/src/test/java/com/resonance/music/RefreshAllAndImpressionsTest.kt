package com.resonance.music

import android.app.Application
import com.resonance.music.data.Repository
import com.resonance.music.net.RemoteAlbum
import com.resonance.music.net.RemoteTrack
import com.resonance.music.providers.ProviderOutput
import com.resonance.music.ui.screenshots.ScreenshotHarness
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * Robolectric end-to-end tests for [Repository.refreshAll]: 500 ms debounce,
 * 0%-overlap rotation, persistent impression logging & clear, Earlier page
 * (`stepPage(-1)`) preservation, and non-yanking background top-up banner.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class RefreshAllAndImpressionsTest {

    @Test
    fun refreshAllDebouncesRotatesZeroOverlapPreservesBackAndBackgroundTopUpDoesNotYank() {
        val app: Application = RuntimeEnvironment.getApplication()
        ScreenshotHarness.resetSingletons()
        val repo = Repository.get(app)
        repo.ensureLoaded()

        // Seed 260 upstream tracks & releases into the pool so two consecutive
        // batches have plenty of headroom for strict 0% overlap.
        val tracks = (0 until 260).map { i ->
            RemoteTrack(
                id = "up-tr-$i",
                title = "Discovery Track $i",
                artist = "Discovery Artist $i",
                album = "Discovery Album $i",
                label = "Indie Label ${i % 20}",
                genre = when (i % 3) { 0 -> "Rock"; 1 -> "Jazz"; else -> "Electronic" },
                year = 2018 + (i % 8),
                durationS = 210,
                hires = false,
                cover = null,
                artistId = "up-ar-$i",
                albumId = "up-al-$i",
                streamable = true,
                albumTracksCount = 10,
                albumReleaseType = "album",
                albumProductType = "album"
            )
        }
        val nowS = 1_760_000_000L
        repo.applyDiscoveryOutput(
            ProviderOutput(providerId = "qobuz", tracks = tracks),
            nowS = nowS,
            yankScreen = true
        )

        val firstTracks = repo.suggestions.map { it.songId }
        val firstAlbums = repo.albumSuggestions.map { it.albumKey }
        val firstAlbumTitles = firstAlbums.map { repo.catalog.albumTitle(it) }
        assertTrue(firstTracks.isNotEmpty())
        assertTrue(firstAlbums.isNotEmpty())
        val initialPages = repo.pageCount

        // First Refresh all rotates with 0% overlap and logs impressions.
        val r1 = repo.refreshAll(nowMs = 1_000L, nowS = nowS)
        assertFalse(r1.debounced)
        assertTrue(r1.rotated)
        assertEquals(initialPages + 1, repo.pageCount)

        val secondTracks = repo.suggestions.map { it.songId }
        val secondAlbums = repo.albumSuggestions.map { it.albumKey }
        val secondAlbumTitles = secondAlbums.map { repo.catalog.albumTitle(it) }
        val firstTrackSet = firstTracks.toSet()
        val firstAlbumSet = firstAlbums.toSet()
        assertTrue(
            "Refresh all must have 0% track overlap with previous batch",
            secondTracks.none { it in firstTrackSet }
        )
        assertTrue(
            "Refresh all must have 0% album overlap with previous batch",
            secondAlbums.none { it in firstAlbumSet }
        )
        assertTrue(
            "Refresh all must have 0% shelfEntries overlap with previous batch",
            repo.shelfEntries.none { entry ->
                when (entry) {
                    is com.resonance.music.taste.ShelfEntry.Track -> entry.song.id in firstTrackSet
                    is com.resonance.music.taste.ShelfEntry.Release -> entry.albumKey in firstAlbumSet
                }
            }
        )
        assertFalse(repo.impressions.isEmpty)

        // Rapid double-tap at +499 ms is debounced.
        val rDebounced = repo.refreshAll(nowMs = 1_499L, nowS = nowS)
        assertTrue(rDebounced.debounced)
        assertFalse(rDebounced.rotated)
        assertEquals(secondTracks, repo.suggestions.map { it.songId })

        // Background top-up arrives: MUST NOT yank active screen, sets quiet banner!
        val added = repo.applyDiscoveryOutput(
            ProviderOutput(
                providerId = "qobuz",
                tracks = listOf(
                    RemoteTrack(
                        id = "bg-tr-1",
                        title = "Background Discovery",
                        artist = "New Band",
                        album = "New Record",
                        label = "Micro Press",
                        genre = "Jazz",
                        year = 2025,
                        durationS = 220,
                        hires = false,
                        cover = null,
                        artistId = "bg-ar-1",
                        albumId = "bg-al-1",
                        streamable = true,
                        albumTracksCount = 9,
                        albumReleaseType = "album",
                        albumProductType = "album"
                    )
                ),
                albums = listOf(
                    RemoteAlbum(
                        id = "bg-al-2",
                        title = "Background Unexpanded LP",
                        artist = "New Band 2",
                        artistId = "bg-ar-2",
                        label = "Micro Press",
                        genre = "Jazz",
                        year = 2025,
                        tracksCount = 8,
                        releaseType = "album",
                        productType = "album",
                        cover = null
                    ),
                    // Duplicate album ID must be deduplicated in pendingDiscoveries count.
                    RemoteAlbum(
                        id = "bg-al-2",
                        title = "Background Unexpanded LP",
                        artist = "New Band 2",
                        artistId = "bg-ar-2",
                        label = "Micro Press",
                        genre = "Jazz",
                        year = 2025,
                        tracksCount = 8,
                        releaseType = "album",
                        productType = "album",
                        cover = null
                    )
                )
            ),
            nowS = nowS + 60,
            yankScreen = false
        )
        assertEquals(2, added)
        assertEquals(secondTracks, repo.suggestions.map { it.songId })
        assertEquals(secondAlbums, repo.albumSuggestions.map { it.albumKey })
        assertEquals(secondAlbumTitles, repo.albumSuggestions.map { repo.catalog.albumTitle(it.albumKey) })
        assertEquals(2, repo.pendingDiscoveries)
        assertEquals(
            "2 new discoveries ready for your next Refresh all",
            repo.topUpBanner
        )

        // Second background top-up with a new track after an unexpanded album MUST NOT shift album keys!
        val added2 = repo.applyDiscoveryOutput(
            ProviderOutput(
                providerId = "qobuz",
                tracks = listOf(
                    RemoteTrack(
                        id = "bg-tr-2",
                        title = "Second Background Discovery",
                        artist = "New Band 3",
                        album = "New Record 3",
                        label = "Micro Press",
                        genre = "Rock",
                        year = 2025,
                        durationS = 205,
                        hires = false,
                        cover = null,
                        artistId = "bg-ar-3",
                        albumId = "bg-al-3",
                        streamable = true,
                        albumTracksCount = 10,
                        albumReleaseType = "album",
                        albumProductType = "album"
                    )
                )
            ),
            nowS = nowS + 120,
            yankScreen = false
        )
        assertEquals(1, added2)
        assertEquals(secondAlbumTitles, repo.albumSuggestions.map { repo.catalog.albumTitle(it.albumKey) })
        assertEquals("Background Unexpanded LP", repo.catalog.albumTitle(repo.catalog.albumKey("Background Unexpanded LP")))

        // Tap at +500 ms rotates and clears the quiet banner.
        val r2 = repo.refreshAll(nowMs = 1_500L, nowS = nowS + 121)
        assertFalse(r2.debounced)
        assertTrue(r2.rotated)
        assertEquals(0, repo.pendingDiscoveries)
        assertEquals("", repo.topUpBanner)

        // Earlier page (◀ back) cleanly restores batch 2, then exact batch 1 (and album titles still match!).
        assertTrue(repo.stepPage(-1))
        assertEquals(secondTracks, repo.suggestions.map { it.songId })
        assertEquals(secondAlbumTitles, repo.albumSuggestions.map { repo.catalog.albumTitle(it.albumKey) })
        assertTrue(repo.stepPage(-1))
        assertEquals(firstTracks, repo.suggestions.map { it.songId })
        assertEquals(firstAlbums, repo.albumSuggestions.map { it.albumKey })
        assertEquals(firstAlbumTitles, repo.albumSuggestions.map { repo.catalog.albumTitle(it.albumKey) })

        // Clear cached data wipes impressions and banner.
        repo.clearSearchCaches()
        assertTrue(repo.impressions.isEmpty)
        assertEquals("", repo.topUpBanner)
    }
}
