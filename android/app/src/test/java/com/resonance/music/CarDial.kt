package com.resonance.music

import com.resonance.music.taste.AlbumSuggestion
import com.resonance.music.ui.AppModel
import com.resonance.music.ui.screenshots.ScreenshotHarness

/**
 * Puts [count] of the sample library's releases on the dial's shelf, as the
 * engine puts suggestions there on a real account. The sample library's
 * releases are undescribed, so the engine holds them back and the dial starts
 * empty; the car tests need a filled one.
 *
 * The main looper is run first, so a rank the model's own load has queued
 * lands before the shelf is set rather than over it.
 */
internal fun seedTheDial(
    model: AppModel,
    count: Int = 6,
    reason: String = "because you play it",
    cover: String? = null,
): List<AlbumSuggestion> {
    val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
    repeat(10) { main.idle(); Thread.sleep(5) }
    val releases = model.repo.library.songs.groupBy { it.albumKey }.keys.take(count)
    check(releases.size >= 2) { "the sample library has fewer than two releases" }
    val shelf = releases.map { key ->
        val songs = model.repo.suggestedAlbumSongs(key)
        AlbumSuggestion(
            albumKey = key, title = model.repo.merged.albumTitle(key), artist = songs.first().artist,
            cover = cover, genre = "", label = "", year = 0, trackCount = songs.size, inLibrary = true,
            score = 1f, reasons = listOf(reason), exploratory = false
        )
    }
    model.repo.albumSuggestions = shelf
    return shelf
}

/** The track ids a press on the shelf's release at [from] queues: that release
 *  and every release behind it on the shelf, as the phone's dial does. */
internal fun dialRunFrom(model: AppModel, from: Int): List<String> {
    val shelf = model.repo.albumShelf()
    return (from until shelf.size)
        .flatMap { model.repo.suggestedAlbumSongs(shelf[it].albumKey) }
        .map { com.resonance.music.play.PlaybackService.TRACK_PREFIX + it.qid }
}

/**
 * Lets every press already handed to [service] finish, without waiting on a
 * change that may never come: a press the service refuses leaves the queue
 * as it was, so there is nothing to wait for but the press itself.
 *
 * A press runs on the main looper, then on the service's own worker (`bg`),
 * then posts its answer back to the main looper; a Media3 controller's press
 * also crosses its own binder thread first. Each of those is run to the end
 * here, over and over for a quarter of a second or more, which is many times
 * what a press takes in this process.
 */
internal fun drainTheService(service: com.resonance.music.play.PlaybackService) {
    val io = com.resonance.music.play.PlaybackService::class.java.getDeclaredField("io")
        .apply { isAccessible = true }.get(service) as java.util.concurrent.ExecutorService
    val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
    repeat(12) {
        main.idle()
        io.submit { }.get()
        main.idle()
        Thread.sleep(20)
    }
}

/** The queue as the service's own player holds it: the truth a dashboard and
 *  the phone both draw from, without waiting for either to hear of it. */
internal fun theServicesQueue(service: com.resonance.music.play.PlaybackService): List<String> {
    val player = com.resonance.music.play.PlaybackService::class.java.getDeclaredField("player")
        .apply { isAccessible = true }.get(service) as androidx.media3.common.Player
    return (0 until player.mediaItemCount).map { player.getMediaItemAt(it).mediaId }
}
