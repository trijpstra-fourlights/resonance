package com.resonance.music

import com.resonance.music.data.SettingsStore
import com.resonance.music.model.Catalog
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.model.orderedAlbumSongs
import com.resonance.music.play.Gain
import com.resonance.music.taste.ALBUM_DIAL_SIZE
import com.resonance.music.taste.ALBUM_UPSTREAM_BONUS
import com.resonance.music.taste.DIVERSITY_WEIGHT
import com.resonance.music.taste.EXPLORATION_SHARE
import com.resonance.music.taste.FLOW_WEIGHT
import com.resonance.music.taste.LIBRARY_SHARE
import com.resonance.music.taste.FOR_YOU_SECTIONS
import com.resonance.music.taste.MAX_ALBUMS_PER_ARTIST
import com.resonance.music.taste.MAX_PER_ARTIST
import com.resonance.music.taste.NOVELTY_WEIGHT
import com.resonance.music.taste.Recommender
import com.resonance.music.taste.ShelfEntry
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.Tuning
import com.resonance.music.taste.summarize
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.json.JSONObject
import org.junit.Test

/**
 * The rules this build shares with the desktop copy, pinned so a change in
 * either has to be deliberate: which releases may be offered as albums, the
 * whole-release treatment of a new discovery on the track shelf, the original's
 * own gain rule, and the engine settings a template carries.
 *
 * These run on the JVM: no device, no network.
 */
class ShelfAndSettingsTest {


    // ── what the For you screen offers, and in what order ────────────────────

    /**
     * The person said the phone's For you had become "just a list of tracks"
     * with no album suggestions, and that the picker had gone. Both are features
     * the app is supposed to keep (`app/FEATURES.md`). This pins the order, so
     * neither can quietly drop off the screen again: the wheel first, the
     * whole-release shelf second, then the tracks.
     */
    @Test
    fun the_for_you_screen_offers_the_wheel_and_the_album_shelf_first() {
        assertEquals("Quick pick", FOR_YOU_SECTIONS.first())
        assertEquals("Albums for you", FOR_YOU_SECTIONS[1])
        assertTrue("the track list is still there", FOR_YOU_SECTIONS.contains("Picks"))
        assertTrue("the wheel offers the top five", ALBUM_DIAL_SIZE == 5)
    }

    private fun oneTrack(album: String, qid: String, lib: Boolean = true): Catalog {
        val c = Catalog()
        c.put(qid, "Track $qid", "Ada Larkin", album, "Neo-Soul", "Northline", 2001, 240, 5, false, null, lib)
        return c
    }

    // ── what may be offered as an album ──────────────────────────────────────

    @Test
    fun a_release_qobuz_calls_an_album_is_one_even_with_a_single_track() {
        val c = oneTrack("Slow Light", "1")
        c.noteAlbum("Slow Light", 1, "album", "album")
        val key = c.albumKey("Slow Light")
        assertTrue(c.albumIsReleasedAlbum(key))
        assertFalse(c.albumIsSingleOrEp(key))
        assertEquals("album", c.albumKindLabel(key))
    }

    @Test
    fun a_single_is_never_offered_however_many_tracks_are_loaded() {
        val c = oneTrack("Paper Wire", "2")
        // Qobuz's own product kind is the field the original's two buckets use
        c.noteAlbum("Paper Wire", 1, "single", "single")
        val key = c.albumKey("Paper Wire")
        assertTrue(c.albumIsSingleOrEp(key))
        assertFalse(c.albumIsReleasedAlbum(key))
        assertEquals("single", c.albumKindLabel(key))
    }

    @Test
    fun product_type_single_wins_over_release_type_album() {
        // measured live on the desktop build: a release with release_type=album
        // and product_type=single is a single in Qobuz's own filing
        val c = oneTrack("Amber Shore", "3")
        c.noteAlbum("Amber Shore", 5, "album", "single")
        assertTrue(c.albumIsSingleOrEp(c.albumKey("Amber Shore")))
    }

