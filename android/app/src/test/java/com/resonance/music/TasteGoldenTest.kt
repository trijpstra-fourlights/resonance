package com.resonance.music

import com.resonance.music.model.Catalog
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.taste.FLOW_WEIGHT
import com.resonance.music.taste.KNOWN_ARTIST_SHARE
import com.resonance.music.taste.LIBRARY_SHARE
import com.resonance.music.taste.Recommender
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.Tuning
import com.resonance.music.taste.mixFromHistory
import com.resonance.music.taste.radioSeedPlan
import com.resonance.music.taste.topRatedItems
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * The shared golden fixture, replayed through the Kotlin → UniFFI → Rust path.
 *
 * `taste/tests/fixtures/taste.json` is what `cargo test -p resonance-taste
 * --test golden` pins on the Rust side. If the phone's mapper or the FFI layer
 * changes an answer, this test fails against the same expected block.
 */
class TasteGoldenTest {

    private fun fixture(): JSONObject {
        var dir = File(System.getProperty("user.dir") ?: ".").absoluteFile
        while (true) {
            val candidate = File(dir, "taste/tests/fixtures/taste.json")
            if (candidate.isFile) return JSONObject(candidate.readText())
            dir = dir.parentFile ?: error("taste/tests/fixtures/taste.json was not found")
        }
    }

    private fun catalog(root: JSONObject): Catalog {
        val json = root.getJSONObject("catalog")
        val cat = Catalog()
        val tracks = json.getJSONArray("tracks")
        for (i in 0 until tracks.length()) {
            val t = tracks.getJSONObject(i)
            cat.put(
                qid = t.getString("qobuz_id"),
                title = t.getString("title"),
                artist = json.getJSONArray("artists")
                    .getJSONObject(t.getInt("artist_id")).getString("name"),
                album = json.getJSONArray("albums")
                    .getJSONObject(t.getInt("album_id")).getString("title"),
                label = t.getString("label"),
                genre = t.getString("genre"),
                year = t.getInt("year"),
                durationS = t.getInt("duration_s"),
                plays = t.getInt("plays"),
                hires = t.getBoolean("hires"),
                cover = null,
                inLibrary = t.getBoolean("in_library"),
                artistQid = json.getJSONArray("artists")
                    .getJSONObject(t.getInt("artist_id")).getString("qobuz_id"),
                albumQid = json.getJSONArray("albums")
                    .getJSONObject(t.getInt("album_id")).getString("qobuz_id"),
                albumTracksCount = json.getJSONArray("albums")
                    .getJSONObject(t.getInt("album_id")).getInt("tracks_count"),
                albumReleaseType = json.getJSONArray("albums")
                    .getJSONObject(t.getInt("album_id")).getString("release_type"),
                albumProductType = json.getJSONArray("albums")
                    .getJSONObject(t.getInt("album_id")).getString("product_type")
            )
        }
        return cat
    }

    private fun history(root: JSONObject): List<PlayEvent> {
        val rows = root.getJSONArray("history")
        return (0 until rows.length()).map { i ->
            val e = rows.getJSONObject(i)
            PlayEvent(
                e.getInt("track_id"),
                e.getLong("age_s"),
                e.getBoolean("completed"),
                PlaySource.valueOf(e.getString("source").uppercase()),
                // both optional in the fixture (`#[serde(default)]` on the
                // Rust side), added 2026-12-14
                skipped = e.optBoolean("skipped", false),
                localHour = if (e.isNull("local_hour")) null else e.getInt("local_hour")
            )
        }
    }

    private fun tuning(root: JSONObject): Tuning {
        val t = root.getJSONObject("tuning")
        return Tuning(
            explorationShare = t.getDouble("exploration_share").toFloat(),
            alreadyPlayedPenalty = t.getDouble("already_played_penalty").toFloat(),
            noveltyWeight = t.getDouble("novelty_weight").toFloat(),
            diversityWeight = t.getDouble("diversity_weight").toFloat(),
            upstreamTrackBonus = t.getDouble("upstream_track_bonus").toFloat(),
            maxPerArtist = t.getInt("max_per_artist"),
            albumAlreadyPlayedPenalty = t.getDouble("album_already_played_penalty").toFloat(),
            albumUpstreamBonus = t.getDouble("album_upstream_bonus").toFloat(),
            maxAlbumsPerArtist = t.getInt("max_albums_per_artist"),
            includeEpsInAlbums = t.getBoolean("include_eps_in_albums"),
            albumLevelNewDiscoveries = t.getBoolean("album_level_new_discoveries"),
            // optional in the fixture (the Rust `Tuning` is `#[serde(default)]`):
            // absent means the engine's own defaults, as on the Rust side
            libraryShare = t.optDouble("library_share", LIBRARY_SHARE.toDouble()).toFloat(),
            flow = t.optDouble("flow", FLOW_WEIGHT.toDouble()).toFloat(),
            knownArtistShare = t.optDouble("known_artist_share", KNOWN_ARTIST_SHARE.toDouble()).toFloat()
        )
    }

    private fun ints(root: JSONObject, key: String): List<Int> {
        val a = root.getJSONArray(key)
        return (0 until a.length()).map { a.getInt(it) }
    }

    private fun strings(root: JSONObject, key: String): List<String> {
        val a = root.getJSONArray(key)
        return (0 until a.length()).map { a.getString(it) }
    }

