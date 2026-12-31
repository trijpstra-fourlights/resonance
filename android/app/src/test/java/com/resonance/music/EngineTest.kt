package com.resonance.music

import com.resonance.music.data.Browse
import com.resonance.music.model.Catalog
import com.resonance.music.model.Kind
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import com.resonance.music.net.Credentials
import com.resonance.music.net.NATIVE_APP_ID
import com.resonance.music.net.NATIVE_OAUTH_SECRET
import com.resonance.music.net.OAuth
import com.resonance.music.net.QobuzException
import com.resonance.music.net.RemoteAlbum
import com.resonance.music.net.RemoteArtist
import com.resonance.music.net.RemotePopular
import com.resonance.music.net.RemoteTrack
import com.resonance.music.net.SearchReply
import com.resonance.music.search.Meili
import com.resonance.music.search.SearchIndex
import com.resonance.music.search.rankQuery
import com.resonance.music.taste.ffi.SearchThrottle
import com.resonance.music.taste.MAX_PER_ARTIST
import com.resonance.music.taste.MIX_TRACKS_PER_ARTIST
import com.resonance.music.taste.RATING_CEILING
import com.resonance.music.taste.Recommender
import com.resonance.music.taste.ShelfEntry
import com.resonance.music.taste.TasteProfile
import com.resonance.music.taste.Tuning
import com.resonance.music.taste.albumsOf
import com.resonance.music.taste.itemRating
import com.resonance.music.taste.itemRatingBreakdown
import com.resonance.music.taste.mixFromHistory
import com.resonance.music.taste.radioSeedPlan
import com.resonance.music.taste.suggestionWindow
import com.resonance.music.taste.topRatedItems
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The engines the person asked for, pinned so a change in either has to be
 *  deliberate. These run on the JVM: no device, no network. */
class EngineTest {

    private fun catalog(): Catalog {
        val c = Catalog()
        fun t(qid: String, title: String, artist: String, album: String, genre: String, label: String, year: Int, plays: Int = 10, lib: Boolean = true) {
            c.put(qid, title, artist, album, label, genre, year, 240, plays, false, null, lib)
        }
        // Ada Larkin — Neo-Soul, 4 tracks over two albums
        t("1", "Quiet Season", "Ada Larkin", "Slow Light", "Neo-Soul", "Northline", 1998)
        t("2", "Paper Wire", "Ada Larkin", "Slow Light", "Neo-Soul", "Northline", 1998)
        t("3", "Salt Room", "Ada Larkin", "Night Air", "Neo-Soul", "Northline", 2003)
        t("4", "Amber Shore", "Ada Larkin", "Night Air", "Neo-Soul", "Northline", 2003)
        // Harbour Static — Trip-Hop
        t("5", "Harbour Static", "The Quiet Hours", "Harbour Static", "Trip-Hop", "Kestrel", 2001)
        t("6", "Glass Signal", "The Quiet Hours", "Harbour Static", "Trip-Hop", "Kestrel", 2001)
        // something rare, from a different world
        t("7", "Folded Maps", "Elif Kaplan", "Folded Maps", "Experimental", "Paper Lantern", 2022, plays = 1)
        t("8", "Café Noir", "Junko Mori", "Small Rooms", "Modern Jazz", "Paper Lantern", 2007)
        return c
    }

    @Test
    fun accents_and_punctuation_fold_away() {
        assertEquals("cafe noir", Meili.normalise("Café Noir"))
        assertEquals(listOf("harbour", "static"), Meili.tokensOf("Harbour-Static!"))
    }

    @Test
    fun typos_are_tolerated_from_four_letters() {
        assertEquals(0, Meili.typoBudget(3))
        assertEquals(1, Meili.typoBudget(4))
        assertEquals(2, Meili.typoBudget(9))
        val idx = SearchIndex(catalog())
        // "larkn" is one edit from "larkin"
        val hits = idx.search("larkn")
        assertTrue("a typo still finds the artist", hits.hits.any { it.kind == Kind.ARTIST })
        // and a two-edit typo on a long word
        assertTrue(SearchIndex(catalog()).search("harbur statik").hits.isNotEmpty())
    }