    @Test
    fun an_ep_is_offered_only_when_it_is_asked_for() {
        val c = oneTrack("Salt Room", "4")
        c.noteAlbum("Salt Room", 5, "epmini", "")
        val key = c.albumKey("Salt Room")
        assertTrue(c.albumIsEp(key))
        assertFalse(c.albumIsReleasedAlbum(key))
        assertFalse(c.albumOffersOnAlbumShelf(key, includeEps = false))
        assertTrue(c.albumOffersOnAlbumShelf(key, includeEps = true))
        assertEquals("EP", c.albumKindLabel(key))
    }

    @Test
    fun a_release_qobuz_never_described_is_held_back_not_guessed_at() {
        // the artist-radio case: no release_type, no product_type, no size
        val c = oneTrack("Unknown Release", "5")
        val key = c.albumKey("Unknown Release")
        assertFalse(c.albumIsReleasedAlbum(key))
        assertFalse(c.albumOffersOnAlbumShelf(key, includeEps = true))
        assertEquals(1, c.albumUndescribedReleases())
    }

    @Test
    fun an_undescribed_release_with_a_real_size_is_offered() {
        val c = oneTrack("Night Air", "6")
        c.noteAlbum("Night Air", 11, "", "")
        assertTrue(c.albumIsReleasedAlbum(c.albumKey("Night Air")))
    }

    @Test
    fun the_album_shelf_leaves_singles_and_bare_releases_out_and_takes_eps_when_asked() {
        val c = Catalog()
        fun add(qid: String, album: String, count: Int, rt: String, pt: String) {
            c.put(qid, "Track $qid", "Ada Larkin", album, "Neo-Soul", "Northline", 2001, 240, 5, false, null, true)
            c.noteAlbum(album, count, rt, pt)
        }
        add("1", "Real Album", 10, "album", "album")
        add("2", "A Single", 1, "single", "single")
        add("3", "An EP", 5, "epmini", "album")
        add("4", "No Kind", 0, "", "")

        val history = listOf(PlayEvent(0, 3600, true, PlaySource.LIBRARY))
        val rec = Recommender(c)
        val profile = TasteProfile.build(c, history)

        val albumsOnly = rec.suggestAlbums(profile, history, 30, Tuning(explorationShare = 0f))
            .map { it.title }
        assertTrue("a real album is offered", albumsOnly.contains("Real Album"))
        assertFalse("a single is not", albumsOnly.contains("A Single"))
        assertFalse("an EP is not, by default", albumsOnly.contains("An EP"))
        assertFalse("an undescribed release is not", albumsOnly.contains("No Kind"))

        val withEps = rec.suggestAlbums(
            profile, history, 30, Tuning(explorationShare = 0f, includeEpsInAlbums = true)
        ).map { it.title }
        assertTrue("an EP is offered once it is asked for", withEps.contains("An EP"))
        assertFalse("a single still is not, either way", withEps.contains("A Single"))
    }

    // ── the track shelf's whole-release treatment ───────────────────────────

    @Test
    fun a_new_discovery_is_offered_as_the_whole_release_it_came_from() {
        val c = Catalog()
        // two tracks of a record the account does not hold, and one it does
        c.put("9", "Harbour Static", "The Quiet Hours", "Harbour Static", "Neo-Soul", "Kestrel", 2001, 240, 0, false, null, false)
        c.put("10", "Glass Signal", "The Quiet Hours", "Harbour Static", "Neo-Soul", "Kestrel", 2001, 240, 0, false, null, false)
        c.noteAlbum("Harbour Static", 8, "album", "album")
        c.put("11", "Quiet Season", "Ada Larkin", "Slow Light", "Neo-Soul", "Northline", 1998, 240, 9, false, null, true)

        val history = listOf(PlayEvent(2, 3600, true, PlaySource.LIBRARY))
        val profile = TasteProfile.build(c, history)
        val rec = Recommender(c)
        val entries = rec.shelfEntries(profile, history, 10, Tuning(explorationShare = 0f))

        val release = entries.filterIsInstance<ShelfEntry.Release>().firstOrNull()
        assertTrue("the record the account does not hold arrives as a release", release != null)
        assertEquals("Harbour Static", release!!.title)
        assertEquals(8, release.trackCount)
        assertEquals(2, release.songs.size)
        assertTrue(
            "and it is offered once, not once per track",
            entries.count { it is ShelfEntry.Release && it.title == "Harbour Static" } == 1
        )
        assertTrue(
            "a track the account already holds stays a track",
            entries.any { it is ShelfEntry.Track && it.song.title == "Quiet Season" }
        )
    }