    @Test
    fun the_shared_fixture_matches_through_the_ffi() {
        val root = fixture()
        val expected = root.getJSONObject("expected")
        val cat = catalog(root)
        val history = history(root)
        val tune = tuning(root)
        val skip = ints(root, "skip").toSet()
        val dismissed = ints(root, "dismissed").toSet()
        val dismissedAlbums = ints(root, "dismissed_albums").toSet()
        // the fixture's own hour (`now_hour`, added 2026-12-14): the Rust golden
        // builds its profile with `TasteProfile::build_for(.., now_hour)`, so the
        // phone hands the engine the same hour instead of its clock, and the
        // fixture's `local_hour` / `skipped` rows pin the FFI mapping of both
        // `PlayEvent` fields. Absent means no clock, as on the Rust side.
        val nowHour: Int? = if (root.isNull("now_hour")) null else root.getInt("now_hour")
        val profile = TasteProfile.build(cat, history, nowHour = nowHour)

        // profile
        val expectedProfile = expected.getJSONObject("profile")
        assertEquals(expectedProfile.getInt("plays"), profile.plays)
        assertEquals(expectedProfile.getInt("window_plays"), profile.windowPlays)
        val topGenres = expectedProfile.getJSONArray("top_genres")
        assertEquals(
            topGenres.getJSONArray(0).getString(0),
            profile.topGenres(1).first().first
        )

        // radio seeds
        val expectedRadio = expected.getJSONArray("radio_albums")
        val (albums, artists) = radioSeedPlan(strings(root, "radio_albums"), strings(root, "radio_artists"))
        assertEquals((0 until expectedRadio.length()).map { expectedRadio.getString(it) }, albums)
        assertEquals(strings(expected, "radio_artists"), artists)

        // mixes are the same ids, in the same order
        assertEquals(
            ints(expected, "mix"),
            mixFromHistory(cat, history, skip, root.getInt("mix_target"), root.getLong("mix_seed"))
        )

        // the original's ranked list
        val expectedTop = expected.getJSONArray("top_rated")
        val top = topRatedItems(cat, history, root.getInt("top_n"))
        assertEquals(expectedTop.length(), top.size)
        for (i in 0 until top.size) {
            assertEquals(expectedTop.getJSONObject(i).getInt("track_id"), top[i].songId)
            assertEquals(expectedTop.getJSONObject(i).getInt("rating"), top[i].rating)
        }

        // suggestions
        val rec = Recommender(cat) { nowHour }
        val expectedSuggest = expected.getJSONArray("suggest")
        val suggest = rec.suggest(
            profile, history, root.getInt("suggest_n"), tune, dismissed, skip
        )
        assertEquals(
            "the track batch",
            (0 until expectedSuggest.length()).map { expectedSuggest.getJSONObject(it).getInt("track_id") },
            suggest.map { it.songId }
        )
        for (i in 0 until suggest.size) {
            val want = expectedSuggest.getJSONObject(i)
            assertEquals(want.getDouble("score").toFloat(), suggest[i].score, 1e-4f)
            assertEquals(want.getBoolean("exploratory"), suggest[i].exploratory)
        }

        // the album shelf, by title (the phone's album keys are its own)
        val albumsJson = root.getJSONObject("catalog").getJSONArray("albums")
        fun titleOf(id: Int): String = albumsJson.getJSONObject(id).getString("title")
        val expectedAlbums = expected.getJSONArray("suggest_albums")
        val shelf = rec.suggestAlbums(profile, history, root.getInt("albums_n"), tune, dismissedAlbums)
        assertEquals(
            "the release shelf",
            (0 until expectedAlbums.length()).map {
                titleOf(expectedAlbums.getJSONObject(it).getInt("album_id"))
            },
            shelf.map { it.title }
        )
        for (i in 0 until shelf.size) {
            assertEquals(
                expectedAlbums.getJSONObject(i).getDouble("score").toFloat(),
                shelf[i].score,
                1e-4f
            )
            assertEquals(
                expectedAlbums.getJSONObject(i).getBoolean("exploratory"),
                shelf[i].exploratory
            )
        }

        // cold start
        val expectedCold = expected.getJSONArray("cold_start_tracks")
        val cold = rec.suggest(TasteProfile(), emptyList(), root.getInt("suggest_n"))
        assertEquals(
            (0 until expectedCold.length()).map { expectedCold.getJSONObject(it).getInt("track_id") },
            cold.map { it.songId }
        )

        // the collapsing shelf: kinds and the first release's title
        val expectedShelf = expected.getJSONArray("shelf")
        val entries = rec.shelfEntries(profile, history, root.getInt("suggest_n"), tune, dismissed, skip)
        assertEquals(expectedShelf.length(), entries.size)
        for (i in 0 until entries.size) {
            val want = expectedShelf.getJSONObject(i)
            when (val entry = entries[i]) {
                is com.resonance.music.taste.ShelfEntry.Track -> {
                    assertEquals("track", want.getString("kind"))
                    assertEquals(want.getInt("track_id"), entry.song.id)
                }
                is com.resonance.music.taste.ShelfEntry.Release -> {
                    assertEquals("release", want.getString("kind"))
                    assertEquals(titleOf(want.getInt("album_id")), entry.title)
                    assertTrue(entry.songs.isNotEmpty())
                }
            }
        }
    }
}