    @Test
    fun prefixes_match_while_typing() {
        val hits = SearchIndex(catalog()).search("harb")
        assertTrue(hits.hits.any { it.kind == Kind.TRACK })
    }

    @Test
    fun a_title_match_outranks_a_label_match() {
        val cat = catalog()
        // "paper" appears in a title and in a label name
        cat.put("9", "Evening", "Someone", "Album", "Folk", "Paper", 2010, 240, 1, false, null, true)
        val hits = SearchIndex(cat).search("paper").hits.filter { it.kind == Kind.TRACK }
        assertTrue(hits.first().matchedFields.contains("title"))
    }

    @Test
    fun a_word_nobody_has_does_not_kill_the_query() {
        val hits = SearchIndex(catalog()).search("quiet zzzzqqq")
        assertTrue("the matching word still counts", hits.hits.isNotEmpty())
    }

    @Test
    fun item_rating_matches_the_original_app() {
        // 5 launches and 30 plays right now: every capped term at its ceiling
        assertEquals(900f, itemRating(0, 5, 30), 0.01f)
        assertEquals(RATING_CEILING, 900f, 0.01f)
        // one 7-day e-fold back, nothing else: round(100/e)=37, ×4 = 148
        assertEquals(148f, itemRating(7 * 86_400, 0, 0), 0.01f)
        // one completed play, right now: 400 + round(20)*2 + round(3.33)*3
        assertEquals(449f, itemRating(0, 1, 1), 0.01f)
        assertEquals("400 + 200 + 300", itemRatingBreakdown(0, 5, 30))
    }

    @Test
    fun the_analysed_window_matches_the_original_request() {
        assertEquals(0, suggestionWindow(3).count())
        assertEquals(0, suggestionWindow(5).count())
        assertEquals(695, suggestionWindow(1000).first)
        assertEquals(995, suggestionWindow(1000).last + 1)
        assertEquals(300, suggestionWindow(1000).count())
    }

    @Test
    fun radio_seeds_take_twenty_of_each_kind_and_drop_duplicates() {
        val albums = (1..30).map { "a$it" }
        val artists = (1..30).map { "r$it" }
        val (a, r) = radioSeedPlan(albums, artists)
        assertEquals(20, a.size)
        assertEquals(20, r.size)
        val (dup, _) = radioSeedPlan(listOf("x", "x", "y", ""), emptyList())
        assertEquals(listOf("x", "y"), dup)
    }

    @Test
    fun a_taste_profile_follows_what_is_played() {
        val cat = catalog()
        val history = (0..3).map {
            PlayEvent(it, it * 3600L, true, PlaySource.LIBRARY)
        }
        val profile = TasteProfile.build(cat, history)
        assertEquals("Neo-Soul", profile.topGenres(1).first().first)
        assertEquals(4, profile.plays)
        assertFalse(profile.isEmpty)
    }

    @Test
    fun a_cold_start_still_returns_a_list() {
        val cat = catalog()
        val rec = Recommender(cat)
        val picks = rec.suggest(TasteProfile(), emptyList(), 5)
        assertEquals(5, picks.size)
        assertTrue(picks.first().reasons.isNotEmpty())
    }

    @Test
    fun suggestions_never_take_more_than_two_tracks_by_one_artist() {
        val cat = catalog()
        val history = (0..3).map { PlayEvent(it, it * 600L, true, PlaySource.LIBRARY) }
        val profile = TasteProfile.build(cat, history)
        val picks = Recommender(cat).suggest(profile, history, 8, Tuning(explorationShare = 0f))
        val perArtist = picks.groupingBy { cat.songs[it.songId].artistKey }.eachCount()
        assertTrue(perArtist.values.all { it <= MAX_PER_ARTIST })
    }