    @Test
    fun turning_the_whole_release_treatment_off_keeps_every_pick_a_track() {
        val c = Catalog()
        c.put("9", "Harbour Static", "The Quiet Hours", "Harbour Static", "Neo-Soul", "Kestrel", 2001, 240, 0, false, null, false)
        val history = listOf(PlayEvent(0, 3600, true, PlaySource.LIBRARY))
        val profile = TasteProfile.build(c, history)
        val entries = Recommender(c).shelfEntries(
            profile, history, 10,
            Tuning(explorationShare = 0f, albumLevelNewDiscoveries = false)
        )
        assertTrue(entries.all { it is ShelfEntry.Track })
    }

    // ── the wheel's learning: what a waved-away sleeve teaches ───────────────

    /**
     * The person asked for the wheel to *learn* from what is waved away, not
     * just hide one card: a sleeve pushed off the wheel must not come back, and
     * the artist it was aimed at must fall with it — while a release by another
     * artist is untouched. The "less like the release you waved away" reason is
     * the engine's own statement that it learned, so the test reads that rather
     * than an ordering a tie could hide.
     */
    @Test
    fun waving_a_sleeve_away_teaches_the_shelf_rather_than_hiding_one_card() {
        val c = Catalog()
        fun add(qid: String, album: String, artist: String, genre: String) {
            c.put(qid, "Track $qid", artist, album, genre, "Northline", 2001, 240, 5, false, null, true)
            c.noteAlbum(album, 2, "album", "album")
        }
        // two releases by Ada, two by Bo, one by Cass
        add("1", "Ada One", "Ada Larkin", "Neo-Soul")
        add("2", "Ada Two", "Ada Larkin", "Neo-Soul")
        add("3", "Bo One", "Bo Vance", "Ambient")
        add("4", "Bo Two", "Bo Vance", "Ambient")
        add("5", "Cass One", "Cass Roy", "House")

        val history = listOf(PlayEvent(0, 3600, true, PlaySource.LIBRARY))
        val profile = TasteProfile.build(c, history)
        val rec = Recommender(c)
        val tuning = Tuning(explorationShare = 0f, maxAlbumsPerArtist = 2)

        val before = rec.suggestAlbums(profile, history, 10, tuning)
        assertTrue("both Ada releases ride the shelf before any wave", before.any { it.title == "Ada Two" })
        assertTrue(
            "nothing has been waved away yet",
            before.none { it.reasons.contains("less like the release you waved away") }
        )

        val keyAdaOne = c.albumKey("Ada One")
        val after = rec.suggestAlbums(profile, history, 10, tuning, dismissed = setOf(keyAdaOne))

        assertFalse(
            "the waved-away release itself never comes back",
            after.any { it.title == "Ada One" }
        )
        assertTrue(
            "her other release is pushed down — the artist was learned, not just the record",
            after.first { it.title == "Ada Two" }
                .reasons.contains("less like the release you waved away")
        )
        assertFalse(
            "a release by another artist is untouched by the swipe",
            after.first { it.title == "Cass One" }
                .reasons.contains("less like the release you waved away")
        )
    }

    // ── the release's own page: the whole release, in its own order ──────────

