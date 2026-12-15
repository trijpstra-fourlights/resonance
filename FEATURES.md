# The common ground — what every copy of Resonance keeps

This is the list of features the program has. It exists because the same app is
built for more than one place — a desktop program and a phone/car app — and a
feature has twice now stopped being drawn on one copy while it stayed on the
other. Nobody decided to remove it; it simply was not written down anywhere, so
the next pass did not know it had to be kept.

So it is written down here and in `features.json` (the same list, for the
program to read), and the program checks itself against it:

* `resonance --feature-check` prints every feature and whether each copy still
  carries it, and says what is missing. It prints the version each copy states
  first, because the person asked for both halves in one breath.
* `resonance --version-check` is that half on its own: this program's version,
  the phone app's version and the phone's whole store number, each with the file
  it was read out of, plus when the phone package on disk was built.
* A unit test runs the same check on every build, so a copy that loses a feature
  — or that is a version behind — fails the build instead of failing the person.
* `build-all.sh` runs the same check before it builds anything, and refuses to
  build while a copy is behind — the person asked for that on 2026-11-13: "make
  sure all builds always are at the latest version. All builds should have
  feature parity always."
* The About screen inside the app shows the same list.

## The rule

**Add a row when a feature is added. Never delete or shorten a row.**

A feature comes out of a copy only when the person asks for it to, and then the
row is not deleted: it gains a note saying so, with the date. Removing the code
of a listed feature without touching this file makes the build fail, which is
the point.

## Every copy carries these — thirty-seven of the forty-three rows

