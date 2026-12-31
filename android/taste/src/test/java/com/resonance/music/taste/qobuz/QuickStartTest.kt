package com.resonance.music.taste.qobuz

import com.resonance.music.taste.ffi.Engine
import com.resonance.music.taste.ffi.EntityTags
import com.resonance.music.taste.ffi.EntityTarget
import com.resonance.music.taste.ffi.LabelMetadata
import com.resonance.music.taste.ffi.PlaySource
import com.resonance.music.taste.ffi.Reason
import com.resonance.music.taste.ffi.SignalContribution
import com.resonance.music.taste.ffi.SimilarityEdge
import com.resonance.music.taste.ffi.SimilarityKind
import com.resonance.music.taste.ffi.WeightedTag
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

// README.md §6 (Quick start) and §9 (Reasons → UI text), copied verbatim below
// the markers, so the integration document cannot describe an API that does not
// compile or does not answer. Keep the two in step: change one, change both.

// ── README §6, verbatim ─────────────────────────────────────────────────────

data class Recommendations(
    val tracks: List<QobuzTrackSuggestion>,
    val albums: List<QobuzAlbumSuggestion>,
    val shelf: List<QobuzShelfEntry>,
    val mix: List<String>,
    val topRated: List<QobuzRatedItem>
)

/** Call off the main thread. Every id in and out is a Qobuz id. */
fun recommend(
    library: List<QobuzTrackInput>,        // inLibrary = true
    candidates: List<QobuzTrackInput>,     // inLibrary = false
    candidateAlbums: List<QobuzAlbumInput>,
    plays: List<PlayRecord>,               // from your own store
    queuedTrackIds: List<String>,          // leave these out of the batch
    dismissedAlbumIds: List<String>,       // releases the listener waved away
    nowEpochMs: Long = System.currentTimeMillis()
): Recommendations {
    // 1. One catalogue: the library plus the upstream candidates.
    val catalog = QobuzCatalogBuilder()
        .addTracks(library)
        .addTracks(candidates)
        .addAlbums(candidateAlbums)
        .build()

    // 2. History, skips and dismissals in this catalogue's terms. Recompute them
    //    for every new catalogue; ages are computed from nowEpochMs here.
    val history = catalog.history(plays, nowEpochMs)
    val skip = catalog.skip(queuedTrackIds)
    val dismissed = catalog.dismissed(dismissedAlbumIds)

    // 3. Ask, and map every answer back to Qobuz ids.
    return Engine(catalog.data, defaultTuning(), defaultRatingSettings()).use { engine ->
        Recommendations(
            tracks = engine.suggest(history, 20, skip, dismissed).map { it.toQobuz(catalog) },
            albums = engine.suggestAlbums(history, 10, dismissed).map { it.toQobuz(catalog) },
            shelf = engine.shelfEntries(history, 20, skip, dismissed).map { it.toQobuz(catalog) },
            mix = catalog.trackQobuzIds(engine.mix(history, skip, 30, nowEpochMs)),
            topRated = engine.topRated(history, 10).map { it.toQobuz(catalog) }
        )
    }
}

// ── README §9, verbatim ─────────────────────────────────────────────────────

fun reasonText(reason: Reason): String = when (reason) {
    Reason.UpstreamTrack -> "new to you — from Qobuz, not in your library"
    is Reason.LabelReturning -> "label ${reason.label} you keep returning to"
    is Reason.ArtistPlayed -> "an artist you play"
    is Reason.Era -> "a ${reason.decade}s record"
    is Reason.GenreAffinity -> "you listen to ${reason.genre}"
    Reason.OutsideUsual -> "outside your usual listening"
    Reason.PopularInCatalogue -> "popular in the catalogue — play something and this list re-ranks"
    Reason.CatalogueRelease -> "a release in the catalogue — play something and this re-ranks"
    Reason.StretchOutside -> "outside your usual listening — a deliberate stretch"
    Reason.StretchFromQobuzTrack -> "new to you — picked from a Qobuz record like the ones you play"
    Reason.UpstreamRelease -> "new to you — a whole release from Qobuz, not in your library"
    is Reason.ReleaseLabelReturning -> "label ${reason.label} you keep returning to"
    is Reason.ReleaseArtistPlayed -> "an artist you play (${reason.artist})"
    is Reason.ReleaseEra -> "a ${reason.decade}s release"
    is Reason.ReleaseGenreAffinity -> "you listen to ${reason.genre} (affinity %.2f)".format(reason.affinity)
    is Reason.ReleaseTracksToExplore -> "${reason.count} tracks to explore"
    Reason.LessLikeWavedAway -> "less like the release you waved away"
    Reason.StretchFromQobuzRelease -> "new to you — a whole release picked from a Qobuz record like the ones you play"
    Reason.WholeReleaseOfTrack -> "new to you — the whole release this track came from"
    is Reason.NicheLabel -> reason.releasesCount?.let {
        "small label ${reason.label} ($it releases) matching your taste"
    } ?: "independent label ${reason.label} matching your taste"
    is Reason.SharedCollaborator -> if (reason.viaArtist.isBlank()) {
        "${reason.role} ${reason.name}"
    } else {
        "${reason.role} ${reason.name} (from ${reason.viaArtist})"
    }
    is Reason.BandConnection -> if (reason.viaArtist.isBlank()) {
        "band connection via ${reason.member}"
    } else {
        "${reason.member} (from ${reason.viaArtist})"
    }
    is Reason.CoListenedWith -> {
        val names = reason.viaArtists.joinToString(", ")
        if (reason.provider.isBlank()) "co-listened with $names"
        else "co-listened with $names (${reason.provider})"
    }
    is Reason.TagMatch -> "matching tags: ${reason.tags.joinToString(", ")}"
    is Reason.EditorialPick -> {
        val g = if (reason.genre.isBlank()) "" else " (${reason.genre})"
        if (reason.provider.isBlank()) "${reason.shelf}$g"
        else "${reason.shelf}$g · ${reason.provider}"
    }
}

