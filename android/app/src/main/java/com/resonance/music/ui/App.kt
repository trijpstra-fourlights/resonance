package com.resonance.music.ui

import android.annotation.SuppressLint
import android.net.Uri
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AccountCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Explore
import androidx.compose.material.icons.filled.LibraryMusic
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.automirrored.filled.PlaylistPlay
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.SkipNext
import androidx.compose.material3.Icon
import androidx.compose.material3.Button
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.AccessibilityManager
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.resonance.music.taste.ALREADY_PLAYED_PENALTY
import com.resonance.music.taste.DIVERSITY_WEIGHT
import com.resonance.music.taste.EXPLORATION_SHARE
import com.resonance.music.taste.MAX_EXPLORATION
import com.resonance.music.taste.MAX_PER_ARTIST
import com.resonance.music.taste.NOVELTY_WEIGHT
import com.resonance.music.taste.RATING_CEILING
import com.resonance.music.taste.UPSTREAM_NOVELTY_WEIGHT
import com.resonance.music.BUILD_SUMMARY
import com.resonance.music.BUILD_VERSION
import kotlinx.coroutines.delay

@Composable
fun AppRoot(model: AppModel) {
    BackHandler(enabled = model.route != Route.Main || model.menu != null) {
        if (model.menu != null) model.closeMenu() else model.goBack()
    }

    // the seek bar follows the player, one tick every half second
    LaunchedEffect(model.playback.isPlaying) {
        while (true) {
            model.playback.tick()
            delay(500)
        }
    }

    Scaffold(
        containerColor = Palette.background,
        bottomBar = {
            if (model.route == Route.Main) {
                Column {
                    MiniPlayer(model) { model.route = Route.Player }
                    BottomNav(model)
                }
            }
        }
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding)) {
          Column(Modifier.fillMaxSize()) {
            if (model.repo.demo) {
                DemoBanner(onSignIn = {
                    model.tab = Tab.ACCOUNT
                    model.route = Route.Main
                })
            }
            Box(Modifier.fillMaxWidth().weight(1f)) {
            when (val route = model.route) {
                Route.Main -> when (model.tab) {
                    Tab.FOR_YOU -> ForYouScreen(
                        model,
                        onOpenArtist = { model.openArtistKey(it) },
                        onOpenAlbum = { model.openAlbumKey(it) }
                    )
                    Tab.SEARCH -> SearchScreen(
                        model,
                        onOpenArtist = { model.openArtistKey(it) },
                        onOpenAlbum = { model.openAlbumKey(it) }
                    )
                    Tab.PLAYLISTS -> PlaylistsScreen(model)
                    Tab.LIBRARY -> LibraryScreen(
                        model,
                        onOpenArtist = { model.openArtistKey(it) },
                        onOpenAlbum = { model.openAlbumKey(it) }
                    )
                    Tab.ACCOUNT -> AccountScreen(model)
                }
                is Route.Album -> AlbumScreen(model, route.key) { model.goBack() }
                is Route.Artist -> ArtistScreen(model, route.key) { model.goBack() }
                is Route.ArtistQ -> ArtistQScreen(model, route) { model.goBack() }
                Route.Player -> PlayerScreen(
                    model,
                    onBack = { model.route = Route.Main },
                    onOpenQueue = { model.route = Route.Queue }
                )
                Route.Queue -> QueueScreen(model) { model.route = Route.Main }
                Route.Settings -> SettingsScreen(model) { model.route = Route.Main }
                Route.SignIn -> SignInScreen(model)
            }
            }
          }

            // The busy line and the notice sit at the bottom of the content
            // area, which the Scaffold already ends above the mini player and
            // the bottom bar, so neither is ever covered. Both are live
            // regions: a screen reader reads them out when they appear.
            val busyText = model.busy
            if (busyText != null) {
                Toast(Modifier.align(Alignment.BottomCenter)) {
                    BufferingArc(18.dp)
                    Spacer(Modifier.width(12.dp))
                    Text(
                        busyText, color = Palette.text, style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.weight(1f).padding(vertical = 4.dp)
                    )
                }
            }

            val notice = model.notice
            if (notice != null && busyText == null) {
                // The notice's own action (Undo after Replace suggestion), shown
                // only while the notice it was made with is the one up — see
                // AppModel.NoticeAction. A notice with an action stays up a
                // little longer, so there is time to reach for it — and as long
                // as the person's accessibility settings ask (noticeTimeoutMillis).
                val action = model.noticeAction?.takeIf { it.notice == notice }
                val accessibility = LocalAccessibilityManager.current
                LaunchedEffect(notice) {
                    delay(noticeTimeoutMillis(action != null, accessibility))
                    if (model.notice == notice) model.notice = null
                }
                Toast(
                    Modifier.align(Alignment.BottomCenter),
                    onClick = { model.notice = null },
                    onClickLabel = "Dismiss"
                ) {
                    Text(
                        notice, color = Palette.text, style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.weight(1f).padding(vertical = 4.dp)
                    )
                    if (action != null) {
                        TextButton(
                            onClick = { action.run() },
                            modifier = Modifier.heightIn(min = MinTouchTarget)
                        ) {
                            Text(
                                action.label, color = Palette.accentSoft,
                                style = MaterialTheme.typography.labelLarge
                            )
                        }
                    }
                    IconButton(
                        onClick = { model.notice = null },
                        modifier = Modifier.size(MinTouchTarget)
                    ) {
                        Icon(
                            Icons.Filled.Close, contentDescription = "Dismiss notice",
                            tint = Palette.textDim, modifier = Modifier.size(18.dp)
                        )
                    }
                }
            }

            // A held-down row's menu, over everything else, as a menu is.
            RowMenuSheet(model)
        }
    }
}