    /**
     * The person opened an album the picker had called "10 tracks" and saw only
     * the two that happened to be filed. The page now reads the release in full
     * and lists it in the release's own order; this pins that ordering, and that
     * a track sharing the release but missing from Qobuz's list is still shown
     * rather than hidden.
     */
    @Test
    fun an_opened_release_lists_its_tracks_in_the_releases_own_order() {
        val c = Catalog()
        // filed in reverse, as a paged upstream pull would leave them
        c.put("t4", "Fourth", "Ada Larkin", "Slow Light", "Neo-Soul", "Northline", 2001, 240, 0, false, null, false)
        c.put("t3", "Third", "Ada Larkin", "Slow Light", "Neo-Soul", "Northline", 2001, 240, 0, false, null, false)
        c.put("t2", "Second", "Ada Larkin", "Slow Light", "Neo-Soul", "Northline", 2001, 240, 0, false, null, false)
        c.put("t1", "First", "Ada Larkin", "Slow Light", "Neo-Soul", "Northline", 2001, 240, 0, false, null, false)
        c.put("x1", "Bonus", "Ada Larkin", "Slow Light", "Neo-Soul", "Northline", 2001, 240, 0, false, null, false)
        c.put("o1", "Elsewhere", "Bo Vance", "Other Record", "Ambient", "Kestrel", 2002, 200, 0, false, null, false)
        val key = c.albumKey("Slow Light")

        // with no known order, the catalogue order is used (all of the release)
        val plain = orderedAlbumSongs(null, c.songs, key).map { it.title }
        assertEquals(listOf("Fourth", "Third", "Second", "First", "Bonus"), plain)

        // Qobuz's own order wins, and the track it did not list is still shown
        val ordered = orderedAlbumSongs(
            listOf("t1", "t2", "t3", "t4"),
            c.songs,
            key
        ).map { it.title }
        assertEquals(listOf("First", "Second", "Third", "Fourth", "Bonus"), ordered)
    }

    // ── the release's own page: it can be opened even with no tracks held ────

    /**
     * The person opened an album the picker called "10 tracks" and the page
     * could not read it whole, because the suggestion was a release whose tracks
     * this app holds none of — so there was no song to read a Qobuz album id off
     * and no way to ask for the rest. The release's own size, kinds *and id* are
     * now remembered beside the album key and carried into the merged catalogue
     * the page reads from, so the page can agree with the picker and open it.
     */
    @Test
    fun a_release_keeps_its_qobuz_id_with_no_tracks_held_so_it_can_be_opened_whole() {
        val c = Catalog()
        // Qobuz described the release; none of its tracks were ever expanded
        c.noteAlbum("Long Player", 10, "album", "album", "qobuz-album-42")
        val key = c.albumKey("Long Player")
        assertEquals(10, c.albumTracksCount(key))
        assertEquals("qobuz-album-42", c.albumQobuzId(key))

        // the merged catalogue the album page reads from must know both, and
        // must keep the album under the same key the suggestion used
        val merged = Catalog()
        merged.addAll(c)
        assertEquals(key, merged.albumKey("Long Player"))
        assertEquals("qobuz-album-42", merged.albumQobuzId(key))
        assertEquals(10, merged.albumTracksCount(key))

        // a track arriving afterwards still fills the id in the ordinary way
        val withTrack = Catalog()
        withTrack.put(
            "t1", "One", "Ada Larkin", "Fresh Record", "Neo-Soul", "Northline",
            2001, 240, 0, false, null, false, "", "album-77"
        )
        assertEquals("album-77", withTrack.albumQobuzId(withTrack.albumKey("Fresh Record")))
    }

    // ── the original's own gain rule ────────────────────────────────────────