// ── the check ────────────────────────────────────────────────────────────────

class QuickStartTest {

    private fun t(qid: String, artist: String, album: String, genre: String, lib: Boolean) = QobuzTrackInput(
        qobuzId = qid, title = "T$qid", artistQobuzId = artist, artistName = "A$artist",
        albumQobuzId = album, albumTitle = "R$album", genre = genre, label = "L$genre",
        year = 2001, durationS = 200, hires = false, inLibrary = lib
    )

    @Test
    fun theReadmeQuickStartAnswersInQobuzIds() {
        val library = (1..8).map { t("l$it", "a${it % 3}", "r${it % 4}", "Neo-Soul", true) }
        val candidates = (1..12).map { t("c$it", "u${it % 5}", "s$it", if (it % 2 == 0) "Neo-Soul" else "Trip-Hop", false) }
        val albums = (1..12).map {
            QobuzAlbumInput(
                qobuzId = "s$it", title = "Rs$it", artistQobuzId = "u${it % 5}", artistName = "Au${it % 5}",
                genre = if (it % 2 == 0) "Neo-Soul" else "Trip-Hop", label = "L", year = 2010, hires = false,
                tracksCount = 10, releaseType = "album", productType = "album"
            )
        }
        val now = 1_900_000_000_000L
        val plays = (1..8).map { PlayRecord("l$it", now - it * 600_000L, it % 4 != 0, PlaySource.LIBRARY) } +
            PlayRecord("not-in-the-catalogue", now - 1_000, true, PlaySource.SEARCH)

        val r = recommend(library, candidates, albums, plays, listOf("c2"), listOf("s4"), now)

        val known = (library + candidates).map { it.qobuzId }.toSet()
        assertTrue(r.tracks.isNotEmpty())
        assertTrue(r.tracks.all { it.trackQobuzId in known })
        assertFalse(r.tracks.any { it.trackQobuzId == "c2" })
        assertTrue(r.albums.isNotEmpty())
        assertFalse(r.albums.any { it.albumQobuzId == "s4" })
        assertTrue(r.shelf.isNotEmpty())
        assertTrue(r.mix.all { it in known } && "c2" !in r.mix)
        assertTrue(r.topRated.all { it.trackQobuzId.startsWith("l") })
        // every reason the engine gave has the phone's wording
        val texts = (r.tracks.flatMap { it.reasons } + r.albums.flatMap { it.reasons }).map { reasonText(it) }
        assertTrue(texts.isNotEmpty() && texts.all { it.isNotBlank() })
        assertEquals(
            "you listen to Jazz (affinity ${"%.2f".format(0.5f)})",
            reasonText(Reason.ReleaseGenreAffinity("Jazz", 0.5f))
        )
    }

    @Test
    fun pluggableProviderSignalsMergeAndRetractOverFfi() {
        val library = listOf(t("l1", "a0", "r0", "Rock", true))
        val candidates = listOf(
            t("c1", "u1", "s1", "Rock", false),
            t("c2", "u2", "s2", "Rock", false)
        )
        val catalog = QobuzCatalogBuilder()
            .addTracks(library)
            .addTracks(candidates)
            .build()
        val now = 1_900_000_000_000L
        val history = catalog.history(listOf(PlayRecord("l1", now - 600_000L, true, PlaySource.LIBRARY)), now)
        val tuning = defaultTuning().copy(explorationShare = 0f, flow = 0f, diversityWeight = 0f)
        val a0 = catalog.data.tracks[0].artistId
        val u2 = catalog.data.tracks[2].artistId

        Engine(catalog.data, tuning, defaultRatingSettings()).use { engine ->
            engine.setSignals(
                "custom-provider",
                SignalContribution(
                    provider = "custom-provider",
                    labels = listOf(LabelMetadata(labelKey = "LRock", totalReleases = 25)),
                    entityTags = listOf(
                        EntityTags(EntityTarget.Artist(a0), listOf(WeightedTag("krautrock", 1f))),
                        EntityTags(EntityTarget.Artist(u2), listOf(WeightedTag("krautrock", 1f)))
                    ),
                    similarityEdges = listOf(
                        SimilarityEdge(
                            seed = EntityTarget.Artist(a0),
                            candidate = EntityTarget.Artist(u2),
                            weight = 0.9f,
                            kind = SimilarityKind.CoListen
                        )
                    )
                )
            )
            val withSig = engine.suggest(history, 2, listOf(0), emptyList())
            assertEquals("c2", withSig.first().toQobuz(catalog).trackQobuzId)
            val excluded = engine.suggestExcluding(history, 1, listOf(0), emptyList(), listOf(2))
            assertEquals("c1", excluded.single().toQobuz(catalog).trackQobuzId)
            engine.removeSignals("custom-provider")
            engine.clearSignals()
        }
    }
}
