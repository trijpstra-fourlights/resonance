package com.resonance.music.ui

import android.graphics.Bitmap
import android.util.LruCache
import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.taste.ALBUM_DIAL_SIZE
import com.resonance.music.taste.AlbumSuggestion
import com.resonance.music.ui.screenshots.ScreenshotHarness
import com.resonance.music.ui.screenshots.ScreenshotHarness.shoot
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * The quick-pick wheel and the album shelf's cards with something on them. The
 * sample library puts nothing on either ("Nothing on the wheel yet"), so the
 * full-screen scenes never show them; these draw the two composables alone on
 * invented releases.
 *
 * The wheel is drawn as the phone really fills it: [ALBUM_DIAL_SIZE] releases
 * (the For you screen hands it `albumPicks.take(ALBUM_DIAL_SIZE)`; this fixture
 * used to pass six, a wheel the phone never draws). The first is the exploratory
 * "stretch" pick and has no cover, so the middle shows the gradient stand-in;
 * the second has a real decoded cover — a solid-colour bitmap put straight into
 * [CoverCache]'s memory, so no network is asked — so the sleeve and the middle
 * are drawn from a bitmap as they are with a signed-in library. The rest have
 * no cover. `for_you_dial_cover` is the same wheel one step on, with that
 * covered release in the middle.
 *
 * They live outside the `screenshots` package on purpose: `screenshots.sh`
 * records and verifies only that package against `docs/ui-pass/baseline`, which
 * has no such shots. Record them on their own with
 * `-Proborazzi.test.record=true --tests 'com.resonance.music.ui.ForYouComponentShots'`;
 * a plain test run only checks that both compose.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = RobolectricDeviceQualifiers.Pixel5)
class ForYouComponentShots {

    private val compose = createAndroidComposeRule<ComponentActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotHarness.HostActivityRule()).around(compose)

    @Before
    fun primeTheOneCover() = primeCover(COVER_URL, 0xFFD9822B.toInt())

    @Test
    fun dialWithSuggestions() {
        compose.setContent {
            ResonanceTheme {
                Column(Modifier.fillMaxSize().background(Palette.background).padding(16.dp)) {
                    AlbumDial(albums = (1..ALBUM_DIAL_SIZE).map(::album), onPlay = {}, onOpen = {})
                }
            }
        }
        compose.shoot("for_you_dial_filled")
        compose.onNodeWithContentDescription("Next album").performClick()
        compose.shoot("for_you_dial_cover")
    }

    /** The wheel with a finger resting on it: once [DIAL_HOLD_MS] has passed
     *  the wheel has hold of it, and its rim is lit to say so (moves turn the
     *  wheel now, not the page). The finger rests on the second sleeve, the
     *  covered one, which the hold brings to the middle. */
    @Test
    fun dialHeld() {
        compose.setContent {
            ResonanceTheme {
                Column(Modifier.fillMaxSize().background(Palette.background).padding(16.dp)) {
                    AlbumDial(albums = (1..ALBUM_DIAL_SIZE).map(::album), onPlay = {}, onOpen = {})
                }
            }
        }
        val wheel = compose.onNode(hasContentDescription("Suggested albums dial", substring = true))
        // the second sleeve sits at -18°, 0.755 of the radius out
        wheel.performTouchInput { down(Offset(centerX + width / 2f * 0.718f, centerY - width / 2f * 0.233f)) }
        compose.mainClock.advanceTimeBy(DIAL_HOLD_MS + 40)
        compose.shoot("for_you_dial_held")
        wheel.performTouchInput { up() }
    }

    /** Puts a solid [color] bitmap in [CoverCache]'s memory under [url], so the
     *  wheel's `CoverCache.load(url)` answers with a real decoded cover and never
     *  reaches for the network. The cache's memory is private; the app has no
     *  reason to expose it, so the fixture reaches it the way
     *  [ScreenshotHarness.resetSingletons] reaches the singletons. */
    private fun primeCover(url: String, color: Int) {
        val bitmap = Bitmap.createBitmap(600, 600, Bitmap.Config.ARGB_8888).apply { eraseColor(color) }
        @Suppress("UNCHECKED_CAST")
        val memory = CoverCache::class.java.getDeclaredField("memory")
            .apply { isAccessible = true }
            .get(CoverCache) as LruCache<String, Bitmap>
        memory.put(url, bitmap)
    }

    @Test
    fun albumCards() {
        compose.setContent {
            ResonanceTheme {
                Row(
                    Modifier.fillMaxSize().background(Palette.background).padding(16.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    AlbumCard(album(1), onPlay = {}, onOpen = {})
                    AlbumCard(album(2), onPlay = {}, onOpen = {})
                }
            }
        }
        compose.shoot("for_you_album_cards")
    }

    private fun album(n: Int) = AlbumSuggestion(
        albumKey = n,
        title = listOf("Glass Meridian", "Night Shift", "Velvet Hours", "Lagos Session", "Deep Water", "Slow Light")[n - 1],
        artist = listOf("Mira Voss", "Bram Ostend", "The Vellum Club", "Kofi Mensah Trio", "Cyan Tide", "Ada Larkin")[n - 1],
        cover = if (n == 2) COVER_URL else null,
        genre = "Modern Jazz",
        label = "Label",
        year = 2018 + n,
        trackCount = 8 + n,
        inLibrary = n % 2 == 0,
        score = 1f,
        reasons = listOf("Because you play Neo-Soul and this label's other records"),
        exploratory = n == 1
    )

    private companion object {
        const val COVER_URL = "https://static.qobuz.example/covers/night-shift_600.jpg"
    }
}