| Feature | What it is | Desktop (Rust) | Phone + car (Kotlin) |
| --- | --- | --- | --- |
| **iPod-style quick picker** | A wheel of the top suggested releases: tap a sleeve to bring it to the middle, tap the middle to play that release. | `src/dial.rs`, drawn on For you and on its own Quick pick page | `ui/Dial.kt`, at the top of For you |
| **The wheel learns from what you ask to replace** | A suggestion you ask to replace is remembered: the release never comes back, its artist and genre fall with it, and another suggestion takes its place, with the sleeve drawn flying off the wheel. It is a plain **Replace suggestion** button under the wheel and on every card — the swipe-it-off-the-wheel gesture was removed on 2026-11-13 at the person's own request, and this row is kept with this note rather than deleted. | `src/dial.rs` `DialAction::ReplaceSuggestion`, `app.rs` `replace_suggestion` | `ui/Dial.kt` `onWaveAway` |
| **Albums for you** | A shelf of whole releases scored by the same taste profile as the tracks, one release per artist. | `app.rs` `album_suggestion_row` | `Screens.kt`, off `Repository.albumShelf()` |
| **Suggested for you** | Tracks ranked against a taste profile built from your own library and plays. | `app.rs` `suggestion_row` | `Repository.suggestionSongs()` |
| **Both apps run the same recommendation engine** | The desktop and phone score suggestions with one Rust engine — the same taste profile, item rating, album shelf and stretch rule — instead of two copies that drift apart. The phone reaches it through UniFFI bindings over the same crate, and one golden fixture is replayed by both. *Since 1.31.0 (2026-12-10) the bindings live in the `:taste` Android library module, which is also published as an AAR for other apps (`com.resonance:resonance-taste-android`, with a Qobuz-keyed helper); integration docs: `android/taste/README.md`.* | `taste/` crate (`resonance-taste`) + `src/app.rs` | `taste/Taste.kt` over `taste/ffi/resonance_taste_ffi.kt` (in `android/taste/`) |
| **Search with typo tolerance** | One local index: prefix matching, typos, phrase bonus, rarity weighting, per-kind counts — in the shared `resonance-search` crate, so both copies run the same Rust code. | `search/` crate (`resonance-search`) + `src/search.rs` | `search/Meili.kt` `SearchIndex` over the same FFI |
| **One results page** | A top result, then tracks, albums, artists, playlists and Magazine stories: the library and Qobuz merged, de-duplicated and ranked together. Every row opens its own page; Back returns to the same query; every track row keeps its own Play. | `app.rs` `search_screen`, `search_result_row`, `remote_album_page_ui` | `ui/Screens.kt` `SearchScreen`, `ArtistQScreen` |
| **Both copies run the same search ranker** | The index, the merge/rank rules and the API brakes are one pure Rust crate; the phone reaches them through the same UniFFI bindings as the taste engine. | `search/` (`rank`, `Throttle`, `QueryCache`) | `taste-ffi` exports, `search/Page.kt`, `SearchThrottle` |
| **Search replies cached across runs** | Search, album and artist replies are kept for 24 hours — 500 queries and 1000 releases/artists — with the least recently used dropped first; Clear every cache removes them. | `src/search_cache.rs` `DiskCache` | `data/SearchCache.kt` |
| **Your library** | Saved tracks, the releases they came from, and artists, with a local copy so it opens instantly. | `app.rs` `library` | `ui/Screens.kt` `LibraryScreen` |
| **Playlists** | The playlists on the account, listed and playable. | `app.rs` `playlists` | `ui/Screens.kt` `PlaylistsScreen` |
| **The player** | Play/pause, next, previous, a seekable line and a volume control. | `app.rs` `player_bar` | `ui/App.kt` `MiniPlayer` |
| **Real sound, the original's volume rule** | Tracks really play; volume capped at 1.0, floored at 0.0. | `audio.rs` | `play/Gain.kt` |
| **Settings as named templates** | Every engine knob on a slider, saved as a named template you can export and import. | `app.rs` `settings_screen` | `ui/SettingsScreen.kt` |
| **Qobuz sign-in** | Browser round-trip sign-in; no account means a sign-in gate, never an invented catalogue. | `app.rs` `account`, `qobuz.rs` | `ui/App.kt` `AccountScreen` |
| **Version and release notes** | The app states its own version and lists what changed in each release. | `version.rs` | `Version.kt` |
| **A home built of shelves** | Rows of records to try rather than a chart. | `app.rs` `discover` | `ui/Screens.kt` `ForYouScreen` |
| **New music from Qobuz itself** | Album "more like this" and artist radio pulled in and re-ranked by your listening. | `app.rs` `start_upstream_fetch` | `Repository.discover()` |
| **A mix of what you actually played** | Your real plays, newest first, grouped by artist, capped per artist. | `app.rs` "Your mix" | `Browse.mixes` ("Made for you") |
| **This list, checked on every build** | The registry itself, and the check that reads it. | `src/features.rs` | `Version.kt` names this file |
| **A row's own menu: the release and the artist** | Holding a row down opens Play, Play next, Add to play queue, See Release, Go to artist page and the favourite toggle — the original's own long-press menu, in its own words. | `app.rs` `row_gesture`, `row_menu` | `ui/Screens.kt` `RowMenuSheet`, `AppModel.openMenu` |
| **The queue, in the open, navigable and orderable** | Upcoming, Current and Previous; a row can be jumped into, moved up or down, taken out, and the whole queue emptied. | `app.rs` `queue_screen`, `queue_move`, `queue_jump` | `ui/Screens.kt` `QueueScreen`, `Playback.moveItem` |
| **The For you playlist, and the batches behind it** | The batch is a numbered playlist that can be played or queued whole, and the batches already built are pages to step back and forth between. | `app.rs` `play_page_from`, `step_page` | `AppModel.stepPage`, `Repository.stepPage` |
| **A play from For you takes its batch with it** | Pressing play on a suggestion queues the whole page behind it, so something always follows; the same for a release on the album shelf. | `app.rs` `play_page_from`, `play_album_shelf_from` | `AppModel.playPage`, `AppModel.playAlbumShelfFrom` |
| **A track being fetched shows that** | While a track is being resolved and fetched, the player bar and the row draw a turning arc and say "buffering…" instead of a play icon. | `app.rs` `Mark::Buffering`, `is_buffering` | `ui/Screens.kt` `BufferingArc`, `Playback.buffering` |
| **A track played once is played from the disk the next time** | Every track played is kept under the cache folder — the original's own 5,000,000,000-byte ceiling, oldest files cleared first — so a repeat play costs no signing call and no download. | `src/cache.rs` | `play/SongCache.kt` (Media3's disk cache) |
| **The Qobuz API is not hammered** | The live search waits for typing to stop, asks once per query and answers a repeated query from what it already has; the pull from Qobuz is not repeated within half a minute. | `app.rs` `poll_remote_search`, `SEARCH_DEBOUNCE_S` | `data/Brakes.kt`, `Repository.searchRemote` |
| **The wheel is picked with a finger held down** | The pointer (or a thumb) may go **down anywhere** on the wheel — the middle included, which is where a thumb lands — and with it held down, moving through the suggestions brings each one in turn to the middle as the selected one. Letting go does nothing; the person refined this on 2026-11-13: *"finger down in the middle, and with finger down you go to each of the suggestions and they are the 'selected' one, e.g. in the center"*. | `src/dial.rs` `on_the_ring`, `DIAL_SCRUB_MIN` | `ui/Dial.kt` `DIAL_SCRUB_MIN` |
| **The For you page is the original's own hundred** | Each page is a hundred tracks — the size the original asks its own suggestion service for when it builds the mix behind that screen. Autoplay queues the fifty of its other request. | `taste/src/engine.rs` `SUGGESTION_LIMIT_MIX`, `AUTOPLAY_LIMIT` | `taste/Taste.kt` `SUGGESTION_LIMIT_MIX`, `AUTOPLAY_LIMIT` |
| **A suggestion never repeats what is already queued** | A track that is already in the play queue, or playing, is never offered back; the page is filled with other music instead of being left short. | `app.rs` `suggestion_exclusions` | `Repository.setQueueExclusions` |
| **A track is signed when it is played, not when the queue is built** | Building a queue costs no network at all: a hundred-row page is a hundred lines of text, and Qobuz is asked for one signed address at the moment that track is opened — so the first track starts at once, and one track that cannot be played does not take the rest of the queue with it. | `app.rs` `begin_playback` (signs the track it is about to play, on the audio worker) | `play/QueuePlan.kt`, `play/MediaResolver.kt` |
| **A track that makes no sound says why** | A track that will not play has the reason put on the player itself — the words Qobuz answered with, or the app's own sentence for an output that stopped making progress (120 ms, 500 ms after 300 buffers: `libusbaudio.so` `FUN_00105150` @ `0x5150`) — instead of silence with nothing to read. | `src/audio.rs` `stalled_line`, `no sound — ` | `play/PlaybackFault`, `play/Stall.kt` |
| **A stretch is only music you have not listened to** | Both shelves may offer a deliberate stretch outside what you play — and only ever from music your history has not touched at all: a track you have never launched, by an artist you have never played. Whatever the stretch cannot fill comes from the near list and is left unmarked, so the batch is never short and a record you play most is never handed back to you with the word "stretch" on it. | `taste/src/engine.rs` `artist_outside_the_listening`, `suggest_skipping` | `taste/Taste.kt` `artistOutsideListening` |
| **One version, every copy — and the program says so** | Every copy states the same version, and the program reads each copy's own files back and says whether they agree: this program's version, the phone app's version and the phone's whole store number. A copy that is a version behind stops the build instead of being found out later. | `src/version.rs` `PHONE_VERSION_CODE`, `version_check_report` | `Version.kt` `BUILD_VERSION` |
| **A track plays from its first bytes** | Playback starts on the part of a track that has already arrived instead of after the whole file: the decoder reads from a growing buffer, a read that has caught up waits rather than reporting a false end of track, and the track's length comes from the reply's own `Content-Length`. The first-sound time is printed on the player bar. This is the half of the person's 2026-11-13 report that read *"initial play on phone does indeed take 5 seconds or so"*: the original streams through Android's own media3 player with a cache underneath, which the desktop now matches in kind. | `src/stream.rs` `FIRST_BYTES`, `Stream::live` | `play/QueuePlan.kt` (ExoPlayer + Media3's disk cache) |
| **A finished sign-in hands itself back to the app** | When the browser finishes the Qobuz sign-in it hands the address it ended on back to the app, and the app completes the sign-in from it — the window that is already open takes it and the account appears, and a window that is not opens already signed in. No page that draws nothing, and no way to end up with a signed-in browser and an app that never noticed. | `src/handoff.rs` `deliver`, `HANDOFF_PORT`, `--install-handler` | `MainActivity.kt` `onNewIntent`, `OAuth.parseRedirect` |
| **The taste playlist learns from skips, flows, and knows the hour** | Moving on from a track early (under thirty seconds, or under half of it) is a skip, and a skip now counts *against* that track, its artist and a little its genre, where it used to count for them; a track heard to the end, or a taste-playlist track played through, counts in full. At most a quarter of a batch is music the account already holds, and the saved library's weight fades as real listening grows. The batch is put in an order that flows (genre, era, label, length), never one artist twice in a row when that can be avoided, and plays made around the current hour weigh more. The person's report of 2026-12-14 (Dutch, translated): *"the taste recommender still seems to suggest a lot from my saved albums/tracks. I want it to have a better 'flow' and adapt better to the time of day … as few skips etc. from the user as possible, and to have the taste playlists played as often as possible"*. `resonance --taste-stats` prints the skip rate and how much is played from the taste surfaces. See `MECHANICS.md` §71. | `src/listen.rs` (`classify_listen`), `app.rs` `end_listen`, `TasteProfile::build_for`, `resonance_taste::LIBRARY_SHARE` | `taste/Taste.kt` `classifyListen`, `setNowHour`, `LIBRARY_SHARE`; `Repository.recordListen` |

## Carried by one copy only, on purpose

| Feature | Where | Why not the other |
| --- | --- | --- |
| **Artist stations** | Phone | The desktop reaches the same artist radio through its upstream pull ("More from Qobuz"). |
| **The car's dashboard** | Phone | A desktop program has no dashboard to answer; Android Auto asks the phone app. |
| **The car skips to the next and previous track** | Phone | A track pressed in Android Auto plays on into the rest of the list it was pressed in, from that track, so the dashboard has a next and a previous track to offer; the ten-second jumps back and forward stay beside them as two buttons of their own, each exactly ten seconds. The person's report of 2026-12-15 (Dutch, translated): *"In Android Auto I can only do play/pause and +10 / -10 seconds. Not to the next or previous track."* The session keeps the two places beside play for previous and next at all times (`EXTRAS_KEY_SLOT_RESERVATION_SEEK_TO_PREV` / `_NEXT`), the two jump buttons carry the standard ±10 icons, and the system's media controls offer the jumps only as those two buttons, not also as rewind / fast-forward (`systemPlayerCommands`) — so the jumps can no longer take the skip places; the phone's own player keeps every command, and the phone's notification and lock screen show the two jump buttons too. A headset's, a steering wheel's or a car stereo's rewind / fast-forward key still jumps ten seconds, one jump per press: Media3 runs every media key as the system's media controls, which no longer hold the jumps, so the first version of this change refused those two keys (the verifier's finding of 2026-12-15), and the session now answers them itself before Media3's own key handling (`fun onMediaButtonEvent`). A desktop program has no dashboard. `play/CarQueue.kt`, `PlaybackService.onSetMediaItems`, `SEEK_BACK_COMMAND`, `SEEK_FORWARD_COMMAND`, `EXTRAS_KEY_SLOT_RESERVATION_SEEK_TO_NEXT`, `fun systemPlayerCommands`, `fun onMediaButtonEvent`. |
| **The dial's Quick pick in the car** | Phone | Android Auto has a Quick pick tab right after For You: the phone's iPod-style dial's top releases as a grid of sleeves, each with its artist and the dial's reason under the title; a sleeve plays that release and the ones behind it on the shelf, as the dial's middle button does. The tab itself is a folder a driver opens, not a button: Android Auto gives a folder no play action, so a request to play the Quick pick as a whole can only come from another controller (another app holding the session's controls, say), and that plays the dial from the top (the verifier's note of 2026-12-15 corrected an earlier line here that said pressing the whole tab in the car played it). An empty dial says so on its tab, and a press that finds nothing to play leaves the music alone. A car that draws only a few root tabs gets the first ones and a More tab with every other shelf. The lines under the titles now reach the car at all (Media3 drops a subtitle without a display title), which also brings back the folder lines and the For You reasons. The person's report of 2026-12-15 (Dutch, translated): *"I'd also like to use the iPod-style picker there (and improve it as such; its UX is not very good at the moment)."* A desktop program has no dashboard; its own Quick pick is the dial itself. `PlaybackService`: `QUICK_PICK`, `PICK_PREFIX`, `fun pickItem`, `MORE_PREFIX`, `class NothingToPlay`. |
| **The window photographs itself** | Desktop | The build check runs it before the app is looked at; a phone has no window to photograph. |
| **The phone app updates itself from the GitHub releases** | Phone | Every four hours between 08:00 and 22:00, and when Settings opens (at most once per quarter of an hour, never two checks at once), the phone asks the repository's releases for a newer APK — the rolling dev build too while *Dev builds* is on — downloads it on Wi-Fi, checks it against `SHA256SUMS`, its package name and its version, and hands it to Android's own installer once the music has been stopped a while. The token the private repository needs is typed into Settings and kept encrypted on the phone. Asked for on 2026-12-14: *"add auto-update for the android apk based on polling the github releases once per 4 hours between 8 am and 10pm. And whenever the settings is opened as well. Make sure to properly debounce this."* The desktop builds are plain executables with no platform installer to hand an update to, and it was asked for the phone. `update/Updater.kt`, `update/UpdatePolicy.kt`, `update/ApkInstaller.kt`, `ui/UpdatesCard.kt`; `MECHANICS.md` §72. |

## Where the list lives

* `features.json` — the same rows in a form the program reads, with the exact
  words that have to be in each copy's source for the feature to count as
  present. Edit this one when a feature's code moves; the check follows it.
* `src/features.rs` — the checker. `resonance --feature-check`, and the unit
  test `every_feature_is_present_in_every_copy`.
* `src/version.rs` — the other half: `PHONE_VERSION_CODE`, the rule that derives
  the phone's whole store number from the version (`major*10000 + minor*100 +
  patch`), and `--version-check`'s check that every copy states the same one.
* `build-all.sh` — writes one version number into every copy before building
  (the phone's `Version.kt`, its `build.gradle.kts` and this program's own
  `PHONE_VERSION_CODE`), runs the same check, and refuses to build while a copy
  is behind.
* `MECHANICS.md` §55 — where the numbers on the wheel come from, and which of
  them are this rebuild's own choice rather than a value read out of the
  original package. §60 — the pass that brought the phone level.