@Composable
private fun BottomNav(model: AppModel) {
    val items = listOf(
        Triple(Tab.FOR_YOU, "For you", Icons.Filled.Explore),
        Triple(Tab.SEARCH, "Search", Icons.Filled.Search),
        Triple(Tab.LIBRARY, "Library", Icons.Filled.LibraryMusic),
        // The same list the desktop copy's Playlists screen shows: the phone
        // keeps it too (app/FEATURES.md), and it is a tab rather than something
        // hidden inside another screen.
        Triple(Tab.PLAYLISTS, "Playlists", Icons.AutoMirrored.Filled.PlaylistPlay),
        Triple(Tab.ACCOUNT, "Account", Icons.Filled.AccountCircle)
    )
    NavigationBar(containerColor = Palette.surface, tonalElevation = 0.dp) {
        for ((tab, label, icon) in items) {
            NavigationBarItem(
                selected = model.tab == tab,
                onClick = {
                    model.tab = tab
                    model.route = Route.Main
                },
                // The label under the icon names the tab, so the icon itself
                // says nothing: a screen reader reads each tab's name once.
                icon = { Icon(icon, contentDescription = null, modifier = Modifier.size(24.dp)) },
                label = {
                    Text(
                        label,
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = if (model.tab == tab) FontWeight.SemiBold else FontWeight.Medium,
                        maxLines = 1
                    )
                },
                colors = NavigationBarItemDefaults.colors(
                    selectedIconColor = Palette.accentSoft,
                    selectedTextColor = Palette.accentSoft,
                    unselectedIconColor = Palette.textDim,
                    unselectedTextColor = Palette.textDim,
                    indicatorColor = Palette.accent.copy(alpha = 0.12f)
                )
            )
        }
    }
}

