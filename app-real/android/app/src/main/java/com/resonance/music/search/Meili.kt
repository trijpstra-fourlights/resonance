package com.resonance.music.search

import com.resonance.music.model.Catalog
import com.resonance.music.model.Kind
import com.resonance.music.taste.ffi.SearchEngine as FfiSearchEngine
import com.resonance.music.taste.ffi.SearchKind as FfiSearchKind
import com.resonance.music.taste.searchCatalogData

/**
 * The phone's face of the shared search engine.
 *
 * The engine itself lives in `app-real/search` and is reached through the same
 * `.so` as the taste engine. This file keeps only the small pure helpers the
 * JVM tests pin (normalisation, tokenising, the typo budget) and a thin
 * [SearchIndex] wrapper, so the phone and the desktop rank a query with exactly
 * the same Rust code.
 *
 * The person's "better (meilisearch-based) search": normalised tokenising,
 * prefix matching, typo tolerance by edit distance, per-field weights, an
 * exact-phrase bonus and a popularity tie-break. The original app only runs a
 * SQLite FTS4 `MATCH` over four columns on the device.
 */
object Meili {
    /** The typo budget, by query-word length: Meilisearch's documented default
     *  (1 edit from 4 characters, 2 from 5), not a value from the APK. Kept in
     *  Kotlin only for the test that pins it; the engine uses the shared Rust
     *  implementation. */
    fun typoBudget(len: Int): Int = when {
        len >= 5 -> 2
        len >= 4 -> 1
        else -> 0
    }

    /** Accent folding and punctuation collapsing, the same normal form the
     *  shared engine uses. Kept here so the test can read it without an FFI
     *  round-trip. */
    fun normalise(s: String): String {
        val out = StringBuilder(s.length)
        var lastSpace = true
        for (raw in s) {
            val c = when (raw) {
                'á', 'à', 'â', 'ä', 'ã', 'å', 'Á', 'À', 'Â', 'Ä', 'Ã', 'Å' -> 'a'
                'é', 'è', 'ê', 'ë', 'É', 'È', 'Ê', 'Ë' -> 'e'
                'í', 'ì', 'î', 'ï', 'Í', 'Ì', 'Î', 'Ï' -> 'i'
                'ó', 'ò', 'ô', 'ö', 'õ', 'Ó', 'Ò', 'Ô', 'Ö', 'Õ' -> 'o'
                'ú', 'ù', 'û', 'ü', 'Ú', 'Ù', 'Û', 'Ü' -> 'u'
                'ç', 'Ç' -> 'c'
                'ñ', 'Ñ' -> 'n'
                else -> raw
            }
            if (c.isLetterOrDigit()) {
                out.append(c.lowercaseChar())
                lastSpace = false
            } else if (!lastSpace) {
                out.append(' ')
                lastSpace = true
            }
        }
        return out.toString().trim()
    }

    fun tokensOf(s: String): List<String> =
        normalise(s).split(' ').filter { it.isNotEmpty() }
}

/** One row of a local search. */
data class Hit(
    val kind: Kind,
    val id: Int,
    val score: Float,
    val matchedFields: List<String>,
    val exactPhrase: Boolean
)

data class SearchResults(
    val hits: List<Hit> = emptyList(),
    val byKind: Map<String, Int> = emptyMap(),
    val byGenre: List<Pair<String, Int>> = emptyList(),
    val byAuthor: List<Pair<String, Int>> = emptyList(),
    val query: String = ""
) {
    val isEmpty: Boolean get() = hits.isEmpty()
}

private fun FfiSearchKind.toModel(): Kind = when (this) {
    FfiSearchKind.TRACK -> Kind.TRACK
    FfiSearchKind.ALBUM -> Kind.ALBUM
    FfiSearchKind.ARTIST -> Kind.ARTIST
    FfiSearchKind.PLAYLIST -> Kind.PLAYLIST
}

private fun Kind.toFfi(): FfiSearchKind = when (this) {
    Kind.TRACK -> FfiSearchKind.TRACK
    Kind.ALBUM -> FfiSearchKind.ALBUM
    Kind.ARTIST -> FfiSearchKind.ARTIST
    Kind.PLAYLIST -> FfiSearchKind.PLAYLIST
}

/**
 * The local index over one catalogue. The shared Rust engine holds the postings;
 * this object only converts the catalogue once and maps the hits back to the
 * phone's own [Kind].
 */
class SearchIndex(private val cat: Catalog) {
    private val data = searchCatalogData(cat)
    private val engine = FfiSearchEngine(data)

    fun search(query: String, kind: Kind? = null, genre: String? = null): SearchResults {
        if (query.isBlank()) return SearchResults(query = query)
        val res = engine.search(data, query, kind?.toFfi(), genre)
        val hits = res.hits.map {
            Hit(
                kind = it.kind.toModel(),
                id = it.id,
                score = it.score,
                matchedFields = it.matchedFields,
                exactPhrase = it.exactPhrase
            )
        }
        return SearchResults(
            hits = hits,
            byKind = res.byKind.associate { it.value to it.count },
            byGenre = res.byGenre.map { it.value to it.count },
            byAuthor = res.byAuthor.map { it.value to it.count },
            query = res.tookQuery
        )
    }
}
