package com.resonance.music.search

import com.resonance.music.model.Catalog
import com.resonance.music.model.Kind

/**
 * The search engine — the person's "better (meilisearch-based) search".
 *
 * Qobuz's own app sends the query to its server (`catalog/search`) and, on the
 * device, only runs a SQLite FTS4 `MATCH` over four columns. This is a local
 * Meilisearch-shaped index instead: normalised tokenising, prefix matching, typo
 * tolerance by edit distance, per-field weights, an exact-phrase bonus and a
 * popularity tie-break, with facets and a genre filter.
 *
 * The numbers are the same ones the desktop build carries, so the phone and the
 * desktop rank identically.
 */
object Meili {
    const val N_FIELDS = 5
    val FIELD_NAMES = listOf("title", "artist", "album", "label", "genre")
    val FIELD_WEIGHTS = floatArrayOf(1.00f, 0.90f, 0.70f, 0.50f, 0.40f)

    /** The typo budget, by query-word length: Meilisearch's documented default
     *  (1 edit from 4 characters, 2 from 5), not a value from the APK. */
    fun typoBudget(len: Int): Int = when {
        len >= 5 -> 2
        len >= 4 -> 1
        else -> 0
    }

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

    fun editDistance(a: String, b: String, budget: Int): Int {
        if (Math.abs(a.length - b.length) > budget) return budget + 1
        var prev = IntArray(b.length + 1) { it }
        var cur = IntArray(b.length + 1)
        for (i in 1..a.length) {
            cur[0] = i
            var rowMin = cur[0]
            for (j in 1..b.length) {
                val cost = if (a[i - 1] == b[j - 1]) 0 else 1
                cur[j] = minOf(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + cost)
                rowMin = minOf(rowMin, cur[j])
            }
            if (rowMin > budget) return budget + 1
            val t = prev
            prev = cur
            cur = t
        }
        return prev[b.length]
    }
}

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
    val query: String = ""
) {
    val isEmpty: Boolean get() = hits.isEmpty()
}

private class Posting(val doc: Int, val field: Int, val tf: Int)

class SearchIndex(private val cat: Catalog) {
    private val postings = HashMap<String, MutableList<Posting>>()
    private val tokens: Array<String>
    private var maxPlays = 1f

    init {
        for (t in cat.songs) {
            add(0, t.id, t.title)
            add(1, t.id, t.artist)
            add(2, t.id, t.album)
            add(3, t.id, t.label)
            add(4, t.id, t.genre)
            add(4, t.id, t.parent)
            if (t.plays > maxPlays) maxPlays = t.plays.toFloat()
        }
        tokens = postings.keys.sorted().toTypedArray()
    }

    private fun add(field: Int, doc: Int, text: String) {
        val counts = HashMap<String, Int>()
        for (tok in Meili.tokensOf(text)) counts[tok] = (counts[tok] ?: 0) + 1
        for ((tok, tf) in counts) {
            postings.getOrPut(tok) { ArrayList() }.add(Posting(doc, field, tf))
        }
    }

    /** Every indexed token that matches a query token, with how good the match is. */
    private fun matchToken(q: String): List<Pair<String, Float>> {
        val out = ArrayList<Pair<String, Float>>()
        val budget = Meili.typoBudget(q.length)
        var i = lowerBound(q)
        while (i < tokens.size && tokens[i].startsWith(q)) {
            out.add(tokens[i] to if (tokens[i] == q) 1.0f else 0.88f)
            i++
        }
        if (budget > 0) {
            for (tok in tokens) {
                if (tok == q || tok.startsWith(q)) continue
                val d = Meili.editDistance(q, tok, budget)
                if (d in 1..budget) out.add(tok to (1f - 0.18f * d))
            }
        }
        return out
    }

    private fun lowerBound(q: String): Int {
        var lo = 0
        var hi = tokens.size
        while (lo < hi) {
            val mid = (lo + hi) ushr 1
            if (tokens[mid] < q) lo = mid + 1 else hi = mid
        }
        return lo
    }