    @Test
    fun the_gain_rule_is_the_originals_cap_floor_and_nan_behaviour() {
        assertEquals(1f, Gain.apply(1.5f), 0f)
        assertEquals(0f, Gain.apply(-0.5f), 0f)
        assertEquals(0.5f, Gain.apply(0.5f), 0f)
        assertEquals(1f, Gain.apply(1f), 0f)
        // fmaxnm against a zeroed register: a gain that is not a number lands on
        // the floor, where a plain clamp would pass it through
        assertEquals(0f, Gain.apply(Float.NaN), 0f)
        assertEquals(1f, Gain.DEFAULT, 0f)
    }

    // ── the settings a template carries ─────────────────────────────────────

    @Test
    fun the_engine_settings_start_at_the_constants_the_engine_used() {
        val d = Tuning()
        assertEquals(EXPLORATION_SHARE, d.explorationShare, 0f)
        assertEquals(NOVELTY_WEIGHT, d.noveltyWeight, 0f)
        assertEquals(DIVERSITY_WEIGHT, d.diversityWeight, 0f)
        assertEquals(MAX_PER_ARTIST, d.maxPerArtist)
        assertEquals(MAX_ALBUMS_PER_ARTIST, d.maxAlbumsPerArtist)
        assertEquals(ALBUM_UPSTREAM_BONUS, d.albumUpstreamBonus, 0f)
        assertFalse("EPs are off by default", d.includeEpsInAlbums)
        assertTrue("whole-release discoveries are on by default", d.albumLevelNewDiscoveries)
        assertEquals(LIBRARY_SHARE, d.libraryShare, 0f)
        assertEquals(FLOW_WEIGHT, d.flow, 0f)
    }

    /** The two knobs of 2026-12-14 — the library share and the flow — are
     *  sliders, kept in a template under the desktop's own field names, and a
     *  file written before them reads with the defaults. */
    @Test
    fun the_library_share_and_the_flow_are_knobs_a_template_keeps() {
        val labels = Tuning.KNOBS.map { it.label }
        assertTrue(labels.contains("Library share"))
        assertTrue(labels.contains("Flow"))
        val share = Tuning.KNOBS.first { it.label == "Library share" }
        assertEquals(0.4f, share.get(share.set(Tuning(), 0.4f)), 0f)

        val t = Tuning(libraryShare = 0.1f, flow = 0.9f)
        val json = SettingsStore.tuningToJson(t)
        assertEquals(0.1, json.getDouble("library_share"), 1e-6)
        assertEquals(0.9, json.getDouble("flow"), 1e-6)
        val back = SettingsStore.tuningFromJson(json)
        assertEquals(0.1f, back.libraryShare, 1e-6f)
        assertEquals(0.9f, back.flow, 1e-6f)

        val old = SettingsStore.tuningFromJson(JSONObject().put("exploration_share", 0.3))
        assertEquals(LIBRARY_SHARE, old.libraryShare, 0f)
        assertEquals(FLOW_WEIGHT, old.flow, 0f)
        // out of range is clamped, like every other share
        assertEquals(1f, SettingsStore.tuningFromJson(JSONObject().put("library_share", 3.0)).libraryShare, 0f)
    }

    /** At most a quarter of a batch is the account's own library when the
     *  catalogue has music it does not hold — the report of 2026-12-14: "still
     *  suggests a lot from my saved albums/tracks". */
    @Test
    fun a_batch_is_mostly_music_the_account_does_not_hold() {
        val c = Catalog()
        for (i in 0 until 20) {
            c.put("l$i", "Lib $i", "Lib Artist $i", "Lib Album $i", "Northline", "Neo-Soul", 2001, 240, 0, false, null, true)
        }
        for (i in 0 until 20) {
            c.put("u$i", "New $i", "New Artist $i", "New Album $i", "Northline", "Neo-Soul", 2001, 240, 0, false, null, false)
        }
        val history = listOf(PlayEvent(0, 3600, true, PlaySource.LIBRARY))
        val rec = Recommender(c) { null }
        val picks = rec.suggest(TasteProfile.build(c, history, null), history, 10, Tuning(explorationShare = 0f))
        assertEquals(10, picks.size)
        val held = picks.count { c.songs[it.songId].inLibrary }
        assertTrue("library tracks in the batch: $held", held <= 3)
    }

