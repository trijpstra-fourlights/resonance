package com.resonance.music

import android.content.ComponentName
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import androidx.media3.session.LibraryResult
import androidx.media3.session.MediaBrowser
import androidx.media3.session.MediaConstants
import androidx.media3.session.MediaLibraryService
import androidx.media3.session.SessionToken
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.MoreExecutors
import com.resonance.music.play.PlaybackService
import com.resonance.music.taste.ALBUM_DIAL_SIZE
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Opens the media service the way a car's launcher does — a `MediaBrowser`
 * against the exported `MediaLibraryService` — and reads the browse tree the
 * dashboard would draw. This is the closest thing to Android Auto that can run
 * without a dashboard: the same service, the same browse API, the same items.
 *
 * `MediaController` calls must happen on its application thread, so every call
 * is posted to the main looper and the test thread waits on the future. It is
 * not a substitute for a real head unit: it cannot check how the car draws the
 * list, only that the list is there and shaped like tracks.
 */
@RunWith(AndroidJUnit4::class)
class CarBrowseTest {

    private fun ctx() = InstrumentationRegistry.getInstrumentation().targetContext

    /** Run [call] on the main looper and wait here for its future to settle. */
    private fun <T> onMain(call: () -> ListenableFuture<T>): T {
        val latch = CountDownLatch(1)
        var value: T? = null
        var failure: Throwable? = null
        Handler(Looper.getMainLooper()).post {
            try {
                val future = call()
                future.addListener(
                    {
                        try {
                            value = future.get()
                        } catch (t: Throwable) {
                            failure = t
                        }
                        latch.countDown()
                    },
                    MoreExecutors.directExecutor(),
                )
            } catch (t: Throwable) {
                failure = t
                latch.countDown()
            }
        }
        assertTrue("no answer from the media service in 40s", latch.await(40, TimeUnit.SECONDS))
        failure?.let { throw AssertionError("media service call failed: $it", it) }
        @Suppress("UNCHECKED_CAST")
        return value as T
    }

    private fun <T> value(result: LibraryResult<T>): T {
        assertTrue(
            "library call failed with result code ${result.resultCode}",
            result.resultCode == LibraryResult.RESULT_SUCCESS,
        )
        return result.value!!
    }

    private fun browser(): MediaBrowser {
        val token = SessionToken(
            ctx(),
            ComponentName(ctx(), PlaybackService::class.java),
        )
        return onMain { MediaBrowser.Builder(ctx(), token).buildAsync() }
    }

    @Test
    fun carRootOffersForYouLibraryAndArtists() {
        val mediaBrowser = browser()
        try {
            val root = value(onMain { mediaBrowser.getLibraryRoot(null) })
            val children = value(onMain { mediaBrowser.getChildren(root.mediaId, 0, 20, null) })
            val titles = children.map { it.mediaMetadata.title.toString() }
            assertTrue("root should offer For You, got $titles", titles.contains("For You"))
            // the phone's dial, as a grid of sleeves
            assertTrue("root should offer Quick pick, got $titles", titles.contains("Quick pick"))
            assertTrue("root should offer Your library, got $titles", titles.contains("Your library"))
            assertTrue("root should offer Artists, got $titles", titles.contains("Artists"))
            // the shelves a car reaches for while driving
            assertTrue("root should offer Radio, got $titles", titles.contains("Radio"))
            assertTrue("root should offer Made for you, got $titles", titles.contains("Made for you"))
            assertTrue("root should offer Recently played, got $titles", titles.contains("Recently played"))
            assertTrue("root should offer Genres, got $titles", titles.contains("Genres"))
            assertTrue("root should offer Albums, got $titles", titles.contains("Albums"))
            assertTrue("every shelf should be browsable", children.all { it.mediaMetadata.isBrowsable == true })
        } finally {
            Handler(Looper.getMainLooper()).post { mediaBrowser.release() }
        }
    }

