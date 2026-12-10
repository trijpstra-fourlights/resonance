package com.resonance.music.taste.qobuz

// The engine's answers, turned back into Qobuz ids. Every answer names engine
// positions, which are only valid for the catalogue the engine was given, so map
// with the same [QobuzCatalog] whose `data` the `Engine` holds.

import com.resonance.music.taste.ffi.AlbumSuggestion
import com.resonance.music.taste.ffi.RatedItem
import com.resonance.music.taste.ffi.Reason
import com.resonance.music.taste.ffi.ShelfEntry
import com.resonance.music.taste.ffi.Suggestion

data class QobuzTrackSuggestion(
    val trackQobuzId: String,
    val score: Float,
    val reasons: List<Reason>,
    /** Drawn from the stretch share (outside the profile), not from the taste match. */
    val exploratory: Boolean
)

data class QobuzAlbumSuggestion(
    val albumQobuzId: String,
    val score: Float,
    val reasons: List<Reason>,
    val exploratory: Boolean
)

/** One entry of the mixed track shelf: a track, or a whole release offered in
 *  its place (`Tuning.albumLevelNewDiscoveries`). */
sealed class QobuzShelfEntry {
    data class Track(
        val trackQobuzId: String,
        val suggestion: QobuzTrackSuggestion
    ) : QobuzShelfEntry()

    data class Release(
        val albumQobuzId: String,
        val trackQobuzIds: List<String>,
        val firstTrackQobuzId: String,
        val reason: Reason,
        val exploratory: Boolean
    ) : QobuzShelfEntry()
}

data class QobuzRatedItem(
    val trackQobuzId: String,
    /** The computed item rating (recency × launches × plays), not a user score. */
    val rating: Int,
    val breakdown: String
)

fun Suggestion.toQobuz(catalog: QobuzCatalog): QobuzTrackSuggestion =
    QobuzTrackSuggestion(catalog.trackQobuzId(trackId), score, reasons, exploratory)

fun AlbumSuggestion.toQobuz(catalog: QobuzCatalog): QobuzAlbumSuggestion =
    QobuzAlbumSuggestion(catalog.albumQobuzId(albumId), score, reasons, exploratory)

fun ShelfEntry.toQobuz(catalog: QobuzCatalog): QobuzShelfEntry = when (this) {
    is ShelfEntry.Track -> QobuzShelfEntry.Track(
        catalog.trackQobuzId(trackId),
        suggestion.toQobuz(catalog)
    )
    is ShelfEntry.Release -> QobuzShelfEntry.Release(
        albumQobuzId = catalog.albumQobuzId(albumId),
        trackQobuzIds = catalog.trackQobuzIds(trackIds),
        firstTrackQobuzId = catalog.trackQobuzId(firstTrackId),
        reason = reason,
        exploratory = exploratory
    )
}

fun RatedItem.toQobuz(catalog: QobuzCatalog): QobuzRatedItem =
    QobuzRatedItem(catalog.trackQobuzId(trackId), rating, breakdown)