@Composable
private fun MiniPlayer(model: AppModel, onClick: () -> Unit) {
    val p = model.playback
    val title = p.currentTitle ?: return
    Column(
        Modifier
            .fillMaxWidth()
            .background(Palette.surface)
            .clickable(onClickLabel = "Open player") { onClick() }
    ) {
        val frac = if (p.durationMs > 0) (p.positionMs.toFloat() / p.durationMs).coerceIn(0f, 1f) else 0f
        Box(Modifier.fillMaxWidth().height(2.dp).background(Palette.line)) {
            Box(Modifier.fillMaxWidth(frac).height(2.dp).background(Palette.accent))
        }
        Row(
            Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            CoverArt(p.currentAlbum.ifBlank { title }, 40.dp, radius = 7.dp, cover = p.currentCover)
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    title, color = Palette.text, fontSize = 14.sp, fontWeight = FontWeight.Medium,
                    maxLines = 1, overflow = TextOverflow.Ellipsis
                )
                Text(
                    p.currentArtist, color = Palette.textDim, fontSize = 12.sp,
                    maxLines = 1, overflow = TextOverflow.Ellipsis
                )
                // Why this track made no sound, right where the person is looking
                // when nothing plays: the reason the signing call gave, or the
                // original's own stalled line. Never silence with no reason.
                p.fault?.let { why ->
                    Spacer(Modifier.height(2.dp))
                    Text(
                        why,
                        color = Palette.warning,
                        fontSize = 11.sp,
                        lineHeight = 14.sp,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
            // Every control is a full thumb-sized target and says what it does;
            // while a track is being fetched the first one says so too.
            NowPlayingFavouriteButton(model)
            IconButton(
                onClick = { p.toggle() },
                modifier = Modifier
                    .size(MinTouchTarget)
                    .semantics { if (p.buffering) stateDescription = "Buffering" }
            ) {
                if (p.buffering) {
                    BufferingArc(20.dp)
                } else {
                    Icon(
                        if (p.isPlaying) Icons.Filled.Pause else Icons.Filled.PlayArrow,
                        contentDescription = if (p.isPlaying) "Pause" else "Play",
                        tint = Palette.text
                    )
                }
            }
            IconButton(onClick = { p.next() }, modifier = Modifier.size(MinTouchTarget)) {
                Icon(Icons.Filled.SkipNext, contentDescription = "Next track", tint = Palette.text)
            }
        }
    }
}

/**
 * The bar the busy line and a notice are shown in: a raised, rounded strip a
 * little in from the screen's edges, at least [MinTouchTarget] tall, read out
 * by a screen reader when it appears. With [onClick] the whole strip is one
 * press (labelled [onClickLabel]).
 */
@Composable
private fun Toast(
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
    onClickLabel: String? = null,
    content: @Composable RowScope.() -> Unit
) {
    val shape = RoundedCornerShape(12.dp)
    Row(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 10.dp)
            .shadow(6.dp, shape)
            .clip(shape)
            .background(Palette.surfaceHigh)
            .border(1.dp, Palette.line, shape)
            .then(
                if (onClick != null) Modifier.clickable(onClickLabel = onClickLabel) { onClick() } else Modifier
            )
            .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }
            .heightIn(min = MinTouchTarget)
            .padding(start = 16.dp, end = if (onClick != null) 4.dp else 16.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        content = content
    )
}

// ── Account ──────────────────────────────────────────────────────────────────