    fun search(query: String, kind: Kind? = null, genre: String? = null): SearchResults {
        val qTokens = Meili.tokensOf(query)
        if (qTokens.isEmpty()) return SearchResults(query = query)

        val docScore = HashMap<Int, Float>()
        val docFields = HashMap<Int, FloatArray>()
        val phrase = Meili.normalise(query)

        for (q in qTokens) {
            for ((tok, quality) in matchToken(q)) {
                val post = postings[tok] ?: continue
                for (p in post) {
                    val tf = 1f + Math.log(p.tf.toDouble()).toFloat()
                    val inc = Meili.FIELD_WEIGHTS[p.field] * quality * tf
                    docScore[p.doc] = (docScore[p.doc] ?: 0f) + inc
                    val fs = docFields.getOrPut(p.doc) { FloatArray(Meili.N_FIELDS) }
                    fs[p.field] += inc
                }
            }
        }

        val hits = ArrayList<Hit>()
        for ((doc, baseScore) in docScore) {
            val t = cat.songs[doc]
            var score = baseScore
            var exact = false
            if (phrase.isNotEmpty() && Meili.normalise(t.title).contains(phrase)) {
                score += 1.4f
                exact = true
            }
            val artistN = Meili.normalise(t.artist)
            val albumN = Meili.normalise(t.album)
            if (phrase.isNotEmpty() && (artistN.contains(phrase) || albumN.contains(phrase))) {
                score += 0.7f
                exact = true
            }
            // popularity tie-break, the job the server's ranking does for the original
            val pop = Math.log(1.0 + t.plays) / Math.log(1.0 + maxPlays.toDouble()).coerceAtLeast(1.0001)
            score += 0.30f * pop.toFloat()

            if (genre != null && t.genre != genre && t.parent != genre) continue

            val matched = ArrayList<String>()
            docFields[doc]?.forEachIndexed { i, v ->
                if (v > 0f) matched.add(Meili.FIELD_NAMES[i])
            }
            hits.add(Hit(Kind.TRACK, doc, score, matched, exact))
        }

        // albums and artists are their own documents, scored from their best track
        val albumBest = HashMap<Int, Float>()
        for (h in hits) {
            if (h.kind != Kind.TRACK) continue
            val a = cat.songs[h.id].albumKey
            if ((albumBest[a] ?: 0f) < h.score) albumBest[a] = h.score
        }
        for ((aid, score) in albumBest) {
            val title = cat.albumTitle(aid)
            var s = score * 0.92f
            val p = phrase.isNotEmpty() && Meili.normalise(title).contains(phrase)
            if (p) s += 1.0f
            hits.add(Hit(Kind.ALBUM, aid, s, listOf("album"), p))
        }
        val artistBest = HashMap<Int, Float>()
        for (h in hits) {
            if (h.kind != Kind.TRACK) continue
            val a = cat.songs[h.id].artistKey
            if ((artistBest[a] ?: 0f) < h.score) artistBest[a] = h.score
        }
        for ((arid, score) in artistBest) {
            val name = cat.artistName(arid)
            var s = score * 0.85f
            val p = phrase.isNotEmpty() && Meili.normalise(name).contains(phrase)
            if (p) s += 1.2f
            val all = qTokens.all { q ->
                Meili.tokensOf(name).any { t -> t.startsWith(q) || Meili.editDistance(q, t, 2) <= 2 }
            }
            if (all) s += 1.6f
            hits.add(Hit(Kind.ARTIST, arid, s, listOf("artist"), p))
        }

        val filtered = if (kind == null) hits else hits.filter { it.kind == kind }
        val sorted = filtered.sortedWith(
            compareByDescending<Hit> { it.score }.thenByDescending { it.exactPhrase }
        ).take(200)

        val byKind = sorted.groupingBy { it.kind.label }.eachCount()
        val byGenre = HashMap<String, Int>()
        for (h in sorted) {
            val g = when (h.kind) {
                Kind.TRACK -> cat.songs[h.id].genre
                Kind.ALBUM -> cat.songs.firstOrNull { it.albumKey == h.id }?.genre ?: ""
                Kind.ARTIST -> cat.songs.firstOrNull { it.artistKey == h.id }?.genre ?: ""
                Kind.PLAYLIST -> ""
            }
            val key = g.ifBlank { "No genre" }
            byGenre[key] = (byGenre[key] ?: 0) + 1
        }
        val genres = byGenre.entries.sortedWith(
            compareByDescending<Map.Entry<String, Int>> { it.value }.thenBy { it.key }
        ).take(10).map { it.key to it.value }

        return SearchResults(sorted, byKind, genres, query)
    }
}