    @Test
    fun an_unplayed_record_from_qobuz_outranks_a_played_one() {
        val cat = Catalog()
        cat.put("l1", "Slow Light", "Ada Larkin", "Slow Light", "Northline", "Neo-Soul", 1998, 240, 10, false, null, true)
        cat.put("u1", "New Light", "Nadia Renard", "Soft Machines", "Kestrel", "Downtempo", 2004, 240, 0, false, null, false)
        val history = listOf(PlayEvent(0, 0, true, PlaySource.LIBRARY))
        val profile = TasteProfile.build(cat, history)
        val picks = Recommender(cat).suggest(profile, history, 2, Tuning(explorationShare = 0f))
        // the record Qobuz pulled in is scored higher than the one played to death
        assertTrue(picks.any { cat.songs[it.songId].qid == "u1" })
        assertEquals("u1", cat.songs[picks.first().songId].qid)
    }

    @Test
    fun a_mix_gives_each_artist_at_most_three_tracks() {
        val cat = catalog()
        val history = cat.songs.map { PlayEvent(it.id, it.id * 60L, true, PlaySource.LIBRARY) }
        val mix = mixFromHistory(cat, history, emptySet(), 12, 7L)
        val adaKey = cat.songs.first { it.artist == "Ada Larkin" }.artistKey
        assertEquals(MIX_TRACKS_PER_ARTIST, mix.count { cat.songs[it].artistKey == adaKey })
    }

    @Test
    fun search_history_cap_is_the_originals_150() {
        assertEquals(150, com.resonance.music.data.Store.RECENT_SEARCH_CAP)
    }

    // ── the whole-release shelf behind the dial ──────────────────────────────

    @Test
    fun releases_are_grouped_the_way_every_screen_groups_them() {
        val groups = albumsOf(catalog())
        assertTrue("the catalogue's albums are offered", groups.isNotEmpty())
        for (g in groups) {
            assertTrue("a release holds only its own tracks", g.songs.all { it.albumKey == g.key })
            assertEquals(g.songs.size, g.trackCount)
        }
        // the eight sample tracks sit on five releases
        assertEquals(5, groups.size)
    }

    @Test
    fun the_album_shelf_keeps_one_release_per_artist_and_leads_with_new_music() {
        val cat = Catalog()
        // two releases by one artist, and one record the account does not hold
        cat.put("a1", "Quiet Season", "Ada Larkin", "Slow Light", "Northline", "Neo-Soul", 1998, 240, 5, false, null, true)
        cat.put("a2", "Amber Shore", "Ada Larkin", "Night Air", "Northline", "Neo-Soul", 2003, 240, 5, false, null, true)
        cat.put("u1", "New Light", "Nadia Renard", "Soft Machines", "Kestrel", "Downtempo", 2004, 240, 0, false, null, false)
        // Qobuz's own description of each release, which is what the shelf goes
        // by: a release Qobuz never described is held back rather than guessed
        // to be an album
        cat.noteAlbum("Slow Light", 10, "album", "album")
        cat.noteAlbum("Night Air", 9, "album", "album")
        cat.noteAlbum("Soft Machines", 7, "album", "album")
        val history = listOf(PlayEvent(0, 0, true, PlaySource.LIBRARY))
        val profile = TasteProfile.build(cat, history)
        val shelf = Recommender(cat).suggestAlbums(profile, history, 5, Tuning(explorationShare = 0f))
        assertEquals(1, shelf.count { it.artist == "Ada Larkin" })
        assertEquals("a release the account does not hold leads the shelf", "Soft Machines", shelf.first().title)
        assertTrue("every card carries a reason", shelf.all { it.reasons.isNotEmpty() })
        assertTrue("and a playable track count", shelf.all { it.trackCount > 0 })
        assertEquals(
            "a card shows the release's own size, not the one track loaded here",
            true, shelf.first { it.artist == "Ada Larkin" }.trackCount > 1
        )
    }

    @Test
    fun an_empty_catalogue_offers_no_album_shelf() {
        val cat = Catalog()
        assertTrue(Recommender(cat).suggestAlbums(
            TasteProfile(), emptyList(), 5, Tuning(explorationShare = 0.5f)
        ).isEmpty())
    }

    // ── the browse shelves the car tree and the phone now share ───────────────