@Composable
fun AccountScreen(model: AppModel) {
    var tokenField by remember { mutableStateOf("") }
    var showToken by remember { mutableStateOf(false) }
    // The chosen format lives in the store's preferences, which Compose does
    // not watch: this copy of it is what redraws the chips the moment one is
    // tapped. It is written through to the store on the same tap.
    var formatId by remember { mutableStateOf(model.repo.store.formatId) }
    @Suppress("UNUSED_EXPRESSION") model.version

    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Spacing.screen)
    ) {
        ScreenTitle("Account")
        Spacer(Modifier.height(Spacing.block))

        CardBlock {
            if (model.repo.isSignedIn) {
                Text(
                    model.displayName().ifBlank { "Signed in" },
                    color = Palette.text, fontSize = 18.sp, fontWeight = FontWeight.SemiBold
                )
                Text(
                    model.repo.store.plan.ifBlank { "Qobuz account" },
                    color = Palette.textDim, fontSize = 13.sp
                )
                Spacer(Modifier.height(10.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = { model.syncLibrary() }) {
                        Text("Sync library", color = Palette.accentSoft, fontSize = 14.sp)
                    }
                    TextButton(onClick = { model.signOut() }) {
                        Text("Sign out", color = Palette.textDim, fontSize = 14.sp)
                    }
                }
            } else {
                Text("Sign in to Qobuz", color = Palette.text, fontSize = 18.sp, fontWeight = FontWeight.SemiBold)
                Spacer(Modifier.height(4.dp))
                Text(
                    "Discovery needs your account: the taste profile is built from what you play, " +
                        "and the new records come from Qobuz's own radio and “more like this”.",
                    color = Palette.textDim, fontSize = 14.sp, lineHeight = 20.sp
                )
                Spacer(Modifier.height(12.dp))
                // the way in for nearly everyone is the primary, filled button;
                // pasting a token is the fallback beside it
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Button(onClick = { model.startSignIn() }) {
                        Text("Sign in with Qobuz", fontSize = 14.sp)
                    }
                    TextButton(onClick = { showToken = !showToken }) {
                        Text("Use a token", color = Palette.textDim, fontSize = 14.sp)
                    }
                }
                if (showToken) {
                    Spacer(Modifier.height(8.dp))
                    SecretField(
                        value = tokenField,
                        onValueChange = { tokenField = it },
                        label = "user_auth_token",
                        modifier = Modifier.fillMaxWidth()
                    )
                    TextButton(onClick = { model.useExistingToken(tokenField) }) {
                        Text("Use this token", color = Palette.accentSoft, fontSize = 14.sp)
                    }
                }
            }
            if (model.signInError != null) {
                Spacer(Modifier.height(8.dp))
                SignInErrorLine(model.signInError!!)
            }
        }

        Spacer(Modifier.height(12.dp))
        CardBlock {
            SectionLabel("Streaming quality")
            Spacer(Modifier.height(4.dp))
            QualityChoices(selected = formatId) {
                formatId = it
                model.repo.store.formatId = it
            }
            Spacer(Modifier.height(4.dp))
            TechnicalDetails(topic = "format id") {
                Text(
                    "The format id is the one the original asks for: 5, 6 and 7.",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                )
            }
        }

        Spacer(Modifier.height(12.dp))
        CardBlock {
            SectionLabel("Discovery")
            Spacer(Modifier.height(8.dp))
            Text(
                "Stretch %.0f%% — the share of each batch drawn from outside your taste.".format(
                    model.exploration * 100
                ),
                color = Palette.text, fontSize = 14.sp, lineHeight = 20.sp
            )
            Spacer(Modifier.height(4.dp))
            Text(
                "Default ${(EXPLORATION_SHARE * 100).toInt()}%, up to ${(MAX_EXPLORATION * 100).toInt()}%. " +
                    "A page is ${com.resonance.music.taste.SUGGESTION_BATCH}; Autoplay queues " +
                    "${com.resonance.music.taste.AUTOPLAY_LIMIT}; at most $MAX_PER_ARTIST tracks per artist.",
                color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
            )
            Spacer(Modifier.height(8.dp))
            val scoring = (
                "How a pick is scored: genre/artist/label/era affinity × rarity, minus " +
                    "%.2f × the original's item rating (out of %.0f), plus %.2f novelty and %.2f for " +
                    "a record Qobuz suggested that you do not hold. Similar picks are then separated " +
                    "by %.2f × their cosine."
                ).format(
                    ALREADY_PLAYED_PENALTY, RATING_CEILING, NOVELTY_WEIGHT,
                    UPSTREAM_NOVELTY_WEIGHT, DIVERSITY_WEIGHT
                )
            TechnicalDetails(topic = "pick scoring") {
                Text(scoring, color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp)
            }
            Spacer(Modifier.height(4.dp))
            // Discovery's own action: ask Qobuz for new records now, rather than
            // wait for the next automatic pull.
            TextButton(onClick = { model.discover() }) {
                Text("Pull new music from Qobuz now", color = Palette.accentSoft, fontSize = 14.sp)
            }
        }

        Spacer(Modifier.height(12.dp))
        CardBlock {
            SectionLabel("Suggestions & settings")
            Spacer(Modifier.height(8.dp))
            Text(
                "Every knob of the engine under a name you can keep, switch between and hand " +
                    "to somebody else — the stretch share, the new-to-you bonuses, EPs on the " +
                    "album shelf, and whether a new discovery arrives as its whole release.",
                color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
            )
            Spacer(Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { model.route = Route.Settings }) {
                    Text("Open settings", color = Palette.accentSoft, fontSize = 14.sp)
                }
                Spacer(Modifier.weight(1f))
                Text(
                    "using ${model.settings.active.ifBlank { "custom" }}",
                    color = Palette.textDim, fontSize = 12.sp
                )
            }
        }

        Spacer(Modifier.height(12.dp))
        CardBlock {
            SectionLabel("Storage & cache")
            Spacer(Modifier.height(8.dp))
            val songs = model.songCacheUsage()
            val all = model.allCacheUsage()
            Text(
                "Cache ${com.resonance.music.play.SongCache.humanBytes(songs.second)} — " +
                    "${songs.first} track${if (songs.first == 1) "" else "s"} kept on the phone. " +
                    "Everything cached: ${com.resonance.music.play.SongCache.humanBytes(all.second)}.",
                color = Palette.text, fontSize = 14.sp, lineHeight = 20.sp
            )
            Spacer(Modifier.height(4.dp))
            Text(
                "Max cache size ${com.resonance.music.play.SongCache.humanBytes(com.resonance.music.play.SongCache.CACHE_BYTES)} — " +
                    "we'll automatically clear older files when you reach this limit.",
                color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
            )
            TechnicalDetails(topic = "cache size") {
                Text(
                    "It is the player's own figure from the original package (defaultMaxSpace=5000000000).",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                )
            }
            Spacer(Modifier.height(4.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TextButton(onClick = { model.clearSongCache() }) {
                    Text("Clear cache", color = Palette.accentSoft, fontSize = 14.sp)
                }
                TextButton(onClick = { model.clearAllCached() }) {
                    Text("Clear all cached data", color = Palette.textDim, fontSize = 14.sp)
                }
            }
            Spacer(Modifier.height(4.dp))
            Text(
                "Clear app cache? This will free up space by removing temporary files. Your downloads " +
                    "and library won't be affected — and neither button goes near the sign-in, which is " +
                    "not kept in the cache folder at all.",
                color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
            )
            Spacer(Modifier.height(8.dp))
            TechnicalDetails(topic = "search limits") {
                Text(
                    "The live Qobuz search waits ${model.repo.let { "%.1f".format(com.resonance.music.data.Brakes.SEARCH_DEBOUNCE_S) }}s " +
                        "after the typing stops, asks at most once per query, keeps the last " +
                        "${com.resonance.music.data.Brakes.REMOTE_CACHE_QUERIES} replies " +
                        "(using ${model.repo.remoteCacheSize}) and will not pull new music twice inside " +
                        "${com.resonance.music.data.Brakes.UPSTREAM_MIN_GAP_S}s.",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                )
            }
        }

        Spacer(Modifier.height(12.dp))
        CardBlock {
            SectionLabel("This build")
            Spacer(Modifier.height(8.dp))
            Text(
                "Resonance $BUILD_VERSION for Android",
                color = Palette.text, fontSize = 14.sp, lineHeight = 20.sp
            )
            TechnicalDetails(topic = "this build") {
                Text("— $BUILD_SUMMARY", color = Palette.text, fontSize = 14.sp, lineHeight = 20.sp)
            }
            Spacer(Modifier.height(8.dp))
            Text(
                "In the car it appears under media apps: For You, New for you, your library and " +
                    "artists are browsable there, and the car's search box uses the same index.",
                color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
            )
            Spacer(Modifier.height(8.dp))
            Text(
                "Library ${model.repo.library.size} records · new ${model.repo.upstreamTracks} · " +
                    "plays ${model.repo.profile.plays} · ${model.repo.store.recentSearches().size} recent searches",
                color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
            )
        }

        Spacer(Modifier.height(70.dp))
    }
}