    @Test
    fun everyShelfIsBrowsableAndHonoursThePage() {
        // Shelves whose rows are tracks themselves, shelves whose rows are
        // folders, and the dial's shelf, whose rows are whole releases that
        // play when pressed. Checked separately: a car draws them differently.
        val trackShelves = setOf("For You", "New for you", "Recently played", "Your library")
        val folderShelves = setOf("Radio", "Made for you", "Genres", "Albums", "Artists")
        val releaseShelves = setOf("Quick pick")
        val mediaBrowser = browser()
        try {
            val root = value(onMain { mediaBrowser.getLibraryRoot(null) })
            val children = value(onMain { mediaBrowser.getChildren(root.mediaId, 0, 20, null) })
            for (shelf in children) {
                val title = shelf.mediaMetadata.title.toString()
                // a car asks for a small page; the reply may never be longer
                val page = value(onMain { mediaBrowser.getChildren(shelf.mediaId, 0, 8, null) })
                assertTrue("$title replied with more than the page asked for", page.size <= 8)
                if (title in trackShelves) {
                    for (item in page) {
                        assertTrue(
                            "$title returned a non-playable row: ${item.mediaMetadata.title}",
                            item.mediaMetadata.isPlayable == true && item.mediaId.startsWith("track:"),
                        )
                    }
                } else if (title in folderShelves) {
                    for (item in page) {
                        assertTrue(
                            "$title returned a row that is not a folder: ${item.mediaMetadata.title}",
                            item.mediaMetadata.isBrowsable == true,
                        )
                    }
                } else if (title in releaseShelves) {
                    assertTrue("$title holds more than the dial", page.size <= ALBUM_DIAL_SIZE)
                    for (item in page) {
                        assertTrue(
                            "$title returned a row that is not a playable release: ${item.mediaMetadata.title}",
                            item.mediaMetadata.isPlayable == true &&
                                item.mediaMetadata.isBrowsable == false &&
                                item.mediaId.startsWith(PlaybackService.PICK_PREFIX),
                        )
                    }
                } else {
                    throw AssertionError("unexpected shelf in the car tree: $title")
                }
            }
        } finally {
            Handler(Looper.getMainLooper()).post { mediaBrowser.release() }
        }
    }

    @Test
    fun aCarThatDrawsFourTabsReachesEveryShelfThroughMore() {
        val mediaBrowser = browser()
        try {
            val flat = value(onMain { mediaBrowser.getLibraryRoot(null) })
            val every = value(onMain { mediaBrowser.getChildren(flat.mediaId, 0, 50, null) })
                .map { it.mediaMetadata.title.toString() }
            // what Android Auto sends: the number of root tabs it draws
            val hints = MediaLibraryService.LibraryParams.Builder()
                .setExtras(Bundle().apply { putInt(MediaConstants.EXTRAS_KEY_ROOT_CHILDREN_LIMIT, 4) })
                .build()
            val root = value(onMain { mediaBrowser.getLibraryRoot(hints) })
            val tabs = value(onMain { mediaBrowser.getChildren(root.mediaId, 0, 50, null) })
            assertTrue("four tabs, got ${tabs.size}", tabs.size == 4)
            assertTrue("every tab is a folder", tabs.all { it.mediaMetadata.isBrowsable == true })
            val more = tabs.last()
            assertTrue("the last tab is More", more.mediaMetadata.title.toString() == "More")
            val rest = value(onMain { mediaBrowser.getChildren(more.mediaId, 0, 50, null) })
            val reached = tabs.dropLast(1).map { it.mediaMetadata.title.toString() } +
                rest.map { it.mediaMetadata.title.toString() }
            assertTrue("every shelf is still reachable: $reached vs $every", reached == every)
        } finally {
            Handler(Looper.getMainLooper()).post { mediaBrowser.release() }
        }
    }

    @Test
    fun forYouFolderHoldsPlayableTracks() {
        val mediaBrowser = browser()
        try {
            val root = value(onMain { mediaBrowser.getLibraryRoot(null) })
            val children = value(onMain { mediaBrowser.getChildren(root.mediaId, 0, 20, null) })
            val forYou = children.firstOrNull { it.mediaMetadata.title == "For You" }
            assertTrue("no For You folder in the car tree", forYou != null)
            // A car asks for small pages; the reply may never be longer than
            // the page it asked for (Media3 throws otherwise).
            val picks = value(onMain { mediaBrowser.getChildren(forYou!!.mediaId, 0, 10, null) })
            assertTrue("For You should be filled by the taste engine", picks.isNotEmpty())
            assertTrue("reply is longer than the page asked for", picks.size <= 10)
            assertTrue(
                "every pick should be a playable track item",
                picks.all { it.mediaMetadata.isPlayable == true && it.mediaId.startsWith("track:") },
            )
        } finally {
            Handler(Looper.getMainLooper()).post { mediaBrowser.release() }
        }
    }

    @Test
    fun libraryPagingReturnsWholePagesOnly() {
        val mediaBrowser = browser()
        try {
            val root = value(onMain { mediaBrowser.getLibraryRoot(null) })
            val children = value(onMain { mediaBrowser.getChildren(root.mediaId, 0, 20, null) })
            val library = children.firstOrNull { it.mediaMetadata.title == "Your library" }
            assertTrue("no library folder in the car tree", library != null)
            val first = value(onMain { mediaBrowser.getChildren(library!!.mediaId, 0, 5, null) })
            val second = value(onMain { mediaBrowser.getChildren(library!!.mediaId, 1, 5, null) })
            assertTrue("first page should hold five tracks, got ${first.size}", first.size == 5)
            assertTrue("second page should hold five tracks, got ${second.size}", second.size == 5)
            assertTrue(
                "pages should not repeat the same tracks",
                first.map { it.mediaId }.intersect(second.map { it.mediaId }.toSet()).isEmpty(),
            )
        } finally {
            Handler(Looper.getMainLooper()).post { mediaBrowser.release() }
        }
    }
}
