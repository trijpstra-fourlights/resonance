# Resonance taste engine for Android

`com.resonance:resonance-taste-android` is the recommender Resonance runs on the
phone and the desktop, packaged as an Android library (AAR) for another app that
has its own Qobuz API client. You add one Gradle dependency, map your Qobuz data
into plain values, and ask the engine for suggestions in Qobuz ids.

The phone app in this repository builds against this same module
(`implementation(project(":taste"))`), so the AAR is the engine that ships, not
a copy of it.

## 1. What it is

A pure taste engine, in-process. It is Rust (the `resonance-taste` crate) behind
generated UniFFI Kotlin bindings, loaded through JNA. It does the following:

- **Taste profile**: genre, parent genre, artist, label and decade weights built
  from a play history (`Engine.profile`).
- **Item rating**: the original Qobuz app's recency × launches × plays rating
  (`itemRating`, `itemRatingBreakdown`, `Engine.topRated`).
- **Track suggestions**: profile match, novelty, diversity and a stretch share
  drawn from outside the profile (`Engine.suggest`).
- **Album suggestions**: one release per artist, EPs optional
  (`Engine.suggestAlbums`).
- **The mixed shelf**: tracks, with a new discovery optionally offered as its
  whole release (`Engine.shelfEntries`).
- **Cold start**: for a listener with no history (`Engine.coldStart`,
  `Engine.coldStartAlbums`; `suggest` falls back to it by itself).
- **Mixes**: a seeded shuffle drawn from the artists in the history
  (`Engine.mix`).
- **Top rated**: the items with the highest computed rating (`Engine.topRated`).

The engine has **no IO, no network and no clock**. It never calls Qobuz. Your app
fetches everything and passes it in, and passes the time in too, as ages in
seconds.

**Search is included.** The same library also carries Resonance's search engine:
`SearchEngine(catalog).search(catalog, query, kind, genre)`, with prefix
matching, typo tolerance, a phrase bonus, rarity weighting and per-kind/genre
facets over the same `CatalogData`. It also has `rankSearch`, which merges your
library with live Qobuz hits on one results page, and `SearchThrottle`, which
debounces requests to Qobuz. This document does not cover search further; the
generated KDoc in `com.resonance.music.taste.ffi` is the reference.

## 2. Requirements

