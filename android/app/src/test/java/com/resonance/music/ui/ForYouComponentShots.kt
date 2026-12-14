package com.resonance.music.ui

import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.RobolectricDeviceQualifiers
import com.resonance.music.taste.AlbumSuggestion
import com.resonance.music.ui.screenshots.ScreenshotHarness
import com.resonance.music.ui.screenshots.ScreenshotHarness.shoot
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
 * invented releases (no covers, so the sleeves are the gradient stand-ins).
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

    @Test
    fun dialWithSuggestions() {
        compose.setContent {
            ResonanceTheme {
                Column(Modifier.fillMaxSize().background(Palette.background).padding(16.dp)) {
                    AlbumDial(albums = (1..6).map(::album), onPlay = {}, onOpen = {})
                }
            }
        }
        compose.shoot("for_you_dial_filled")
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
        cover = null,
        genre = "Modern Jazz",
        label = "Label",
        year = 2018 + n,
        trackCount = 8 + n,
        inLibrary = n % 2 == 0,
        score = 1f,
        reasons = listOf("Because you play Neo-Soul and this label's other records"),
        exploratory = n == 1
    )
}