// ── Sign-in ──────────────────────────────────────────────────────────────────

@Composable
fun SignInScreen(model: AppModel) {
    // A blank screen has been the whole of the reported sign-in failure, so this
    // screen draws itself **always**: with a sign-in in flight it offers the one
    // thing that works, the system browser; with nothing in flight it says so and
    // offers to start again. There is no in-app page any more — Qobuz's sign-in
    // page came up blank inside a `WebView`, and the browser is the path that can
    // hand `resonance://oauth` back to the app (the person's own answer of
    // 2026-11-13: "qobuz sign-in works on all devices").
    val url = model.signInUrl
    val context = LocalContext.current
    var pasted by remember { mutableStateOf("") }

    /** Hand the sign-in page to the system browser. A browser can follow the
     *  `resonance://oauth` redirect back into this app; a `WebView` cannot even
     *  open the scheme (`net::ERR_UNKNOWN_URL_SCHEME`). */
    fun openInBrowser(target: String) {
        val intent = android.content.Intent(
            android.content.Intent.ACTION_VIEW,
            Uri.parse(target)
        ).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching { context.startActivity(intent) }.onFailure {
            model.notify("No browser would open the sign-in page: ${it.message ?: "unknown reason"}.")
        }
    }

    Column(Modifier.fillMaxSize()) {
        BackTopBar("Sign in to Qobuz", onBack = { model.route = Route.Main })

        Column(
            Modifier.fillMaxWidth().padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            if (model.signInError != null) {
                SignInErrorLine(model.signInError!!)
            }

            if (url == null) {
                Text(
                    "No sign-in is in progress. Start one and the browser will open the " +
                        "Qobuz sign-in page.",
                    color = Palette.textDim,
                    fontSize = 14.sp,
                    lineHeight = 20.sp
                )
                Button(onClick = { model.startSignIn() }) {
                    Text("Start sign-in")
                }
            } else {
                Text(
                    "Your browser opens Qobuz's own sign-in page, and hands the answer " +
                        "straight back to this app when you are done.",
                    color = Palette.textDim,
                    fontSize = 14.sp,
                    lineHeight = 20.sp
                )
                Button(onClick = { openInBrowser(url) }) {
                    Text("Open the Qobuz sign-in page")
                }
                TextButton(onClick = { model.startSignIn() }) {
                    Text("Start again", color = Palette.accentSoft, fontSize = 14.sp)
                }
            }

            Spacer(Modifier.height(8.dp))
            // The fallback, set apart from the main way in: the field takes the
            // whole width, so a long pasted address stays readable, and the
            // button that uses it sits right under it.
            Text(
                "If the browser ends on an address it cannot open, copy the whole address " +
                    "(it carries the code) and paste it here.",
                color = Palette.textDim,
                fontSize = 12.sp,
                lineHeight = 17.sp
            )
            Column(Modifier.fillMaxWidth()) {
                OutlinedTextField(
                    value = pasted,
                    onValueChange = { pasted = it },
                    singleLine = true,
                    label = { Text("resonance://oauth?code=…", fontSize = 14.sp) },
                    modifier = Modifier.fillMaxWidth()
                )
                TextButton(
                    onClick = { model.completeFromAddress(pasted) },
                    modifier = Modifier.align(Alignment.End)
                ) {
                    Text("Finish sign-in", color = Palette.accentSoft, fontSize = 14.sp)
                }
            }
        }
    }
}