    /** A skip sent from the phone pushes the skipped artist down the next
     *  batch: the play row's `skipped` reaches the engine. */
    @Test
    fun a_skipped_artist_falls_down_the_phone_batch() {
        val c = Catalog()
        for (i in 0 until 10) {
            c.put("t$i", "Track $i", "Artist $i", "Album $i", "Northline", "Neo-Soul", 2001, 240, 0, false, null, true)
        }
        // a second track by artist 1, never played
        c.put("t10", "Track 10", "Artist 1", "Album 10", "Northline", "Neo-Soul", 2001, 240, 0, false, null, true)
        val rec = Recommender(c) { null }
        fun rankOf10(history: List<PlayEvent>): Int {
            val picks = rec.suggest(
                TasteProfile.build(c, history, null), history, 5, Tuning(), emptySet(), setOf(0, 1)
            )
            val i = picks.indexOfFirst { it.songId == 10 }
            return if (i < 0) Int.MAX_VALUE else i
        }
        val played = listOf(
            PlayEvent(0, 3600, true, PlaySource.LIBRARY),
            PlayEvent(1, 3600, true, PlaySource.LIBRARY)
        )
        val before = rankOf10(played)
        val skipped = played + List(3) { PlayEvent(1, 3600, false, PlaySource.LIBRARY, skipped = true) }
        val after = rankOf10(skipped)
        assertTrue("rank of the skipped artist's other track: $before -> $after", after > before)
    }

    /** The profile leans towards what is played around the current hour. */
    @Test
    fun plays_around_the_current_hour_weigh_more() {
        val c = Catalog()
        c.put("m", "Morning", "Ada Larkin", "Slow Light", "Northline", "Neo-Soul", 1998, 240, 0, false, null, true)
        c.put("e", "Evening", "The Quiet Hours", "Harbour Static", "Kestrel", "Trip-Hop", 2001, 240, 0, false, null, true)
        val history = listOf(
            PlayEvent(0, 3600, true, PlaySource.LIBRARY, localHour = 8),
            PlayEvent(1, 3600, true, PlaySource.LIBRARY, localHour = 20)
        )
        val morning = TasteProfile.build(c, history, nowHour = 8)
        assertEquals("Neo-Soul", morning.topGenres(1).first().first)
        val evening = TasteProfile.build(c, history, nowHour = 20)
        assertEquals("Trip-Hop", evening.topGenres(1).first().first)
        val noClock = TasteProfile.build(c, history, nowHour = null)
        assertEquals(noClock.genre["Neo-Soul"]!!, noClock.genre["Trip-Hop"]!!, 1e-6f)
    }

    @Test
    fun a_starter_template_changes_what_the_engine_does() {
        val c = Catalog()
        for (i in 0 until 12) {
            c.put("$i", "Track $i", "Artist $i", "Album $i", "Neo-Soul", "Northline", 2001, 240, 0, false, null, false)
        }
        val history = listOf(PlayEvent(0, 3600, true, PlaySource.LIBRARY))
        val profile = TasteProfile.build(c, history)
        val rec = Recommender(c)

        // one knob moved, and the batch's composer follows it
        val tuning = Tuning(explorationShare = 0f, maxPerArtist = 0)
        val strict = rec.suggest(profile, history, 5, tuning)
        assertEquals("no artist may appear at all", 0, strict.size)
        assertTrue(rec.suggest(profile, history, 5, Tuning(explorationShare = 0f)).isNotEmpty())
    }

    @Test
    fun a_template_says_what_it_does() {
        val text = summarize(com.resonance.music.taste.starterTemplates().first { it.name == "Adventurous" })
        assertTrue(text.contains("EPs on the album shelf"))
        assertTrue(text.contains("whole releases"))
    }
}
