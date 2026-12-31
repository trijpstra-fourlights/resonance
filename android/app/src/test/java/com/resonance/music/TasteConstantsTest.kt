package com.resonance.music

import com.resonance.music.taste.ALBUM_DIAL_SIZE
import com.resonance.music.taste.ALBUM_SKIPPED_TRACK_SHARE
import com.resonance.music.taste.COMPLETED_FRACTION
import com.resonance.music.taste.COMPLETED_TAIL_S
import com.resonance.music.taste.FLOW_WEIGHT
import com.resonance.music.taste.FLOW_WINDOW
import com.resonance.music.taste.KNOWN_ARTIST_SHARE
import com.resonance.music.taste.LIBRARY_SEED_WEIGHT
import com.resonance.music.taste.LIBRARY_SHARE
import com.resonance.music.taste.PARTIAL_PLAY_WEIGHT
import com.resonance.music.taste.SEED_FADE_PLAYS
import com.resonance.music.taste.SKIPPED_ARTIST_PENALTY
import com.resonance.music.taste.SKIPPED_GENRE_PENALTY
import com.resonance.music.taste.SKIPPED_TRACK_PENALTY
import com.resonance.music.taste.SKIP_EARLY_S
import com.resonance.music.taste.SKIP_FRACTION
import com.resonance.music.taste.SOURCE_WEIGHT_LIBRARY
import com.resonance.music.taste.SOURCE_WEIGHT_SEARCH
import com.resonance.music.taste.SOURCE_WEIGHT_SUGGESTION
import com.resonance.music.taste.TIME_OF_DAY_WEIGHT
import com.resonance.music.taste.UNKNOWN_DURATION_COMPLETED_S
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
        assertEquals(LIBRARY_SEED_WEIGHT, c.librarySeedWeight, 0.0f)
    }

    /** The numbers of the taste rework of 2026-12-14 (skips, flow, the time of
     *  day, the library share): every one this rebuild's own choice, estimated,
     *  carried by the engine and named again here. */
    @Test
    fun the_skip_flow_and_hour_constants_are_the_shared_ones() {
        val c = constants()
        assertEquals(LIBRARY_SHARE, c.libraryShare, 0.0f)
        assertEquals(FLOW_WEIGHT, c.flowWeight, 0.0f)
        assertEquals(FLOW_WINDOW, c.flowWindow)
        assertEquals(TIME_OF_DAY_WEIGHT, c.timeOfDayWeight, 0.0f)
        assertEquals(SKIPPED_TRACK_PENALTY, c.skippedTrackPenalty, 0.0f)
        assertEquals(SKIPPED_ARTIST_PENALTY, c.skippedArtistPenalty, 0.0f)
        assertEquals(SKIPPED_GENRE_PENALTY, c.skippedGenrePenalty, 0.0f)
        assertEquals(ALBUM_SKIPPED_TRACK_SHARE, c.albumSkippedTrackShare, 0.0f)
        assertEquals(SOURCE_WEIGHT_LIBRARY, c.sourceWeightLibrary, 0.0f)
        assertEquals(SOURCE_WEIGHT_SEARCH, c.sourceWeightSearch, 0.0f)
        assertEquals(SOURCE_WEIGHT_SUGGESTION, c.sourceWeightSuggestion, 0.0f)
        assertEquals(PARTIAL_PLAY_WEIGHT, c.partialPlayWeight, 0.0f)
        assertEquals(SEED_FADE_PLAYS, c.seedFadePlays, 0.0f)
        assertEquals(SKIP_EARLY_S, c.skipEarlyS)
        assertEquals(SKIP_FRACTION, c.skipFraction, 0.0f)
        assertEquals(COMPLETED_FRACTION, c.completedFraction, 0.0f)
        assertEquals(COMPLETED_TAIL_S, c.completedTailS)
        assertEquals(UNKNOWN_DURATION_COMPLETED_S, c.unknownDurationCompletedS)
        assertEquals(KNOWN_ARTIST_SHARE, c.knownArtistShare, 0.0f)
    }
}