    @Test
    fun a_station_is_the_artists_tracks_then_its_genre_family() {
        val cat = Catalog()
        cat.put("a1", "Quiet Season", "Ada Larkin", "Slow Light", "Northline", "Neo-Soul", 1998, 240, 5, false, null, true)
        cat.put("a2", "Paper Wire", "Ada Larkin", "Slow Light", "Northline", "Neo-Soul", 1998, 240, 5, false, null, true)
        // a different artist, same genre family (both fold to "Soul")
        cat.put("b1", "Sea Glass", "Nadia Renard", "Soft Machines", "Kestrel", "Soul", 2004, 240, 5, false, null, true)
        val ada = cat.songs.first { it.artist == "Ada Larkin" }.artistKey
        val station = Browse.stationFor(cat, ada, 30)
        assertEquals("own tracks first, then the genre family", 3, station.size)
        assertEquals("a1", station[0].qid)
        assertEquals("a2", station[1].qid)
        assertEquals("the family fills the station", "b1", station[2].qid)
        assertTrue("an artist nobody has is no station", Browse.stationFor(cat, 999, 30).isEmpty())
    }

    @Test
    fun a_station_harvests_only_its_own_vocabulary() {
        // a one-genre catalogue must not invent neighbours that are not there
        val cat = Catalog()
        cat.put("a1", "Amber Shore", "Ada Larkin", "Night Air", "Northline", "Neo-Soul", 2003, 240, 5, false, null, true)
        cat.put("z1", "Folded Maps", "Elif Kaplan", "Folded Maps", "Paper Lantern", "Experimental", 2022, 240, 1, false, null, true)
        val ada = cat.songs.first { it.artist == "Ada Larkin" }.artistKey
        val station = Browse.stationFor(cat, ada, 30)
        assertEquals(1, station.size)
        assertEquals("a1", station.single().qid)
    }

    @Test
    fun mixes_fall_back_to_the_taste_picks_when_nothing_has_been_played() {
        val cat = catalog()
        val cold = Browse.mixes(cat, emptyList(), fallback = cat.songs, count = 3, target = 3)
        assertEquals(3, cold.size)
        assertTrue("a shelf is never empty", cold.all { it.second.isNotEmpty() })
        // with a history, the original's own builder fills it
        val history = cat.songs.map { PlayEvent(it.id, it.id * 60L, true, PlaySource.LIBRARY) }
        val warm = Browse.mixes(cat, history, fallback = emptyList(), count = 2, target = 6)
        assertTrue(warm.isNotEmpty())
        assertTrue("every mix names its lead artist", warm.all { it.first.startsWith("Mix ") && it.first.contains(" · ") })
    }

    @Test
    fun a_one_track_shelf_is_not_a_mix() {
        val cat = catalog()
        // a single play cannot make a real mix, so the shelf must not show a
        // one-track "mix" — it falls back to the taste picks instead
        val history = listOf(PlayEvent(2, 10L, true, PlaySource.LIBRARY))
        val mixes = Browse.mixes(cat, history, fallback = cat.songs, count = 4, target = 6)
        assertTrue(mixes.isNotEmpty())
        assertTrue(
            "a shelf of one track is not a mix",
            mixes.all { it.second.size >= Browse.MIN_MIX_TRACKS },
        )
    }

    @Test
    fun recently_played_keeps_one_row_per_track_newest_first() {
        val cat = catalog()
        // newest first, as the repository hands it over; the second row repeats
        // the first track, the third is a fresh one
        val history = listOf(
            PlayEvent(2, 10L, true, PlaySource.LIBRARY),
            PlayEvent(2, 20L, true, PlaySource.LIBRARY),
            PlayEvent(5, 30L, true, PlaySource.SUGGESTION),
        )
        val recent = Browse.recentlyPlayed(cat, history, limit = 10)
        // songId 2 first (its repeat is folded), then songId 5
        assertEquals(listOf(cat.songs[2].qid, cat.songs[5].qid), recent.map { it.qid })
    }

    @Test
    fun genre_and_album_shelves_hold_the_catalogue_they_are_named_for() {
        val cat = catalog()
        val genres = Browse.genreBuckets(cat)
        assertTrue("genres are offered", genres.isNotEmpty())
        // most-populated genre first
        assertEquals(genres.maxOf { it.second.size }, genres.first().second.size)
        for ((name, songs) in genres) assertTrue(songs.all { it.genre == name })

        val albums = Browse.albumBuckets(cat)
        assertTrue("albums are offered", albums.isNotEmpty())
        for ((key, songs) in albums) assertTrue(songs.all { it.albumKey == key })
    }

