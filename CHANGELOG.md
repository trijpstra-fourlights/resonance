# Resonance — version history

How the numbers work: **major** changes the shape of the app or drops something,
**minor** adds a feature you can see, **patch** fixes something that was wrong.
A release that only touches a build script or a comment is not listed.

The entries before 1.12.0 were written when versioning was added, from this
project's own build log (2026-11-06 to 2026-11-10). They mark milestones, not
separately shipped installers: the numbering is applied afterwards, and no
earlier copy of the program knew its own version. Everything from 1.12.0 on is
recorded as it happens.

## 1.31.0 — 2026-12-10 — The recommender as a library other apps can take

The taste engine the phone runs is now an Android library of its own, so
another app with its own Qobuz client can add Resonance's recommender with one
Gradle dependency. The phone builds against the same module, so what another
app installs is what the phone ships.

- new: **the engine as an AAR, with a Qobuz-keyed helper and its own guide.**
  `com.resonance:resonance-taste-android` carries the generated bindings, the
  engine for three ABIs and a helper (`com.resonance.music.taste.qobuz`) that
  takes Qobuz ids in and gives Qobuz ids back: it de-duplicates the catalogue,
  makes missing album and artist rows, drops plays, skips and dismissals the
  catalogue does not hold (so a stale play is never credited to the first
  track), and computes ages at call time. `android/taste/README.md` is the
  integration guide; its quick start is compiled and run as a test.
- build: the `:taste` Android library module (`android/taste/`) holds the
  bindings and the `.so` files; `:app` depends on it, `build.sh` writes the
  `cargo ndk` output into it, and it refuses to package without them. It
  publishes to mavenLocal and GitHub Packages, versioned from `Cargo.toml`.
- build: `taste-ffi/bindgen.sh` regenerates the Kotlin bindings the one recorded
  way (byte-identical to the checked-in file); `--check` fails on stale bindings
  and runs in `./build-all.sh check`.
- build: consumer R8 rules ship in the AAR, keeping JNA and the bindings in a
  minified host app.

## 1.30.0 — 2026-12-10 — Search that behaves like a search

The search box was two lists: a debug panel of the live reply above, the
library's own hits below, one line per group, nothing to press. This release
makes it one page, and moves the engine into a pure crate both copies run.

- new: **one results page.** A top result, then tracks, albums, artists,
  playlists and Magazine stories, merged and de-duplicated by one ranker: a
  library copy wins and is badged "in library", a remote record sits beside it
  without joining the catalogue.
- new: **each row opens its own page.** An album is fetched once with
  `album/get` and merged only because it was opened; an artist is fetched once
  with `artist/get?extra=albums`; Back returns to the same query and its results.
- new: **a track row keeps its own Play.** Every track row, remote or local,
  has a ▶ button; a track from outside the library starts once its release has
  been fetched.
- fix: **`o/i` vs `o\i`.** Both spellings normalise to `o i`, so the 2026 album
  `o\i` is the top result for either; `i/o` still finds the 2023 album, and a
  one-letter token no longer prefix-expands into "Into Orbit Over Ohio".
- better: **the shared engine.** `SearchIndex`, the merge/ranker, the throttle
  and the cache policy live in `resonance-search`; the phone reaches them through
  the same UniFFI bindings as the taste engine.
- better: **the brakes are real state machines.** 300 ms debounce, one request
  in flight, only the latest settled query afterwards, cache hits send nothing.
- better: **replies cached across runs.** 24 hours, 500 search queries and 1000
  album/artist replies, least recently used first out, under the cache folder.
- fix: **the top bar waits too.** It used to skip the debounce the Search screen
  had; both boxes now feed the same throttle.
- fix: **typing "I" no longer crashes the highlighter.** The lower-cased string
  can change byte length; the highlight is skipped rather than sliced out of
  bounds.

## 1.29.0 — 2026-12-10 — One engine for both copies

The desktop program and the phone carried two copies of the suggestion engine,
and they had already drifted: one panicked on a track id the catalogue had since
lost, one read its rating history from the wrong end of the log, and a few
numbers were simply not the same on both. This release makes the engine one
crate, `resonance-taste`, and has both copies run it. The phone reaches it
through UniFFI bindings.

- new: **one shared engine.** The taste profile, the original's item rating, the
  mix builder, the album shelf and the stretch rule now live in one Rust crate
  with no IO and no globals. The desktop keeps only its Qobuz conversion and the
  English wording of the reasons; the phone keeps its screens and wording and
  calls the same engine over the FFI. The removed `src/taste.rs` is the same
  code moved, not rewritten.
- new: **a golden fixture both copies replay.** One catalogue, one listening
  history and one set of settings produce a pinned answer for every entry point;
  `cargo test` checks the Rust engine against it and a JVM test checks the same
  answers through Kotlin → UniFFI → Rust, so the two copies cannot silently
  disagree.
- better: **the engine's own smaller faults, fixed once for both.** Every sort
  now uses a total order, so a NaN score can no longer reorder a batch; the IDF
  and profile maths run in `f64`; the album cold start breaks a popularity tie
  by the release's own size; a radio seed that is blank after trimming is
  dropped; a track of a release the person waved away is hidden from the track
  shelf as well as the album shelf; and an id the catalogue no longer has is
  skipped instead of indexing out of bounds.
- better: **the phone's engine is now the same code, not a port.** It picks up
  those fixes, the album-level new-discovery shelf and the desktop's rating
  rules, and the phone's own `Taste.kt` is a thin wrapper that converts its
  catalogue and renders its own wording.
- build: the workspace adds `taste/` and `taste-ffi/`; `android/build.sh` builds
  the phone `.so` files with `cargo ndk` and the host library the JVM tests load,
  and Gradle packages JNA for the bindings.