| | |
|---|---|
| `minSdk` | 23 |
| ABIs | `arm64-v8a`, `armeabi-v7a`, `x86_64` (no 32-bit `x86`) |
| JVM target | 17 |
| Kotlin | **2.4.21** — the compiler that built the AAR; an older one cannot read its metadata and fails with "Module was compiled with an incompatible version of Kotlin" |
| Android Gradle Plugin | 8.9 or newer (the AAR's metadata declares `minAndroidGradlePluginVersion=1.0.0`); AGP 9's built-in Kotlin also works |
| JNA | 5.14.0 (Android AAR), arrives transitively; do not declare it yourself |
| Rust toolchain | not needed; the `.so` files are inside the AAR |

On Kotlin 2.4 the old `android.kotlinOptions { jvmTarget = "17" }` block is a
script compilation error. Set the target with the current DSL, which is also
what the build in this repository uses:

```kotlin
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}
```

AGP 9 and newer enable Kotlin without the `org.jetbrains.kotlin.android`
plugin; applying that plugin there fails ("no longer required for Kotlin support
since AGP 9.0"). On AGP 8.9 keep the plugin, at Kotlin 2.4.21.

## 3. Install

The package is on GitHub Packages, in the public repository
`trijpstra-fourlights/resonance`. GitHub Packages' Maven registry still asks
for credentials, even for a public package: you need a GitHub personal access
token (classic) with the **`read:packages`** scope.

Put the credentials in your user-level `~/.gradle/gradle.properties`, not in the
project:

```properties
gpr.user=your-github-login
gpr.key=ghp_your_token_with_read_packages
```

In `settings.gradle.kts`:

```kotlin
dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
        maven {
            name = "ResonanceGitHubPackages"
            url = uri("https://maven.pkg.github.com/trijpstra-fourlights/resonance")
            credentials {
                username = providers.gradleProperty("gpr.user").orNull ?: System.getenv("GITHUB_ACTOR")
                password = providers.gradleProperty("gpr.key").orNull ?: System.getenv("GITHUB_TOKEN")
            }
            content { includeGroup("com.resonance") }
        }
    }
}
```

In the app module's `build.gradle.kts`:

```kotlin
dependencies {
    implementation("com.resonance:resonance-taste-android:1.31.0")
}
```

Limit the app to the engine's ABIs, in the same `build.gradle.kts`:

```kotlin
android {
    defaultConfig {
        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64")
        }
    }
}
```

JNA's AAR also carries `libjnidispatch.so` for `x86`, `armeabi`, `mips` and
`mips64`. Without the filter those folders end up in your APK, and a device that
picks one of them loads JNA but not the engine (`UnsatisfiedLinkError`).

**Local builds.** For a build published from a checkout of this repository
(see [Maintainers](#15-maintainers)), add `mavenLocal()` to the same
`repositories` block, **before** the GitHub Packages entry, so that a local
version resolves without asking GitHub (and without credentials). Keep
`content { includeGroup("com.resonance") }` on it, so that nothing else
resolves from `~/.m2`. Remove it again to take published versions:

```kotlin
mavenLocal { content { includeGroup("com.resonance") } }
```

## 4. Concepts

**The catalogue** is everything the engine may rank or reason from, in one
`CatalogData`. It holds two kinds of item:

- the account's **library**, built with `inLibrary = true`: favourite tracks,
  favourite albums' tracks, purchases;
- **upstream candidates**, built with `inLibrary = false`: music the account does
  not hold yet, from Qobuz's "more like this" and artist radio.

Suggestions come from both. The "new to you" bonus, and every `Upstream…` and
`StretchFromQobuz…` reason, apply to candidates only. A catalogue with no
candidates can only re-rank the library.

**History** is a list of plays, one `PlayRecord` per play, newest first. Each row
names a `PlaySource`, which sets how much the play counts towards the profile:

| `PlaySource` | weight | meaning |
|---|---|---|
| `LIBRARY` | 1.0 | the listener chose it from their own library |
| `SEARCH` | 0.85 | the listener searched for it |
| `SUGGESTION` | 1.0 | the listener played something the engine offered (0.60 before 1.32) |
| `LIBRARY_SEED` | 0.70, fading | not a play: a library item used to shape a cold profile (see §5) |

**Skips are their own signal** (since 1.32). Decide what a play was with the
engine's `classifyListen(listenedS, durationS)` — `COMPLETED`, `PARTIAL` or
`SKIPPED` (under 30 s, or under half the track, is a skip; 85 % of it, or within
10 s of its end, is completed) — and store it on the `PlayRecord`: `completed =
true` for a completed play, `skipped = true` for a skip. A partial play
(`completed = false, skipped = false`) counts ×0.55. A skip counts **nothing**
towards the taste; instead it pushes the track, its artist and its genre down
later batches (an aversion that saturates and is cancelled by completed plays
of the same artist or genre). Every row is also weighted by recency,
`exp(−age / 7 days)`, and repeated plays of one track are damped
(`1 + ln(1 + plays)`). `LIBRARY_SEED` rows get recency × 0.70 only, fading as
real plays accumulate (`0.70 · 40 / (40 + real plays)`), and are never counted
as plays.

**The time of day.** `QobuzCatalog.history` gives each event the local hour it
was played at (the device's time zone by default). Call
`engine.setNowHour(hour)` with the hour it is now (0..23) before ranking, and
plays made around that hour weigh more — up to 2.5× a play made twelve hours
away. `setNowHour(null)` leaves the clock out. The engine has no clock of its
own.

**The rating is computed, not given.** `topRated` and `itemRating` derive a score
from how recently, how often and how completely an item was played. That is the
original Qobuz app's `Lw27;->a` formula; there is no user star rating.

**Dismissed albums are the other negative signal** (beside skips). Passing a release's album
position in `dismissed` hides that release, and its tracks, everywhere. On the
album shelf, other releases by the same artist or in the same genre are pushed
down too, and the ones sharing the artist carry the `LessLikeWavedAway` reason.
This only lasts while the release stays in the list, so store the dismissals
and pass them on every call. Nothing but a dismissal and a skip counts against
an item.

**`skip`** (on `suggest`, `shelfEntries`, `coldStart`) is unrelated to skipped
plays. It is the set of tracks to leave out of this batch: what is already in the
queue, or what you showed a moment ago.

**Settings.** `Tuning` holds the suggestion knobs; `RatingSettings` holds the
rating formula. `defaultTuning()` and `defaultRatingSettings()` (in
`com.resonance.music.taste.qobuz`) return the values Resonance runs with, read
from the engine's own `constants()`:

| `Tuning` field | default | what it does |
|---|---|---|
| `explorationShare` | 0.50 | share of a batch drawn from outside the profile (0..1) |
| `alreadyPlayedPenalty` | 0.50 | pushes down tracks played a lot, × rating / ceiling |
| `noveltyWeight` | 0.35 | bonus for an unfamiliar artist or genre |
| `diversityWeight` | 0.60 | penalty for repeating a pick already in the batch |
| `upstreamTrackBonus` | 0.60 | bonus for a candidate the account does not hold |
| `maxPerArtist` | 2 | tracks per artist in one batch |
| `albumAlreadyPlayedPenalty` | 0.55 | the album shelf's played-out penalty |
| `albumUpstreamBonus` | 0.60 | bonus for a release the account does not hold |
| `maxAlbumsPerArtist` | 1 | releases per artist in one album batch |
| `includeEpsInAlbums` | false | offer EPs on the album shelf (singles never) |
| `albumLevelNewDiscoveries` | true | `shelfEntries` offers a new discovery as its whole release |
| `libraryShare` | 0.25 | the most of a batch (and of the album shelf) the account already holds; lifted only when the catalogue has too little else |
| `flow` | 0.60 | how much the batch's order follows smooth transitions (genre, era, label, length) against the score rank; 0 keeps the score order |
| `knownArtistShare` | 0.25 | maximum share of already-known artists on discovery shelves (ensuring ≥75% brand-new artists when candidates exist); lifted only when the pool has too few new artists |

`RatingSettings` defaults: a 7-day rolling window and a 7-day launch decay, at
most 5 launches and 30 plays, and the weights 4 (recency), 2 (launches) and
3 (plays). The rating's ceiling is `constants().ratingCeiling` (900).

## 5. Feeding it from the Qobuz API

These are the calls Resonance makes. Any client that reaches the same endpoints
can feed the engine the same way.

| endpoint | gives | build as |
|---|---|---|
| `favorite/getUserFavorites?type=tracks` (paged, `limit`/`offset`; Resonance uses 150) | the library's tracks | `QobuzTrackInput(inLibrary = true)` |
| `favorite/getUserFavorites?type=albums` | the library's releases | `QobuzAlbumInput`; expand with `album/get` for their tracks (`inLibrary = true`) |
| `album/suggest?album_id=…&limit=8` | "more like this" releases | `QobuzAlbumInput` candidates |
| `album/get?album_id=…` | one release and its tracks | `QobuzTrackInput(inLibrary = false)` for candidates |
| `radio/artist?artist_id=…&limit=30` | an artist station's tracks | `QobuzTrackInput(inLibrary = false)` |

**Choosing seeds.** Take the album and artist ids of what the listener played,
newest first, then the library's own as a fallback. Pass both lists to
`radioSeedPlan(albumIds, artistIds)`. It trims, de-duplicates and keeps at most
20 of each (`constants().radioSeedsPerKind`).

**Resonance's own limits**, kept so as not to hammer the API:

- at most 20 seeds of each kind;
- `album/suggest` with a limit of 8 per album seed, at most 24 suggested
  releases kept, and the tracks of only the first **4** expanded with
  `album/get`;
- `radio/artist` with a limit of 30, stopping at **120** candidate tracks in
  total;
- at most one discovery pull every **30 s**;
- an upstream track the account already holds is dropped as a candidate (the
  builder also upgrades it to `inLibrary = true`).

**Field mapping.** This is how Resonance reads Qobuz's JSON
(`app/src/main/java/com/resonance/music/net/QobuzApi.kt`, `remoteTrack` and
`remoteAlbum`).

Track (`QobuzTrackInput`):

| input field | Qobuz JSON |
|---|---|
| `qobuzId`, `title` | `id`, `title` |
| `artistQobuzId`, `artistName` | `performer.id`/`.name`, else `artist.id`/`.name`; for `radio/artist` tracks with neither, `artists[0]` |
| `albumQobuzId`, `albumTitle` | `album.id`, `album.title`; tracks from `album/get` carry no `album`, so use the outer release |
| `genre` | `album.genre.name`, else `genre.name`; from `album/get`, the release's `genre.name` |
| `parentGenre` | defaults to `genre`; pass a parent genre if you keep one |
| `label` | `album.label.name` (the release's `label.name` from `album/get`) |
| `year` | the first four characters of `album.release_date_original`, else `release_date_original`, else `release_date_stream`; 0 when missing or outside 1900..2100 |
| `durationS` | `duration` |
| `hires` | `hires` (false when absent) |
| `cover` | `image.large` (else `extralarge`, `small`, `thumbnail`), else the album's `image` |

Release (`QobuzAlbumInput`):

| input field | Qobuz JSON |
|---|---|
| `qobuzId`, `title` | `id`, `title` |
| `artistQobuzId`, `artistName` | `artist.id`/`.name`, else `artists[0]` |
| `genre`, `label` | `genre.name`, `label.name` |
| `year` | `release_date_original[:4]` |
| `tracksCount` | `tracks_count` (album endpoints) or `track_count` (`album/suggest`) |
| `releaseType` | `release_type` (`album`, `single`, `ep`, `epmini`, …) |
| `productType` | `product_type` (`album` or `single`) |

`tracksCount`, `releaseType` and `productType` decide what counts as an album, an
EP or a single. Without them a one-track release is treated as a single and kept
off the album shelf. If a track's nested album lacks them (common with
`radio/artist`), look the release up once with `album/get` and add a
`QobuzAlbumInput`. An album that you add overrides the stub the builder would
otherwise make from the track. A release with no tracks in the catalogue can
still be suggested, but it ranks lower because it cannot be played from the
suggestion; add the tracks of the releases you want to offer.

**A cold profile.** A listener who just signed in has a library but no plays. To
shape the profile from the library meanwhile, add up to about 220 library tracks
as `PlayRecord(trackId, at, completed = false, source = PlaySource.LIBRARY_SEED)`,
spread over the past month. Resonance uses 12 h + 3 h × i, so that the recency
clock does not treat the whole library as just played. Seed rows shape the
profile but never count as plays. Store them beside real plays, and drop them
when the listener has enough history of their own.

## 6. Quick start

```kotlin
import com.resonance.music.taste.ffi.Engine
import com.resonance.music.taste.qobuz.PlayRecord
import com.resonance.music.taste.qobuz.QobuzAlbumInput
import com.resonance.music.taste.qobuz.QobuzAlbumSuggestion
import com.resonance.music.taste.qobuz.QobuzCatalogBuilder
import com.resonance.music.taste.qobuz.QobuzRatedItem
import com.resonance.music.taste.qobuz.QobuzShelfEntry
import com.resonance.music.taste.qobuz.QobuzTrackInput
import com.resonance.music.taste.qobuz.QobuzTrackSuggestion
import com.resonance.music.taste.qobuz.defaultRatingSettings
import com.resonance.music.taste.qobuz.defaultTuning
import com.resonance.music.taste.qobuz.toQobuz

data class Recommendations(
    val tracks: List<QobuzTrackSuggestion>,
    val albums: List<QobuzAlbumSuggestion>,
    val shelf: List<QobuzShelfEntry>,
    val mix: List<String>,
    val topRated: List<QobuzRatedItem>
)

/** Call off the main thread. Every id in and out is a Qobuz id. */
fun recommend(
    library: List<QobuzTrackInput>,        // inLibrary = true
    candidates: List<QobuzTrackInput>,     // inLibrary = false
    candidateAlbums: List<QobuzAlbumInput>,
    plays: List<PlayRecord>,               // from your own store
    queuedTrackIds: List<String>,          // leave these out of the batch
    dismissedAlbumIds: List<String>,       // releases the listener waved away
    nowEpochMs: Long = System.currentTimeMillis()
): Recommendations {
    // 1. One catalogue: the library plus the upstream candidates.
    val catalog = QobuzCatalogBuilder()
        .addTracks(library)
        .addTracks(candidates)
        .addAlbums(candidateAlbums)
        .build()

    // 2. History, skips and dismissals in this catalogue's terms. Recompute them
    //    for every new catalogue; ages are computed from nowEpochMs here.
    val history = catalog.history(plays, nowEpochMs)
    val skip = catalog.skip(queuedTrackIds)
    val dismissed = catalog.dismissed(dismissedAlbumIds)

    // 3. Ask, and map every answer back to Qobuz ids.
    return Engine(catalog.data, defaultTuning(), defaultRatingSettings()).use { engine ->
        Recommendations(
            tracks = engine.suggest(history, 20, skip, dismissed).map { it.toQobuz(catalog) },
            albums = engine.suggestAlbums(history, 10, dismissed).map { it.toQobuz(catalog) },
            shelf = engine.shelfEntries(history, 20, skip, dismissed).map { it.toQobuz(catalog) },
            mix = catalog.trackQobuzIds(engine.mix(history, skip, 30, nowEpochMs)),
            topRated = engine.topRated(history, 10).map { it.toQobuz(catalog) }
        )
    }
}
```

When the history is empty, `suggest` falls back to the cold start by itself.
`engine.coldStart(n, skip, dismissed)` and `engine.coldStartAlbums(n, dismissed)`
ask for it directly. They rank by the catalogue's own popularity (a track's
`plays`, a release's `popularity`), with upstream releases first.
`ShelfEntry`/`QobuzShelfEntry` is a sealed class: a `Track`, or a `Release` with
its track ids and the track to start playing (`firstTrackQobuzId`).

The same code is compiled and run by `QuickStartTest` in this module, so this
section cannot drift from the API.

## 6a. Pluggable external signals, library signals & zero-overlap rotation

The engine is **100% provider-agnostic**: it knows nothing about Qobuz,
MusicBrainz, ListenBrainz, Last.fm, Discogs, or your own backend. Any data
source can attach structured signals keyed by an opaque `provider` string via
`SignalContribution`:

- `LabelMetadata`: catalog size (`totalReleases`), `parentGroup`, and optional
  `isConglomerate` flag — drives conglomerate-dampened niche-label discovery.
- `EntityTags`: weighted folksonomy tags, subgenres, or moods attached to a
  track, album, or artist (`EntityTarget`).
- `CreditLink`: producer, engineer, composer, band-member, founder, or
  collaborator links (`CreditRole`).
- `SimilarityEdge`: directed co-listen / similar-artist / related-graph edges
  from a seed entity to a candidate (`SimilarityKind`). Endorsements from
  multiple independent seeds or multiple independent providers receive
  triangulation and corroboration multipliers.
- `CandidateProvenance`: which provider and channel surfaced a candidate (plus
  optional `editorialShelf`), used for source diversity in MMR and editorial
  explanations.

```kotlin
engine.setSignals("my-graph", SignalContribution(
    provider = "my-graph",
    labels = listOf(LabelMetadata(labelKey = "Warp Records", totalReleases = 420)),
    entityTags = listOf(EntityTags(EntityTarget.Artist(artistId), listOf(WeightedTag("idm", 1f)))),
    credits = listOf(CreditLink(EntityTarget.Artist(artistId), "Producer Name", CreditRole.Producer)),
    similarityEdges = listOf(SimilarityEdge(EntityTarget.Artist(seedId), EntityTarget.Artist(candId), 0.85f, SimilarityKind.CoListen)),
    provenance = listOf(CandidateProvenance(EntityTarget.Album(albumId), channel = "editorial", editorialShelf = "Press Awards"))
))

// Retract one provider cleanly (e.g. when a Settings toggle turns it off):
engine.removeSignals("my-graph")
engine.clearSignals()
```

Additional pure inputs on `Engine`:

- `engine.setLibrarySignals(LibrarySignals(savedAlbumIds, followedArtistIds, playlistTrackCounts))`
  so unexpanded saved albums (0 loaded tracks), followed artists, and playlist
  membership shape the taste profile.
- `engine.setImpressions(Impressions(tracks, albums, artists))` — recently-shown
  ages in seconds (5-day exponential fatigue decay, capped at 2,000 entries /
  14-day retention).
- `engine.suggestExcluding(history, n, skip, dismissed, excludeTracks)`,
  `engine.suggestAlbumsExcluding(history, n, dismissed, excludeAlbums)`, and
  `engine.shelfEntriesExcluding(history, n, skip, dismissed, excludeTracks, excludeAlbums)`
  for 0%-overlap rotation against the previous batch (gracefully backfilling
  only if the remaining pool is smaller than `n`).
- `engine.stratifiedSeeds(history, recentlySeeded, seed)` to pick upstream
  pull seeds stratified across taste clusters while demoting recently-seeded
  tracks.

## 7. Lifecycle and threading

- **Call off the main thread.** Every call is synchronous. Calls on one `Engine`
  are serialised by a lock, and each one rebuilds the IDF and the profile from
  the whole catalogue and history. The cost grows with the size of the
  catalogue on every call, so use `Dispatchers.Default` or a worker.
- **One long-lived engine, or one per call.** Both are correct. For a
  long-lived `Engine`, call `updateCatalog(catalog.data)` whenever you build a
  new `QobuzCatalog`. Then recompute history, skips and dismissals against that
  catalogue, because the positions changed. `setTuning` and `setRating` change
  settings in place. Constructing an engine is cheap next to a suggestion call.
- **Always `close()`** (or `use { }`). The engine holds native memory. A
  `Cleaner` frees an unreachable engine eventually, but not promptly.
- Keep the `QobuzCatalog` that you passed to the engine, and map its answers
  with that same catalogue.

## 8. Persistence

- Store plays and dismissals **by Qobuz id and epoch milliseconds**
  (`PlayRecord`), never by engine position. Positions are only valid for one
  `QobuzCatalog`.
- **Recompute ages at call time.** `catalog.history(records, now)` does it, so
  do not store `ageS`.
- **Cap the history.** Resonance keeps the newest 2000 rows. Older rows barely
  move the profile (the 7-day recency decay) and cost time on every call.
- Rows whose track is no longer in the catalogue are dropped by `history`.
  Keep them in storage anyway: they count again once the track returns.

## 9. Reasons → UI text

Every suggestion carries `reasons: List<Reason>` (a shelf `Release` carries one
`reason`). The engine gives structure, not text, so each app writes its own
wording. These are the phone's strings, in an exhaustive `when` (from
`app/.../taste/Taste.kt`, `reasonText`):

```kotlin
import com.resonance.music.taste.ffi.Reason

fun reasonText(reason: Reason): String = when (reason) {
    Reason.UpstreamTrack -> "new to you — from Qobuz, not in your library"
    is Reason.LabelReturning -> "label ${reason.label} you keep returning to"
    is Reason.ArtistPlayed -> "an artist you play"
    is Reason.Era -> "a ${reason.decade}s record"
    is Reason.GenreAffinity -> "you listen to ${reason.genre}"
    Reason.OutsideUsual -> "outside your usual listening"
    Reason.PopularInCatalogue -> "popular in the catalogue — play something and this list re-ranks"
    Reason.CatalogueRelease -> "a release in the catalogue — play something and this re-ranks"
    Reason.StretchOutside -> "outside your usual listening — a deliberate stretch"
    Reason.StretchFromQobuzTrack -> "new to you — picked from a Qobuz record like the ones you play"
    Reason.UpstreamRelease -> "new to you — a whole release from Qobuz, not in your library"
    is Reason.ReleaseLabelReturning -> "label ${reason.label} you keep returning to"
    is Reason.ReleaseArtistPlayed -> "an artist you play (${reason.artist})"
    is Reason.ReleaseEra -> "a ${reason.decade}s release"
    is Reason.ReleaseGenreAffinity -> "you listen to ${reason.genre} (affinity %.2f)".format(reason.affinity)
    is Reason.ReleaseTracksToExplore -> "${reason.count} tracks to explore"
    Reason.LessLikeWavedAway -> "less like the release you waved away"
    Reason.StretchFromQobuzRelease -> "new to you — a whole release picked from a Qobuz record like the ones you play"
    Reason.WholeReleaseOfTrack -> "new to you — the whole release this track came from"
    is Reason.NicheLabel -> reason.releasesCount?.let {
        "small label ${reason.label} ($it releases) matching your taste"
    } ?: "independent label ${reason.label} matching your taste"
    is Reason.SharedCollaborator -> if (reason.viaArtist.isBlank()) {
        "${reason.role} ${reason.name}"
    } else {
        "${reason.role} ${reason.name} (from ${reason.viaArtist})"
    }
    is Reason.BandConnection -> if (reason.viaArtist.isBlank()) {
        "band connection via ${reason.member}"
    } else {
        "${reason.member} (from ${reason.viaArtist})"
    }
    is Reason.CoListenedWith -> {
        val names = reason.viaArtists.joinToString(", ")
        if (reason.provider.isBlank()) "co-listened with $names"
        else "co-listened with $names (${reason.provider})"
    }
    is Reason.TagMatch -> "matching tags: ${reason.tags.joinToString(", ")}"
    is Reason.EditorialPick -> {
        val g = if (reason.genre.isBlank()) "" else " (${reason.genre})"
        if (reason.provider.isBlank()) "${reason.shelf}$g"
        else "${reason.shelf}$g · ${reason.provider}"
    }
}
```

With no `else` branch, a new reason in a later version fails your build instead
of showing nothing.

## 10. Errors

No engine call returns an error value. What can be thrown:

- **`InternalException`**
  (`com.resonance.music.taste.ffi.InternalException`): the Rust side panicked.
  The engine's lock is then poisoned, and every later call on that `Engine` fails
  the same way. Discard it (`close()`) and create a new one. The helper keeps
  the inputs valid (positions in range, no negative ids), so this indicates a
  bug; please report it.
- **`IllegalStateException`** ("Engine object has already been destroyed"): a
  call after `close()`.
- **`IllegalArgumentException`** from `QobuzCatalog.trackQobuzId` and its
  siblings: you mapped an answer with a different catalogue than the engine
  holds.

## 11. R8 / ProGuard

Nothing to add. The AAR bundles consumer rules (`proguard.txt`) that keep JNA
and the generated bindings, so a minified release build works as is.

## 12. Testing in the host app

The AAR carries Android `.so` files only, so a JVM unit test in your app cannot
load the engine. Choose one of these:

- **Instrumented tests** (`androidTest`) on a device or emulator run the real
  engine.
- **A fake in JVM tests.** `Engine` implements `EngineInterface`; depend on the
  interface and pass a fake in unit tests. `QobuzCatalogBuilder`/`QobuzCatalog`
  need no native code and run anywhere. Building one is plain Kotlin, but
  `defaultTuning()`/`defaultRatingSettings()` do call native code.
- **The real engine on the JVM.** Build the host library from a checkout of this
  repository (`cargo build -p resonance_taste_ffi` in the repo root). Add
  `testImplementation("net.java.dev.jna:jna:5.14.0")` (the plain jar, for the
  desktop `libjnidispatch`), and point the tests at the library:

  ```kotlin
  android {
      testOptions {
          unitTests.all {
              it.systemProperty("jna.library.path", "/path/to/resonance/target/debug")
          }
      }
  }
  ```

  The host library must be built from the same version as the AAR (see §13).

## 13. Versioning and compatibility

- The AAR version **is** the Resonance version (the root `Cargo.toml`).
  It goes up with every Resonance release, even when the engine did not change.
- The generated Kotlin and the `.so` files ship together, and are checked
  against each other at load time (UniFFI API checksums and contract
  version 29). Never mix the bindings from one version with the native library
  from another.
- **Do not bundle a second copy** of `libresonance_taste_ffi.so`, or JNA's
  desktop jar, beside the AAR. Duplicate native libraries make the merge
  ambiguous, and the desktop jar is not meant for Android.
- Breaking changes (renamed records, new `Reason` variants, changed defaults) are
  listed under the version's heading in `CHANGELOG.md`.

## 14. Troubleshooting

- **`UnsatisfiedLinkError: … libresonance_taste_ffi.so`**: the device's ABI is
  not in the AAR (32-bit `x86` emulators are not supported; use an `x86_64`
  image), or your `ndk.abiFilters` / ABI splits leave it out. If the APK has a
  `lib/x86/` or `lib/armeabi/` folder (JNA's), set the `abiFilters` from §3 so
  that such a device does not pick it.
- **"UniFFI API checksum mismatch" / "contract version mismatch"**: the bindings
  and the native library come from different versions. Typical causes: a second
  `.so` on the path, a stale `jna.library.path` in JVM tests, or a mavenLocal
  build mixed with a GitHub Packages one. Clean, and resolve exactly one
  version.
- **An empty result** usually means one of the following:
  - the catalogue is empty, or holds the library only and every library track
    is in `skip`;
  - every candidate was skipped or belongs to a dismissed release;
  - `n` is 0;
  - all candidates are singles, which never appear on the album shelf.
  
  Check `catalog.data.tracks.size` and the sizes of `skip` and `dismissed` first.
- **Suggestions ignore the history**: the play records name Qobuz ids that are
  not in the catalogue (`catalog.history(...)` returned fewer rows than you
  passed). Add the played tracks to the catalogue, as library or candidates.

## 15. Maintainers

All commands run from a checkout of this repository. They are shell-neutral
(fish or bash).

- **Bindings**: never edit `resonance_taste_ffi.kt` by hand. After an FFI change
  in `taste-ffi/src/lib.rs`, run `taste-ffi/bindgen.sh` and
  commit the result. `taste-ffi/bindgen.sh --check` fails when the
  checked-in file is stale; `./build-all.sh check` runs it.
- **Tests**: from `android/`, run `./build.sh :taste:testDebugUnitTest`
  (helper and quick-start tests against the host build).
- **Build and publish locally**: from `android/`, run
  `./build.sh :taste:publishToMavenLocal`. `build.sh` builds the three ABIs with
  `cargo ndk` into `taste/src/main/jniLibs` (git-ignored). Gradle refuses to
  package the module without them, so always go through `build.sh`. This writes
  `~/.m2/repository/com/resonance/resonance-taste-android/<version>/`.
- **Publish to GitHub Packages** (only when releasing): with `gpr.user`/`gpr.key`
  (a token with `write:packages`) in `~/.gradle/gradle.properties`, run
  `./build.sh :taste:publishReleasePublicationToGitHubPackagesRepository`. A
  version that is already published cannot be overwritten.
- **Version bump**: the version comes from `Cargo.toml` only. Follow
  the checklist in the root `AGENTS.md`: `CHANGELOG.md`, `RELEASES_IN_THE_HISTORY`,
  the `mechanics.json` version rows, then `cargo test --workspace` and
  `./build-all.sh check`. The AAR needs no extra step.

## 16. Licence

No licence is declared. The repository is public (since 2026-12-15), but
without a licence using this library outside it still needs the owner's
permission.