    /** The sign-in redirect, as the app now reads it: the reported failure was a
     *  WebView that could not follow a custom scheme, and an app that did
     *  nothing when the URL arrived without a code in the expected place. */
    @Test
    fun a_sign_in_redirect_is_read_in_every_shape_it_arrives() {
        val loopback = OAuth.parseRedirect("http://127.0.0.1:43051/callback?code=AB%2F12&state=xy")
        assertEquals("AB/12", loopback?.code)
        assertEquals("xy", loopback?.state)

        // the custom scheme the phone app declares, and the one this build uses
        assertEquals("ZZ99", OAuth.parseRedirect("resonance://oauth?code=ZZ99")?.code)
        assertEquals("ZZ99", OAuth.parseRedirect("qobuzapp://oauth?code=ZZ99")?.code)

        // a fragment, a bare query and a bare code
        assertEquals("FRAG", OAuth.parseRedirect("resonance://oauth#code=FRAG")?.code)
        assertEquals("BARE", OAuth.parseRedirect("code=BARE&state=s1")?.code)
        assertEquals("ONLYTHECODE", OAuth.parseRedirect("ONLYTHECODE")?.code)

        // an address with no query at all is an empty redirect, not a code
        val bare = OAuth.parseRedirect("resonance://oauth")
        assertTrue(bare != null && bare.code == null)

        // a refusal is passed on as an error, not as a code
        val refused = OAuth.parseRedirect("resonance://oauth?error=access_denied")
        assertEquals("access_denied", refused?.error)
        assertTrue(refused?.code == null)
    }

    /** The second reported failure: a phone sign-in that started fine and then
     *  stopped with *"no private_key: it could not be read from the player
     *  bundle"*.
     *
     *  The page names its script `/resources/<build>/bundle.js`. Reading only
     *  the file name resolves against `play.qobuz.com` to `/bundle.js`, which
     *  answers **HTTP 200 with the page shell** — no credentials, no error — so
     *  the reader got an empty credential and the failure looked like a Qobuz
     *  problem. The whole path is kept now, and a reply is only accepted when
     *  it is the player's own script. */
    @Test
    fun the_sign_in_script_is_read_from_its_whole_path() {
        val page = "<!DOCTYPE html><html><head><title>Qobuz</title>" +
            "<script defer=\"defer\" src=\"/resources/8.3.0-b029/bundle.js\"></script>" +
            "</head><body><div id=\"root\"></div></body></html>"
        assertEquals(
            listOf("/resources/8.3.0-b029/bundle.js"),
            Credentials.findBundlePaths(page)
        )
        // what the old reader asked for: the shell, never the script
        assertFalse(Credentials.findBundlePaths(page).contains("/bundle.js"))

        // the shell answers every unknown path with HTTP 200; it is not the script
        assertFalse(Credentials.looksLikePlayerScript(page))
        assertFalse(Credentials.looksLikePlayerScript("<!DOCTYPE html><html></html>"))
        assertTrue(
            Credentials.looksLikePlayerScript(
                "production:{api:{appId:\"798273057\",appSecret:\"05a4851e\"}},privateKey:\"6lz8C03UDIC7\"}"
            )
        )

        // a page whose script is not called bundle.js still names its scripts
        val other = "<script src=\"/resources/9.9.9-b001/player.js\"></script>"
        assertEquals(listOf("/resources/9.9.9-b001/player.js"), Credentials.findBundlePaths(other))
    }

    @Test
    fun the_sign_in_credentials_come_out_of_the_player_script() {
        val bundle = "jsonprod=production:{api:{appId:\"798273057\"," +
            "appSecret:\"05a4851e74ee47fda346f50cfdfc4f09\"}" +
            "};os.env=\"\",privateKey:\"6lz8C03UDIC7\"};"
        val c = Credentials.parseBundle(bundle)
        assertEquals("798273057", c.appId)
        assertEquals("05a4851e74ee47fda346f50cfdfc4f09", c.appSecret)
        assertEquals("6lz8C03UDIC7", c.privateKey)
        // and the app's own signing secrets are still there as a last resort
        assertTrue(c.candidates().isNotEmpty())
    }

