package com.resonance.music

import com.resonance.music.taste.ALBUM_DIAL_SIZE
import com.resonance.music.taste.ALBUM_SUGGESTION_LIMIT
import com.resonance.music.taste.ALREADY_PLAYED_PENALTY
import com.resonance.music.taste.ARTISTS_TO_UNLOCK
import com.resonance.music.taste.AUTOPLAY_LIMIT
import com.resonance.music.taste.DIVERSITY_WEIGHT
import com.resonance.music.taste.EXPLORATION_SHARE
import com.resonance.music.taste.LAUNCH_DECAY_DAYS
import com.resonance.music.taste.MAX_ALBUMS_PER_ARTIST
import com.resonance.music.taste.MAX_EXPLORATION
import com.resonance.music.taste.MAX_LAUNCHES
import com.resonance.music.taste.MAX_PER_ARTIST
import com.resonance.music.taste.MAX_PLAYS
import com.resonance.music.taste.MIX_ARTIST_POOL
import com.resonance.music.taste.MIX_TRACKS_PER_ARTIST
import com.resonance.music.taste.NOVELTY_WEIGHT
import com.resonance.music.taste.PLAYED_TRACK_QUERY_CAP
import com.resonance.music.taste.PLAY_HISTORY_PAGE
import com.resonance.music.taste.RADIO_SEEDS_PER_KIND
import com.resonance.music.taste.RATING_HISTORY_PAGE
import com.resonance.music.taste.ROLLING_WINDOW_DAYS
import com.resonance.music.taste.SUGGESTION_BATCH
import com.resonance.music.taste.SUGGESTION_LIMIT_HISTORY
import com.resonance.music.taste.SUGGESTION_LIMIT_MIX
import com.resonance.music.taste.SUGGESTION_PAGES_KEPT
import com.resonance.music.taste.TRACKS_TO_ANALYSE
import com.resonance.music.taste.UPSTREAM_NOVELTY_WEIGHT
import com.resonance.music.taste.ffi.constants
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The phone's constants are the shared engine's, number for number.
 *
 * The phone keeps its own `const val`s (the screens and the tuning templates
 * have always named them), but the engine now carries the values. This test is
 * what keeps a hand-copied number from drifting away from the crate's.
 */
class TasteConstantsTest {

    @Test
    fun the_phone_constants_are_the_shared_ones() {
        val c = constants()
        assertEquals(ROLLING_WINDOW_DAYS.toLong(), c.rollingWindowDays)
        assertEquals(LAUNCH_DECAY_DAYS, c.launchDecayDays)
        assertEquals(MAX_LAUNCHES, c.maxLaunches)
        assertEquals(MAX_PLAYS, c.maxPlays)
        assertEquals(SUGGESTION_LIMIT_HISTORY, c.suggestionLimitHistory)
        assertEquals(SUGGESTION_LIMIT_MIX, c.suggestionLimitMix)
        assertEquals(SUGGESTION_BATCH, c.suggestionBatch)
        assertEquals(AUTOPLAY_LIMIT, c.autoplayLimit)
        assertEquals(TRACKS_TO_ANALYSE, c.tracksToAnalyse)
        assertEquals(RADIO_SEEDS_PER_KIND, c.radioSeedsPerKind)
        assertEquals(RATING_HISTORY_PAGE, c.ratingHistoryPage)
        assertEquals(PLAY_HISTORY_PAGE, c.playHistoryPage)
        assertEquals(MIX_ARTIST_POOL, c.mixArtistPool)
        assertEquals(MIX_TRACKS_PER_ARTIST, c.mixTracksPerArtist)
        assertEquals(PLAYED_TRACK_QUERY_CAP, c.playedTrackQueryCap)
        assertEquals(ALBUM_SUGGESTION_LIMIT, c.albumSuggestionLimit)
        assertEquals(ALBUM_DIAL_SIZE, c.albumDialSize)
        assertEquals(MAX_ALBUMS_PER_ARTIST, c.maxAlbumsPerArtist)
        assertEquals(MAX_PER_ARTIST, c.maxPerArtist)
        assertEquals(ARTISTS_TO_UNLOCK, c.artistsToUnlock)
        assertEquals(SUGGESTION_PAGES_KEPT, c.suggestionPagesKept)
        assertEquals(EXPLORATION_SHARE, c.explorationShare, 0.0f)
        assertEquals(MAX_EXPLORATION, c.maxExploration, 0.0f)
        assertEquals(ALREADY_PLAYED_PENALTY, c.alreadyPlayedPenalty, 0.0f)
        assertEquals(NOVELTY_WEIGHT, c.noveltyWeight, 0.0f)
        assertEquals(DIVERSITY_WEIGHT, c.diversityWeight, 0.0f)
        assertEquals(UPSTREAM_NOVELTY_WEIGHT, c.upstreamNoveltyWeight, 0.0f)
    }
}