## 1.28.0 — 2026-11-13 — The first sound arrives on the way, and the browser's return finishes the sign-in

The person's own report, in two halves: *"initial play on phone does indeed take
5 seconds or so. And the sign-in bug report is a white screen on the webview
return URI (so after login with qobuz) and the when logging in with external
browser, the return intent does not seem to trigger actual signin in the app."*
Both halves were read out of the original package this pass rather than guessed
at, and the desktop answers both in its own way.

- fix: **a track starts playing on the bytes that have arrived, not after the
  whole file.** The desktop used to ask Qobuz for a signed address, download the
  entire track into memory and only then hand it to the decoder — which is the
  whole of the wait the person reported (17-35 s for a queue's first track here,
  against the phone's own five seconds). The original does not work that way: it
  streams through `androidx.media3` (ExoPlayer, shipped in the package) with a
  `CacheDataSource` on top of its cache, and a player starts as soon as its load
  control has had enough. The desktop now hands the decoder a growing buffer once
  256 kB has arrived, blocks a read that has caught up instead of reporting a
  false end of track, and takes the track's length from the reply's own
  `Content-Length`; the file is still written to the song cache once all of it
  has arrived
- fix: **the address the browser ends on is what finishes the sign-in.** The
  original's in-app sign-in page comes up blank because its WebView client never
  overrides `shouldOverrideUrlLoading` — its `case 0` falls straight through to
  `invoke-super` — so the WebView walks into the `qobuzapp://` redirect and has
  nothing to draw; and when no WebView provider exists it opens the address in an
  outside browser and closes itself, leaving the return to a deep-link table with
  no sign-in route in it, which is "the return intent does not seem to trigger
  actual signin". The desktop does the two halves properly: a window that is
  already open listens on one loopback port and finishes the sign-in the moment
  the address arrives, and a launch given the address opens already signed in
- new: **`--install-handler` writes the desktop entry that lets a browser open
  the app with a return address** — the desktop's equivalent of the manifest
  entry that makes a phone hand its own scheme back to it
- new: **the player bar states its own measured first-sound time**, so the figure
  the person reported can be read off this copy instead of argued about
- the feature registry is now **35 rows** (33 before); `--feature-check` prints them
- every copy states **1.28.0** (the phone's own `BUILD_VERSION` and store number included)

## 1.27.0 — 2026-11-13 — A stretch is music you have not listened to, and the wheel answers a finger

Four things the person reported in one breath, all four looked at, and three of
them fixed in the engine and the picker rather than in the paint.

- fix: **a record you play most is never handed back to you as a "stretch"** — the
  person's own report: *"I'm getting suggestions as 'stretch' that are from albums
  that I played the most of almost all so not sure what is happening there."* What
  was happening: "how far outside your listening is this" was measured with the
  search index's **rarity** weight, and rarity is counted over the catalogue — so
  the artist whose records fill the catalogue scored as the *least* familiar music
  in it (`Idf`'s `ln(n/(1+df))`, floored at `0.05`). Those records took the top of
  the stretch ranking, and whenever the distance tied — which is most of the time,
  one coarse dimension carries it — the order fell back to the score order, whose
  head is the engine's own favourites. A stretch is now music the person's own
  history has not touched at all: a track never launched, by an artist never
  played, on both shelves
- fix: **a batch the stretch cannot fill is filled from the near list and left
  unmarked** instead of being handed over short — so the page states how many
  stretches it really holds, and the words "outside your usual listening" are
  never printed on a record you play
- better: **the browser's return finishes the sign-in however it arrives.** The
  phone read one query parameter (`code`) out of the address Qobuz sent back;
  anything else — a `#code=…` fragment, Qobuz's own `code_autorisation`, a bare
  code — was dropped in silence, which is the "intent return is not working" half
  of the report. It now hands the whole address to the app's own reader, exactly
  as the original app hands a deep link's whole URI to its parser
  (`QobuzDeepLinkActivity.onCreate` reads `Intent;->getDataString()`, read out of
  the APK this pass)
- fix: **the phone's sign-in screen is never blank.** It used to draw nothing at
  all when no sign-in was in flight — a blank screen with no way back — and its
  in-app page for Qobuz's sign-in came up blank too, which is the other half of
  the report. The in-app page is gone: the screen always draws itself, offers the
  system browser (the round trip the person confirmed works on every device) and
  falls back to pasting the address, with a Start sign-in button when there is
  nothing in flight
- new: **the wheel answers a finger held down in the middle** — the person's own
  words: *"finger down in the middle, and with finger down you go to each of the
  suggestions and they are the 'selected' one, e.g. in the center."* The button may
  go down anywhere on the wheel, and with it held down, moving through the
  suggestions brings each one in turn to the middle as the selected one
- removed: **the swipe-it-off-the-wheel wave-off** (*"the swipe to wave off should
  be removed, because it's fucking annoying"*). The action stays and is now a plain
  **Replace suggestion** button under the wheel and on every card: the record never
  comes back, its artist and genre fall with it, and another suggestion takes its
  place, with the sleeve still drawn flying off the wheel. The feature list keeps
  the row, with a note, as its own rule requires
- the feature registry is now **33 rows** (32 before); `--feature-check` prints them
- every copy states **1.27.0** (the phone's own `BUILD_VERSION` and store number included)

## 1.26.0 — 2026-11-13 — A track is signed when it is played, not when the queue is built

The report was: *"playback on android is broken, nothing plays, keeps buffering
or stops buffering but nothing plays."* It was reproduced first, on the emulator
with the account signed in, and then fixed.

What was happening: pressing play on the hundred-track For-you page handed the
player its whole page and had **every row signed with Qobuz before the first
note** — a hundred requests to Qobuz's API while the queue was being built. The
player sat on its buffering arc for over a minute with a hundred connections
open at once, then the arc went away and nothing had played, which is exactly the
two ways the person described it. Worse, a row whose signing failed was handed
over **with no address at all**, and the reason was thrown away: silence, with
nothing on screen to explain it. Pressing play on a single release was fine (a
small queue), which is why it looked like it sometimes worked.

- fix: **a track is signed when it is played, not when the queue is built.** The
  queue now carries the app's own address for each track (the track and the
  quality, plain text) and Qobuz is asked for one signed address at the moment
  that track is opened. Built a hundred-row page: no requests at all
- fix: **a track that cannot be signed no longer takes the rest of the queue with
  it.** One row failing is one row failing, and the player reports it for that
  track; the other ninety-nine are untouched
- better: **a track that makes no sound now says why**, on the player bar and on
  the mini player — Qobuz's own words when it will not sign an address, or the
  original's own stalled line when the output stops making progress. The reason
  used to be swallowed, which is the half of the report that read "nothing plays"
- better: **the phone now watches for a stalled output** the way the desktop copy
  has since 1.4.0: 120 ms, lengthened to 500 ms after 300 buffers — the
  original's own audio thread (`libusbaudio.so` `FUN_00105150` @ `0x5150`)
- better: **a song already on the card is played without asking Qobuz anything.**
  The stream cache sits over the signing, so a repeat play needs no signature at
- note: on this emulator the first track of a page still took 17–35 s before any
  sound, because the same fetch takes 0.2 s from this computer and the emulator's
  own network is the difference; a track already on the card started in 4–8 s.
  That residue is not the queue — with 1.25.0 the page never started at all

## 1.25.0 — 2026-11-13 — Sign-in is one flow, on every device

The person answered the three open questions about Qobuz sign-in with one line:
"qobuz sign-in works on all devices." That is the confirmation the build was
waiting on (it needed a real round-trip into the app with the person's account,
which nothing on this computer can spend), and it is the answer the sign-in copy
had been getting wrong.

- fix: **the app no longer says a phone cannot sign in.** The sign-in screen used
  to warn that "a page inside a phone's WebView answers a custom-scheme redirect
  with 'unknown URL scheme'" and frame the paste box as the way a phone signs in.
  That was the symptom of the one WebView bug that was then fixed; the person has
  since confirmed sign-in works on all devices, so the copy now states plainly
  that the browser round-trip works everywhere — a loopback listener on a
  desktop, the `resonance://oauth` link on a phone — and the pasted address is
  only the fallback for a sign-in the browser cannot hand back
- new: **the three sign-in questions are closed.** `unk_00949ad11681cb68`
  (does Qobuz accept `redirect_url=resonance://oauth`), `unk_36961b7300cabaa9`
  (the Android pair for the web code exchange) and `unk_5481ec22d5ca2992` (the
  web private_key under the Android app id) are recorded resolved, with what the
  person's answer settles and what it does not stated in each one

## 1.24.0 — 2026-11-13 — The original's own rating settings, made live

The Deep-mode pass recorded as §62 named the same three tools again and said the
original had not been decompiled. It had — §11, §14, §16, §18, §20, §22 and §59
read it, and the two native readers refuse an APK and a `.dex` outright — so §62
records that pass and everything it re-read. What it found that was *new* is this
release: two things read out of the original were sitting in the build as names
nothing read.

- new: **the rating settings are the original's own preferences file.**
  `Lsu0;->U` (classes.dex) fills the seven `ItemRatingSettings` fields out of
  `ITEM_RATING_SETTINGS_PREFS`; this rebuild now reads the same file, with the
  same six keys and the same defaults, so the seven numbers `Lw27;->a` runs on
  are live here too — write the file (the phone's own XML form, or plain
  `KEY=value` lines) and the rating follows it. `rollingDayCount` is not read
  from it, because the original does not read it either (`const/4 v3, 7` at
  classes.dex offset 0038)
- new: **`resonance --rating-settings`** prints the seven values in force under
  the names the original's own `toString()` gives them, and where they came from
- fix: **a damaged preferences file cannot half-apply.** A key the file does not
  carry, or a value that is not a number, keeps the original's default rather
  than leaving the engine scoring on a fragment of the settings

## 1.23.0 — 2026-11-13 — Every copy's version, checked instead of remembered

1.22.0 answered the first half of the person's ask — the phone carries every
feature now. This release makes the other half a thing the program checks rather
than a thing somebody has to remember: which version each copy states. Their
words, once: "make sure all builds always are at the latest version. All builds
should have feature parity always."

- new: **the program reads every copy's version back.** `resonance --version-check`
  prints this program's version, the phone app's version and the phone's whole
  store number, each with the file it was read out of, and the day the phone
  package on disk was built. A copy whose files are not beside the program is
  reported as unread, never guessed at
- new: **a copy that is a version behind stops the build.** `--feature-check` —
  the one command `build-all.sh` runs before it builds anything — prints the
  version each copy states before the feature list and fails for a version
  behind, exactly as it already failed for a missing feature. The same check runs
  as a unit test, so a stale copy fails the build rather than the person
- new: **the phone's whole number is derived in the program.** `PHONE_VERSION_CODE`
  (12300 for this version) and the rule behind it — `major*10000 + minor*100 +
  patch` — sit in `src/version.rs` beside the check that reads them, and
  `build-all.sh` writes the same number into the phone's `Version.kt` and
  `build.gradle.kts` from `Cargo.toml` before it builds anything
- new: **the About screen says which version each copy states**, under its own
  heading, in the same words `--version-check` prints
- new: **the common ground is thirty rows, all of them carried by every copy**:
  "one version, every copy — and the program says so"
- fix: **release notes no longer show their markdown.** A bolded sentence in a
  changelog entry used to be drawn with its asterisks on the What's new panel and
  in `--version`
- note: **the phone's new screens were looked at this time, not just compiled.**
  The 1.23.0 package was installed on an emulator and photographed screen by
  screen: the For you page with its hundred-track playlist card, the row menu
  opened by a long press, the queue holding the whole page behind a play, the
  buffering mark on both players, and the phone's own "Resonance 1.23.0 for
  Android". Eight screenshots are in `app/shots/phone/`.

## 1.22.0 — 2026-11-13 — The phone is brought level: every copy now carries the same features

The person asked for this in as many words on 2026-11-13: "bring the phone up to
latest version and make sure all builds always are at the latest version. All
builds should have feature parity always." Before this release the phone and car
app was a whole pass behind: it stated 1.19.2 and its own feature list marked ten
rows "not carried, on purpose". Those ten are now on the phone, so the two copies
hold the same list again — and the build script makes that check itself instead
of leaving it to whoever remembers.

- new: **the phone's For you page is the original's own hundred.** The page is
  `SUGGESTION_LIMIT_MIX` (100) — read out of `Ls6g;->c`, the Mix repository's own
  `const/16 v6, 0x64` — and Autoplay queues `AUTOPLAY_LIMIT` (50), the size of
  the *other* request the original makes (`Lcx8;->f`, `const/16 v6, 0x32`, the
  one whose tracking name is "Autoplay"). Both numbers now sit in the phone's
  `taste/Taste.kt` beside the desktop's, with the same names
- new: **a suggestion never repeats the queue on the phone either.**
  `taste::EXCLUDE_QUEUED_TRACKS` and `taste::EXCLUDE_SEED_TRACKS` are now carried
  by the Kotlin engine: what the player holds is published to the engine
  (`Repository.setQueueExclusions`) and dropped before anything is scored, which
  is the original's own filter, `Lfr4;->a`, fed from the play queue by
  `Lcx8;->f`
- new: **the row menus, with a finger held down.** A long press on a track, a
  release or a queue row opens the original's own entries in its own words:
  Play, Play next (`options_action_readAfter`), Add to play queue
  (`options_action_addToQueue`), See Release (`track_option_seeAlbum`), Go to
  artist page (`library_go_to_artist_page`), See Artist
  (`album_view_artist_button`) and the favourite toggle
- new: **the queue, in the open.** Upcoming, Current and Previous, each row
  jumpable, movable up or down and removable, with "Clear play queue" and its
  own warning ("This will empty your queue, stop playback, and close the
  player."). The original drags a row to reorder it
  (`player_content_desc_drag` = "Drag queue item"); the phone moves it with two
  buttons, as the desktop copy does
- new: **the For you playlist, and the pages behind it.** The batch on screen can
  be played or queued whole, and the batches already built are pages to step back
  and forth between — the person's own ask of 2026-11-12
- new: **a play from For you takes its whole page with it**, so a play is a
  listening session rather than one song that leaves nothing behind. Playing a
  release on the album shelf takes the releases behind it too
- new: **a track being fetched shows that.** The player bar, the rows and the
  full player draw a turning arc and say "buffering…" while the player is in the
  original's own `isBuffering` state, instead of showing a play icon that means
  nothing is happening
- new: **songs are kept on the phone.** Streamed audio goes through Media3's own
  disk cache under the app's cache folder, bounded by the original's own
  `defaultMaxSpace=5000000000` and evicting the least recently used file first,
  keyed by track rather than by the signed URL (which changes on every request,
  so the URL could never be a hit). "Clear cache" and "Clear all cached data" sit
  on the Account tab with the real sizes read off the disk, and neither goes near
  the sign-in
- new: **the Qobuz API is not hammered on the phone either**: the live search
  waits `SEARCH_DEBOUNCE_S` (0.4 s) after the typing stops, asks only for a query
  of `MIN_REMOTE_QUERY` (2) characters or more, answers a repeated query out of
  its own kept replies (`REMOTE_CACHE_QUERIES`, 32 of them) and will not pull new
  music from Qobuz twice inside `UPSTREAM_MIN_GAP_S` (30 s)
- new: **the wheel is picked with a thumb held down on the phone too** — the
  drag now starts on the ring from `DIAL_SCRUB_MIN` (0.30 of the radius), the
  desktop copy's own constant, instead of only from further out
- better: **`build-all.sh` cannot leave a copy behind any more.** One number is
  the source of truth (`Cargo.toml`), the script writes it into the phone's
  `Version.kt` and `build.gradle.kts` before it builds anything, checks that no
  copy has lost a feature the registry names, builds, and then prints every
  copy's exact path with the version that copy *really states*, read back out of
  the built file
- the feature registry is now 29 rows, **all of them carried by every copy**,
  and `resonance --feature-check` says so: "every feature the registry names is
  present in every copy that should carry it"

## 1.21.1 — 2026-11-12 — A suggestion never comes back a track the batch was seeded with

The original filters a suggestion reply twice, and this copy only had the first
half. `Lfr4;->a(Lir4;Li63;)` (classes3.dex, 228 code-units) first drops every
returned track whose id is among the request's `listenedTracksIds` (code-units
`0067`–`007d`), then drops every returned track whose id is one of the request's
own `tracksToAnalyse` seeds (code-units `0094`–`00ca`). The second pass was
documented in this project but never ran.

- fix: **the five tracks your taste was just read from are no longer offered
  back as suggestions.** The seeds are the `TRACKS_TO_ANALYSE` (5) youngest
  distinct tracks of the listening history — the same five the original takes
  off the tail of the play queue in `Lcx8;->f` (`Ljo2;->d1(5, list)` at
  code-unit `0069`). `taste::EXCLUDE_SEED_TRACKS` and
  `taste::seed_track_ids` carry it; `app::suggestion_exclusions` feeds it to the
  engine. It applies to the For you page and to Autoplay alike, which is what
  the original does — the Mix does not run the listened-ids pass at all
  (`Ls6g;->c` sends `Lbw4;->a`, the empty-list singleton), but it does run the
  seeds pass through the same filter.
- note: the phone copy does not carry this rule yet.

## 1.21.0 — 2026-11-12 — The For you page is the original's own mix, and a suggestion never repeats the queue

The person's list of 2026-11-12 asked for a suggestion engine that suggests
music rather than a "top of similar artists", and for a For you playlist you can
page back and forth through. This release goes back into the original's own
suggestion code and takes its two sizes and its one filter from it. The phone
copy is still the earlier pass' work and does not carry these three yet.

- new: **the For you page holds the original's own hundred.** The original's
  Mix repository builds its `dynamic/suggest` request in `Ls6g;->c`
  (classes3.dex, `const/16 v6, 0x64` at code-unit `00a3`, i.e. **100**), and
  `Ls6g` is the class whose `d` steps over `MixType$Welcome` and calls
  `Lfx9;->a(MixType)`; `Ley9;->a(MixType)` calls it. A page was holding the 50
  of the *other* request the original carries, the history-seeded one. Each
  page is now a hundred tracks, and the pages kept behind it are unchanged
- new: **Autoplay queues the original's own fifty.** That other request —
  `Lcx8;->f` (classes3.dex, `const/16 v6, 0x32` at code-unit `00a9`) — is the
  one whose tracking name is "Autoplay", so its 50 is what Autoplay queues
  behind what is playing. The For you page keeps its whole hundred
- new: **a suggestion never repeats the queue.** `Lfr4;->a` (classes3.dex,
  code-units `00a1`–`00e3`) drops every track the suggestion service returns
  whose id is among the request's listened ids or among the tracks it was seeded
  with; `Lcx8;->f` fills those listened ids from the play queue. The rebuild now
  does the same: a track that is already in the play queue, or playing, is
  dropped before scoring, so the page is filled with other music instead of
  being shortened. The engine's existing played-history penalty is untouched —
  this is the hard rule beside it
- the engine panel on the For you screen prints both sizes and says the filter
  is on, so the numbers can be checked in the window rather than only here
- the feature registry is now **29 rows** (27 before), the two new ones carried
  by the desktop copy

## 1.20.0 — 2026-11-12 — The eight things on the person's own list, done on the desktop copy

The person wrote a list of bugs and missing features on 2026-11-12. Every item is
in this release, and each one is now a row in `app/features.json` so it cannot
quietly go away. The phone copy has **not** been brought level in this round: it
still states 1.19.2 and its own long-press menus, queue page, cache screen and
wheel work are the next pass. Everything below is the desktop program.

- new: **a row's own menu**, opened by a long press on it (with a mouse: holding
  the button down for half a second) or by a right-click. On a search result it
  offers the original's own entries and its own words — Play, Play next
  (`options_action_readAfter`), Add to play queue (`options_action_addToQueue`),
  **See Release** (`track_option_seeAlbum`), **Go to artist page**
  (`library_go_to_artist_page`) and the favourite toggle. The original's rows
  carry the same menus (`onTrackLongClick`, `onAlbumLongClick`,
  `onArtistLongClick` in the DEX) and the same strings; a search result now
  really does lead to the release it came from and to its artist
- new: **an artist page** — everything of theirs the catalogue holds, with their
  releases openable and queueable, reached from a result's menu, from a track's
  menu, or from a release's own "See Artist" (`album_view_artist_button`)
- new: **the queue in the open**, as a page of its own, in the original's own
  three groups — "Upcoming", "Current", "Previous" (`player_queue_next_items`,
  `player_queue_current_item`, `player_queue_previous_items`) — where a row can be
  jumped into, moved up or down, or taken out, where the queue is emptied with
  "Clear play queue" (`player_queue_clear_title` = "Clear queue?"), and where the
  row's own menu is one press away. The phone reorders by dragging a row
  (`player_content_desc_drag` = "Drag queue item"); a window gets buttons
- fix: **a play from For you now takes the rest of the batch with it.** Pressing
  play on a suggestion used to start that one track and leave the other forty-nine
  unqueued, so nothing followed it — the person's own report. The whole page is
  queued behind it now, the album shelf does the same for whole releases, a
  finished track moves on by itself, and a queue with nothing behind it says the
  original's own line, "Nothing else is queued up" (`error_message_end_of_playlist`)
- new: **the For you playlist, with pages you can go back and forth through.** The
  suggestion batch is drawn as a numbered playlist that can be played or queued
  whole, and the batches already built are kept as pages ("page 2 of 3") that
  ◀ back and forward ▶ step between. The account's own Qobuz mixes (the original's
  DailyQ, WeeklyQ, WelcomeQ and Custom Mix) are listed on the same screen when the
  account holds them
- new: **a track that is buffering says so.** While a track is being resolved and
  downloaded the player bar and the row it belongs to draw a turning arc and the
  word "buffering", instead of a play icon that says nothing is happening — the
  original's own state, `isBuffering`
  (`tracking_player_issue_player_status_buffering`)
- new: **a track played once is played from the disk next time.** Every track is
  kept under the cache folder up to the original's own figure for its stream cache
  — `defaultMaxSpace=5000000000` beside `settingsCacheMaxSpaceKey=key.cache.max_space`
  in the DEX — with the oldest files cleared first, so a repeat play costs the
  Qobuz API no signing call and no download
- new: **Storage & cache, on the settings screen** — the original's own heading
  (`settings_player_storage_title`) with its own two clear-ups: "Clear cache"
  (`…_delete_cache_warning_button`), which removes the played songs and leaves the
  rest, exactly as its own sentence promises ("your downloads and library won't be
  affected"), and the wider one that removes every cached copy — songs, covers,
  the saved library and the kept search replies — while **the sign-in stays**: the
  token lives in the config folder, which neither button goes near
- better: **the Qobuz API is not hammered.** The live `catalog/search` waits for
  the typing to settle (0.4 s, this rebuild's own figure — the package holds no
  debounce of its own, its only debouncing class is the third-party reporter's),
  asks at most once per query, and answers a query it has already seen from the
  reply it kept rather than asking again; the outside-candidates pull (`album/suggest`
  plus artist radio, up to forty calls) is not repeated within half a minute; and
  the local search list is still rebuilt once per change rather than once per frame
- new: **the wheel is picked with a thumb held down** — hold the pointer on the
  wheel and move it round the rim, and the sleeve under it comes to the middle as
  it goes, rather than one tap per sleeve; a thumb that leaves the wheel pushes the
  sleeve it was on off it, which is what it already did with the mouse
- the feature registry is now **27 rows** (19 before), the eight new ones carried
  by the desktop copy, and `--feature-check` prints them
- the desktop copy states **1.20.0**; the phone copy still states 1.19.2

## 1.19.2 — 2026-11-11 — The original's own audio thread, read, and a silent output that says it stalled

- fix: an output that stops making progress is now said, not suffered. The desktop player watches the track's own position; a track that has started and then moves no further for two of the original's stall windows is reported on the status line ("no sound — the audio output stopped making progress; press play to try that track again") and released, instead of the app sitting on a player that is going nowhere and leaving the person silence with no reason. A track that has not started yet is left alone: that is buffering, not a stall
- better: the deep pass this revision read the original's own audio thread (`libusbaudio.so`, FUN_00105150 @ 0x5150) rather than only its exports, and the app now uses its numbers instead of a constant of its own: the audio thread wakes at the original's stall window — 120 ms, lengthening to 500 ms once 300 buffers have been reaped in the run — and asks the operating system for the same raised priority (nice −16) the original's thread takes, best-effort, carrying on at the default priority when the kernel refuses, exactly as the module does
- better: `--audio-check` now quotes the audio thread's own numbers beside the gain rule and the isochronous period it already quoted — four buffers in flight, the two stall windows and the priority — with the address they were read from, and says plainly that a desktop output has no buffer ring of its own to size
- every copy states 1.19.2

## 1.19.1 — 2026-11-11 — An album the picker sizes can now be opened whole

- fix: opening an album on the phone now works even for a release whose held tracks carry no Qobuz album id — which is what a record that arrived through artist radio leaves behind. The release's own size, kind and Qobuz album id are now remembered beside its album key and carried into the merged catalogue the album page reads from, so the page can agree with the picker's "10 tracks" and answer it by asking Qobuz, instead of showing only the two that happened to be filed
- fix: the phone copy's merged catalogue keeps a release's own size and kind now, so a suggestion whose tracks arrived without a size no longer reads as "2 tracks on the release" beside a picker that says 10
- better: the phone's wheel is quicker and more physical — the highlighted sleeve settles with a spring rather than an ease, the sleeves that are not highlighted sit a little smaller and dimmer so one face rides forward, and a waved-away sleeve spins as it flies off, with haptics on every step
- every copy states 1.19.1

## 1.19.0 — 2026-11-11 — The wheel learns what you wave away, and an album opens whole

- new: the wheel learns from what you wave away. A sleeve pushed off the wheel is remembered: the record never comes back on the shelf, and its artist and genre fall with it, so the wheel is taught by the gesture rather than merely losing one card. Another suggestion takes its place at once. On the phone a sleeve is swiped off with a finger and on the desktop it is dragged off, or pushed off with a Wave off button; either way the waving release is still drawn flying off the wheel rather than vanishing
- new: the phone's wheel answers every step with haptics — a tick as the highlight moves, a firmer buzz the moment a sleeve is far enough out to be waved away, a click on play — and the chosen sleeve pops as it comes up, so the picker feels like something in the hand. The desktop shows the same states with a warm ring on the dragged sleeve
- fix: opening an album on the phone now reads the release in full. A suggestion only carried a track or two of a record, so the picker said "10 tracks" and the album page showed the two it held; the page now asks Qobuz for the whole release as it opens, files its tracks (in the release's own order, top to bottom) and says "reading the whole release…" while it arrives
- better: a released album's page states the release's real size beside how much of it is here, so the two can no longer disagree without saying so
- the wheel's learning is written down as a feature every copy keeps (the registry is now 19 rows), and both copies pin it with a test
- every copy states 1.19.0

## 1.18.0 — 2026-11-11 — The picker comes back, and the features every copy must keep are written down

- fix: the iPod-style quick picker is drawn again — and the reason it went missing is fixed with it. On the phone the wheel and the "Albums for you" shelf under it were drawn only while there happened to be release suggestions, so an account with no plays yet saw a For you that was nothing but a list of tracks, with no wheel and no album shelf. Both are now always drawn, and each says in one line what will fill it
- new: the desktop program gains the same picker it never had — a wheel of the top five suggested releases on a Quick pick page of its own and at the top of For you. Tap a sleeve to bring it to the middle, tap the middle to play that release, and the chevrons or a scroll step round the ring
- new: the features every copy must keep, written down once — FEATURES.md for reading, features.json for the program — and checked on every build: running the program with --feature-check prints all 18 with a verdict for each copy, a test does the same, and About this build lists them. A copy that loses one fails the build instead of failing you
- new: the phone's For you states its sections in a fixed order, pinned by a test — Quick pick, Albums for you, Picks, Stations, Made for you — with a strip at the top that names them as you scroll
- new: the phone gains the Playlists tab, built from the same account call (playlist/getUserPlaylists) the desktop's Playlists screen has used since the first build, with a Play button that queues one and starts it
- better: the phone's bottom bar now reads For you · Search · Library · Playlists · Account, the same order as the desktop's own menu
- every copy states 1.18.0

## 1.17.0 — 2026-11-11 — The original's own "Top rated items" list, and the sort direction read off its comparator

- new: the engine panel now shows the original's own ranked list of what you have played, under the app's own name for it — **Top rated items** — each row with its item rating and the rating's working ("400 + 200 + 240"), highest first
- better: that order is no longer an assumption. §22.5 had recorded it as unresolved; this pass read `Lsc6;->compare`'s selector-2 arm (`Ljo2;->a1` @ classes3.dex code-unit 0170, the comparator built at 016b–016d from `const/4 v5, 2` @ 0021), which hands its two ratings to `compareValues` **in reverse** — descending — and the rebuild now does exactly that (`taste::top_rated_items`)
- fix: the phone copy's item rating counted every finished row of the 250-row launch page as a play; the original pages the *play* rows at **24** (`Lq9a;-><init>(0x18)` @ classes3.dex 006e), so the phone now uses the same two paged flows the desktop does, and carries the same "Top rated items" rule (`taste/Taste.kt ratingCounts` / `topRatedItems`)
- fix: the desktop's rating page (the newest 250 history rows, `Lno2;-><init>(0xfa)`) was taken from the *end* of the history, which is where the library-seed rows sit — not the plays. The rating pass therefore saw no real play and the played-again penalty never applied. It is now chosen by age, so a record you have worn out is pushed down as it should be
- every copy states 1.17.0

## 1.16.0 — 2026-11-11 — The phone catches up, and every copy states the same number

- new: the phone and car copy is rebuilt level with this one. It gains what the desktop gained since it was last built: the album-kind rules (a release is an album because Qobuz says so — its `release_type` and `product_type`, never the track count), a new discovery on the track shelf offered as the whole release it came from, and the same settings screen with named templates that can be saved, switched between, exported and imported
- new: the phone copy gains this build's audio rule too — its player's volume is capped at 1.0 and floored at 0.0 with a gain that is not a number landing on 0, exactly as the original's own audio module does (`nativeSetGain` @ 0x60f4)
- new: a release Qobuz describes one way and counts another is settled by its own metadata on the phone as well, and the artist-radio half of the phone's discovery looks each release it brings up once, so a station's records are known for what they are instead of reading as undescribed
- better: every copy carries the same version number. The phone build reads it from one place of its own, and this window's About this build now names the phone copy beside the Linux and Windows ones
- better: the phone app's search screen says how many times its list has been rebuilt, the way this one does — once per change, not once per frame
- fix: the phone app called this build "1.0" in its About card, its user agent and its package metadata while this copy said something else; the number now moves for all of them at once

## 1.15.0 — 2026-11-10 — Whole-release discoveries, and settings you can keep and share

- new: a new discovery on the *track* shelf is offered as the whole release it came from — something to listen to for an hour rather than one song. It is the album-level treatment the album shelf already had, applied to the track shelf; a track you already hold stays a track
- new: **Include EP suggestions in albums** is now a setting — off by default (the shelf is Qobuz's own albums), on it may offer EPs beside them. A single is never offered either way: Qobuz's own release kind decides, never the number of tracks loaded here
- new: a Settings screen listing every engine knob — the stretch share, the novelty and upstream bonuses, the penalties, the per-artist ceilings and the two switches — each on a slider
- new: settings are **templates**, each with a name and a note. A fresh copy carries Balanced, Adventurous and Comfortable, and any number of your own can be saved, switched between and deleted
- new: a template can be written to a small JSON file and read back in — handed to somebody else, or carried to another computer — from the Settings screen or from a shell (`--export-settings`, `--import-settings`), and `--settings` prints what is in use
- better: a setting changed by hand is kept on disk at once and applied to the next batch, so the app opens on the way of listening you last chose
- better: the Settings screen is reachable with no Qobuz account signed in (it is about the app, not the account), and `--view settings` opens it directly

## 1.14.1 — 2026-11-10 — The volume rule, read one instruction further

- fix: the volume rule is now the original's rule exactly, including the one case the decompiler's listing hides — a gain that is not a number (NaN). The original's floor is `fmaxnm` against a register zeroed by `movi d1, #0`, so such a gain lands on 0.0; the rebuild had used a plain clamp, which passes it through to the sound card
- better: the gain and period rules now cite the instructions they were read from (addresses and bytes), not only the function entry, and say why the decompiled listing shows the ceiling but not the floor
- fix: the gain rule's note in the values sheet pointed at a checks file that does not exist; it now names the files that do

## 1.14.0 — 2026-11-10 — Albums that are albums, and a search that stops searching

- fix: a release is only offered on the album shelf when Qobuz's own description of it says it is an album — its release type and its product kind decide, never the number of its tracks loaded here
- fix: a release Qobuz has not described at all (no kind, no size) is held back and counted instead of being guessed to be an album, which is what put one-track "albums" on the shelf
- fix: a genuine album that carries a single track stays on the shelf, exactly as asked
- fix: a card no longer reports a track count the app made up — when Qobuz has not given a release's size, the card says so
- fix: the second suggestion source (artist radio) now has each release it brings looked up, so its kind and size are known instead of every such release reading as a one-track album
- fix: the search list was rebuilt on every frame the window drew — two hundred times a second on a fast monitor; it is now rebuilt only when the query, the sort, a filter or the catalogue changes
- new: the search screen says how many times its list has been rebuilt, so the difference is visible on the screen itself
- new: `--search-check [query]` prints that count over 120 drawn frames, with and without the cache, over your saved library — no window, nothing fetched
- new: `--upstream-check` fetches the suggestion engine's outside candidates and lists every release they bring, with Qobuz's own kind for it, its real size, and whether the album shelf will offer it
- better: the window only asks to be redrawn when something is actually moving (the playhead, a worker, a cover still arriving), instead of on every frame it could

## 1.13.0 — 2026-11-10 — The original's own audio rules

- new: `--audio-check` prints the audio rules read out of the original's own native audio module, each with the function it came from
- better: the volume rule is the original's own — its app caps gain at 1.0 and floors it at 0.0, and this app now applies that one rule everywhere the volume is set instead of three loose copies of it
- better: a fresh copy starts at full volume, the default gain the original allocates its audio pipeline with
- better: the two rules are pinned by tests, so the numbers cannot drift from the module they were read from

## 1.12.0 — 2026-11-10 — Version tracking

- new: the app now knows its own version and prints it in the window, the sidebar and About this build
- new: a written history of every release, readable inside the app and with `--version-history`
- new: after an update, a What's new panel lists exactly the changes since the version this computer last ran, and remembers when you have read them
- new: this copy keeps a small record of its own: when it was first opened, how many times, and which versions it has run
- better: one source of truth — the release notes are read from a text file next to the program, so the history can be edited without touching code
- better: `--version` answers instantly without opening a window, for scripts and for checking which build you are holding
- fix: a release now says out loud whether it is an album, an EP or a single, instead of calling every one-track release an album

## 1.11.0 — 2026-11-10 — Singles stay out of the album shelf

- fix: whole albums no longer appear as one-track "albums" — a release's own type and track count from Qobuz decide what it is, not how many of its tracks happen to be saved on the account
- better: the album page shows the release's real size and says how many of its tracks are loaded here, so a twelve-track record holding one saved track no longer reads as a single
- better: the library says how many of its releases are single-track releases instead of pretending they are all albums

## 1.10.0 — 2026-11-10 — A Windows copy

- new: a single-file Windows program, built from the same source, that runs without anything else installed beside it
- fix: on Windows the app was writing its saved sign-in and its play history next to whatever folder it was started from; it now uses the proper Windows folders
- better: About this build lists which ready-made copy is which, and what each one needs from the processor

## 1.9.0 — 2026-11-09 — The phone and the car

- new: the phone app draws real cover art instead of initials, and has the album shelf the desktop already had
- new: an iPod-style dial on the phone: the top five suggested albums round a wheel, one tap to bring one to the middle and open it
- fix: signing in on the phone opened the wrong page and silently read the wrong settings; it now opens the real sign-in page in the browser
- better: the car's home screen offers nine shelves instead of four, including stations and made-for-you lists

## 1.8.0 — 2026-11-09 — Album suggestions

- new: a shelf of whole releases, scored by the same taste profile as the track suggestions
- better: a record is judged by its best-fitting track, so one good track is enough to offer the album
- better: records you do not already own come first, and no artist takes more than one place in a batch

## 1.7.0 — 2026-11-09 — Fresh music from Qobuz itself

- new: suggestions are no longer limited to your own library — Qobuz's album "more like this" and artist radio are pulled in and re-ranked by your listening
- better: seeding uses the original app's own rule: the twenty most-played albums and twenty most-played artists
- better: every suggestion says where it came from and why it fits, including how far outside your usual listening it sits

## 1.6.0 — 2026-11-07 — Search shows everything the reply holds

- new: the search screen draws Top Results and Magazine blocks, because the reply carries seven groups, not four
- new: the app's own empty state for a search that finds nothing
- fix: a playlist with no tracks is no longer listed as an empty shelf
- better: sort labels use the original's own names instead of an invented one

## 1.5.0 — 2026-11-06 — The library opens instantly

- better: the app keeps a copy of your library on this computer, so it opens with your records already on screen and checks Qobuz in the background
- new: a Your mix row built from what you actually played, newest first, grouped by artist

## 1.4.0 — 2026-11-06 — Real sound

- new: tracks actually play — a real audio engine behind the player bar, not a moving progress line
- fix: when the usual way of opening the sound card failed, the app gave up for good; it now walks every output the computer offers until one opens
- better: the player says plainly what went wrong instead of blaming the computer in three contradictory sentences

## 1.3.0 — 2026-11-06 — A pure Qobuz client

- better: with no account signed in the app shows only its sign-in gate — it keeps no invented catalogue and cannot pretend to have one
- better: every screen is built from the signed-in account's library, so the app is empty rather than fictional before you sign in

## 1.2.0 — 2026-11-06 — Qobuz sign-in, Qobuz typefaces, real covers

- new: signing in through Qobuz's own browser round-trip, and the same API behind every screen
- new: the app draws in the original's typefaces, read out of the phone package
- new: album art is downloaded and cached instead of drawn as a coloured square, with a drawn placeholder while it loads

## 1.1.0 — 2026-11-06 — The engine behind the two screens

- new: a local search index with typo tolerance, phrase bonus and per-kind counts
- new: a taste profile built from genres, artists, labels and eras, with a deliberate stretch outside your usual listening in every batch
- better: suggestions are drawn from your own listening instead of a top-fifty list of similar artists

## 1.0.0 — 2026-11-06 — First working rebuild

- new: a desktop program with the original's core parts: a Discover home, Search, For you, Library, Playlists and a player bar
- new: a written sheet of every value read out of the phone package, with its source