    @Test
    fun a_sign_in_with_no_readable_private_key_says_what_to_do() {
        val e = runCatching { OAuth.exchange("798273057", "", "CODE") }.exceptionOrNull()
        assertTrue("a blank private key must be refused here", e is QobuzException)
        assertTrue(e!!.message!!.contains("play.qobuz.com"))
    }

    /** The reported phone failure: the player's script could not be read, so the
     *  sign-in had a blank private key and stopped. The fallback must instead be
     *  the *original app's own complete pair* — its app id and its OAuth secret
     *  as the key, both decoded from its native library
     *  (`NativeSecrets.appId` @0x7c0, `NativeSecrets.oAuthSecret` @0x980) — so a
     *  phone that cannot reach play.qobuz.com can still sign in. */
    @Test
    fun the_bundle_less_fallback_is_a_complete_app_id_and_private_key_pair() {
        val c = Credentials.unread()
        assertEquals(NATIVE_APP_ID, c.appId)
        assertEquals(NATIVE_OAUTH_SECRET, c.privateKey)
        assertTrue("the fallback must carry a private key", c.privateKey.isNotBlank())
        // and it is not the web app id with nothing to go with it
        assertTrue("the app id must not be blank", c.appId.isNotBlank())
        assertTrue(c.candidates().contains(NATIVE_OAUTH_SECRET))
    }

    /** `Lw27;->a` returns its rated history ordered **descending** by the rating —
     *  the direction read off `Lsc6;->compare`'s selector-2 arm, which hands
     *  `ng5.v` its two ratings in reverse — and its play count is drawn from the
     *  play rows' own 24-row page, not the 250-row launch page. Both copies share
     *  the rule (`topRatedItems`), so this pins it once. */
    @Test
    fun the_ranked_items_are_ordered_descending_by_the_rating() {
        // track 0: thirty finished plays and five launches now -> 840, not 900,
        //   because the play rows page at PLAY_HISTORY_PAGE (24)
        // track 2: one launch now         -> 440
        // track 1: one launch a week ago  -> 188
        val history = ArrayList<PlayEvent>()
        for (i in 0 until 30) history.add(PlayEvent(0, 1L, true, PlaySource.LIBRARY))
        for (i in 0 until 5) history.add(PlayEvent(0, 1L, false, PlaySource.LIBRARY))
        history.add(PlayEvent(2, 1L, false, PlaySource.LIBRARY))
        history.add(PlayEvent(1, 7 * 86_400L, false, PlaySource.LIBRARY))

        val top = topRatedItems(catalog(), history, 10)
        assertEquals(3, top.size)
        assertEquals(0, top[0].songId)
        assertEquals(840, top[0].rating)
        assertEquals("400 + 200 + 240", top[0].breakdown)
        assertEquals("the week-old single launch is rated lowest", 1, top[2].songId)
        for (i in 0 until top.size - 1) {
            assertTrue("descending by the rating: $top", top[i].rating > top[i + 1].rating)
        }

        // a library seed is neither a launch nor a play, so it is not rated
        val withSeed = ArrayList(history)
        withSeed.add(PlayEvent(3, 0L, true, PlaySource.LIBRARY_SEED))
        assertTrue(topRatedItems(catalog(), withSeed, 10).none { it.songId == 3 })

        // the cap belongs to the caller, never to the original
        assertEquals(2, topRatedItems(catalog(), history, 2).size)
        assertTrue(topRatedItems(catalog(), history, 0).isEmpty())
    }

    // ── the shared search page ───────────────────────────────────────────────