/** How long a plain notice stays up at the bottom of the app (mechanics.json
 *  "phone notice, how long it stays"). */
internal const val NOTICE_MILLIS = 5_000L

/** How long a notice with an action — Undo after Replace suggestion — stays
 *  up: a little longer, so there is time to reach for it (dial UX round of
 *  2026-12-15; mechanics.json "phone notice with an action, how long it
 *  stays"). */
internal const val NOTICE_WITH_ACTION_MILLIS = 8_000L

/**
 * How long the notice stays up, [NOTICE_WITH_ACTION_MILLIS] when it carries an
 * action and [NOTICE_MILLIS] when not — or longer, when the person's Android
 * accessibility settings ask for more time ("time to take action"). Asked as
 * Material's SnackbarHost asks for a snackbar: text, an icon (the dismiss ✕),
 * and controls only when there is an action to reach. Never sooner than the
 * app's own time. Added after the verifier's finding on the dial UX round
 * (2026-12-15): the wheel's Replace became a TalkBack action that round, but
 * the Undo that follows it went away on a fixed timer.
 */
internal fun noticeTimeoutMillis(hasAction: Boolean, accessibility: AccessibilityManager?): Long {
    val own = if (hasAction) NOTICE_WITH_ACTION_MILLIS else NOTICE_MILLIS
    val asked = accessibility?.calculateRecommendedTimeoutMillis(
        own,
        containsIcons = true,
        containsText = true,
        containsControls = hasAction
    ) ?: own
    return maxOf(own, asked)
}
