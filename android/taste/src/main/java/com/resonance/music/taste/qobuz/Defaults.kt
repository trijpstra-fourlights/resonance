package com.resonance.music.taste.qobuz

// The settings Resonance itself runs with, read from the engine's own constants
// (`constants()`), so a host app starts from the same numbers the phone and the
// desktop use and follows them when the engine changes. The two booleans are the
// phone's defaults (`app/.../taste/Tuning.kt`): albums only on the album shelf,
// and a new discovery on the track shelf offered as its whole release.

import com.resonance.music.taste.ffi.RatingSettings
import com.resonance.music.taste.ffi.Tuning
import com.resonance.music.taste.ffi.constants

fun defaultTuning(): Tuning {
    val c = constants()
    return Tuning(
        explorationShare = c.explorationShare,
        alreadyPlayedPenalty = c.alreadyPlayedPenalty,
        noveltyWeight = c.noveltyWeight,
        diversityWeight = c.diversityWeight,
        upstreamTrackBonus = c.upstreamNoveltyWeight,
        maxPerArtist = c.maxPerArtist,
        albumAlreadyPlayedPenalty = c.albumAlreadyPlayedPenalty,
        albumUpstreamBonus = c.albumUpstreamBonus,
        maxAlbumsPerArtist = c.maxAlbumsPerArtist,
        includeEpsInAlbums = false,
        albumLevelNewDiscoveries = true,
        // 2026-12-14: at most a quarter of a batch from the listener's own
        // library, and the batch ordered for flow
        libraryShare = c.libraryShare,
        flow = c.flowWeight,
        knownArtistShare = c.knownArtistShare
    )
}

fun defaultRatingSettings(): RatingSettings {
    val c = constants()
    return RatingSettings(
        rollingDayCount = c.rollingWindowDays.toInt(),
        launchedAtDecayDayCount = c.launchDecayDays,
        maxLaunches = c.maxLaunches,
        maxPlays = c.maxPlays,
        lastLaunchWeight = c.lastLaunchWeight,
        launchCountWeight = c.launchCountWeight,
        playCountWeight = c.playCountWeight
    )
}