    private fun pgReply(): SearchReply = SearchReply(
        tracks = listOf(
            RemoteTrack(
                "t1", "Into Orbit Over Ohio", "The O Band", "ob", "Orbit", "al-orbit",
                "Rock", "Northline", 2004, 214, false, true, null
            ),
            RemoteTrack(
                "t2", "I Owe It All", "Peter Gabriel", "pg", "i/o", "i/o",
                "Art Rock", "Real World", 2023, 240, true, true, null
            )
        ),
        // Qobuz puts the exact album in `most_popular`, not the albums group.
        albums = listOf(
            RemoteAlbum("n-o-i-s-e", "N / O / I / S / E", "Nils Frahm", "nf", "Modern", "Erased", 2024, null, 12, "album", "album")
        ),
        artists = listOf(RemoteArtist("pg", "Peter Gabriel", 26, null)),
        playlists = emptyList(),
        stories = emptyList(),
        mostPopular = listOf(
            RemotePopular("albums", "o\\i", "o\\i", "Peter Gabriel"),
            RemotePopular("albums", "i/o", "i/o", "Peter Gabriel"),
            RemotePopular("artists", "pg", "Peter Gabriel", "26 albums")
        )
    )

    /** Both spellings of the 2026 album reach the same normal form, and it is
     *  the top result — not a track full of o/i words. */
    @Test
    fun both_spellings_of_the_album_rank_the_backslash_release() {
        for (q in listOf("o/i", "o\\i", "o i")) {
            val page = rankQuery(q, emptyList(), pgReply())
            assertEquals("query $q", "o\\i", page.top?.title)
        }
        val page = rankQuery("i/o", emptyList(), pgReply())
        assertEquals("i/o", page.top?.title)
        val person = rankQuery("peter gabriel", emptyList(), pgReply())
        assertEquals(Kind.ARTIST, person.top?.kind)
    }

    /** The shared throttle sends one settled query, and only the latest one
     *  after an in-flight call — the phone's own copy of the rule. */
    @Test
    fun the_phone_throttle_sends_only_the_latest_settled_query() {
        val t = SearchThrottle(300u, 2)
        t.edited(0u, "ne")
        assertEquals(null, t.poll(100u, false))
        assertEquals("ne", t.poll(300u, false))
        t.edited(350u, "neo")
        t.edited(400u, "neon")
        assertEquals(null, t.poll(800u, false))
        t.finished()
        assertEquals("neon", t.poll(800u, false))
        t.finished()
        assertEquals(null, t.poll(900u, false))
    }

    /** The live parser reads every group, not tracks alone. */
    @Test
    fun the_search_parser_reads_all_six_groups() {
        val raw = org.json.JSONObject(
            """{"tracks":{"items":[{"id":"t1","title":"One","performer":{"id":"a","name":"A"}}]},
               "albums":{"items":[{"id":"al","title":"Album","artist":{"id":"a","name":"A"}}]},
               "artists":{"items":[{"id":"a","name":"A","albums_count":3}]},
               "playlists":{"items":[{"id":"p","name":"List","tracks_count":4}]},
               "stories":{"items":[{"id":"s","title":"Story","description_short":"x"}]},
               "most_popular":{"items":[{"type":"album","content":{"id":"al","title":"Album"}}]}}"""
        )
        val r = com.resonance.music.net.QobuzApi("id", null, emptyList()).parseSearch(raw)
        assertEquals(1, r.tracks.size)
        assertEquals(1, r.albums.size)
        assertEquals(1, r.artists.size)
        assertEquals(1, r.playlists.size)
        assertEquals(1, r.stories.size)
        assertEquals(1, r.mostPopular.size)
    }

    @Test
    fun noted_albums_with_zero_loaded_tracks_reach_the_engine_catalog() {
        val cat = catalog()
        cat.noteAlbum("Unexpanded Gem", 12, "album", "album", "q-unexpanded-gem")
        val data = com.resonance.music.taste.searchCatalogData(cat)
        val found = data.albums.firstOrNull { it.qobuzId == "q-unexpanded-gem" }
        assertTrue("noted album with 0 loaded tracks must be included in FfiCatalogData.albums", found != null)
        assertEquals("Unexpanded Gem", found!!.title)
        assertEquals(12, found.tracksCount)
        assertEquals("album", found.releaseType)
        assertTrue(found.trackIds.isEmpty())
    }
}
