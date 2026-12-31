//! The window and the screens.

use crate::account_ui;
use crate::shell::StatusTone;
use crate::artwork::ArtworkCache;
use crate::catalog::Catalog;
use crate::handoff;
use crate::qobuz;
use crate::search::{Hit, Kind, SearchIndex, Sort, FACET_DIMENSIONS};
use crate::settings::Settings;
use crate::shell;
use crate::theme;
use crate::version::{self, ChangeKind, Tracker};
use resonance_search::{Candidate, Page as RankPage, Ranked, RemoteGroups};
use resonance_taste::{
    seed_track_ids, AlbumSuggestion, PlayEvent, PlaySource, Recommender, Suggestion, TasteProfile,
    ALBUM_SUGGESTION_BATCH, AUTOPLAY_LIMIT, EXCLUDE_SEED_TRACKS, SUGGESTION_BATCH,
};

pub const ACCENT: egui::Color32 = egui::Color32::from_rgb(0x00, 0x70, 0xEF);
pub const ACCENT_DIM: egui::Color32 = egui::Color32::from_rgb(0x00, 0x73, 0xD5);
pub const BG: egui::Color32 = egui::Color32::from_rgb(0x0E, 0x11, 0x16);
pub const PANEL: egui::Color32 = egui::Color32::from_rgb(0x15, 0x19, 0x20);
pub const PANEL_HI: egui::Color32 = egui::Color32::from_rgb(0x1D, 0x22, 0x2B);
pub const LINE: egui::Color32 = egui::Color32::from_rgb(0x2A, 0x31, 0x3D);
pub const TEXT: egui::Color32 = egui::Color32::from_rgb(0xE8, 0xEC, 0xF2);
pub const TEXT_DIM: egui::Color32 = egui::Color32::from_rgb(0x9A, 0xA5, 0xB4);
/// Cap on stored queries, from `SELECT ... FROM search_history ... LIMIT 150`.
pub const RECENT_SEARCH_CAP: usize = 150;

/// How long the search box waits after the last keystroke before it asks Qobuz
/// (the live `catalog/search` call) for the query being typed. Every keystroke
/// used to be its own request the moment the button was pressed; now the box
/// settles first, so typing a seven-letter word costs one call rather than
/// seven. The number is this rebuild's own: the package holds no debounce of its
/// own for the search box — the only debouncing class in the APK is the
/// third-party crash reporter's (`Lai/luciq/library/util/TaskDebouncer;`, found
/// in classes3.dex) — so the window is a choice, not a value read out of the
/// original. 400 ms is roughly the pause between two words.
pub const SEARCH_DEBOUNCE_S: f64 = 0.3;

/// The shortest query the live Qobuz search is asked about. One letter matches
/// almost the whole catalogue and is not worth a call.
pub const MIN_REMOTE_QUERY: usize = 2;

/// How many live `catalog/search` replies are kept, by query. A query typed
/// twice — the person going back and forth between two searches — is answered
/// from here, so the same question is never put to the API twice.
pub const REMOTE_CACHE_QUERIES: usize = 32;

/// How long a finger or a mouse button has to stay down on a row before the row's
/// menu opens. Android's own long-press timeout is 500 ms
/// (`ViewConfiguration.getLongPressTimeout()`); the original's rows use it, this
/// build uses the same figure for the mouse. The package's DEX names the
/// callbacks (`onTrackLongClick`, `onArtistLongClick`, `onAlbumLongClick`,
/// `LONG_PRESS`, `getLongPressTimeout`) but the timeout itself is Android's, not
/// an app constant — so this is **estimated** from the platform, not read out of
/// the APK. A right-click opens the same menu at once, which is what a mouse
/// expects.
pub const LONG_PRESS_S: f64 = 0.5;

/// How many suggestion batches are kept so the person can go back and forth
/// between them on For you. Each batch is one page, and its tracks are the
/// "For you playlist" for that page.
pub const SUGGESTION_PAGES_KEPT: usize = resonance_taste::SUGGESTION_PAGES_KEPT;

/// The shortest gap between two pulls of outside candidates from Qobuz.
/// The package holds no such constant — this is the rebuild's own brake
/// (**estimated**, raised from 30 s to 45 s in Phase 3) — and it answers the
/// person's "make sure you don't hammer the Qobuz API".
pub const UPSTREAM_MIN_GAP_S: u64 = 45;

/// Minimum wait between two consecutive "Refresh all" clicks so accidental
/// double-taps cannot double-rotate or log a batch twice (**estimated**).
pub const REFRESH_DEBOUNCE_MS: u64 = 500;

/// Minimum unshown fresh upstream tracks before "Refresh all" triggers a
/// budgeted background top-up (**estimated**).
pub const UNSHOWN_TRACK_FLOOR: usize = 250;

/// Minimum unshown fresh upstream albums before "Refresh all" triggers a
/// budgeted background top-up (**estimated**).
pub const UNSHOWN_ALBUM_FLOOR: usize = 60;

/// Maximum age (6 hours) of the last upstream pull before "Refresh all" or
/// startup schedules a budgeted background top-up (**estimated**).
pub const UPSTREAM_TOPUP_MAX_AGE_S: u64 = 6 * 3_600;

/// Grace delay (60 seconds) after startup before the first low-rate MetaBrainz
/// background trickle runs, guaranteeing zero startup network burst (**estimated**).
pub const METABRAINZ_STARTUP_GRACE_S: u64 = 60;

/// Payload sent back from the low-priority MetaBrainz trickle thread:
/// `(merged_output, enriched_track_ids, enriched_artist_mbids)`.
type MetaBrainzTrickleReply = (crate::providers::ProviderOutput, Vec<String>, Vec<String>);

/// Decide whether the low-priority MetaBrainz background trickle worker should
/// start a small (5–10 item) enrichment pass right now.
///
/// Pure and clock-injected so startup grace, 30-minute periodic cadence,
/// settings toggle, and `--fixture` network isolation are all tested directly.
#[allow(clippy::too_many_arguments)]
pub fn should_metabrainz_trickle(
    enabled: bool,
    signed_in: bool,
    fixture_active: bool,
    lib_ready: bool,
    in_flight: bool,
    uptime_s: u64,
    last_trickle_s: Option<u64>,
    now_s: u64,
) -> bool {
    if !enabled || !signed_in || fixture_active || !lib_ready || in_flight {
        return false;
    }
    if uptime_s < METABRAINZ_STARTUP_GRACE_S {
        return false;
    }
    match last_trickle_s {
        None => true,
        Some(prev) => now_s.saturating_sub(prev) >= resonance_metabrainz::TRICKLE_INTERVAL_S,
    }
}

/// Outcome of pressing the unified "Refresh all" action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshAllOutcome {
    /// Ignored because another "Refresh all" ran less than [`REFRESH_DEBOUNCE_MS`] ago.
    Debounced,
    /// Instant local rotation completed (0% overlap with prior batch);
    /// `topup_requested` is true when a budgeted background top-up was started.
    Rotated { topup_requested: bool },
}

/// Decide whether a budgeted background upstream top-up should run.
///
/// Pure and clock-injected so every threshold can be tested deterministically.
pub fn should_background_topup(
    unshown_tracks: usize,
    unshown_albums: usize,
    last_pull_age_s: Option<u64>,
    since_last_attempt_s: Option<u64>,
    in_flight: bool,
) -> bool {
    if in_flight {
        return false;
    }
    if since_last_attempt_s.is_some_and(|waited| waited < UPSTREAM_MIN_GAP_S) {
        return false;
    }
    unshown_tracks < UNSHOWN_TRACK_FLOOR
        || unshown_albums < UNSHOWN_ALBUM_FLOOR
        || last_pull_age_s.is_none_or(|age| age > UPSTREAM_TOPUP_MAX_AGE_S)
}

/// Quiet non-yanking banner shown when background top-up discoveries land.
pub fn format_topup_ready(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "1 new discovery ready for your next Refresh all".to_string(),
        n => format!("{n} new discoveries ready for your next Refresh all"),
    }
}

/// Roll a guaranteed-fresh non-zero variety salt (different from `current`) so
/// consecutive "Refresh all" presses advance the taste-cluster spotlight.
pub fn next_variety_salt(current: u64) -> u64 {
    if crate::fixture::is_active() {
        return if current == 0 {
            1
        } else {
            current.wrapping_add(2) | 1
        };
    }
    let rolled = fresh_salt();
    if rolled == 0 || rolled == current {
        current.wrapping_add(2) | 1
    } else {
        rolled
    }
}

/// How many pulled upstream records are kept for re-merging after a library
/// re-read (`ResonanceApp::upstream_rows`). One pull is at most twenty
/// `album/suggest` seeds plus twenty artist radios, a few hundred records; a
/// few pulls' worth is kept, the oldest dropped first. This rebuild's own
/// choice (estimated), a memory bound rather than a taste number.
pub const UPSTREAM_ROWS_KEPT: usize = 4000;
/// How many entries of the original's *"Top rated items"* list the engine panel
/// shows (`settings_lab_top_rated_items_title`, res/values strings). The original
/// returns the whole rated history; fitting it on one panel is this rebuild's own
/// choice, so the number is the rebuild's, not a value of the original's.
pub const TOP_RATED_SHOWN: usize = 8;

/// How wide the Quick pick wheel is drawn, in points, on its own page. A wheel is
/// a picture, not a column: wide enough that a sleeve is readable and the middle
/// is easy to hit, narrow enough to leave the shelf beside it on a laptop screen.
pub const DIAL_SIDE: f32 = 380.0;

/// How wide the same wheel is drawn when it sits at the top of the For you shelf:
/// smaller, so that the For you playlist under it is on the same screen rather
/// than a scroll away — the person asked for that list to be visible.
pub const DIAL_SIDE_IN_SHELF: f32 = 320.0;

/// The colours the wheel draws in, from this screen's own tokens — so the dial
/// cannot drift into a palette of its own.
fn dial_look() -> crate::dial::Look {
    crate::dial::Look {
        background: BG,
        panel: PANEL,
        surface: PANEL_HI,
        line: LINE,
        accent: ACCENT,
        accent_soft: ACCENT_DIM,
        text: TEXT,
        text_dim: TEXT_DIM,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Discover,
    Search,
    ForYou,
    Library,
    Playlists,
    /// The Qobuz account: sign in through Qobuz's OIDC/OAuth2 flow.
    Account,
    /// The engine's own settings: the two switches, the stretch share and the
    /// weights, and the named templates they can be saved as, switched between
    /// and shared (`crate::settings`). Drawn even with no account signed in —
    /// it is about the app, not about Qobuz.
    Settings,
    /// The Quick pick dial on a page of its own (`crate::dial`): the iPod-style
    /// wheel of the top suggested releases, which the person asked for and which
    /// must stay in every copy of this app (`app/FEATURES.md`).
    QuickPick,
    /// The play queue as a page of its own: what is playing, what is coming, what
    /// has been played — and the queue can be reordered, jumped into and emptied
    /// from here. The original's own names for the three groups are its
    /// `player_queue_previous_items` / `…_current_item` / `…_next_items` ("Previous",
    /// "Current", "Upcoming") and its page is `player_queue_tab_title` ("Queue");
    /// "Drag queue item" (`player_content_desc_drag`) is its reorder gesture.
    Queue,
    /// Plain-language notes about this rebuild itself: what it is, whether there
    /// is a phone version, and where the ready-to-run copies of the program sit.
    /// Drawn even with no account signed in — it is the screen a reader who is
    /// not sure what got built needs first.
    About,
}

/// Whether the signed-in account's library has been read yet. The window only
/// shows content once it is `Ready` — before that there is nothing to show,
/// because every screen is built from the account.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LibState {
    /// No account, or the account just signed out.
    Idle,
    /// A worker thread is reading `favorite/getUserFavorites` and the playlists.
    Loading,
    /// The library is in `self.library` and the catalogue is built from it.
    Ready,
}

/// The buttons a sign-in form can raise, handed to `apply_signin` once the
/// frame's drawing is done.
#[derive(Default, Clone, Copy)]
pub struct SignInFlags {
    pub sign_in: bool,
    pub cancel: bool,
    pub sign_out: bool,
    pub refresh: bool,
    pub fetch_creds: bool,
    pub use_token: bool,
    pub pw_signin: bool,
    /// Finish a sign-in from an address the person pasted rather than from the
    /// loopback listener — the uncommon case where the browser that finished the
    /// sign-in cannot reach this machine (a sign-in started elsewhere). The
    /// browser round-trip itself works on every device: the person confirmed it.
    pub paste_login: bool,
    /// Leave the sign-in gate and open the plain-language "About this build"
    /// screen. Shared like the rest so the gate and the Account screen agree.
    pub about: bool,
}

/// The search screen's finished list, kept next to the exact inputs it was built
/// from.
///
/// The window redraws at whatever rate the display runs at (egui is asked for a
/// repaint every frame, so the playhead and the cover placeholders move), and on
/// a 200 Hz monitor that is two hundred redraws a second. The result list used to
/// be rebuilt on every one of them — one full Meilisearch-style pass, typo
/// tolerance and all, per frame — for a query that had not changed at all. This
/// cache is the fix: the list is rebuilt once per *change of input*, and every
/// other frame reads what is already there.
#[derive(Clone)]
pub struct SearchCache {
    /// The inputs, so a frame can tell in one comparison whether this is stale.
    query: String,
    sort: Sort,
    kind: Option<Kind>,
    genre: Option<String>,
    index_gen: u64,
    /// The list itself, already reordered, with the per-kind and per-genre counts.
    pub hits: Vec<Hit>,
    pub by_kind: std::collections::HashMap<&'static str, usize>,
    pub by_genre: Vec<(String, usize)>,
    /// The original's third facet dimension, the author
    /// (`search::FACET_DIMENSIONS`): a value with its count.
    pub by_author: Vec<(String, usize)>,
    /// The query exactly as it was typed when the list was built.
    #[allow(dead_code)]
    pub took_query: String,
    /// How many times this screen's list has been rebuilt since the app started.
    /// Shown on the search screen, so "the list is rebuilt N times a second"
    /// can be read off the window instead of guessed at.
    pub rebuilds: u64,
}

impl SearchCache {
    /// Build one result list from one set of inputs. Pure: the index is already
    /// in memory and nothing goes out to the network.
    ///
    /// `previous_rebuilds` is carried so the screen can show how many times the
    /// list has been rebuilt since the app started.
    pub fn build(
        index: &SearchIndex,
        cat: &Catalog,
        query: &str,
        sort: Sort,
        kind: Option<Kind>,
        genre: Option<&str>,
        index_gen: u64,
        previous_rebuilds: u64,
    ) -> SearchCache {
        let res = index.search(cat, query, kind, genre);
        let mut hits = res.hits;
        SearchIndex::reorder(&mut hits, sort, cat);
        SearchCache {
            query: query.to_string(),
            sort,
            kind,
            genre: genre.map(|g| g.to_string()),
            index_gen,
            hits,
            by_kind: res.by_kind,
            by_genre: res.by_genre,
            by_author: res.by_author,
            took_query: res.took_query,
            rebuilds: previous_rebuilds + 1,
        }
    }

    /// True when this list still answers exactly these inputs — the whole point
    /// of the cache: a redraw with nothing changed is not a rebuild.
    pub fn is_current(
        &self,
        query: &str,
        sort: Sort,
        kind: Option<Kind>,
        genre: Option<&str>,
        index_gen: u64,
    ) -> bool {
        self.query == query
            && self.sort == sort
            && self.kind == kind
            && self.genre.as_deref() == genre
            && self.index_gen == index_gen
    }

    /// The list for one frame of the search screen: the one handed in when it
    /// already answers these inputs, a freshly built one otherwise.
    ///
    /// This is the whole decision the search screen makes on a redraw, kept here
    /// so it can be driven 120 times in a test without a window — see
    /// `catalog::tests::the_result_list_is_built_once_however_many_frames_are_drawn`.
    pub fn refreshed(
        current: Option<SearchCache>,
        index: &SearchIndex,
        cat: &Catalog,
        query: &str,
        sort: Sort,
        kind: Option<Kind>,
        genre: Option<&str>,
        index_gen: u64,
    ) -> Option<SearchCache> {
        let previous = current.as_ref().map(|c| c.rebuilds).unwrap_or(0);
        if let Some(c) = &current {
            if c.is_current(query, sort, kind, genre, index_gen) {
                return current;
            }
        }
        Some(SearchCache::build(
            index, cat, query, sort, kind, genre, index_gen, previous,
        ))
    }
}

/// One row of the rebuild's `search_history` table, same columns as the original:
/// id, type, super_title, title, subtitle, updated_time_at.
#[derive(Clone)]
pub struct SearchEntry {
    pub id: String,
    pub kind: String,
    pub super_title: String,
    pub title: String,
    pub subtitle: String,
    pub updated_at: u64,
}

/// One page of suggestions: the batch the For you screen is showing. It is kept
/// so the person can step back to a batch they have already seen — the "go back
/// and forth" they asked for — and so the same batch can be played as a list.
#[derive(Clone, Default)]
pub struct SuggestionPage {
    pub tracks: Vec<Suggestion>,
    pub albums: Vec<AlbumSuggestion>,
}

/// What a row's menu is about. The three things the person asked to be able to
/// reach from a search result — the release it came from, its artist, the album
/// itself — plus a playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuTarget {
    Track { id: usize },
    Album { id: usize },
    Artist { id: usize },
    Playlist { id: usize },
    /// A row that came from Qobuz and is not in the catalogue yet. The menu is
    /// the same gesture on every row; the only entry is the one this record can
    /// honour without being filed first.
    Remote {
        kind: Kind,
        id: String,
        album_id: String,
        title: String,
        artist: String,
        genre: String,
        cover: Option<String>,
    },
}

/// A row's menu, open: what it is about, what it is called, and where on the
/// screen it was opened. The original opens the same kind of menu — separately
/// for tracks, albums and artists (`onTrackLongClick`, `FonAlbumLongClick`,
/// `HonArtistLongClick` in the DEX) — and its own names for the entries are used
/// here: `options_action_play` ("Play"), `options_action_readAfter` ("Play
/// next"), `options_action_addToQueue` ("Add to play queue"),
/// `track_option_seeAlbum` ("See Release"), `library_go_to_artist_page` ("Go to
/// artist page") and `album_view_artist_button` ("See Artist").
#[derive(Clone, Debug)]
pub struct RowMenu {
    pub target: MenuTarget,
    pub title: String,
    pub at: egui::Pos2,
    /// Opened with the keyboard: the first entry takes the focus once.
    pub from_keyboard: bool,
}

/// One entry of the navigation back stack. Opening an album or an artist saves
/// where the person was — the screen, and which album/artist page was open — so
/// Back returns there with the query and its results intact.
#[derive(Clone, Debug)]
pub struct NavEntry {
    pub view: View,
    pub album: Option<usize>,
    pub artist: Option<usize>,
    /// A remote artist page that was open, so Back from one of its releases
    /// returns to it rather than all the way to Search.
    pub remote_album: Option<RemoteAlbumPage>,
    pub remote_artist: Option<RemoteArtistPage>,
}

impl NavEntry {
    /// Whether this step of the trail was an album or artist page rather than
    /// a screen.
    fn is_page(&self) -> bool {
        self.album.is_some()
            || self.artist.is_some()
            || self.remote_album.is_some()
            || self.remote_artist.is_some()
    }
}

/// The side-bar entry to light. The album and artist pages are drawn on the
/// Discover screen, so while one is open (`page_open`) the entry lit is the
/// screen the page was opened from: the newest step of the Back trail that is
/// a screen rather than another page. With no page open, or a trail with no
/// screen left in it, the screen itself.
pub fn nav_highlight(view: View, page_open: bool, nav: &[NavEntry]) -> View {
    if !page_open {
        return view;
    }
    nav.iter()
        .rev()
        .find(|e| !e.is_page())
        .map(|e| e.view)
        .unwrap_or(view)
}

/// An album a search result offered that the catalogue does not hold yet. The
/// page shows the candidate straight away (title, artist, cover) and swaps in the
/// real tracks when `album/get` answers; it is merged only because it was opened.
#[derive(Clone, Debug, Default)]
pub struct RemoteAlbumPage {
    pub qobuz_id: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    pub loading: bool,
    pub error: String,
}

/// The same for an artist: `artist/get?extra=albums`, one call, with the
/// release list it answered.
#[derive(Clone, Debug, Default)]
pub struct RemoteArtistPage {
    pub qobuz_id: String,
    pub name: String,
    pub genre: String,
    pub cover: Option<String>,
    pub albums: Vec<qobuz::RemoteAlbum>,
    pub loading: bool,
    pub error: String,
}

/// What a click on one result row asked the app to do. The UI collects it while
/// drawing (so no catalogue borrow is held across a mutation) and the screen
/// performs it once, after the scroll area closes.
#[derive(Default)]
struct SearchActions {
    play: Option<usize>,
    playlist: Option<usize>,
    album: Option<(String, Option<Candidate>)>,
    artist: Option<(String, Option<Candidate>)>,
    highlight: Option<String>,
    play_after: Option<String>,
}

fn open_candidate_action(c: &Candidate, a: &mut SearchActions) {
    match c.kind {
        Kind::Track => {
            if !c.album_id.is_empty() {
                a.album = Some((c.album_id.clone(), None));
                a.highlight = Some(c.id.clone());
            } else if let Some(id) = c.library_id {
                a.play = Some(id);
            }
        }
        Kind::Album => {
            if !c.id.is_empty() {
                a.album = Some((c.id.clone(), Some(c.clone())));
            }
        }
        Kind::Artist => {
            if !c.id.is_empty() {
                a.artist = Some((c.id.clone(), Some(c.clone())));
            }
        }
        Kind::Playlist => {
            if let Some(id) = c.library_id {
                a.playlist = Some(id);
            }
        }
    }
}

fn play_candidate_action(c: &Candidate, a: &mut SearchActions) {
    if let Some(id) = c.library_id {
        a.play = Some(id);
    } else if !c.album_id.is_empty() {
        a.album = Some((c.album_id.clone(), None));
        a.highlight = Some(c.id.clone());
        a.play_after = Some(c.id.clone());
    }
}

impl RemoteAlbumPage {
    /// "Try again" after `album/get` failed: back to loading, error cleared.
    /// True when the caller should start the fetch again; a page that is
    /// already asking, or that did not fail, is left as it is.
    fn retry(&mut self) -> bool {
        if self.loading || self.error.is_empty() {
            return false;
        }
        self.loading = true;
        self.error.clear();
        true
    }
}

impl RemoteArtistPage {
    /// The same "Try again" for `artist/get?extra=albums`.
    fn retry(&mut self) -> bool {
        if self.loading || self.error.is_empty() {
            return false;
        }
        self.loading = true;
        self.error.clear();
        true
    }
}

/// The menu a search result opens on a right-click or a held press: the
/// library row's own menu when the library holds it, otherwise the remote
/// record's.
fn search_menu_target(c: &Candidate) -> MenuTarget {
    match c.kind {
        Kind::Track => c.library_id.map(|id| MenuTarget::Track { id }),
        Kind::Album => c.library_id.map(|id| MenuTarget::Album { id }),
        Kind::Artist => c.library_id.map(|id| MenuTarget::Artist { id }),
        Kind::Playlist => c.library_id.map(|id| MenuTarget::Playlist { id }),
    }
    .unwrap_or_else(|| MenuTarget::Remote {
        kind: c.kind,
        id: c.id.clone(),
        album_id: c.album_id.clone(),
        title: c.title.clone(),
        artist: c.artist.clone(),
        genre: c.genre.clone(),
        cover: c.cover.clone(),
    })
}

/// The kind label a search row draws at its right end ("Track", "Album", …),
/// or `None` when the row sits under a section header of its own kind.
///
/// The UX audit of 2026-12-21 found every row under "TRACKS 12" also saying
/// "Track", the same in small grey on each line; the phone's rows did the
/// same with an outlined tag that cut their titles short. The header says it
/// once for the group, so a row under a header of its own kind leaves it out;
/// the top result card (`header` `None`: nothing above it names a kind) and
/// any list that mixes kinds without headers keep it. The kind stays in what a
/// screen reader announces for the row ([`search_row_spoken`]).
fn search_kind_tag(row: Kind, header: Option<Kind>) -> Option<&'static str> {
    (header != Some(row)).then(|| row.label())
}

/// What a screen reader announces for a search result row: its kind, its
/// title, and who it is by when that is not the title itself ("Track:
/// Lantern Frequencies, Juniper Static"). The row's click target is a bare
/// rectangle (`clickable_row`), so without this it would have no name of its
/// own, and the kind label [`search_kind_tag`] leaves out under a header would
/// be lost to a listener.
fn search_row_spoken(c: &Candidate) -> String {
    if c.artist.is_empty() || c.artist == c.title {
        format!("{}: {}", c.kind.label(), c.title)
    } else {
        format!("{}: {}, {}", c.kind.label(), c.title, c.artist)
    }
}

/// Why the results area has no rows to show, when it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchEmpty {
    /// A `catalog/search` request is out, or the box is waiting out its
    /// debounce: rows may still arrive.
    Searching,
    /// Neither the library nor Qobuz's reply holds a match.
    NoResults,
    /// The page has results, but the kind filter keeps a group that is empty.
    FilteredOut(Kind),
}

/// The results group the kind filter keeps.
fn page_group(page: &RankPage, kind: Kind) -> &[Ranked] {
    match kind {
        Kind::Track => &page.tracks,
        Kind::Album => &page.albums,
        Kind::Artist => &page.artists,
        Kind::Playlist => &page.playlists,
    }
}

/// What the results area says instead of rows. `asking` is "a live request
/// is out or due" (`Throttle::is_in_flight || has_pending`); a page that
/// already shows rows needs no empty state, the status line carries the rest.
fn search_empty_state(
    page: &RankPage,
    kind_filter: Option<Kind>,
    asking: bool,
) -> Option<SearchEmpty> {
    if page.is_empty() {
        return Some(if asking {
            SearchEmpty::Searching
        } else {
            SearchEmpty::NoResults
        });
    }
    let k = kind_filter?;
    if !page_group(page, k).is_empty() {
        return None;
    }
    Some(if asking {
        SearchEmpty::Searching
    } else {
        SearchEmpty::FilteredOut(k)
    })
}

/// How many of the folded filters narrow or reorder the page: a sort other
/// than relevance, a kind, a genre.
fn active_search_filters(sort: Sort, kind: Option<Kind>, genre: Option<&str>) -> usize {
    usize::from(sort != Sort::Relevance)
        + usize::from(kind.is_some())
        + usize::from(genre.is_some())
}

/// The "Filters" fold's label, with the count when any filter is on.
fn filters_header(active: usize) -> String {
    if active == 0 {
        "Filters".to_string()
    } else {
        format!("Filters · {active} active")
    }
}

/// How the live search line is drawn. Not `shell::StatusTone`: besides
/// information and a failure it has a third state, a request that is out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchActivity {
    /// A request is out: a spinner in front.
    Busy,
    /// `catalog/search` failed or its worker stopped: the error colour.
    Failed,
    /// The summary of the last reply: plain secondary text.
    Info,
}

/// Read the tone off the status line `poll_remote_worker` writes: its two
/// failure wordings are "… — catalog/search failed: …" and "the search worker
/// stopped — …".
fn remote_status_tone(status: &str, asking: bool) -> SearchActivity {
    if status.contains("catalog/search failed") || status.contains("search worker stopped") {
        SearchActivity::Failed
    } else if asking {
        SearchActivity::Busy
    } else {
        SearchActivity::Info
    }
}

/// "3 tracks", "1 track": a count with its noun.
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The remote artist's header line: genre, how many releases Qobuz answered,
/// and that the artist is not in the library — only the parts that are there.
fn remote_artist_line(genre: &str, releases: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !genre.is_empty() {
        parts.push(genre.to_string());
    }
    if releases > 0 {
        parts.push(counted(releases, "release", "releases"));
    }
    parts.push("not in your library yet".to_string());
    parts.join(" · ")
}

/// A release row's second line: artist, year, track count, leaving out a
/// year (0) or count (0) that Qobuz did not send.
fn release_line(artist: &str, year: u16, tracks: u32) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !artist.is_empty() {
        parts.push(artist.to_string());
    }
    if year > 0 {
        parts.push(year.to_string());
    }
    if tracks > 0 {
        parts.push(counted(tracks as usize, "track", "tracks"));
    }
    parts.join(" · ")
}

/// A result row: one panel whose whole surface is a click target (open the
/// record; the caller adds the right-click / held-press menu), with the
/// accent outline and a pointing hand while the pointer is on it.
///
/// The row's click is an `ui.interact` over the finished frame, so it sits on
/// top of the labels inside it: a click anywhere on the row is the row's,
/// while a drag on a label still selects its text (egui 0.29 gives the click
/// to the topmost click-sensing widget and the drag to the label below).
/// Because it is on top, a button drawn *inside* the frame would never see a
/// click — the ▶ on a track row used to open the album instead of playing.
/// A row button is therefore only reserved inside the frame
/// ([`reserve_row_button`]) and placed after the row ([`row_button`]).
fn clickable_row<R>(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let row = egui::Frame::none()
        .fill(PANEL)
        .inner_margin(egui::Margin::symmetric(8.0, 6.0))
        .rounding(egui::Rounding::same(5.0))
        .show(ui, add_contents);
    let rect = row.response.rect;
    let resp = ui
        .interact(rect, egui::Id::new(id_salt), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    // `contains_pointer`, not `hovered`: the outline stays while the pointer
    // is on the row's own button.
    if resp.contains_pointer() {
        ui.painter().rect_stroke(
            rect,
            egui::Rounding::same(5.0),
            egui::Stroke::new(1.0_f32, ACCENT),
        );
    }
    egui::InnerResponse::new(row.inner, resp)
}

/// The height of a row in [`ResonanceApp::track_row`]: room for the 28-point ▶
/// and ⋮ with a little air.
const TRACK_ROW_H: f32 = 34.0;

/// The room a row's ▶ or ⋮ takes (`row_play_mark`, `row_menu_button`): the
/// queue's 28-point square, an easy target.
const ROW_BUTTON_SIZE: egui::Vec2 = egui::vec2(28.0, 28.0);

/// Keep room for a row button inside a [`clickable_row`]; returns where it
/// goes.
fn reserve_row_button(ui: &mut egui::Ui) -> egui::Rect {
    ui.allocate_exact_size(ROW_BUTTON_SIZE, egui::Sense::hover())
        .0
}


pub struct ResonanceApp {
    pub cat: Catalog,
    pub index: SearchIndex,
    pub rec: Recommender,
    pub history: Vec<PlayEvent>,
    pub search_history: Vec<SearchEntry>,
    pub clock: u64,

    pub query: String,
    pub view: View,
    pub kind_filter: Option<Kind>,
    pub genre_filter: Option<String>,
    pub sort: Sort,
    pub genre_chips: Vec<(String, usize)>,
    /// The author facet, the original's third facet dimension
    /// (`search::FACET_DIMENSIONS`): the authors of the matching results.
    pub author_chips: Vec<(String, usize)>,
    /// The finished search list with the inputs it was built from, so the screen
    /// rebuilds it only when something it depends on changed (see
    /// `refresh_search`).
    pub search_cache: Option<SearchCache>,
    /// How many times the search index has been rebuilt. The cache compares it so
    /// a list built from an older catalogue is never served.
    pub index_gen: u64,

    pub now_playing: Option<usize>,
    pub playing: bool,
    pub position_s: f32,
    pub volume: f32,
    /// The sound card. `play_track` drives this, and it plays whatever the
    /// signed-in account signs for the current track.
    pub audio: crate::audio::AudioEngine,
    pub queue: Vec<usize>,
    pub queue_suggested: Vec<bool>,
    pub last_started_from: &'static str,
    /// The queue page's own line: what the last queue action did ("Added to
    /// queue." is the original's own wording for it, `notify_added_to_queue`).
    pub queue_status: String,
    /// The "Clear queue?" question "Clear play queue" asks before it empties
    /// the queue, and the focus keys the input hook kept from egui for it.
    pub queue_clear_ask: QueueClearAsk,
    /// The "Delete template …?" question Settings › Templates "Delete" asks
    /// before a template goes. It shares `queue_clear_keys` (only one question
    /// is ever open).
    pub template_delete_ask: TemplateDeleteAsk,
    queue_clear_keys: Vec<QueueClearKey>,

    pub favourites: Vec<usize>,
    pub suggestions: Vec<Suggestion>,
    /// The album suggester's shelf: whole releases, scored from the same taste
    /// profile as `suggestions` (see `taste::Recommender::suggest_albums`).
    pub album_suggestions: Vec<AlbumSuggestion>,
    /// The Quick pick dial's own state: which sleeve on the wheel is brought to
    /// the middle. Kept here so the highlight survives a redraw
    /// (`crate::dial::QuickPick`).
    pub quick_pick: crate::dial::QuickPick,
    /// The engine's own settings: the switches, the weights and the named
    /// templates (`crate::settings`). `settings.tuning` is what `rec` is built
    /// with, so a change here is a change to the suggestions.
    pub settings: Settings,
    /// The Settings screen's working fields: a name and note for the template
    /// being saved, the path a template is written to or read from when it is
    /// shared, and the one line that screen reports what last happened.
    pub template_name: String,
    pub template_note: String,
    pub share_path: String,
    pub settings_status: String,
    /// Whether `settings_status` reports a failure (drawn in the error colour).
    pub settings_tone: StatusTone,
    pub open_album: Option<usize>,
    /// The artist whose page is open, if any (see `artist_page`).
    pub open_artist: Option<usize>,
    /// The row menu that is open — opened by a long press or a right-click.
    pub menu: Option<RowMenu>,
    /// The live `catalog/search` replies already fetched, by query, and the
    /// queries already asked (so a failure is not retried every frame).
    pub remote_cache: Vec<(String, qobuz::SearchResults)>,
    pub remote_asked: Vec<String>,
    /// The shared throttle: one settled query in flight, Enter sends at once, a
    /// cache hit sends nothing (see `resonance_search::Throttle`).
    pub search_throttle: resonance_search::Throttle,
    /// The live search on a worker thread, tagged with its query.
    remote_rx:
        Option<std::sync::mpsc::Receiver<(String, Result<(qobuz::SearchResults, String), String>)>>,
    /// Replies kept across runs: search, `album/get`, `artist/get`, and the
    /// multi-namespace tiered discovery cache under `<cache>/api-cache/`.
    pub search_disk: crate::search_cache::DiskCache,
    pub album_disk: crate::search_cache::DiskCache,
    pub artist_disk: crate::search_cache::DiskCache,
    pub api_cache: crate::search_cache::ApiCache,
    qobuz_limiter: std::sync::Arc<std::sync::Mutex<resonance_search::HostRateLimiter>>,
    mb_limiter: std::sync::Arc<std::sync::Mutex<resonance_search::HostRateLimiter>>,
    lb_limiter: std::sync::Arc<std::sync::Mutex<resonance_search::HostRateLimiter>>,
    /// Low-priority background MetaBrainz trickle worker (5–10 items per
    /// session, periodic 30 min cadence; never runs under `--fixture` or when
    /// `settings.external_metadata` is false).
    metabrainz_rx: Option<std::sync::mpsc::Receiver<MetaBrainzTrickleReply>>,
    metabrainz_enriched_tracks: std::collections::HashSet<String>,
    metabrainz_enriched_artist_mbids: std::collections::HashSet<String>,
    metabrainz_last_trickle_s: Option<u64>,
    pub metabrainz_status: String,
    app_started_s: u64,
    /// Persistent aging pool of upstream tracks, unexpanded candidate albums,
    /// localized genre-parent map, and per-provider signals.
    pub candidate_pool: crate::providers::CandidatePool,
    /// Persistent impression store: timestamps of shown tracks, albums, and
    /// artists across restarts (`<data>/impressions-<user>.json`).
    pub impressions: crate::impressions::ImpressionStore,
    /// Monotonic ms timestamp of the last accepted "Refresh all" press (for the
    /// 500 ms debounce guard).
    last_refresh_all_ms: Option<u64>,
    /// Unix timestamp (seconds) of the last upstream pull attempt (for
    /// `UPSTREAM_MIN_GAP_S`).
    upstream_last_s: Option<u64>,
    /// New tracks + albums merged by background top-ups since the last "Refresh
    /// all" press — held quietly without yanking the screen.
    pub pending_discoveries: usize,
    /// Quiet status note shown while new background discoveries await the next
    /// "Refresh all" press.
    pub topup_banner: String,
    /// The back stack: Search → Album → Artist → Back → Album → Back → Search.
    pub nav: Vec<NavEntry>,
    /// An album or artist the catalogue does not hold, opened from a result.
    pub remote_album_page: Option<RemoteAlbumPage>,
    pub remote_artist_page: Option<RemoteArtistPage>,
    album_rx: Option<std::sync::mpsc::Receiver<(String, Result<serde_json::Value, String>)>>,
    artist_rx: Option<std::sync::mpsc::Receiver<(String, Result<serde_json::Value, String>)>>,
    /// A track to bring into view on the album page, by Qobuz id.
    pub highlight_track: Option<String>,
    /// A track to start once the release it belongs to has been fetched.
    pub play_after_merge: Option<String>,
    /// Bumped whenever the live reply or the index changes, so the one results
    /// page is re-ranked only when its inputs changed.
    pub page_gen: u64,
    page_cache: Option<(String, u64, u64, u64, RankPage)>,
    /// The suggestion batches kept, and which one is being shown. This is what
    /// "go back and forth" reads.
    pub pages: Vec<SuggestionPage>,
    pub page: usize,
    /// The tracks the queue has already given up, newest last: the queue page's
    /// "Previous" group (`player_queue_previous_items`).
    pub queue_played: Vec<usize>,
    /// What the storage screen last did, in one line.
    pub storage_status: String,
    /// The outputs the Settings list offers, read when Settings is first drawn
    /// and again on "Look again" (`audio::list_outputs`); `None` before that.
    pub audio_outputs: Option<Vec<crate::audio::OutputChoice>>,

    pub frame_count: u64,
    pub screenshot: Option<String>,
    pub screenshot_frame: u64,
    /// Set once the capture has been asked for, so a shot that waits for the
    /// library is requested exactly once.
    pub screenshot_asked: bool,
    pub screenshot_saved: bool,
    pub status: String,

    /// Album art: remote Qobuz covers, disk-cached and texture-cached.
    pub covers: ArtworkCache,

    /// The Qobuz side. `qobuz` is the stored account; `pending` is a browser
    /// sign-in waiting on its loopback redirect; `remote` is the last live
    /// `catalog/search` reply and `stream` the last signed track URL.
    pub qobuz: Option<qobuz::Session>,
    pub pending: Option<qobuz::PendingLogin>,
    /// This window's listener for a sign-in address the system opened the
    /// program with (a browser handing a registered link back). `None` when
    /// another window already holds the port — i.e. when this is a second
    /// window, which is not a thing that should be able to happen.
    pub handoff: Option<handoff::Handoff>,
    /// The port this window answers on, shown on the Qobuz screen so the
    /// address can be checked by hand.
    pub handoff_port: u16,
    pub credentials: Option<qobuz::Credentials>,
    pub qobuz_note: String,
    /// Whether `qobuz_note` reports a failure (drawn in the error colour).
    pub qobuz_note_tone: StatusTone,
    pub token_input: String,
    /// The redirect address someone pasted instead of letting the loopback
    /// listener catch it.
    pub paste_url: String,
    pub remote: Option<qobuz::SearchResults>,
    pub remote_status: String,
    pub stream: Option<qobuz::FileUrl>,
    pub remote_favs: std::collections::HashSet<String>,
    pub pw_user: String,
    pub pw_pass: String,

    /// Everything the signed-in Qobuz account holds. This is the app's whole
    /// data source; `cat`, `index`, `rec` and `history` are all built from it.
    pub library: qobuz::QobuzLibrary,
    pub lib_state: LibState,
    pub library_status: String,
    /// The worker reading the library, so a screen never blocks on the network.
    lib_rx: Option<std::sync::mpsc::Receiver<qobuz::QobuzLibrary>>,
    /// The worker pulling *upstream* Qobuz candidates via `QobuzTasteProvider`,
    /// so the suggestion list is not confined to what the library already holds.
    upstream_rx: Option<std::sync::mpsc::Receiver<crate::providers::ProviderOutput>>,
    /// The one line a screen shows about the last upstream fetch.
    pub upstream_status: String,
    /// When the last outside-candidates pull was made, so the same pull is not
    /// repeated within `UPSTREAM_MIN_GAP_S` (see `start_upstream_fetch_with`).
    pub upstream_last: Option<std::time::Instant>,
    /// Every record the upstream pulls brought in this session, kept so a
    /// re-read library does not lose them. `apply_library` rebuilds the
    /// catalogue from the library alone, and up to 1.31 that silently dropped
    /// every merged upstream record — the very music the person does not hold
    /// yet — while `UPSTREAM_MIN_GAP_S` then held the refetch back, so a batch
    /// built right after a library refresh came almost all from the library
    /// (the report of 2026-12-14: "it still suggests a lot from my saved
    /// albums/tracks"). They are merged back in before the plays are restored.
    pub upstream_rows: Vec<qobuz::RemoteTrack>,
    /// The play running now and how long it has really been heard
    /// (`listen.rs`), so the play can be marked completed, partial or skipped
    /// when it ends, however it ends.
    pub listen: Option<crate::listen::OpenListen>,
    /// The local hour of day the taste profile was last built for
    /// (`TasteProfile::build_for`; the report of 2026-12-14 asked the taste
    /// playlist to "adapt better to the time of day"). `update` looks at the
    /// clock at most once a minute and re-ranks when the hour turns.
    pub now_hour: Option<u8>,
    hour_checked: Option<std::time::Instant>,
    /// The salt of the variety seed (report of 2026-12-20: "de suggestions
    /// zijn elke keer hetzelfde"): rolled at start-up and by "new batch". The
    /// seed mixes it with the day and the part of the day
    /// (`resonance_taste::variety_seed`), so a batch moves with the clock but
    /// does not churn after every play. 0 under `--fixture`: the screenshots
    /// keep the fixed ranking.
    pub variety_salt: u64,

    /// Version tracking: this build's number, its release notes, and what this
    /// copy of the program has run before. `unseen` is what the What's new
    /// panel is built from.
    pub version: Tracker,

    /// The sample library's scene (`--fixture`, `crate::fixture`): which one,
    /// whether it is set up yet, and when the window opened. Idle in a normal
    /// run.
    pub scene_run: crate::fixture::SceneRun,
    pub scene_started: std::time::Instant,
}

fn hash_u64(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51afd7ed558ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
    x ^= x >> 33;
    x
}

fn seed_colors(seed: usize) -> (egui::Color32, egui::Color32) {
    let h = hash_u64(seed as u64 * 2654435761);
    let hue = (h % 360) as f32;
    let hue2 = (hue + 40.0 + (h >> 9) as f32 % 80.0) % 360.0;
    (hsv(hue, 0.55, 0.62), hsv(hue2, 0.62, 0.30))
}

fn hsv(h: f32, s: f32, v: f32) -> egui::Color32 {
    let c = v * s;
    let hh = (h / 60.0) % 6.0;
    let x = c * (1.0 - ((hh % 2.0) - 1.0).abs());
    let (r, g, b) = match hh as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    egui::Color32::from_rgb(
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    )
}

impl ResonanceApp {
    pub fn new_at(
        cc: &eframe::CreationContext<'_>,
        screenshot: Option<String>,
        start_view: Option<View>,
        start_query: Option<String>,
        start_return: Option<String>,
    ) -> Self {
        // The Qobuz faces first, so every screen below draws in them.
        theme::install(&cc.egui_ctx);

        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG;
        visuals.window_fill = PANEL;
        visuals.extreme_bg_color = theme::FIELD_FILL;
        visuals.widgets.noninteractive.bg_fill = PANEL;
        visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, LINE);
        visuals.widgets.inactive.bg_fill = PANEL_HI;
        visuals.widgets.inactive.weak_bg_fill = PANEL_HI;
        visuals.widgets.hovered.bg_fill = theme::HOVER_FILL;
        visuals.widgets.hovered.weak_bg_fill = theme::HOVER_FILL;
        visuals.widgets.active.bg_fill = ACCENT;
        visuals.selection.bg_fill = ACCENT.gamma_multiply(0.35);
        visuals.window_rounding = egui::Rounding::same(theme::RADIUS);
        visuals.override_text_color = Some(TEXT);
        cc.egui_ctx.set_visuals(visuals);
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
        cc.egui_ctx.set_style(style);

        // Version tracking. A screenshot run reads the copy's record without
        // changing it: a picture taken by a checker is not a use of the app,
        // and the numbers under About should stay honest.
        let version = Tracker::open(screenshot.is_none());

        // Nothing is invented here. The catalogue starts empty and is filled
        // from the signed-in Qobuz account's library (see `load_library`): its
        // saved tracks, albums, followed artists and playlists, plus the tracks
        // it plays here. A token saved by an earlier run makes signing in a
        // one-time thing; without one, `update` draws the sign-in gate and
        // nothing else.
        let cat = Catalog::empty();
        let index = SearchIndex::build(&cat);
        // The engine's own settings — the two switches, the stretch share and the
        // weights, plus the named templates. A saved copy is read here; the first
        // run gets the starters. The engine is built with them, so a saved
        // preference shapes the suggestions from the very first batch.
        let settings = Settings::load();
        // The sound output chosen in Settings is in place before the audio
        // thread opens its first output.
        crate::audio::set_preferred_output(&settings.audio_output);
        let rec = Recommender::with_settings(
            &cat,
            settings.tuning,
            crate::rating_prefs::rating_settings(),
        );
        let account = qobuz::Session::load();
        // The played_track rows. Empty until the account's library is read (its
        // records seed the profile) and the person plays something.
        let history: Vec<PlayEvent> = Vec::new();

        let api_cache = crate::search_cache::ApiCache::default_app();
        let search_disk = crate::search_cache::DiskCache::from_api_cache(
            &api_cache,
            resonance_search::CacheTiers::QOBUZ_SEARCH,
        );
        let album_disk = crate::search_cache::DiskCache::from_api_cache(
            &api_cache,
            resonance_search::CacheTiers::QOBUZ_ALBUM,
        );
        let artist_disk = crate::search_cache::DiskCache::from_api_cache(
            &api_cache,
            resonance_search::CacheTiers::QOBUZ_ARTIST,
        );

        let mut app = ResonanceApp {
            cat,
            index,
            rec,
            history,
            search_history: Vec::new(),
            clock: 1_700_000_000,
            query: String::new(),
            view: View::Discover,
            kind_filter: None,
            genre_filter: None,
            sort: Sort::Relevance,
            genre_chips: Vec::new(),
            author_chips: Vec::new(),
            search_cache: None,
            index_gen: 0,
            now_playing: None,
            playing: false,
            position_s: 0.0,
            volume: crate::audio::GAIN_DEFAULT,
            // The sample library plays nothing, and must not report on a sound
            // card that differs from one computer to the next.
            audio: if crate::fixture::is_active() {
                crate::audio::AudioEngine::silent(crate::audio::GAIN_DEFAULT)
            } else {
                crate::audio::AudioEngine::new(crate::audio::GAIN_DEFAULT)
            },
            queue: Vec::new(),
            queue_suggested: Vec::new(),
            last_started_from: "discover",
            queue_status: String::new(),
            queue_clear_ask: QueueClearAsk::default(),
            template_delete_ask: TemplateDeleteAsk::default(),
            queue_clear_keys: Vec::new(),
            favourites: Vec::new(),
            suggestions: Vec::new(),
            album_suggestions: Vec::new(),
            quick_pick: crate::dial::QuickPick::default(),
            settings,
            template_name: String::new(),
            template_note: String::new(),
            share_path: crate::settings::default_share_path(),
            settings_status: String::new(),
            settings_tone: StatusTone::Info,
            open_album: None,
            open_artist: None,
            menu: None,
            remote_cache: Vec::new(),
            remote_asked: Vec::new(),
            search_throttle: resonance_search::Throttle::new(
                (SEARCH_DEBOUNCE_S * 1000.0) as u64,
                MIN_REMOTE_QUERY,
            ),
            remote_rx: None,
            search_disk,
            album_disk,
            artist_disk,
            api_cache,
            qobuz_limiter: std::sync::Arc::new(std::sync::Mutex::new(
                resonance_search::HostRateLimiter::for_host(
                    resonance_search::HostKind::QobuzDiscovery,
                ),
            )),
            mb_limiter: std::sync::Arc::new(std::sync::Mutex::new(
                resonance_search::HostRateLimiter::for_host(
                    resonance_search::HostKind::MusicBrainz,
                ),
            )),
            lb_limiter: std::sync::Arc::new(std::sync::Mutex::new(
                resonance_search::HostRateLimiter::for_host(
                    resonance_search::HostKind::ListenBrainz,
                ),
            )),
            metabrainz_rx: None,
            metabrainz_enriched_tracks: std::collections::HashSet::new(),
            metabrainz_enriched_artist_mbids: std::collections::HashSet::new(),
            metabrainz_last_trickle_s: None,
            metabrainz_status: String::new(),
            app_started_s: crate::plays::now_unix(),
            candidate_pool: crate::providers::CandidatePool::default(),
            impressions: crate::impressions::ImpressionStore::default(),
            last_refresh_all_ms: None,
            upstream_last_s: None,
            pending_discoveries: 0,
            topup_banner: String::new(),
            nav: Vec::new(),
            remote_album_page: None,
            remote_artist_page: None,
            album_rx: None,
            artist_rx: None,
            highlight_track: None,
            play_after_merge: None,
            page_gen: 0,
            page_cache: None,
            pages: Vec::new(),
            page: 0,
            queue_played: Vec::new(),
            storage_status: String::new(),
            audio_outputs: None,
            frame_count: 0,
            screenshot,
            screenshot_frame: 120,
            screenshot_asked: false,
            screenshot_saved: false,
            status: String::new(),
            covers: ArtworkCache::new(),
            qobuz: account,
            pending: None,
            // A sample-library run never takes the sign-in hand-off port: a real
            // window may be holding it, and a sample must not catch its sign-in.
            handoff: if crate::fixture::is_active() {
                None
            } else {
                handoff::Handoff::start()
            },
            handoff_port: handoff::HANDOFF_PORT,
            credentials: None,
            qobuz_note: String::new(),
            qobuz_note_tone: StatusTone::Info,
            token_input: String::new(),
            paste_url: String::new(),
            remote: None,
            remote_status: String::new(),
            stream: None,
            remote_favs: std::collections::HashSet::new(),
            pw_user: String::new(),
            pw_pass: String::new(),
            library: qobuz::QobuzLibrary::default(),
            lib_state: LibState::Idle,
            library_status: String::new(),
            lib_rx: None,
            upstream_rx: None,
            upstream_status: String::new(),
            upstream_last: None,
            upstream_rows: Vec::new(),
            listen: None,
            now_hour: crate::plays::local_hour(crate::plays::now_unix()),
            hour_checked: None,
            variety_salt: fresh_salt(),
            version,
            scene_run: crate::fixture::SceneRun::new(crate::fixture::active().map(|f| f.scene)),
            scene_started: std::time::Instant::now(),
        };

        // Draw last time's library (and persistent candidate pool) immediately,
        // then ask Qobuz again in the background. Without this the window opens
        // on an empty Discover for the several seconds the library calls take.
        if let Some(uid) = app.qobuz.as_ref().and_then(|s| s.user_id.clone()) {
            let now_s = crate::plays::now_unix();
            app.impressions = crate::impressions::ImpressionStore::load(&uid, now_s);
            if let Some(pool) = crate::providers::CandidatePool::load(&uid, now_s) {
                app.upstream_rows = pool.remote_tracks();
                app.metabrainz_enriched_tracks = pool.enriched_track_ids.clone();
                app.metabrainz_enriched_artist_mbids = pool.enriched_artist_mbids.clone();
                app.candidate_pool = pool;
            } else {
                app.candidate_pool = crate::providers::CandidatePool::new(&uid);
            }
            if let Some((lib, saved_at)) = qobuz::load_library_cache(&uid) {
                app.apply_library(lib);
                app.start_library_load();
                app.library_status = format!(
                    "showing the library saved {} · checking Qobuz for changes…",
                    qobuz::human_age(saved_at)
                );
            }
        }

        // No invented history and no invented recent searches: the Search
        // screen's history fills from the queries actually typed, and the taste
        // profile from the Qobuz library and what gets played here.
        if let Some(v) = start_view {
            app.view = v;
        }
        if let Some(q) = start_query {
            app.query = q;
        }
        // A sign-in address this launch was started with (the system opening a
        // registered link): finish it right here, in the window, before anything
        // else is drawn — the person sees the account appear instead of a page
        // that renders nothing.
        if let Some(address) = start_return {
            match app.finish_pasted_signin(&address) {
                Ok((tone, note)) => {
                    app.qobuz_note = note;
                    app.qobuz_note_tone = tone;
                    app.view = View::Account;
                }
                Err(e) => {
                    app.qobuz_note = format!(
                        "the sign-in address this window was opened with did not finish the sign-in: {e}"
                    );
                    app.qobuz_note_tone = StatusTone::Failed;
                    app.paste_url = address;
                    app.view = View::Account;
                }
            }
        }
        app
    }

    /// The taste profile for the hour it is now, incorporating `LibrarySignals`
    /// (unexpanded saved albums, followed artists, playlist membership counts)
    /// and provider signals so 100% of the saved library shapes the profile.
    pub fn profile(&self) -> TasteProfile {
        let lib_signals = self.cat.library_signals(&self.library);
        TasteProfile::build_with_signals(
            &self.cat,
            &self.history,
            self.now_hour,
            &lib_signals,
            &self.rec.signals,
        )
    }

    /// Bind all provider signals (free library metadata + cached provider
    /// discovery signals) and persistent impressions onto `self.rec`.
    fn sync_recommender_signals(&mut self) {
        let now_s = crate::plays::now_unix();
        let mut store = resonance_taste::SignalStore::new();
        for (provider, contrib) in self.candidate_pool.signal_contributions_filtered(
            &self.library,
            &self.cat,
            self.settings.external_metadata,
        ) {
            store.set_provider(provider, contrib);
        }
        if !self.settings.external_metadata {
            store.remove_provider(resonance_metabrainz::PROVIDER_MUSICBRAINZ);
            store.remove_provider(resonance_metabrainz::PROVIDER_LISTENBRAINZ);
        }
        let imp = self.impressions.to_engine_impressions(&self.cat, now_s);
        let rec = std::mem::replace(
            &mut self.rec,
            Recommender::with_settings(
                &self.cat,
                self.settings.tuning,
                crate::rating_prefs::rating_settings(),
            ),
        );
        self.rec = rec.with_signals(store).with_impressions(imp);
    }

    /// Enable or disable external music metadata (MusicBrainz & ListenBrainz).
    /// Turning it off immediately stops any in-flight trickle, removes
    /// `"musicbrainz"` and `"listenbrainz"` signals from the taste engine and
    /// candidate pool, and re-ranks shelves cleanly.
    pub fn set_external_metadata(&mut self, enabled: bool) {
        if self.settings.external_metadata == enabled {
            return;
        }
        self.settings.external_metadata = enabled;
        let _ = self.settings.save();
        if !enabled {
            self.metabrainz_rx = None;
            self.metabrainz_status.clear();
            self.metabrainz_enriched_tracks.clear();
            self.metabrainz_enriched_artist_mbids.clear();
            self.candidate_pool.enriched_track_ids.clear();
            self.candidate_pool.enriched_artist_mbids.clear();
            self.candidate_pool.remove_provider_signals(&[
                resonance_metabrainz::PROVIDER_MUSICBRAINZ,
                resonance_metabrainz::PROVIDER_LISTENBRAINZ,
            ]);
            let _ = self.candidate_pool.save();
            self.rec
                .signals
                .remove_provider(resonance_metabrainz::PROVIDER_MUSICBRAINZ);
            self.rec
                .signals
                .remove_provider(resonance_metabrainz::PROVIDER_LISTENBRAINZ);
        } else {
            self.metabrainz_last_trickle_s = None;
        }
        self.sync_recommender_signals();
        if self.lib_state == LibState::Ready && !self.cat.is_empty() {
            self.refresh_suggestions();
        }
    }

    /// Look at the clock — at most once a minute, from `update` — and re-rank
    /// when the local hour has turned, so the batch on screen follows the time
    /// of day. Only the suggestions are rebuilt: the queue and what is playing
    /// are not touched.
    fn check_hour(&mut self) {
        if let Some(t) = self.hour_checked {
            if t.elapsed().as_secs() < 60 {
                return;
            }
        }
        self.hour_checked = Some(std::time::Instant::now());
        let hour = crate::plays::local_hour(crate::plays::now_unix());
        if hour != self.now_hour {
            self.now_hour = hour;
            if self.lib_state == LibState::Ready && !self.cat.is_empty() {
                self.refresh_suggestions();
            }
        }
    }

    /// End the play that is running, however it ends — the track finished,
    /// Next or Previous, another queue row, another track started, the queue
    /// emptied, the library re-read. The play is classified by how long it was
    /// really heard (`resonance_taste::classify_listen`), its history row is
    /// marked completed or skipped, and the outcome line is added to the saved
    /// log so the next start knows it too (`plays::append_outcome`). Up to 1.31
    /// a skip left no trace at all and counted as a half-weight liking (the
    /// report of 2026-12-14).
    fn end_listen(&mut self) {
        let Some(open) = self.listen.take() else {
            return;
        };
        let closed = open.close(&mut self.history);
        if let Some(uid) = self.qobuz.as_ref().and_then(|s| s.user_id.clone()) {
            crate::plays::append_outcome(
                &uid,
                &open.qobuz_id,
                open.started_at,
                closed.outcome,
                closed.listened_s,
                open.hour,
            );
        }
    }

    pub fn refresh_suggestions(&mut self) {
        let empty = std::collections::HashSet::new();
        self.refresh_suggestions_excluding(&empty, &empty, crate::plays::now_unix());
    }

    fn refresh_suggestions_excluding(
        &mut self,
        exclude_tracks: &std::collections::HashSet<usize>,
        exclude_albums: &std::collections::HashSet<usize>,
        now_s: u64,
    ) {
        // The engine is built with, and kept on, the settings in use: a change
        // to a switch or a weight reaches the next batch through here.
        self.rec.tuning = self.settings.tuning;
        self.rec.rating = crate::rating_prefs::rating_settings();
        self.rec.seed = self.variety_seed();
        self.rec.impressions = self.impressions.to_engine_impressions(&self.cat, now_s);
        let profile = self.profile();
        // The original's own filter (`Lfr4;->a`, classes3.dex): a track it is
        // told the person has listened to never comes back. Here that is the
        // play queue — what is already queued, current or played — so a fresh
        // batch is other music rather than the same records again.
        let keep_out = self.suggestion_exclusions();
        // What has been replaced on the wheel, so a release the person asked to
        // swap out never returns and its artist and genre fall with it. The
        // gesture covers both shelves: a dismissed release hides its tracks too.
        let dismissed = self.dismissed_albums();
        let tracks = self.rec.suggest_excluding(
            &self.cat,
            &profile,
            &self.history,
            SUGGESTION_BATCH,
            &keep_out,
            &dismissed,
            exclude_tracks,
        );
        // The album suggester: whole releases, next to the single tracks, from
        // the same profile and the same stretch setting.
        let albums = self.rec.suggest_albums_excluding(
            &self.cat,
            &profile,
            &self.history,
            ALBUM_SUGGESTION_BATCH,
            &dismissed,
            exclude_albums,
        );
        // A fresh batch is a new page: kept, so the person can step back to the
        // batch they were looking at a moment ago.
        self.push_page(tracks, albums);
    }

    /// The variety seed of the batch built now: the salt, the day and the part
    /// of the day. 0 (the fixed ranking) when the salt is 0.
    fn variety_seed(&self) -> u64 {
        if self.variety_salt == 0 {
            return 0;
        }
        let now = crate::plays::now_unix();
        resonance_taste::variety_seed(
            self.variety_salt,
            crate::plays::local_day(now),
            self.now_hour.unwrap_or(0),
        )
    }

    /// Unified "Refresh all": debounced (500 ms), instant 0 ms local rotation
    /// across all taste surfaces with 0% overlap against the current batch,
    /// persistent impression logging, `◀ back` page preservation, and budgeted
    /// async background top-up only when unshown candidates are thin or stale.
    pub fn refresh_all(&mut self) -> RefreshAllOutcome {
        let now_ms = self.scene_started.elapsed().as_millis() as u64;
        let now_s = crate::plays::now_unix();
        self.refresh_all_at(now_ms, now_s)
    }

    /// Clock-injected entry point for [`Self::refresh_all`].
    pub fn refresh_all_at(&mut self, now_ms: u64, now_s: u64) -> RefreshAllOutcome {
        if let Some(prev) = self.last_refresh_all_ms {
            if now_ms.saturating_sub(prev) < REFRESH_DEBOUNCE_MS {
                return RefreshAllOutcome::Debounced;
            }
        }
        self.last_refresh_all_ms = Some(now_ms);

        // 1. Log everything currently displayed into persistent Impressions
        //    and record show counts on the candidate pool.
        let shown_tracks: Vec<usize> = self.suggestions.iter().map(|s| s.track_id).collect();
        let shown_albums: Vec<usize> = self.album_suggestions.iter().map(|a| a.album_id).collect();
        if !shown_tracks.is_empty() || !shown_albums.is_empty() {
            if self.impressions.user_id.is_empty() {
                if let Some(uid) = self.qobuz.as_ref().and_then(|s| s.user_id.clone()) {
                    self.impressions.user_id = uid;
                }
            }
            self.impressions
                .record_from_catalog(&self.cat, &shown_tracks, &shown_albums, now_s);
            let _ = self.impressions.save();

            let shown_track_qids: Vec<String> = shown_tracks
                .iter()
                .filter_map(|&tid| self.cat.tracks.get(tid))
                .filter(|t| !t.qobuz_id.is_empty())
                .map(|t| t.qobuz_id.clone())
                .collect();
            let shown_album_qids: Vec<String> = shown_albums
                .iter()
                .filter_map(|&aid| self.cat.albums.get(aid))
                .filter(|a| !a.qobuz_id.is_empty())
                .map(|a| a.qobuz_id.clone())
                .collect();
            self.candidate_pool
                .record_shown(&shown_track_qids, &shown_album_qids);
        }

        // 2. Prior-batch exclusions for 0% overlap with the batch leaving the screen.
        let exclude_tracks: std::collections::HashSet<usize> = shown_tracks.into_iter().collect();
        let exclude_albums: std::collections::HashSet<usize> = shown_albums.into_iter().collect();

        // 3. Clear any "ready for your next Refresh all" banner — those new
        //    candidates are now folded into the batch built below.
        self.pending_discoveries = 0;
        self.topup_banner.clear();

        // 4. Roll a fresh variety salt (advancing cluster spotlight) and rebuild
        //    all taste surfaces together, pushing a new page so `◀ back` stays intact.
        self.variety_salt = next_variety_salt(self.variety_salt);
        self.quick_pick.selected = 0;
        self.refresh_suggestions_excluding(&exclude_tracks, &exclude_albums, now_s);

        // 5. Budgeted async background top-up only when unshown candidates are
        //    below floor or the last pull is older than 6 h, respecting UPSTREAM_MIN_GAP_S.
        let topup_requested = self.maybe_start_background_topup(now_s);
        RefreshAllOutcome::Rotated { topup_requested }
    }

    /// The tracks a fresh suggestion batch must not offer back: the play queue,
    /// what is playing, what has already been played out of the queue, and the
    /// tracks the batch was seeded with.
    ///
    /// Straight from the original: `Lcx8;->f` (classes3.dex, code-units
    /// `0020`–`003d`) reads the listened ids off the play queue's last
    /// `taste::LISTENED_WINDOW` entries before handing them to the suggestion
    /// request, and `Lfr4;->a` drops every returned track that is among them —
    /// and then drops every returned track that is one of the request's own
    /// seed tracks (`tracksToAnalyse`, code-units `0094`–`00ca`).
    fn suggestion_exclusions(&self) -> std::collections::HashSet<usize> {
        let mut keep_out: std::collections::HashSet<usize> = self.queue.iter().copied().collect();
        keep_out.extend(self.queue_played.iter().copied());
        if let Some(cur) = self.now_playing {
            keep_out.insert(cur);
        }
        if EXCLUDE_SEED_TRACKS {
            keep_out.extend(seed_track_ids(&self.history));
        }
        keep_out
    }

    /// File a freshly built batch as a page and show it.
    ///
    /// The pages behind the one being shown are kept — that is what "go back and
    /// forth" reads — and the pages ahead of it are dropped, because a newly
    /// built batch is a new future. A batch that is *the same* as the one on
    /// screen is not filed as a new page: the engine is rebuilt after the library
    /// is read and after every play, and filing each of those would fill the list
    /// with copies of one batch and make "back" mean nothing. The list is capped,
    /// so a long session cannot pile pages up for ever.
    fn push_page(&mut self, tracks: Vec<Suggestion>, albums: Vec<AlbumSuggestion>) {
        let same_as_now = self
            .pages
            .get(self.page)
            .map(|p| {
                p.tracks.len() == tracks.len()
                    && p.albums.len() == albums.len()
                    && p.tracks
                        .iter()
                        .zip(tracks.iter())
                        .all(|(a, b)| a.track_id == b.track_id)
                    && p.albums
                        .iter()
                        .zip(albums.iter())
                        .all(|(a, b)| a.album_id == b.album_id)
            })
            .unwrap_or(false);
        if same_as_now {
            // Nothing new was built: the page stands, and so does the list.
            self.suggestions = tracks;
            self.album_suggestions = albums;
            return;
        }
        if self.page + 1 < self.pages.len() {
            self.pages.truncate(self.page + 1);
        }
        self.clock += 1;
        self.pages.push(SuggestionPage {
            tracks: tracks.clone(),
            albums: albums.clone(),
        });
        if self.pages.len() > SUGGESTION_PAGES_KEPT {
            let drop = self.pages.len() - SUGGESTION_PAGES_KEPT;
            self.pages.drain(0..drop);
        }
        self.page = self.pages.len() - 1;
        self.suggestions = tracks;
        self.album_suggestions = albums;
    }

    /// Stand on the page at `index`: the batch that was built then is what the
    /// shelves draw again, unchanged.
    pub fn show_page(&mut self, index: usize) {
        if self.pages.is_empty() {
            return;
        }
        self.page = index.min(self.pages.len() - 1);
        let p = &self.pages[self.page];
        self.suggestions = p.tracks.clone();
        self.album_suggestions = p.albums.clone();
    }

    /// Step one page back (`-1`) or forward (`+1`). Forward is only possible
    /// while there are pages ahead; back is possible while there are any behind.
    pub fn step_page(&mut self, by: isize) -> bool {
        if self.pages.is_empty() {
            return false;
        }
        let want = self.page as isize + by;
        if want < 0 || want as usize >= self.pages.len() {
            return false;
        }
        self.show_page(want as usize);
        true
    }

    /// Play the whole "For you playlist" — the batch on the page being shown —
    /// starting at `index`. This is the person's own report turned into a rule:
    /// a play from For you used to start one track and leave the rest of the
    /// batch unqueued, so nothing followed it. Now the batch is the queue, and
    /// the chosen track is where it starts.
    pub fn play_page_from(&mut self, index: usize) {
        let ids: Vec<usize> = self.suggestions.iter().map(|s| s.track_id).collect();
        if ids.is_empty() {
            return;
        }
        let start = index.min(ids.len() - 1);
        let flags = vec![true; ids.len()];
        self.set_queue(ids.clone(), flags);
        self.queue_status = format!(
            "{} tracks queued from this For you page (the whole batch, from #{} on)",
            ids.len(),
            start + 1
        );
        self.play_track(ids[start], true, PlaySource::Suggestion);
    }

    /// The album shelf's own version: play the chosen release, and queue the rest
    /// of the shelf behind it, so the play does not end with the one record.
    pub fn play_album_shelf_from(&mut self, index: usize) {
        let shelf: Vec<usize> = self.album_suggestions.iter().map(|a| a.album_id).collect();
        if shelf.is_empty() {
            return;
        }
        let start = index.min(shelf.len() - 1);
        let mut ids: Vec<usize> = Vec::new();
        for (i, album) in shelf.iter().enumerate() {
            if i < start {
                continue;
            }
            if let Some(a) = self.cat.albums.get(*album) {
                ids.extend(a.track_ids.iter().copied());
            }
        }
        if ids.is_empty() {
            return;
        }
        let flags = vec![true; ids.len()];
        self.set_queue(ids.clone(), flags);
        self.queue_status = format!(
            "{} tracks queued: this release and the {} behind it on the album shelf",
            ids.len(),
            shelf.len() - start - 1
        );
        self.play_track(ids[0], true, PlaySource::Suggestion);
    }

    /// A new discovery offered as its whole release, played from the track shelf:
    /// the release goes into the queue first, and the rest of the batch behind it,
    /// so a play from For you is a listening session rather than one song.
    pub fn play_release_with_batch(&mut self, album_id: usize) {
        let album_ids = self.cat.album(album_id).track_ids.clone();
        if album_ids.is_empty() {
            return;
        }
        let mut ids = album_ids.clone();
        let mut flags = vec![true; album_ids.len()];
        for s in &self.suggestions {
            if !ids.contains(&s.track_id) {
                ids.push(s.track_id);
                flags.push(true);
            }
        }
        self.set_queue(ids.clone(), flags);
        self.queue_status = format!(
            "{} tracks queued: the release and the rest of this For you page",
            ids.len()
        );
        self.play_track(album_ids[0], true, PlaySource::Suggestion);
    }

    /// The album ids, in the catalogue, of every release waved off the wheel.
    /// The waved-away list is kept by Qobuz id so it survives a rebuild of the
    /// catalogue (a catalogue index does not), and mapped back here.
    fn dismissed_albums(&self) -> std::collections::HashSet<usize> {
        if self.settings.waved_away.is_empty() {
            return std::collections::HashSet::new();
        }
        self.cat
            .albums
            .iter()
            .enumerate()
            .filter(|(_, a)| self.settings.waved_away.iter().any(|w| w == &a.qobuz_id))
            .map(|(i, _)| i)
            .collect()
    }

    /// Ask for another record in this suggestion's place: the release is
    /// (by its Qobuz id, so it stays gone across runs) and the shelf is ranked
    /// again without it, so another suggestion takes its place. The gesture is
    /// the person saying no — not a setting, a memory.
    pub fn replace_suggestion(&mut self, album_id: usize) {
        let Some(album) = self.cat.albums.get(album_id) else {
            return;
        };
        let id = album.qobuz_id.clone();
        if !self.settings.waved_away.iter().any(|w| w == &id) {
            self.settings.waved_away.push(id);
        }
        let _ = self.settings.save();
        self.refresh_suggestions();
    }

    pub fn remember_search(
        &mut self,
        query: &str,
        kind: &str,
        super_title: &str,
        title: &str,
        _age: u64,
    ) {
        let q = query.trim().to_string();
        if q.is_empty() {
            return;
        }
        let now = self.clock;
        if let Some(e) = self.search_history.iter_mut().find(|e| e.title == q) {
            e.updated_at = now;
            return;
        }
        self.clock += 1;
        self.search_history.insert(
            0,
            SearchEntry {
                id: format!(
                    "q{}",
                    hash_u64(now ^ self.search_history.len() as u64) % 100000
                ),
                kind: kind.to_string(),
                super_title: super_title.to_string(),
                title: q,
                subtitle: title.to_string(),
                updated_at: now,
            },
        );
        // the original reads ORDER BY updated_time_at DESC LIMIT 150
        if self.search_history.len() > RECENT_SEARCH_CAP {
            self.search_history.truncate(RECENT_SEARCH_CAP);
        }
    }

    pub fn play_track(&mut self, id: usize, suggested: bool, source: PlaySource) {
        // Starting the track whose play is still open (Previous at the head of
        // the queue, a click on the "Current" row) is a restart, not a skip of
        // it: the same play carries on from the top, with no new start line
        // and no outcome yet (`listen::is_restart`, review of 2026-12-14).
        if crate::listen::is_restart(self.listen.as_ref(), id) {
            self.position_s = 0.0;
            self.playing = true;
            self.begin_playback(id);
            return;
        }
        // Whatever was playing ends here (Next, Previous, a queue row, another
        // track picked): its outcome is settled before the new play starts.
        self.end_listen();
        // The queue's own flags are not touched here. Up to 1.31 a suggested
        // play pushed a `queue_suggested` flag with no queue entry behind it,
        // so the flag list drifted out of step with the queue and later rows
        // read the wrong source; `suggested` only chooses the source now.
        let _ = suggested;
        let at = crate::plays::now_unix();
        let hour = crate::plays::local_hour(at);
        if let Some(t) = self.cat.tracks.get(id) {
            if !t.qobuz_id.is_empty() {
                self.candidate_pool.record_played(&t.qobuz_id);
            }
        }
        self.now_playing = Some(id);
        self.position_s = 0.0;
        self.playing = true;
        self.last_started_from = match source {
            PlaySource::Library => "library",
            PlaySource::Suggestion => "for you",
            PlaySource::Search => "search",
            PlaySource::LibrarySeed => "your Qobuz library",
        };
        self.history.push(PlayEvent {
            track_id: id,
            age_s: 0,
            completed: false,
            source,
            skipped: false,
            local_hour: hour,
        });
        // Keep the play for the next start: the taste profile is built from
        // what is actually played, so losing it at exit would reset taste.
        if let (Some(uid), Some(track)) = (
            self.qobuz.as_ref().and_then(|s| s.user_id.clone()),
            self.cat.tracks.get(id),
        ) {
            crate::plays::append(&uid, &track.qobuz_id, at, source.key(), hour);
        }
        if let Some(track) = self.cat.tracks.get(id) {
            self.listen = Some(crate::listen::OpenListen::new(
                id,
                track.qobuz_id.clone(),
                at,
                hour,
                track.duration_s,
            ));
        }
        // The cap drops the oldest real plays, not the front of the list —
        // which after a library read is the restored log, newest first
        // (`listen::trim_history`, review of 2026-12-14).
        crate::listen::trim_history(&mut self.history, 2000, 500);
        self.begin_playback(id);
        self.refresh_suggestions();
    }

    /// Put the chosen track on the sound card.
    ///
    /// The previous track is silenced first, so `next`/`prev` never leave two
    /// songs running. The signed URL is resolved and the audio fetched on a
    /// worker thread (see `audio.rs`); all this does is hand over the account and
    /// the Qobuz track id, and say plainly on the status line when there is
    /// nothing to play them with.
    fn begin_playback(&mut self, id: usize) {
        self.audio.stop();
        let (qobuz_id, title) = match self.cat.tracks.get(id) {
            Some(t) => (t.qobuz_id.clone(), t.title.clone()),
            None => return,
        };
        if qobuz_id.is_empty() {
            self.status = "no sound — this record has no Qobuz track id to stream".into();
            return;
        }
        match self.qobuz.clone() {
            Some(session) if !session.can_sign_streams() => {
                self.status =
                    "no sound — a Qobuz stream URL has to be signed with the player's own \
                     signing secret, which this computer has not read from the Qobuz bundle \
                     yet (Account → Re-read the credentials from the player bundle)"
                        .into();
            }
            Some(session) => self.audio.play(session, qobuz_id, title),
            None => {}
        }
    }

    pub fn set_queue(&mut self, ids: Vec<usize>, suggested: Vec<bool>) {
        self.queue = ids;
        self.queue_suggested = suggested;
        self.queue_played.clear();
    }

    /// Where in the queue the track being played stands, if it is in the queue at
    /// all. The queue page marks that row "Current", the original's own word
    /// (`player_queue_current_item`).
    pub fn queue_position(&self) -> Option<usize> {
        self.now_playing
            .and_then(|c| self.queue.iter().position(|q| *q == c))
    }

    /// Jump straight to a place in the queue and play it — clicking a row.
    pub fn queue_jump(&mut self, index: usize) {
        if index >= self.queue.len() {
            return;
        }
        let id = self.queue[index];
        let suggested = self.queue_suggested.get(index).copied().unwrap_or(false);
        self.queue_status = format!("playing queue item {}", index + 1);
        self.play_track(
            id,
            suggested,
            if suggested {
                PlaySource::Suggestion
            } else {
                PlaySource::Library
            },
        );
    }

    /// Move an entry up (`by = -1`) or down (`by = +1`) the queue. The row's own
    /// "suggested" flag travels with it, so a reordered queue still remembers
    /// where its tracks came from. The original's own gesture for this is a drag
    /// (`player_content_desc_drag` = "Drag queue item"); the window offers the
    /// same thing with buttons, and with the keyboard on the queue page.
    pub fn queue_move(&mut self, index: usize, by: isize) -> bool {
        let moved = move_queue_entry(&mut self.queue, &mut self.queue_suggested, index, by);
        if moved {
            self.queue_status = format!(
                "moved queue item {} to {}",
                index + 1,
                (index as isize + by + 1).max(1)
            );
        }
        moved
    }

    /// Take one entry out of the queue. What is playing keeps playing — only the
    /// list changes.
    pub fn queue_remove(&mut self, index: usize) -> bool {
        let removed = remove_queue_entry(&mut self.queue, &mut self.queue_suggested, index);
        if removed {
            self.queue_status = format!("removed queue item {}", index + 1);
        }
        removed
    }

    /// Put a track at the end of the queue. Answers where it landed; the original
    /// says "Added to queue." (`notify_added_to_queue`) when it does the same
    /// thing (`options_action_addToQueue` = "Add to play queue").
    pub fn enqueue(&mut self, id: usize, suggested: bool) -> usize {
        self.queue.push(id);
        self.queue_suggested.push(suggested);
        self.queue.len() - 1
    }

    /// Put a track next in line — the original's own name for this is
    /// `options_action_readAfter` ("Play next"). With nothing playing, it simply
    /// goes to the front.
    pub fn play_next(&mut self, id: usize, suggested: bool) {
        let at = match self.queue_position() {
            Some(p) => p + 1,
            None => 0,
        };
        self.queue.insert(at, id);
        self.queue_suggested.insert(at, suggested);
        self.queue_status = format!("will play next (queue item {})", at + 1);
    }

    /// Empty the queue and stop — the original's own "Clear queue?" dialog
    /// (`player_queue_clear_title`), whose content is "This will empty your
    /// queue, stop playback, and close the player."
    pub fn queue_clear(&mut self) {
        // "stop playback": the play ends here, and how long it was heard says
        // what kind of end it was
        self.end_listen();
        self.queue.clear();
        self.queue_suggested.clear();
        self.queue_played.clear();
        self.playing = false;
        self.audio.stop();
        self.queue_status = "queue emptied".to_string();
    }

    /// "Clear play queue" was pressed: ask "Clear queue?" first. Nothing is
    /// cleared here, and with nothing queued and nothing playing nothing is
    /// asked.
    pub fn ask_queue_clear(&mut self) {
        let playing = self.queue_clear_stops_a_play();
        self.queue_clear_ask.press(self.queue.len(), playing);
    }

    /// Whether `queue_clear` would stop a play: one running, or one paused
    /// whose listen is still open. A track played straight from a search
    /// result, a library row or a row menu plays without entering the queue,
    /// so this can be true with the queue empty.
    fn queue_clear_stops_a_play(&self) -> bool {
        self.playing || self.listen.is_some()
    }

    /// The "Clear queue?" question was answered: "Clear queue" empties the
    /// queue exactly as the button used to at once (`queue_clear`); Cancel
    /// leaves everything as it was.
    pub fn answer_queue_clear(&mut self, answer: QueueClearAnswer) {
        let (queued, playing) = (self.queue.len(), self.queue_clear_stops_a_play());
        if self.queue_clear_ask.answer(answer, queued, playing) {
            self.queue_clear();
        }
    }

    /// Draw the open "Clear queue?" question over the window and act on its
    /// answer. A question left open after the queue was emptied (and the play
    /// stopped) some other way is put away without a word.
    fn queue_clear_question(&mut self, ctx: &egui::Context) {
        let keys = std::mem::take(&mut self.queue_clear_keys);
        if !self.queue_clear_ask.is_open() {
            // Off the Settings screen a "Delete template …?" still open (the
            // screen was left some other way) is put away here, so it never
            // keeps the keys from the page.
            self.template_delete_question(ctx, &keys);
            return;
        }
        if !queue_clear_enabled(self.queue.len(), self.queue_clear_stops_a_play()) {
            self.answer_queue_clear(QueueClearAnswer::Cancel);
            return;
        }
        if let Some(answer) = queue_clear_dialog(ctx, self.queue.len(), &keys).answer {
            self.answer_queue_clear(answer);
        }
    }

    /// Whether one of the window's "are you sure?" questions is open over it
    /// ("Clear queue?" or "Delete template …?"): the keys that would act on
    /// the page beneath are kept from it meanwhile.
    fn question_open(&self) -> bool {
        self.queue_clear_ask.is_open() || self.template_delete_ask.is_open()
    }

    /// Settings › Templates "Delete" was pressed on `name`: ask "Delete
    /// template …?" first. Nothing is removed here.
    pub fn ask_template_delete(&mut self, name: &str) {
        self.template_delete_ask.press(name);
    }

    /// The template question was answered: its "Delete" removes the template
    /// exactly as the button used to at once (save, and say so on the
    /// Settings screen); Cancel leaves everything as it was.
    pub fn answer_template_delete(&mut self, answer: QueueClearAnswer) {
        if let Some(name) = self.template_delete_ask.answer(answer, &mut self.settings) {
            let _ = self.settings.save();
            self.settings_note(StatusTone::Info, format!("deleted \"{name}\""));
        }
    }

    /// Draw the open "Delete template …?" question over the window and act on
    /// its answer. A question about a template gone some other way, or left
    /// open when the Settings screen was left, is put away without a word.
    fn template_delete_question(&mut self, ctx: &egui::Context, keys: &[QueueClearKey]) {
        let Some(name) = self.template_delete_ask.asked().map(str::to_string) else {
            return;
        };
        if self.view != View::Settings || !self.settings.templates.iter().any(|t| t.name == name) {
            self.answer_template_delete(QueueClearAnswer::Cancel);
            return;
        }
        let active = self.settings.active == name;
        if let Some(answer) = template_delete_dialog(ctx, &name, active, keys).answer {
            self.answer_template_delete(answer);
        }
    }

    pub fn advance(&mut self, dt: f32) {
        if !self.playing {
            return;
        }
        self.position_s += dt;
        if let Some(l) = &mut self.listen {
            l.tick(dt);
        }
        let done = match self.now_playing {
            Some(id) => self.position_s >= self.cat.tracks[id].duration_s as f32,
            None => false,
        };
        if done {
            // The play reached its end: settle its outcome from how long it
            // was really heard (a bar dragged to the end is not a full play),
            // mark the row and save the outcome line.
            self.end_listen();
            if let Some(id) = self.now_playing {
                self.position_s = self.cat.tracks[id].duration_s as f32;
            }
            self.playing = false;
            self.audio.stop();
            // The queue carries on by itself. A batch played from For you now
            // has something behind it (that was the report), so the next entry
            // is what follows; with nothing queued behind, the app says so
            // instead of falling silent — the original's own line for that is
            // `error_message_end_of_playlist` ("Nothing else is queued up").
            if self.queue_ahead().is_some() {
                self.next_track();
            } else {
                self.status = "track finished — Nothing else is queued up".into();
            }
        }
    }

    /// The place in the queue directly after whatever is playing, if there is
    /// one.
    pub fn queue_ahead(&self) -> Option<usize> {
        let idx = match self.queue_position() {
            Some(p) => p + 1,
            None => {
                if self.queue.is_empty() {
                    return None;
                }
                0
            }
        };
        if idx < self.queue.len() {
            Some(idx)
        } else {
            None
        }
    }

    pub fn next_track(&mut self) {
        let Some(idx) = self.queue_ahead() else {
            return;
        };
        if let Some(cur) = self.now_playing {
            self.queue_played.push(cur);
        }
        let id = self.queue[idx];
        let suggested = self.queue_suggested.get(idx).copied().unwrap_or(false);
        self.play_track(
            id,
            suggested,
            if suggested {
                PlaySource::Suggestion
            } else {
                PlaySource::Library
            },
        );
    }

    pub fn prev_track(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        // Back one entry, or to the start of the queue when the track playing is
        // not in it at all.
        let idx = match self.queue_position() {
            Some(p) => p.saturating_sub(1),
            None => 0,
        };
        let id = self.queue[idx];
        let suggested = self.queue_suggested.get(idx).copied().unwrap_or(false);
        self.play_track(
            id,
            suggested,
            if suggested {
                PlaySource::Suggestion
            } else {
                PlaySource::Library
            },
        );
    }

    /// Save or unsave a track. What the screens list is Qobuz's own library, so
    /// this writes the change back to the account (`favorite/create|delete`) as
    /// well as keeping the in-session list in step.
    pub fn toggle_favourite(&mut self, id: usize) {
        let adding = !self.favourites.contains(&id);
        if adding {
            self.favourites.push(id);
        } else {
            self.favourites.retain(|f| *f != id);
        }
        if self.qobuz.is_none() {
            return;
        }
        let qobuz_id = self
            .cat
            .tracks
            .get(id)
            .map(|t| t.qobuz_id.clone())
            .unwrap_or_default();
        if qobuz_id.is_empty() {
            return;
        }
        let api = self.api();
        let res = if adding {
            api.favourite_create("track_id", &qobuz_id)
        } else {
            api.favourite_delete("track_id", &qobuz_id)
        };
        match res {
            Ok(()) => {
                if adding {
                    self.remote_favs.insert(qobuz_id.clone());
                } else {
                    self.remote_favs.remove(&qobuz_id);
                }
                self.status = format!(
                    "{} on Qobuz · track {qobuz_id}",
                    if adding { "saved" } else { "removed" }
                );
            }
            Err(e) => {
                self.status = format!(
                    "Qobuz favorite/{} failed for track {qobuz_id}: {e}",
                    if adding { "create" } else { "delete" }
                )
            }
        }
    }
}

/// What a row's menu can be asked to do. One enum, so the menu itself is only
/// buttons and the work happens in one place after the frame's drawing is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuAction {
    Play,
    PlayNext,
    Enqueue,
    SeeRelease,
    GoArtist,
    SaveTrack,
    OpenAlbum,
    PlayArtist,
    QueueArtist,
    PlayPlaylist,
    QueuePlaylist,
    GoArtistFromAlbum,
    RemoteOpen,
    RemoteExplain,
}

impl ResonanceApp {
    /// A row's gesture: a right-click opens the row's menu at once, and so does
    /// holding the button down on the row for `LONG_PRESS_S` — the mouse's version
    /// of the phone's long press. The original's own rows carry the callbacks for
    /// it (`onTrackLongClick`, `FonAlbumLongClick`, `HonArtistLongClick`,
    /// `IonTopTrackLongClick` in the DEX, beside `LONG_PRESS` and
    /// `getLongPressTimeout`), and its menus carry "See Release" and "Go to artist
    /// page", which is what the person asked to be able to reach from a result.
    fn row_gesture(
        &mut self,
        ui: &egui::Ui,
        resp: &egui::Response,
        target: MenuTarget,
        title: &str,
    ) {
        let held = ui.input(|i| {
            long_press_fires(
                i.pointer.press_start_time(),
                i.time,
                resp.is_pointer_button_down_on(),
            )
        });
        if held || resp.secondary_clicked() {
            let at = resp
                .interact_pointer_pos()
                .or_else(|| ui.input(|i| i.pointer.hover_pos()))
                .unwrap_or(egui::pos2(160.0, 160.0));
            self.open_menu(target, title.to_string(), at);
        } else if resp.has_focus()
            && ui.input(|i| i.modifiers.shift && i.key_pressed(egui::Key::F10))
        {
            // The keyboard's way to a context menu (Shift+F10), for a row that
            // Tab has brought the focus to: opened under the row, first entry
            // focused.
            self.open_menu(target, title.to_string(), resp.rect.left_bottom());
            if let Some(m) = self.menu.as_mut() {
                m.from_keyboard = true;
            }
        }
    }

    /// Open a row's menu at `at`. Called by the long press on a row and by a
    /// right-click on it — the two ways the same menu is asked for.
    pub fn open_menu(&mut self, target: MenuTarget, title: String, at: egui::Pos2) {
        self.menu = Some(RowMenu { target, title, at, from_keyboard: false });
    }

    /// The open row menu, drawn over everything else and acted on at once. The
    /// entries are the original's own: its long-press menus carry "Play", "Play
    /// next", "Add to play queue" and either "See Release"
    /// (`track_option_seeAlbum`), "Go to artist page"
    /// (`library_go_to_artist_page`) or "See Artist" (`album_view_artist_button`).
    fn row_menu(&mut self, ctx: &egui::Context) {
        let Some(menu) = self.menu.clone() else {
            return;
        };
        let mut asked: Option<MenuAction> = None;
        let mut close = false;
        // The entries, as (words, provenance hint, action); `None` is a rule
        // between groups. Laid out first so every row can be as wide as the
        // widest one, and the hover fill lines up down the menu.
        type Line = Option<(&'static str, &'static str, MenuAction)>;
        let lines: Vec<Line> = match &menu.target {
            MenuTarget::Track { id } => {
                let saved = self.favourites.contains(id);
                vec![
                    Some(("Play", "options_action_play = \"Play\"", MenuAction::Play)),
                    Some((
                        "Play next",
                        "options_action_readAfter = \"Play next\" — next in the queue, after what is playing",
                        MenuAction::PlayNext,
                    )),
                    Some((
                        "Add to play queue",
                        "options_action_addToQueue = \"Add to play queue\"",
                        MenuAction::Enqueue,
                    )),
                    None,
                    Some((
                        "See Release",
                        "track_option_seeAlbum = \"See Release\" — the release this track came from",
                        MenuAction::SeeRelease,
                    )),
                    Some((
                        "Go to artist page",
                        "library_go_to_artist_page = \"Go to artist page\"",
                        MenuAction::GoArtist,
                    )),
                    Some((
                        if saved { "Remove from favorites" } else { "Add to favorite" },
                        "player_add_to_favorite = \"Add to favourite\"",
                        MenuAction::SaveTrack,
                    )),
                ]
            }
            MenuTarget::Album { .. } => vec![
                Some(("Play", "Queue the whole release and start it.", MenuAction::Play)),
                Some((
                    "Add to play queue",
                    "options_action_addToQueue = \"Add to play queue\"",
                    MenuAction::Enqueue,
                )),
                Some(("Open the release", "The release's own page.", MenuAction::OpenAlbum)),
                None,
                Some((
                    "See Artist",
                    "album_view_artist_button = \"See Artist\"",
                    MenuAction::GoArtistFromAlbum,
                )),
            ],
            MenuTarget::Artist { .. } => vec![
                Some(("Play this artist's tracks", "Everything of theirs the catalogue holds.", MenuAction::PlayArtist)),
                Some((
                    "Add their tracks to the queue",
                    "options_action_addToQueue",
                    MenuAction::QueueArtist,
                )),
            ],
            MenuTarget::Playlist { .. } => vec![
                Some(("Play", "Queue the playlist and start it.", MenuAction::PlayPlaylist)),
                Some(("Add to play queue", "options_action_addToQueue", MenuAction::QueuePlaylist)),
            ],
            MenuTarget::Remote { kind, .. } => vec![match kind {
                Kind::Track => Some((
                    "Open the release",
                    "The release this track came from; it is fetched once and the track is brought into view.",
                    MenuAction::RemoteOpen,
                )),
                Kind::Album => Some((
                    "Open the release",
                    "Fetched once with album/get; it joins the catalogue only because it was opened.",
                    MenuAction::RemoteOpen,
                )),
                Kind::Artist => Some((
                    "Open the artist page",
                    "Fetched once with artist/get?extra=albums.",
                    MenuAction::RemoteOpen,
                )),
                Kind::Playlist => Some((
                    "Playlists live in the Playlists tab",
                    "This build plays the account's own lists; a Qobuz playlist result is not filed.",
                    MenuAction::RemoteExplain,
                )),
            }],
        };
        // Opened from the keyboard (Shift+F10 on a row): the first entry takes
        // the focus, so the arrow keys, Tab and Enter work the menu at once.
        let focus_first = menu.from_keyboard;
        let area = egui::Area::new(egui::Id::new("resonance-row-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(menu.at)
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let widest = lines
                        .iter()
                        .flatten()
                        .map(|(label, _, _)| shell::text_width(ui, label))
                        .chain(std::iter::once(shell::text_width(ui, "Close")))
                        .fold(0.0_f32, f32::max);
                    let width = (widest + 16.0).max(214.0);
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    // The title starts where the entries' words start.
                    egui::Frame::none()
                        .inner_margin(egui::Margin { left: 8.0, right: 8.0, top: 2.0, bottom: 0.0 })
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&menu.title)
                                        .size(theme::SIZE_BODY_LARGE)
                                        .strong()
                                        .color(TEXT),
                                )
                                .wrap(),
                            );
                        });
                    ui.separator();
                    let mut first = true;
                    for line in &lines {
                        match line {
                            None => {
                                ui.separator();
                            }
                            Some((label, hint, action)) => {
                                let resp = shell::menu_row(ui, *label, width, false, 26.0);
                                if first && focus_first {
                                    resp.request_focus();
                                }
                                first = false;
                                if resp.on_hover_text(*hint).clicked() {
                                    asked = Some(*action);
                                }
                            }
                        }
                    }
                    ui.separator();
                    if shell::menu_row(ui, "Close", width, false, 26.0)
                        .on_hover_text("Esc, or a click outside the menu, closes it too.")
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
        if focus_first {
            if let Some(m) = self.menu.as_mut() {
                m.from_keyboard = false;
            }
        }
        // A click anywhere else puts the menu away, as a menu does.
        let rect = area.response.rect;
        let outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && !i
                    .pointer
                    .interact_pos()
                    .map(|p| rect.contains(p))
                    .unwrap_or(false)
        });
        if outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if let Some(a) = asked {
            self.apply_menu_action(a, menu.target.clone());
            close = true;
        }
        if close {
            self.menu = None;
        }
    }

    /// Do what the menu was asked to do.
    fn apply_menu_action(&mut self, action: MenuAction, target: MenuTarget) {
        match (action, target) {
            (MenuAction::Play, MenuTarget::Track { id }) => {
                self.play_track(id, false, PlaySource::Search);
            }
            (MenuAction::PlayNext, MenuTarget::Track { id }) => {
                self.play_next(id, false);
            }
            (MenuAction::Enqueue, MenuTarget::Track { id }) => {
                let at = self.enqueue(id, false);
                self.queue_status = format!("Added to queue. (item {})", at + 1);
                self.status = "Added to queue.".to_string();
            }
            (MenuAction::SeeRelease, MenuTarget::Track { id }) => {
                let found = self
                    .cat
                    .tracks
                    .get(id)
                    .map(|t| (t.album_id, t.title.clone()));
                if let Some((album, title)) = found {
                    self.open_album_page(album);
                    self.status =
                        format!("see release — {} ({})", self.cat.album_title(album), title);
                }
            }
            (MenuAction::GoArtist, MenuTarget::Track { id }) => {
                if let Some(t) = self.cat.tracks.get(id) {
                    let artist = t.artist_id;
                    self.open_artist_page(artist);
                    self.status = format!("go to artist page — {}", self.cat.artist_name(artist));
                }
            }
            (MenuAction::SaveTrack, MenuTarget::Track { id }) => self.toggle_favourite(id),
            (MenuAction::Play, MenuTarget::Album { id }) => self.play_album(id),
            (MenuAction::Enqueue, MenuTarget::Album { id }) => {
                let ids = self.cat.album(id).track_ids.clone();
                let mut added = 0;
                for t in ids {
                    self.enqueue(t, false);
                    added += 1;
                }
                self.queue_status = format!("Added to queue. ({added} tracks of the release)");
            }
            (MenuAction::OpenAlbum, MenuTarget::Album { id }) => {
                self.open_album_page(id);
            }
            (MenuAction::GoArtistFromAlbum, MenuTarget::Album { id }) => {
                if let Some(a) = self.cat.albums.get(id) {
                    let artist = a.artist_id;
                    self.open_artist_page(artist);
                }
            }
            (MenuAction::RemoteOpen, MenuTarget::Remote { kind, id, album_id, title, artist, genre, cover, .. }) => {
                match kind {
                    Kind::Track => {
                        if !album_id.is_empty() {
                            self.highlight_track = Some(id);
                            self.open_album_qid(&album_id, None);
                        }
                    }
                    Kind::Album => self.open_album_qid(
                        &id,
                        Some(Candidate {
                            kind: Kind::Album,
                            id: id.clone(),
                            title: title.clone(),
                            artist: artist.clone(),
                            album: title,
                            album_id: id.clone(),
                            artist_id: String::new(),
                            label: String::new(),
                            genre,
                            year: 0,
                            duration_s: 0,
                            hires: false,
                            cover,
                            in_library: false,
                            library_id: None,
                            plays: 0,
                            group_pos: None,
                            top_pos: None,
                        }),
                    ),
                    Kind::Artist => {
                        let candidate = Candidate {
                            kind: Kind::Artist,
                            id: id.clone(),
                            title: title.clone(),
                            artist: title,
                            album: String::new(),
                            album_id: String::new(),
                            artist_id: id.clone(),
                            label: String::new(),
                            genre,
                            year: 0,
                            duration_s: 0,
                            hires: false,
                            cover,
                            in_library: false,
                            library_id: None,
                            plays: 0,
                            group_pos: None,
                            top_pos: None,
                        };
                        self.open_artist_qid(&id, Some(candidate));
                    }
                    Kind::Playlist => {}
                }
            }
            (MenuAction::RemoteExplain, _) => {
                self.status =
                    "A Qobuz playlist result is not filed; the account's own playlists are under Playlists."
                        .to_string();
            }
            (MenuAction::PlayArtist, MenuTarget::Artist { id }) => {
                let ids: Vec<usize> = self
                    .cat
                    .tracks
                    .iter()
                    .filter(|t| t.artist_id == id)
                    .map(|t| t.id)
                    .collect();
                if !ids.is_empty() {
                    let flags = vec![false; ids.len()];
                    self.set_queue(ids.clone(), flags);
                    self.queue_status = format!("{} tracks by this artist queued", ids.len());
                    self.play_track(ids[0], false, PlaySource::Library);
                }
            }
            (MenuAction::QueueArtist, MenuTarget::Artist { id }) => {
                let ids: Vec<usize> = self
                    .cat
                    .tracks
                    .iter()
                    .filter(|t| t.artist_id == id)
                    .map(|t| t.id)
                    .collect();
                for t in &ids {
                    self.enqueue(*t, false);
                }
                self.queue_status =
                    format!("Added to queue. ({} tracks by this artist)", ids.len());
            }
            (MenuAction::PlayPlaylist, MenuTarget::Playlist { id }) => {
                if let Some(p) = self.cat.playlists.get(id).cloned() {
                    if !p.track_ids.is_empty() {
                        let flags = vec![false; p.track_ids.len()];
                        self.set_queue(p.track_ids.clone(), flags);
                        self.play_track(p.track_ids[0], false, PlaySource::Library);
                    }
                }
            }
            (MenuAction::QueuePlaylist, MenuTarget::Playlist { id }) => {
                if let Some(p) = self.cat.playlists.get(id).cloned() {
                    for t in &p.track_ids {
                        self.enqueue(*t, false);
                    }
                    self.queue_status = format!("Added to queue. ({})", p.title);
                }
            }
            // An action asked of a target it does not belong to: nothing to do,
            // and nothing said, since the menu never offers that pair.
            _ => {}
        }
    }

    /// The live Qobuz search, on a leash.
    ///
    /// It is asked only when the box has been still for the throttle's debounce,
    /// only for a query of its minimum length, only once per query (a cached
    /// reply is answered from memory or disk and sends nothing) and never while
    /// another request is in flight. `force` is Enter or the button: the person
    /// asked on purpose, so the wait does not apply — the cache still does.
    fn poll_remote_search(&mut self, ctx: &egui::Context, now_ms: u64, force: bool) {
        self.poll_remote_worker(ctx);
        let q = self.query.trim().to_string();
        if q.is_empty() {
            return;
        }
        if force {
            self.search_throttle.submit(now_ms, &q);
        }
        let now_s = crate::plays::now_unix();
        let cached = self.lookup_cached_remote(&q, now_s);
        let cached_now = cached.is_some();
        if let Some(r) = cached {
            self.show_cached_remote(&q, r);
        }
        if self.search_throttle.is_in_flight() {
            return;
        }
        if let Some(q) = self
            .search_throttle
            .poll(now_ms, |qq| cached_now && qq == q)
        {
            self.start_remote_worker(ctx, &q);
        }
    }

    /// The box changed: record the edit for the shared throttle. Both text boxes
    /// call this, so typing in the top bar is debounced exactly like typing on
    /// the Search screen (the top bar used to skip the debounce entirely).
    fn on_query_edited(&mut self, now_ms: u64) {
        self.search_throttle.edited(now_ms, &self.query);
    }

    /// A reply from memory or the disk cache, if either holds a fresh one.
    fn lookup_cached_remote(&mut self, query: &str, now_s: u64) -> Option<qobuz::SearchResults> {
        if let Some((_, r)) = self.remote_cache.iter().find(|(k, _)| k == query) {
            return Some(r.clone());
        }
        let body = self.search_disk.get(query, now_s)?;
        let v: serde_json::Value = serde_json::from_str(&body).ok()?;
        Some(qobuz::SearchResults::from_json(query, &v))
    }

    fn show_cached_remote(&mut self, query: &str, r: qobuz::SearchResults) {
        if self
            .remote
            .as_ref()
            .map(|c| c.query != query)
            .unwrap_or(true)
        {
            self.remote_status = format!(
                "\"{query}\" — the same reply as before, kept here: Qobuz was not asked again"
            );
            self.remember_remote(query, r.clone());
            self.remote = Some(r);
            self.page_gen = self.page_gen.wrapping_add(1);
        }
    }

    /// One live `catalog/search` call on a worker thread. The reply is kept raw,
    /// so the disk cache hands the same JSON back to the same parser later; the
    /// worker repaints the window when it is done.
    fn start_remote_worker(&mut self, ctx: &egui::Context, q: &str) {
        let api = self.api();
        let query = q.to_string();
        let repaint = ctx.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.remote_rx = Some(rx);
        self.remember_search(q, "query", "", "search", 0);
        self.remote_status = format!("\"{q}\" — asking Qobuz…");
        std::thread::spawn(move || {
            let result = api
                .get(
                    "catalog/search",
                    &[("query", query.as_str()), ("limit", "20"), ("offset", "0")],
                )
                .and_then(|v| {
                    let body = serde_json::to_string(&v)
                        .map_err(|e| format!("catalog/search reply: {e}"))?;
                    Ok((qobuz::SearchResults::from_json(&query, &v), body))
                });
            let _ = tx.send((query, result));
            repaint.request_repaint();
        });
    }

    fn poll_remote_worker(&mut self, _ctx: &egui::Context) {
        let arrived = match &self.remote_rx {
            Some(rx) => match rx.try_recv() {
                Ok(v) => Some(Ok(v)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
            },
            None => None,
        };
        match arrived {
            Some(Ok((query, Ok((r, raw))))) => {
                self.remote_rx = None;
                self.search_disk.put(&query, &raw, crate::plays::now_unix());
                self.remember_remote(&query, r.clone());
                if self.query.trim() == query {
                    self.remote_status = format!(
                        "\"{query}\" — {} tracks, {} albums, {} artists, {} playlists, {} articles, {} top results · page {}..{} of {}",
                        r.tracks.len(),
                        r.albums.len(),
                        r.artists.len(),
                        r.playlists.len(),
                        r.stories.len(),
                        r.most_popular.len(),
                        r.offset,
                        r.offset + r.limit,
                        r.total
                    );
                    self.remote = Some(r);
                    self.page_gen = self.page_gen.wrapping_add(1);
                }
                self.search_throttle.finished();
            }
            Some(Ok((query, Err(e)))) => {
                self.remote_rx = None;
                self.remote_status = format!("\"{query}\" — catalog/search failed: {e}");
                self.search_throttle.finished();
            }
            Some(Err(())) => {
                self.remote_rx = None;
                self.remote_status = "the search worker stopped — type again to retry".to_string();
                self.search_throttle.finished();
            }
            None => {}
        }
    }

    /// Keep a live reply by query, oldest dropped first.
    fn remember_remote(&mut self, q: &str, r: qobuz::SearchResults) {
        self.remote_cache.retain(|(k, _)| k != q);
        self.remote_cache.push((q.to_string(), r));
        if self.remote_cache.len() > REMOTE_CACHE_QUERIES {
            self.remote_cache.remove(0);
        }
    }

    /// The live reply converted into the shared candidate record, with the
    /// Qobuz group position and `most_popular` position attached.
    fn remote_groups(&self) -> RemoteGroups {
        let Some(r) = &self.remote else {
            return RemoteGroups::default();
        };
        let mut top: std::collections::HashMap<(String, String), usize> =
            std::collections::HashMap::new();
        for (pos, m) in r.most_popular.iter().enumerate() {
            // Qobuz spells the group names in the plural here ("albums",
            // "tracks", "artists"); the singular is this app's own key.
            let kind = m.kind.to_lowercase();
            let kind = kind.trim_end_matches('s').to_string();
            top.insert((kind, m.id.clone()), pos);
        }
        let top_of = |kind: &str, id: &str| top.get(&(kind.to_string(), id.to_string())).copied();

        let tracks = r
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let library_id = self.cat.index_of_qobuz_track(&t.id);
                Candidate {
                    kind: Kind::Track,
                    id: t.id.clone(),
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    album: t.album.clone(),
                    album_id: t.album_id.clone(),
                    artist_id: t.artist_id.clone(),
                    label: t.label.clone(),
                    genre: t.genre.clone(),
                    year: t.year,
                    duration_s: t.duration_s,
                    hires: t.hires,
                    cover: t.cover.clone(),
                    in_library: library_id.is_some(),
                    library_id,
                    plays: library_id.map(|id| self.cat.tracks[id].plays).unwrap_or(0),
                    group_pos: Some(i),
                    top_pos: top_of("track", &t.id),
                }
            })
            .collect();
        let albums = r
            .albums
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let library_id = self.cat.albums.iter().position(|x| x.qobuz_id == a.id);
                Candidate {
                    kind: Kind::Album,
                    id: a.id.clone(),
                    title: a.title.clone(),
                    artist: a.artist.clone(),
                    album: a.title.clone(),
                    album_id: a.id.clone(),
                    artist_id: a.artist_id.clone(),
                    label: a.label.clone(),
                    genre: a.genre.clone(),
                    year: a.year,
                    duration_s: 0,
                    hires: a.hires,
                    cover: a.cover.clone(),
                    in_library: library_id.is_some(),
                    library_id,
                    plays: library_id.map(|id| self.cat.albums[id].plays).unwrap_or(0),
                    group_pos: Some(i),
                    top_pos: top_of("album", &a.id),
                }
            })
            .collect();
        let artists = r
            .artists
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let library_id = self.cat.artists.iter().position(|x| x.qobuz_id == a.id);
                Candidate {
                    kind: Kind::Artist,
                    id: a.id.clone(),
                    title: a.name.clone(),
                    artist: a.name.clone(),
                    album: String::new(),
                    album_id: String::new(),
                    artist_id: a.id.clone(),
                    label: String::new(),
                    genre: String::new(),
                    year: 0,
                    duration_s: 0,
                    hires: false,
                    cover: a.cover.clone(),
                    in_library: library_id.is_some(),
                    library_id,
                    plays: library_id.map(|id| self.cat.artists[id].plays).unwrap_or(0),
                    group_pos: Some(i),
                    top_pos: top_of("artist", &a.id),
                }
            })
            .collect();
        let playlists = r
            .playlists
            .iter()
            .enumerate()
            .map(|(i, p)| Candidate {
                kind: Kind::Playlist,
                id: p.id.clone(),
                title: p.title.clone(),
                artist: p.owner.clone(),
                album: String::new(),
                album_id: String::new(),
                artist_id: String::new(),
                label: String::new(),
                genre: String::new(),
                year: 0,
                duration_s: 0,
                hires: false,
                cover: p.cover.clone(),
                in_library: false,
                library_id: None,
                plays: 0,
                group_pos: Some(i),
                top_pos: top_of("playlist", &p.id),
            })
            .collect();
        // `most_popular` is the only group some results appear in.
        let top_candidates = r
            .most_popular
            .iter()
            .enumerate()
            .filter_map(|(pos, m)| {
                let kind = match m.kind.to_lowercase().trim_end_matches('s') {
                    "track" => Kind::Track,
                    "album" => Kind::Album,
                    "artist" => Kind::Artist,
                    "playlist" => Kind::Playlist,
                    _ => return None,
                };
                Some(Candidate {
                    kind,
                    id: m.id.clone(),
                    title: m.title.clone(),
                    artist: m.subtitle.clone(),
                    album: String::new(),
                    album_id: String::new(),
                    artist_id: String::new(),
                    label: String::new(),
                    genre: String::new(),
                    year: 0,
                    duration_s: 0,
                    hires: false,
                    cover: None,
                    in_library: false,
                    library_id: None,
                    plays: 0,
                    group_pos: None,
                    top_pos: Some(pos),
                })
            })
            .collect();
        RemoteGroups {
            tracks,
            albums,
            artists,
            playlists,
            stories: r
                .stories
                .iter()
                .map(|s| resonance_search::Story {
                    id: s.id.clone(),
                    title: s.title.clone(),
                    description: s.description.clone(),
                    authors: s.authors.clone(),
                    rubrics: s.rubrics.clone(),
                    image: s.image.clone(),
                    display_date: s.display_date.clone(),
                })
                .collect(),
            top: top_candidates,
        }
    }

    /// The local hits from the index converted into candidates the shared
    /// ranker can score beside the live reply.
    fn library_candidates(&self) -> Vec<Candidate> {
        let Some(cache) = &self.search_cache else {
            return Vec::new();
        };
        cache
            .hits
            .iter()
            .filter_map(|h| match h.kind {
                Kind::Track => {
                    let t = self.cat.tracks.get(h.id)?;
                    Some(Candidate {
                        kind: Kind::Track,
                        id: t.qobuz_id.clone(),
                        title: t.title.clone(),
                        artist: self.cat.artist_name(t.artist_id).to_string(),
                        album: self.cat.album_title(t.album_id).to_string(),
                        album_id: self
                            .cat
                            .albums
                            .get(t.album_id)
                            .map(|a| a.qobuz_id.clone())
                            .unwrap_or_default(),
                        artist_id: self
                            .cat
                            .artists
                            .get(t.artist_id)
                            .map(|a| a.qobuz_id.clone())
                            .unwrap_or_default(),
                        label: t.label.clone(),
                        genre: t.genre.clone(),
                        year: t.year,
                        duration_s: t.duration_s,
                        hires: t.hires,
                        cover: t.cover.clone(),
                        in_library: t.in_library,
                        library_id: Some(t.id),
                        plays: t.plays,
                        group_pos: None,
                        top_pos: None,
                    })
                }
                Kind::Album => {
                    let a = self.cat.albums.get(h.id)?;
                    Some(Candidate {
                        kind: Kind::Album,
                        id: a.qobuz_id.clone(),
                        title: a.title.clone(),
                        artist: self.cat.artist_name(a.artist_id).to_string(),
                        album: a.title.clone(),
                        album_id: a.qobuz_id.clone(),
                        artist_id: self
                            .cat
                            .artists
                            .get(a.artist_id)
                            .map(|x| x.qobuz_id.clone())
                            .unwrap_or_default(),
                        label: a.label.clone(),
                        genre: a.genre.clone(),
                        year: a.year,
                        duration_s: 0,
                        hires: a.hires,
                        cover: a.cover.clone(),
                        in_library: true,
                        library_id: Some(a.id),
                        plays: a.plays,
                        group_pos: None,
                        top_pos: None,
                    })
                }
                Kind::Artist => {
                    let a = self.cat.artists.get(h.id)?;
                    Some(Candidate {
                        kind: Kind::Artist,
                        id: a.qobuz_id.clone(),
                        title: a.name.clone(),
                        artist: a.name.clone(),
                        album: String::new(),
                        album_id: String::new(),
                        artist_id: a.qobuz_id.clone(),
                        label: String::new(),
                        genre: a.main_genre.clone(),
                        year: 0,
                        duration_s: 0,
                        hires: false,
                        cover: a.cover.clone(),
                        in_library: true,
                        library_id: Some(a.id),
                        plays: a.plays,
                        group_pos: None,
                        top_pos: None,
                    })
                }
                Kind::Playlist => {
                    let p = self.cat.playlists.get(h.id)?;
                    Some(Candidate {
                        kind: Kind::Playlist,
                        id: p.qobuz_id.clone(),
                        title: p.title.clone(),
                        artist: p.description.clone(),
                        album: String::new(),
                        album_id: String::new(),
                        artist_id: String::new(),
                        label: String::new(),
                        genre: p.tag.clone(),
                        year: 0,
                        duration_s: 0,
                        hires: false,
                        cover: p.cover.clone(),
                        in_library: true,
                        library_id: Some(p.id),
                        plays: 0,
                        group_pos: None,
                        top_pos: None,
                    })
                }
            })
            .collect()
    }

    /// The one results page, re-ranked only when its inputs change.
    fn refresh_search_page(&mut self) {
        let q = self.query.trim().to_string();
        if q.is_empty() {
            self.page_cache = None;
            return;
        }
        let search_gen = self.search_cache.as_ref().map(|c| c.rebuilds).unwrap_or(0);
        if let Some((cached_q, gen, index_gen, search_gen_cached, _)) = &self.page_cache {
            if cached_q == &q
                && *gen == self.page_gen
                && *index_gen == self.index_gen
                && *search_gen_cached == search_gen
            {
                return;
            }
        }
        let library = self.library_candidates();
        let remote = self.remote_groups();
        let page = resonance_search::rank(&q, &library, &remote);
        self.page_cache =
            Some((q, self.page_gen, self.index_gen, search_gen, page));
    }

    fn page(&self) -> Option<&RankPage> {
        self.page_cache.as_ref().map(|(_, _, _, _, p)| p)
    }

    /// Open a catalogue album, saving where the person was.
    /// When the release is unexpanded (0 loaded tracks) and has a Qobuz id
    /// while signed in, lazily fetches its tracks via `album/get` (through the
    /// shared 30d `qobuz/album` cache) so score-before-expand candidates open
    /// playable on click.
    pub fn open_album_page(&mut self, album: usize) {
        if self.qobuz.is_some() {
            if let Some(al) = self.cat.albums.get(album) {
                if al.track_ids.is_empty() && !al.qobuz_id.is_empty() {
                    let qid = al.qobuz_id.clone();
                    let title = al.title.clone();
                    let artist = self.cat.artist_name(al.artist_id).to_string();
                    let cover = al.cover.clone();
                    self.push_nav();
                    self.open_album = None;
                    self.open_artist = None;
                    self.remote_album_page = Some(RemoteAlbumPage {
                        qobuz_id: qid.clone(),
                        title,
                        artist,
                        cover,
                        loading: true,
                        error: String::new(),
                    });
                    self.remote_artist_page = None;
                    self.view = View::Discover;
                    self.start_album_fetch(&qid);
                    return;
                }
            }
        }
        self.push_nav();
        self.open_album = Some(album);
        self.open_artist = None;
        self.remote_album_page = None;
        self.remote_artist_page = None;
        self.view = View::Discover;
    }

    /// Open a catalogue artist, saving where the person was.
    pub fn open_artist_page(&mut self, artist: usize) {
        self.push_nav();
        self.open_album = None;
        self.open_artist = Some(artist);
        self.remote_album_page = None;
        self.remote_artist_page = None;
        self.view = View::Discover;
    }

    /// Whether an album or artist page is what the window shows now.
    fn page_open(&self) -> bool {
        self.view == View::Discover
            && (self.open_album.is_some()
                || self.open_artist.is_some()
                || self.remote_album_page.is_some()
                || self.remote_artist_page.is_some())
    }

    /// The side-bar entry lit now (`nav_highlight`).
    pub fn nav_view(&self) -> View {
        nav_highlight(self.view, self.page_open(), &self.nav)
    }

    /// Go to a screen from the side bar (or a button that does the same): the
    /// screen itself, with any album or artist page closed, so the screen
    /// chosen is the one drawn and lit. The Back trail is kept, as before; a
    /// release still loading is filed but not reopened, as after Back.
    pub fn choose_view(&mut self, view: View) {
        self.view = view;
        self.open_album = None;
        self.open_artist = None;
        self.remote_album_page = None;
        self.remote_artist_page = None;
    }

    fn push_nav(&mut self) {
        self.nav.push(NavEntry {
            view: self.view,
            album: self.open_album,
            artist: self.open_artist,
            remote_album: self.remote_album_page.clone(),
            remote_artist: self.remote_artist_page.clone(),
        });
        if self.nav.len() > 64 {
            self.nav.remove(0);
        }
    }

    /// One step back: the album, artist or screen that opened this page. The
    /// search query and its finished results are kept, so Back from an album
    /// returns to the same page rather than an empty box.
    pub fn go_back(&mut self) {
        if let Some(entry) = self.nav.pop() {
            self.view = entry.view;
            self.open_album = entry.album;
            self.open_artist = entry.artist;
            self.remote_album_page = entry.remote_album;
            self.remote_artist_page = entry.remote_artist;
            self.highlight_track = None;
        }
    }

    /// Open an album by its Qobuz id: the catalogue row when it is held, and the
    /// `album/get` worker when it is not.
    pub fn open_album_qid(&mut self, qid: &str, fallback: Option<Candidate>) {
        let q = self.query.trim().to_string();
        if !q.is_empty() {
            self.remember_search(&q, "query", "", "open", 0);
        }
        if let Some(i) = self
            .cat
            .albums
            .iter()
            .position(|a| a.qobuz_id == qid && !a.track_ids.is_empty())
        {
            self.open_album_page(i);
            return;
        }
        self.push_nav();
        self.open_album = None;
        self.open_artist = None;
        self.remote_album_page = Some(RemoteAlbumPage {
            qobuz_id: qid.to_string(),
            title: fallback
                .as_ref()
                .map(|c| c.title.clone())
                .unwrap_or_default(),
            artist: fallback
                .as_ref()
                .map(|c| c.artist.clone())
                .unwrap_or_default(),
            cover: fallback.and_then(|c| c.cover.clone()),
            loading: true,
            error: String::new(),
        });
        self.remote_artist_page = None;
        self.view = View::Discover;
        self.start_album_fetch(qid);
    }

    fn start_album_fetch(&mut self, qid: &str) {
        if self.album_rx.is_some() || qid.is_empty() {
            return;
        }
        let now_s = crate::plays::now_unix();
        if let Some(body) = self.album_disk.get(qid, now_s) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                self.apply_album_fetch(qid.to_string(), Ok(qobuz::album_tracks_from_reply(&v)));
                return;
            }
        }
        let api = self.api();
        let id = qid.to_string();
        let query = id.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.album_rx = Some(rx);
        std::thread::spawn(move || {
            let res = api.album_get(&id);
            let _ = tx.send((query, res));
        });
    }

    /// Open an artist by Qobuz id: the catalogue row when held, `artist/get`
    /// with its releases when not.
    pub fn open_artist_qid(&mut self, qid: &str, fallback: Option<Candidate>) {
        let q = self.query.trim().to_string();
        if !q.is_empty() {
            self.remember_search(&q, "query", "", "open", 0);
        }
        if let Some(i) = self.cat.artists.iter().position(|a| a.qobuz_id == qid) {
            self.open_artist_page(i);
            return;
        }
        self.push_nav();
        self.open_album = None;
        self.open_artist = None;
        self.remote_artist_page = Some(RemoteArtistPage {
            qobuz_id: qid.to_string(),
            name: fallback
                .as_ref()
                .map(|c| c.title.clone())
                .unwrap_or_default(),
            genre: fallback
                .as_ref()
                .map(|c| c.genre.clone())
                .unwrap_or_default(),
            cover: fallback.and_then(|c| c.cover.clone()),
            albums: Vec::new(),
            loading: true,
            error: String::new(),
        });
        self.remote_album_page = None;
        self.view = View::Discover;
        self.start_artist_fetch(qid);
    }

    fn start_artist_fetch(&mut self, qid: &str) {
        if self.artist_rx.is_some() || qid.is_empty() {
            return;
        }
        let now_s = crate::plays::now_unix();
        if let Some(body) = self.artist_disk.get(qid, now_s) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                self.apply_artist_fetch(qid.to_string(), Ok(v));
                return;
            }
        }
        let api = self.api();
        let id = qid.to_string();
        let query = id.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.artist_rx = Some(rx);
        std::thread::spawn(move || {
            let res = api.artist_get(&id);
            let _ = tx.send((query, res));
        });
    }

    /// Pick up the two page workers. A fetched album is merged into the
    /// catalogue as an `in_library = false` row — it was opened, so the person
    /// showed interest — and the page then opens the catalogue row like any other.
    fn poll_page_fetches(&mut self) {
        let album = match &self.album_rx {
            Some(rx) => match rx.try_recv() {
                Ok(v) => Some(Ok(v)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
            },
            None => None,
        };
        if let Some(arrived) = album {
            self.album_rx = None;
            match arrived {
                Ok((qid, Ok(v))) => {
                    let body = serde_json::to_string(&v).unwrap_or_default();
                    self.album_disk.put(&qid, &body, crate::plays::now_unix());
                    self.apply_album_fetch(qid, Ok(qobuz::album_tracks_from_reply(&v)));
                }
                Ok((qid, Err(e))) => self.fail_album_page(&qid, &e),
                Err(()) => {
                    if let Some(p) = &mut self.remote_album_page {
                        p.loading = false;
                        p.error = "the album worker stopped".to_string();
                    }
                }
            }
        }

        let artist = match &self.artist_rx {
            Some(rx) => match rx.try_recv() {
                Ok(v) => Some(Ok(v)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
            },
            None => None,
        };
        if let Some(arrived) = artist {
            self.artist_rx = None;
            match arrived {
                Ok((qid, Ok(v))) => {
                    let body = serde_json::to_string(&v).unwrap_or_default();
                    self.artist_disk.put(&qid, &body, crate::plays::now_unix());
                    self.apply_artist_fetch(qid, Ok(v));
                }
                Ok((qid, Err(e))) => self.fail_artist_page(&qid, &e),
                Err(()) => {
                    if let Some(p) = &mut self.remote_artist_page {
                        p.loading = false;
                        p.error = "the artist worker stopped".to_string();
                    }
                }
            }
        }
    }

    fn apply_album_fetch(&mut self, qid: String, tracks: Result<Vec<qobuz::RemoteTrack>, String>) {
        match tracks {
            Ok(mut tracks) => {
                if tracks.is_empty() {
                    self.fail_album_page(&qid, "Qobuz returned no tracks for this release");
                    return;
                }
                for t in tracks.iter_mut() {
                    if t.cover.is_none() {
                        t.cover = self
                            .remote_album_page
                            .as_ref()
                            .and_then(|p| p.cover.clone());
                    }
                }
                let added = self.cat.add_upstream_tracks(&tracks);
                if added > 0 {
                    self.rebuild_index();
                    self.rec = Recommender::with_settings(
                        &self.cat,
                        self.settings.tuning,
                        crate::rating_prefs::rating_settings(),
                    );
                    self.sync_recommender_signals();
                    self.page_gen = self.page_gen.wrapping_add(1);
                }
                // If the person pressed Back while the release was loading, the
                // tracks are still filed but the page they left is not reopened.
                let still_wanted = self
                    .remote_album_page
                    .as_ref()
                    .map(|p| p.qobuz_id == qid)
                    .unwrap_or(false);
                if let Some(i) = self.cat.albums.iter().position(|a| a.qobuz_id == qid) {
                    if still_wanted {
                        self.open_album = Some(i);
                        self.remote_album_page = None;
                        if let Some(want) = self.play_after_merge.take() {
                            if let Some(t) = self.cat.tracks.iter().find(|t| t.qobuz_id == want) {
                                let id = t.id;
                                self.play_track(id, false, PlaySource::Search);
                            }
                        }
                    }
                } else if still_wanted {
                    self.fail_album_page(
                        &qid,
                        "the reply did not name a release this app can open",
                    );
                }
                // A wish to play that went with a page the person left must
                // not start that track when another release lands later.
                let want = self.play_after_merge.clone();
                if !keep_play_after(want.as_deref(), still_wanted, |q| {
                    self.cat.tracks.iter().any(|t| t.qobuz_id == q)
                }) {
                    self.play_after_merge = None;
                }
            }
            Err(e) => self.fail_album_page(&qid, &e),
        }
    }

    fn fail_album_page(&mut self, _qid: &str, error: &str) {
        if let Some(p) = &mut self.remote_album_page {
            p.loading = false;
            p.error = format!("album/get failed: {error}");
        } else {
            self.status = format!("album/get failed: {error}");
        }
    }

    fn apply_artist_fetch(&mut self, _qid: String, v: Result<serde_json::Value, String>) {
        match v {
            Ok(v) => {
                let albums = qobuz::albums_in(&v, "albums");
                let name = qobuz::as_string(&v, "name").unwrap_or_default();
                if let Some(p) = &mut self.remote_artist_page {
                    p.loading = false;
                    p.error.clear();
                    // If the person left, the fetch still ran; the fields are only
                    // painted when the page is the one on screen.
                    if !name.is_empty() {
                        p.name = name;
                    }
                    p.albums = albums;
                    if p.cover.is_none() {
                        p.cover = qobuz::cover_url(&v);
                    }
                    if p.genre.is_empty() {
                        p.genre = v
                            .get("genre")
                            .and_then(|g| qobuz::as_string(g, "name"))
                            .unwrap_or_default();
                    }
                }
            }
            Err(e) => self.fail_artist_page("", &e),
        }
    }

    fn fail_artist_page(&mut self, _qid: &str, error: &str) {
        if let Some(p) = &mut self.remote_artist_page {
            p.loading = false;
            p.error = format!("artist/get failed: {error}");
        } else {
            self.status = format!("artist/get failed: {error}");
        }
    }

    /// The two clear-ups the person asked for, as the original's own storage
    /// screen words them: `settings_player_storage_delete_cache_warning_button`
    /// ("Clear cache") removes the temporary files and leaves everything else,
    /// and the wider one removes every cached copy while the sign-in stays.
    fn clear_song_cache(&mut self) {
        let (files, bytes) = crate::cache::clear_songs();
        self.storage_status = format!(
            "Clear cache — {files} song file(s) removed, {} freed. Your library copy and your sign-in were not touched.",
            crate::cache::human_bytes(bytes)
        );
        self.status = self.storage_status.clone();
    }

    fn clear_every_cache(&mut self) {
        let (files, bytes) = crate::cache::clear_all();
        self.remote_cache.clear();
        self.remote_asked.clear();
        self.search_disk.clear();
        self.album_disk.clear();
        self.artist_disk.clear();
        self.api_cache.clear_all();
        self.upstream_rows.clear();
        let uid = self
            .qobuz
            .as_ref()
            .and_then(|s| s.user_id.clone())
            .unwrap_or_default();
        crate::impressions::ImpressionStore::remove_for(&uid);
        self.impressions.clear();
        self.impressions.user_id = uid.clone();
        self.candidate_pool = crate::providers::CandidatePool::new(uid);
        self.metabrainz_rx = None;
        self.metabrainz_enriched_tracks.clear();
        self.metabrainz_enriched_artist_mbids.clear();
        self.metabrainz_last_trickle_s = None;
        self.metabrainz_status.clear();
        self.pending_discoveries = 0;
        self.topup_banner.clear();
        self.upstream_last = None;
        self.upstream_last_s = None;
        self.sync_recommender_signals();
        self.search_throttle.forget();
        self.storage_status = format!(
            "All cached data cleared — {files} file(s) removed, {} freed. The covers, the saved library copy and the played songs are gone; the Qobuz sign-in is kept, and the last library is still in memory until the next Refresh.",
            crate::cache::human_bytes(bytes)
        );
        self.status = self.storage_status.clone();
    }
}

// ---------------------------------------------------------------------------
// painting helpers
// ---------------------------------------------------------------------------

/// The search box's id, so `/` can jump to it from anywhere.
fn search_id() -> egui::Id {
    egui::Id::new("resonance-top-search")
}

/// A stable seed from a string (a Qobuz id), so remote covers keep the same
/// placeholder colour while they load.
fn seed_of(s: &str) -> usize {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    (h & 0x7fff_ffff) as usize
}

/// Draw a cover. When `remote` carries a Qobuz URL the decoded texture is used
/// as soon as it is ready — downloaded once, cached on disk and kept as a GPU
/// texture — and this generated accent art stands in until then (with a sheen
/// so a slow cover reads as "loading", not as "broken"). With no URL — a record
/// the API returned without one — the generated art is what is drawn.
fn art(
    ui: &mut egui::Ui,
    covers: &ArtworkCache,
    size: egui::Vec2,
    seed: usize,
    hires: bool,
    remote: Option<&str>,
) -> egui::Response {
    if let Some(url) = remote {
        if let Some(tex) = covers.remote(url) {
            return textured(ui, &tex, size, hires);
        }
    }
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let errored = remote.map(|u| covers.error(u).is_some()).unwrap_or(false);
    let (c1, c2) = seed_colors(seed);
    let p = ui.painter_at(rect);
    p.rect_filled(rect, egui::Rounding::same(6.0), c1);
    // two diagonal bands, enough variety to read as cover art without any image
    for (i, alpha) in [(0usize, 90u8), (1, 60)].iter() {
        let o = (i + 1) as f32 * (rect.width() * 0.28);
        let pts = vec![
            egui::pos2(rect.left() + o, rect.bottom()),
            egui::pos2(rect.left() + o + rect.height() * 0.75, rect.bottom()),
            egui::pos2(
                rect.left() + o + rect.height() * 0.75 + rect.width() * 0.35,
                rect.top(),
            ),
            egui::pos2(rect.left() + o + rect.width() * 0.35, rect.top()),
        ];
        p.add(egui::Shape::convex_polygon(
            pts,
            c2.gamma_multiply(*alpha as f32 / 255.0),
            egui::Stroke::NONE,
        ));
    }
    let h = hash_u64(seed as u64 * 7919);
    let cx = rect.left() + rect.width() * (0.2 + (h % 60) as f32 / 100.0);
    let cy = rect.top() + rect.height() * (0.2 + ((h >> 8) % 60) as f32 / 100.0);
    p.circle_filled(
        egui::pos2(cx, cy),
        rect.width() * 0.11,
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 26),
    );
    // A cover that is still downloading sweeps a faint highlight across the
    // placeholder, so a slow network never looks like a missing image.
    if remote.is_some() {
        let t = ui.ctx().input(|i| i.time) as f32;
        let sweep = (t * 0.7).fract();
        let band_w = rect.width() * 0.35;
        let x = rect.left() + sweep * (rect.width() + band_w) - band_w;
        let sheen = egui::Rect::from_min_max(
            egui::pos2(x, rect.top()),
            egui::pos2(x + band_w * 0.5, rect.bottom()),
        );
        p.rect_filled(
            sheen,
            egui::Rounding::ZERO,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 14),
        );
        ui.ctx().request_repaint();
    }
    p.rect_stroke(
        rect,
        egui::Rounding::same(6.0),
        egui::Stroke::new(1.0_f32, LINE),
    );
    if resp.hovered() {
        p.rect_stroke(
            rect,
            egui::Rounding::same(6.0),
            egui::Stroke::new(2.0_f32, ACCENT),
        );
    }
    // A cover that failed keeps the generated art, but says so quietly.
    if errored {
        p.rect_stroke(
            rect,
            egui::Rounding::same(6.0),
            egui::Stroke::new(1.0_f32, ACCENT_DIM),
        );
    }
    if hires && rect.width() >= 90.0 {
        hires_badge(&p, rect);
    }
    resp
}

/// A decoded cover drawn from its GPU texture, rounded to match the panels.
fn textured(
    ui: &mut egui::Ui,
    tex: &egui::TextureHandle,
    size: egui::Vec2,
    hires: bool,
) -> egui::Response {
    let resp = ui.add(
        egui::Image::from_texture(tex)
            .fit_to_exact_size(size)
            .rounding(egui::Rounding::same(6.0))
            .sense(egui::Sense::click()),
    );
    let rect = resp.rect;
    let p = ui.painter_at(rect);
    if resp.hovered() {
        p.rect_stroke(
            rect,
            egui::Rounding::same(6.0),
            egui::Stroke::new(2.0_f32, ACCENT),
        );
    }
    if hires && rect.width() >= 90.0 {
        hires_badge(&p, rect);
    }
    resp
}

fn hires_badge(p: &egui::Painter, rect: egui::Rect) {
    let badge = egui::Rect::from_min_size(
        rect.left_top() + egui::vec2(6.0, 6.0),
        egui::vec2(44.0, 16.0),
    );
    p.rect_filled(
        badge,
        egui::Rounding::same(3.0),
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 170),
    );
    p.text(
        badge.center(),
        egui::Align2::CENTER_CENTER,
        "HI-RES",
        egui::FontId::proportional(10.0),
        TEXT,
    );
}

/// The folder holding the three ready-to-copy programs, found by walking up
/// from wherever this copy was started (`…/app/target/release/resonance` →
/// `…/app/dist`). `None` when the program has been copied somewhere else
/// entirely, so the About screen says that instead of printing a wrong path.
fn dist_dir() -> Option<std::path::PathBuf> {
    let mut dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    for _ in 0..4 {
        let candidate = dir.join("dist");
        if candidate.is_dir() {
            return Some(candidate);
        }
        dir = dir.parent()?.to_path_buf();
    }
    None
}

fn apk_path() -> Option<std::path::PathBuf> {
    let mut dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    for _ in 0..5 {
        let candidate = dir
            .join("android")
            .join("app")
            .join("build")
            .join("outputs")
            .join("apk")
            .join("debug")
            .join("app-debug.apk");
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = dir.parent()?.to_path_buf();
    }
    None
}

/// A screen title, in the Playfair Display face the original uses for its
/// editorial headings.
fn heading(text: &str) -> egui::RichText {
    egui::RichText::new(text)
        .family(theme::display())
        .size(28.0)
        .color(TEXT)
}

/// What a row, or the player bar, is showing about one track. Three states, and
/// the third is the one the person asked for: an item that is being fetched
/// shows a mark of its own rather than the play icon, so "nothing is happening"
/// and "it is on its way" no longer look the same.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    /// Nothing is happening with this track: the plain triangle.
    Play,
    /// This is the track playing, and it is playing: two bars.
    Pause,
    /// This is the track being fetched: a turning arc.
    Buffering,
}

/// Draw one state mark, `size` points square, in `colour`.
pub fn state_mark(ui: &mut egui::Ui, size: f32, mark: Mark, colour: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    paint_state_mark(ui, rect, mark, colour);
}

/// [`state_mark`] painted into `rect` without taking a place of its own, for a
/// control that draws the mark on itself (`row_play_mark`): a widget of the
/// mark's own on top of the control would take the pointer from it.
pub fn paint_state_mark(ui: &egui::Ui, rect: egui::Rect, mark: Mark, colour: egui::Color32) {
    let size = rect.width().min(rect.height());
    let p = ui.painter_at(rect);
    let r = size * 0.28;
    let c = rect.center();
    match mark {
        Mark::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(c.x - r * 0.7, c.y - r),
                    egui::pos2(c.x - r * 0.7, c.y + r),
                    egui::pos2(c.x + r, c.y),
                ],
                colour,
                egui::Stroke::NONE,
            ));
        }
        Mark::Pause => {
            p.rect_filled(
                egui::Rect::from_center_size(
                    c + egui::vec2(-r * 0.5, 0.0),
                    egui::vec2(r * 0.45, r * 2.0),
                ),
                egui::Rounding::ZERO,
                colour,
            );
            p.rect_filled(
                egui::Rect::from_center_size(
                    c + egui::vec2(r * 0.5, 0.0),
                    egui::vec2(r * 0.45, r * 2.0),
                ),
                egui::Rounding::ZERO,
                colour,
            );
        }
        Mark::Buffering => spinner(ui, rect, colour),
    }
}

/// A turning arc — three quarters of a circle, turning with the clock the window
/// already counts, so a track being fetched is visibly *doing something*. Drawn
/// rather than loaded: a picture would have to be shipped, and this is four
/// points of arithmetic.
pub fn spinner(ui: &egui::Ui, rect: egui::Rect, colour: egui::Color32) {
    let centre = rect.center();
    let radius = (rect.width().min(rect.height()) * 0.5 - 1.5).max(3.0);
    let turns = ui.input(|i| i.time) as f32 * 1.4;
    let mut points = Vec::with_capacity(33);
    for i in 0..=32 {
        let a = turns + std::f32::consts::TAU * 0.75 * (i as f32 / 32.0);
        points.push(egui::pos2(
            centre.x + a.cos() * radius,
            centre.y + a.sin() * radius,
        ));
    }
    ui.painter_at(rect).add(egui::Shape::line(
        points,
        egui::Stroke::new(2.0_f32, colour),
    ));
}

/// Move one entry of a queue one place, up (`by = -1`) or down (`by = +1`), with
/// its "suggested" flag travelling beside it — the reorder the person asked a
/// queue to have. Pure over the two lists, so the rule can be pinned without a
/// window; answers whether anything moved.
pub fn move_queue_entry(
    queue: &mut Vec<usize>,
    flags: &mut Vec<bool>,
    index: usize,
    by: isize,
) -> bool {
    if queue.is_empty() || index >= queue.len() {
        return false;
    }
    let target = index as isize + by;
    if target < 0 || target as usize >= queue.len() {
        return false;
    }
    let target = target as usize;
    queue.swap(index, target);
    if index < flags.len() && target < flags.len() {
        flags.swap(index, target);
    }
    true
}

/// Take one entry out of a queue, and its flag with it. Pure for the same
/// reason.
pub fn remove_queue_entry(queue: &mut Vec<usize>, flags: &mut Vec<bool>, index: usize) -> bool {
    if index >= queue.len() {
        return false;
    }
    queue.remove(index);
    if index < flags.len() {
        flags.remove(index);
    }
    true
}

/// The places in a queue that come *after* the one playing: the rows the queue
/// page draws under the original's own word for them, "Upcoming"
/// (`player_queue_next_items`). With nothing playing, the whole queue is upcoming.
pub fn upcoming_positions(position: Option<usize>, len: usize) -> Vec<usize> {
    match position {
        Some(p) => ((p + 1)..len).collect(),
        None => (0..len).collect(),
    }
}

/// Whether a row should open its menu now, because the pointer has been held down
/// on it for `LONG_PRESS_S`. The phone's own gesture is a long press; with a mouse
/// the same thing is holding the button down, and a right-click opens the menu at
/// once. `started_at` is where the current press began (nothing while no button is
/// held), `still_down` says the pointer is still on this row. One line of
/// arithmetic, so it can be pinned without a window.
pub fn long_press_fires(started_at: Option<f64>, now: f64, still_down: bool) -> bool {
    match started_at {
        Some(t) => still_down && (now - t) >= LONG_PRESS_S,
        None => false,
    }
}

fn transport_button(ui: &mut egui::Ui, icon: &str, primary: bool) -> egui::Response {
    let size = if primary {
        egui::vec2(38.0, 38.0)
    } else {
        egui::vec2(30.0, 30.0)
    };
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    // What a screen reader announces for the button: the icon has no words.
    let name = match icon {
        "prev" => "Previous track",
        "next" => "Next track",
        "pause" => "Pause",
        "buffering" => "Buffering",
        _ => "Play",
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    let p = ui.painter_at(rect.expand(3.0));
    let lit = resp.hovered() || resp.has_focus();
    let bg = if primary {
        if lit {
            ACCENT.gamma_multiply(1.1)
        } else {
            ACCENT
        }
    } else if lit {
        // HOVER_FILL rather than PANEL_HI: the player bar itself is PANEL_HI,
        // so a PANEL_HI hover could not be seen there.
        theme::HOVER_FILL
    } else {
        egui::Color32::TRANSPARENT
    };
    if bg != egui::Color32::TRANSPARENT {
        p.circle_filled(rect.center(), size.x * 0.5, bg);
    }
    if resp.has_focus() {
        p.circle_stroke(rect.center(), size.x * 0.5 + 1.5, theme::FOCUS_RING);
    }
    let c = if primary { egui::Color32::WHITE } else { TEXT };
    let r = size.x * 0.22;
    match icon {
        "play" => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(rect.center().x - r * 0.7, rect.center().y - r),
                    egui::pos2(rect.center().x - r * 0.7, rect.center().y + r),
                    egui::pos2(rect.center().x + r, rect.center().y),
                ],
                c,
                egui::Stroke::NONE,
            ));
        }
        "pause" => {
            p.rect_filled(
                egui::Rect::from_center_size(
                    rect.center() + egui::vec2(-r * 0.5, 0.0),
                    egui::vec2(r * 0.45, r * 2.0),
                ),
                egui::Rounding::ZERO,
                c,
            );
            p.rect_filled(
                egui::Rect::from_center_size(
                    rect.center() + egui::vec2(r * 0.5, 0.0),
                    egui::vec2(r * 0.45, r * 2.0),
                ),
                egui::Rounding::ZERO,
                c,
            );
        }
        "next" => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(rect.center().x - r, rect.center().y - r),
                    egui::pos2(rect.center().x - r, rect.center().y + r),
                    egui::pos2(rect.center().x + r * 0.6, rect.center().y),
                ],
                c,
                egui::Stroke::NONE,
            ));
            p.rect_filled(
                egui::Rect::from_center_size(
                    rect.center() + egui::vec2(r * 0.85, 0.0),
                    egui::vec2(r * 0.35, r * 2.0),
                ),
                egui::Rounding::ZERO,
                c,
            );
        }
        "prev" => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(rect.center().x + r, rect.center().y - r),
                    egui::pos2(rect.center().x + r, rect.center().y + r),
                    egui::pos2(rect.center().x - r * 0.6, rect.center().y),
                ],
                c,
                egui::Stroke::NONE,
            ));
            p.rect_filled(
                egui::Rect::from_center_size(
                    rect.center() + egui::vec2(-r * 0.85, 0.0),
                    egui::vec2(r * 0.35, r * 2.0),
                ),
                egui::Rounding::ZERO,
                c,
            );
        }
        "buffering" => {
            // The mark the person asked for: an item that is being fetched shows
            // this instead of the play icon. A turning arc, while the transport
            // control draws it.
            let arc = egui::Rect::from_center_size(
                rect.center(),
                egui::vec2(size.x * 0.62, size.x * 0.62),
            );
            let centre = arc.center();
            let radius = (arc.width() * 0.5 - 1.0).max(3.0);
            let turns = ui.input(|i| i.time) as f32 * 1.6;
            let mut points = Vec::with_capacity(33);
            for i in 0..=32 {
                let a = turns + std::f32::consts::TAU * 0.75 * (i as f32 / 32.0);
                points.push(egui::pos2(
                    centre.x + a.cos() * radius,
                    centre.y + a.sin() * radius,
                ));
            }
            p.add(egui::Shape::line(points, egui::Stroke::new(2.5_f32, c)));
        }
        _ => {}
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Draw `text`, colouring the part that matches the query.
fn highlighted(
    ui: &mut egui::Ui,
    text: &str,
    query: &str,
    size: f32,
    base: egui::Color32,
) -> egui::Response {
    let q = query.trim().to_lowercase();
    let lower = text.to_lowercase();
    if q.is_empty() || !lower.contains(&q) {
        return ui.label(egui::RichText::new(text).size(size).color(base));
    }
    // Lower-casing can change a character's byte length (the Turkish dotted I,
    // for one), which would make an offset in `lower` slice `text` at a
    // non-boundary — the crash the person hit by typing "I" into the box. When
    // the two lengths differ, skip the inline highlight rather than guess.
    if lower.len() != text.len() {
        return ui.label(egui::RichText::new(text).size(size).color(base));
    }
    let mut parts: Vec<(bool, String)> = Vec::new();
    let mut rest = text;
    let mut lrest = lower.as_str();
    while let Some(i) = lrest.find(&q) {
        if i > 0 {
            parts.push((false, rest[..i].to_string()));
        }
        parts.push((true, rest[i..i + q.len()].to_string()));
        rest = &rest[i + q.len()..];
        lrest = &lrest[i + q.len()..];
    }
    if !rest.is_empty() {
        parts.push((false, rest.to_string()));
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (hit, s) in parts {
            let t = if hit {
                egui::RichText::new(s).size(size).color(theme::ACCENT_TEXT).strong()
            } else {
                egui::RichText::new(s).size(size).color(base)
            };
            ui.label(t);
        }
    })
    .response
}

/// A paragraph that wraps inside `max_w`, whatever a neighbouring horizontal
/// scroll area did to the available width.
fn wrapped(ui: &mut egui::Ui, text: &str, size: f32, color: egui::Color32, max_w: f32) {
    // A fixed width rather than only a maximum: inside a centred block the
    // outer layout hands each child the whole row, and a label that is merely
    // allowed to be narrower then wraps at the row width and overflows the
    // margin. Setting the width makes the block the size it is drawn at.
    let w = max_w.max(240.0).min(ui.available_width());
    ui.scope(|ui| {
        ui.set_width(w);
        ui.add(egui::Label::new(egui::RichText::new(text).size(size).color(color)).wrap());
    });
}

/// The colour of the little word in front of a release note: what kind of
/// change it was, at a glance.
fn change_colour(kind: ChangeKind) -> egui::Color32 {
    match kind {
        ChangeKind::New => theme::ACCENT_TEXT,
        ChangeKind::Better => egui::Color32::from_rgb(0x54, 0xC2, 0x7A),
        ChangeKind::Fix => egui::Color32::from_rgb(0xE0, 0xA8, 0x3E),
        ChangeKind::Note => TEXT_DIM,
    }
}

/// One release note: a coloured kind ("new", "better", "fixed") then the words,
/// the whole line wrapping inside `w` so a long note cannot run off the page.
/// `max_rows` 0 draws every line of the note (About); a short panel (the
/// update notice on Discover) passes a limit, and a note cut there ends in "…"
/// with its whole text on hover.
fn change_line(ui: &mut egui::Ui, kind: ChangeKind, text: &str, w: f32, max_rows: usize) {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = w.max(200.0);
    if max_rows > 0 {
        job.wrap.max_rows = max_rows;
        job.wrap.overflow_character = Some('…');
    }
    job.append(
        &format!("{:<16}", kind.label()),
        0.0,
        egui::TextFormat {
            font_id: egui::FontId::new(11.0, egui::FontFamily::Monospace),
            color: change_colour(kind),
            ..Default::default()
        },
    );
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: egui::FontId::new(12.0, egui::FontFamily::Proportional),
            color: TEXT_DIM,
            ..Default::default()
        },
    );
    let galley = ui.fonts(|f| f.layout_job(job));
    let elided = galley.elided;
    let resp = ui.add(egui::Label::new(galley).selectable(false));
    if elided {
        resp.on_hover_text(text);
    }
}

// ---------------------------------------------------------------------------
// Discover, For you and Quick pick: the small shared pieces of these screens
// ---------------------------------------------------------------------------

/// How a shelf lays out its cards: left to right, every card hanging from the
/// top of the row, so covers line up whatever the text under them.
fn shelf_layout() -> egui::Layout {
    egui::Layout::left_to_right(egui::Align::Min)
}

/// A shelf card's button: the small button's width, at a height a pointer
/// can hit (24 points instead of the text's own 16).
fn card_button(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(text).small().min_size(egui::vec2(0.0, 24.0)),
    )
}

/// A shelf card's longer line — the "why this" reason, "the release behind
/// this discovery · N tracks" — in full on up to two lines (one line hides the
/// track count and most of a reason), ending in "…" only past that, with the
/// whole text on hover. The block is always two lines
/// high so the buttons under it sit on one line across the shelf.
fn card_lines(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    let size = theme::SIZE_CAPTION;
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat {
            font_id: egui::FontId::proportional(size),
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: ui.available_width(),
        max_rows: 2,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    let galley = ui.fonts(|f| f.layout_job(job));
    let elided = galley.elided;
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), card_lines_height(ui)),
        egui::Sense::hover(),
    );
    ui.painter().galley(rect.left_top(), galley, color);
    if elided {
        resp.on_hover_text(text);
    }
}

/// The height `card_lines` takes, for a card that leaves the block out but
/// should keep its buttons level with its neighbours'.
fn card_lines_height(ui: &egui::Ui) -> f32 {
    ui.fonts(|f| f.row_height(&egui::FontId::proportional(theme::SIZE_CAPTION))) * 2.0 + 2.0
}

/// A note that stands where a shelf, the wheel or a list would be, when there
/// is nothing to put there yet: the one empty state (`shell::empty_state`)
/// with its text and, when there is one, the action its words point to.
/// Returns true when that action is pressed.
fn empty_note(ui: &mut egui::Ui, text: &str, action: Option<(&str, &str)>, maxw: f32) -> bool {
    let actions: Vec<(&str, &str)> = action.into_iter().collect();
    shell::empty_state(ui, shell::EmptyLook::default(), text, &actions, maxw).pressed() == Some(0)
}

/// The thin rule and the space above a section of a long page (For you,
/// Discover): one gap, one hairline, the same everywhere, so the page reads as
/// a stack of sections rather than one long column.
fn section_break(ui: &mut egui::Ui, maxw: f32) {
    ui.add_space(theme::GAP_SECTION);
    let w = maxw.min(ui.available_width()).max(0.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 1.0), egui::Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0_f32, LINE));
    ui.add_space(theme::GAP_L);
}

/// A section's explanatory line, under its title rather than squeezed beside
/// it: wrapped to the page, at caption size, in the dim text colour.
fn section_caption(ui: &mut egui::Ui, text: &str, maxw: f32) {
    wrapped(ui, text, theme::SIZE_CAPTION, TEXT_DIM, maxw);
}

/// The sections of the For you page, in page order, for the index under its
/// title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ForYouSection {
    QuickPick,
    Playlist,
    Mixes,
    Suggested,
    Albums,
    Mix,
    Why,
}

impl ForYouSection {
    const ALL: [ForYouSection; 7] = [
        ForYouSection::QuickPick,
        ForYouSection::Playlist,
        ForYouSection::Mixes,
        ForYouSection::Suggested,
        ForYouSection::Albums,
        ForYouSection::Mix,
        ForYouSection::Why,
    ];

    /// The section's title, as the page prints it.
    fn title(self) -> &'static str {
        match self {
            ForYouSection::QuickPick => "Quick pick",
            ForYouSection::Playlist => "For you playlist",
            ForYouSection::Mixes => "Your Qobuz mixes",
            ForYouSection::Suggested => "Suggested for you",
            ForYouSection::Albums => "Albums for you",
            ForYouSection::Mix => "Your mix",
            ForYouSection::Why => "Why this is not 'top 50 similar artists'",
        }
    }

    /// The shorter name the index shows.
    fn short(self) -> &'static str {
        match self {
            ForYouSection::Why => "How it works",
            other => other.title(),
        }
    }
}

/// Whether `section` is the one a pending index jump names; if so the jump is
/// used up, so the page scrolls there once and is then free again.
fn take_jump(pending: &mut Option<ForYouSection>, section: ForYouSection) -> bool {
    if *pending == Some(section) {
        *pending = None;
        true
    } else {
        false
    }
}

/// The For you playlist row's fixed parts — the number, the play mark, the
/// length, the two buttons, the gaps between them and the row's margin — in
/// points.
const PLAYLIST_FIXED_W: f32 = 262.0;

/// One column of a row: exactly `w` points wide whatever is drawn in it, so
/// the next column starts at the same x on every row.
fn fixed_cell(ui: &mut egui::Ui, w: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(w, 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(w);
            ui.set_max_width(w);
            add(ui);
        },
    );
}

/// The widths of the For you playlist's title column and its "artist —
/// release" column for a row `avail` points wide: what the fixed parts leave,
/// shared about 45 / 55, never under a readable floor and never wider than a
/// title needs.
fn playlist_columns(avail: f32) -> (f32, f32) {
    let rest = (avail - PLAYLIST_FIXED_W - 8.0).max(230.0);
    let title = (rest * 0.45).clamp(120.0, 260.0);
    let source = (rest - title).clamp(110.0, 300.0);
    (title, source)
}

/// The Settings → Sound output entry for "no output chosen".
const SOUND_OUTPUT_AUTOMATIC: &str = "Automatic — the sound server, else the system default";

/// What the Sound output list shows as chosen: Automatic, the chosen output's
/// name, or — when it is not listed now — its saved id, marked as such.
fn sound_output_label(outputs: &[crate::audio::OutputChoice], chosen: &str) -> String {
    if chosen.is_empty() {
        return SOUND_OUTPUT_AUTOMATIC.to_string();
    }
    match outputs.iter().find(|o| o.id == chosen) {
        Some(o) => o.label.clone(),
        None => format!("{chosen} (not connected)"),
    }
}

/// The line under the list when the chosen output is not there now.
fn sound_output_missing_note(outputs: &[crate::audio::OutputChoice], chosen: &str) -> Option<String> {
    if chosen.is_empty() || outputs.iter().any(|o| o.id == chosen) {
        return None;
    }
    Some(format!(
        "The chosen output ({chosen}) is not connected right now, so the music plays through the automatic choice until it is back."
    ))
}

#[cfg(test)]
mod sound_output_tests {
    use super::*;
    use crate::audio::OutputChoice;

    fn listed() -> Vec<OutputChoice> {
        vec![
            OutputChoice { id: "alsa:pipewire".into(), label: "PipeWire Sound Server [pipewire]".into() },
            OutputChoice { id: "alsa:hw:CARD=2,DEV=0".into(), label: "ALCS1200A Analog [hw:CARD=2,DEV=0]".into() },
        ]
    }

    /// The list shows what is chosen by name; nothing chosen reads as Automatic.
    #[test]
    fn the_sound_output_list_names_the_choice() {
        assert_eq!(sound_output_label(&listed(), ""), SOUND_OUTPUT_AUTOMATIC);
        assert_eq!(sound_output_label(&listed(), "alsa:hw:CARD=2,DEV=0"), "ALCS1200A Analog [hw:CARD=2,DEV=0]");
        // Chosen earlier but not listed now (a USB card unplugged): its id is
        // still shown, so the person sees what was chosen.
        assert_eq!(sound_output_label(&listed(), "alsa:hw:CARD=9,DEV=0"), "alsa:hw:CARD=9,DEV=0 (not connected)");
    }

    /// A chosen output that is not there now is said plainly, with what plays
    /// instead; Automatic and a listed output need no note.
    #[test]
    fn a_missing_sound_output_is_said_plainly() {
        assert_eq!(sound_output_missing_note(&listed(), ""), None);
        assert_eq!(sound_output_missing_note(&listed(), "alsa:pipewire"), None);
        let note = sound_output_missing_note(&listed(), "alsa:hw:CARD=9,DEV=0").unwrap();
        assert!(note.contains("not connected"), "{note}");
        assert!(note.contains("automatic"), "{note}");
    }
}

#[cfg(test)]
mod discover_ui_tests {
    use super::*;

    use crate::theme::contrast_ratio;

    /// WCAG 2.x contrast, checked on the two fixed points of the scale.
    #[test]
    fn contrast_ratio_follows_wcag() {
        let white = egui::Color32::WHITE;
        let black = egui::Color32::BLACK;
        assert!((contrast_ratio(white, black) - 21.0).abs() < 0.05);
        assert!((contrast_ratio(black, white) - 21.0).abs() < 0.05, "order does not matter");
        assert!((contrast_ratio(TEXT, TEXT) - 1.0).abs() < 1e-4);
    }

    /// The blue the shelves write small text in (the "stretch:" reasons, the
    /// library and Qobuz status lines) — the one `theme::ACCENT_TEXT` every
    /// screen uses now — reaches AA on every surface those lines sit on; the
    /// accent tokens themselves do not (≈4.0:1 on the page).
    #[test]
    fn accent_text_is_readable_on_every_surface() {
        assert!(contrast_ratio(ACCENT_DIM, BG) < 4.5, "the token got lighter — this helper may be moot");
        let c = theme::ACCENT_TEXT;
        for bg in [BG, PANEL, PANEL_HI, theme::HOVER_FILL] {
            let r = contrast_ratio(c, bg);
            assert!(r >= 4.5, "accent text at {r:.2}:1 on {bg:?}");
        }
        let [r, _, b, _] = c.to_array();
        assert!(b > r + 60, "accent text is no longer blue: {c:?}");
    }

    /// The shelves lay their cards out from the top: centred on the row, a card
    /// with one line less text would sit a few points lower than its
    /// neighbour, cover and all.
    #[test]
    fn shelf_cards_line_up_at_the_top() {
        let l = shelf_layout();
        assert_eq!(l.main_dir(), egui::Direction::LeftToRight);
        assert_eq!(l.vertical_align(), egui::Align::Min);
    }

    /// The For you playlist's columns: the title and the "artist — release"
    /// column share what the row has left after the fixed parts, never below a
    /// readable floor, and the whole row fits the 900×600 window's content
    /// width (about 640 points) without running under the scroll bar.
    #[test]
    fn playlist_columns_fit_the_narrow_window_and_cap_on_a_wide_one() {
        let narrow = 640.0;
        let (title, source) = playlist_columns(narrow);
        assert!(title >= 120.0 && source >= 110.0, "too narrow: {title} / {source}");
        assert!(
            PLAYLIST_FIXED_W + title + source <= narrow,
            "row is {} wide in {narrow}",
            PLAYLIST_FIXED_W + title + source
        );
        let (wt, ws) = playlist_columns(2400.0);
        assert!(wt <= 260.0 && ws <= 300.0, "columns grew without limit: {wt} / {ws}");
        let (mt, ms) = playlist_columns(1100.0);
        assert!(mt > title && ms > source, "a wider window gives the columns more room");
    }

    /// A jump from the For you section index is taken once, by the section it
    /// names, and is gone afterwards — the page is not pinned there.
    #[test]
    fn a_section_jump_is_taken_once_by_its_own_section() {
        let mut pending = Some(ForYouSection::Albums);
        assert!(!take_jump(&mut pending, ForYouSection::QuickPick));
        assert_eq!(pending, Some(ForYouSection::Albums));
        assert!(take_jump(&mut pending, ForYouSection::Albums));
        assert_eq!(pending, None);
        assert!(!take_jump(&mut pending, ForYouSection::Albums));
    }

    /// Every section of the For you page is in the index, each under the title
    /// the page itself gives it ("For you playlist" and "Your mix" are also
    /// feature markers, so the words cannot drift).
    #[test]
    fn the_for_you_index_names_every_section() {
        let titles: Vec<&str> = ForYouSection::ALL.iter().map(|s| s.title()).collect();
        assert_eq!(
            titles,
            [
                "Quick pick",
                "For you playlist",
                "Your Qobuz mixes",
                "Suggested for you",
                "Albums for you",
                "Your mix",
                "Why this is not 'top 50 similar artists'",
            ]
        );
    }
}

/// One line of a shelf card's text: clipped to the card's width, so a long
/// title, a long artist or a long "why this" note cannot spill into the card
/// drawn beside it.
fn card_line(ui: &mut egui::Ui, text: &str, size: f32, color: egui::Color32) {
    ui.add(
        egui::Label::new(egui::RichText::new(text).size(size).color(color))
            .truncate()
            .selectable(false),
    );
}

/// At most two of the library's error notes, length-capped, so a status line
/// stays readable — Qobuz's error envelopes are long.
fn notes_brief(lib: &qobuz::QobuzLibrary) -> String {
    let mut s = lib
        .notes
        .iter()
        .take(2)
        .cloned()
        .collect::<Vec<_>>()
        .join("; ");
    if lib.notes.len() > 2 {
        s.push_str(&format!("; +{} more", lib.notes.len() - 2));
    }
    if s.chars().count() > 240 {
        s = format!("{}…", s.chars().take(240).collect::<String>());
    }
    s
}

/// One row of a list on the Library, Playlists, album and artist screens: the
/// whole width of the list and a fixed height, so the place a click lands on is
/// the row and not only the few pixels of its title, and every row of a list
/// lines up. The row's own sense is registered before anything drawn on it, so a
/// button on the row (Play, Add to queue) keeps its click — egui gives a click
/// to the last widget registered under the pointer — and a click anywhere else
/// on the row, its text included, is the row's. A row that leads nowhere
/// (`clickable` false) still lights up under the pointer, so the person can see
/// which line a button belongs to. The caller sets the pointing-hand cursor on
/// rows a single click opens; rows that play on a double click keep the arrow,
/// since their single click does nothing.
fn list_row<R>(
    ui: &mut egui::Ui,
    id: egui::Id,
    height: f32,
    clickable: bool,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> (egui::Response, R) {
    list_row_filled(ui, id, height, clickable, None, add)
}

/// [`list_row`] with a fill of its own under the row (the track playing, the
/// track a search pointed at), drawn before the row's contents.
fn list_row_filled<R>(
    ui: &mut egui::Ui,
    id: egui::Id,
    height: f32,
    clickable: bool,
    fill: Option<egui::Color32>,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> (egui::Response, R) {
    let width = ui.available_width().min(LIST_MAX_W);
    let (_, rect) = ui.allocate_space(egui::vec2(width, height));
    let sense = if clickable {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let resp = ui.interact(rect, id, sense);
    if let Some(fill) = fill {
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(theme::RADIUS_SMALL), fill);
    }
    // `contains_pointer`, not `hovered`: over the row's own button the row is
    // not the hovered widget, and the line should not go dark under the
    // pointer just because it moved onto Play.
    if resp.contains_pointer() {
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(theme::RADIUS_SMALL), theme::HOVER_FILL);
    }
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(rect.shrink2(egui::vec2(theme::GAP_M, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.set_clip_rect(rect.intersect(ui.clip_rect()));
    let inner = add(&mut row);
    (resp, inner)
}

/// The note under a list that is cut at its first `shown` rows (the Library
/// screen draws at most 24 saved albums and 24 playlists), so a long account
/// does not look like a short one. `None` when everything is drawn.
fn shown_of(shown: usize, total: usize) -> Option<String> {
    (total > shown).then(|| format!("showing the first {shown} of {total}"))
}

/// The one main action of a page (Play album, Play their tracks): the shared
/// primary button (`shell::primary_button`), with a ▶ in front, a size up
/// from the buttons beside it and as high as they are, so the eye finds it
/// first.
fn page_primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    shell::primary_button_min(
        ui,
        &format!("▶  {text}"),
        theme::SIZE_LEAD,
        egui::vec2(0.0, 30.0),
    )
}

/// The page's other actions, at the same height as its primary one so the row
/// of buttons reads as one bar.
fn page_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_string()).size(theme::SIZE_LEAD))
        .min_size(egui::vec2(0.0, 30.0))
}

/// The widest a list row grows: `theme::LIST_MAX_W`, the one width every
/// list view ends at. In a wide window a row stretched to the full width
/// leaves its Play button a long way from the title it belongs to; at this
/// width the eye still travels from one to the other in one sweep.
const LIST_MAX_W: f32 = theme::LIST_MAX_W;

/// The two lines of a row's text (title above, details below), set closer
/// than the screen's own spacing so they read as one item.
fn row_lines(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        add(ui);
    });
}

/// A piece of a row's text: never selectable, so a click on it is the row's,
/// and cut with "…" where the row runs out of room (the full text shows on
/// hover), so a long title cannot push the row's buttons off the window.
fn row_text(ui: &mut egui::Ui, text: &str, size: f32, color: egui::Color32) -> egui::Response {
    ui.add(
        egui::Label::new(egui::RichText::new(text).size(size).color(color))
            .truncate()
            .selectable(false),
    )
}

#[cfg(test)]
mod list_row_tests {
    use super::*;

    /// What one click at `at` did, after a frame to lay the row out: whether the
    /// row took it (primary, secondary) and whether the row's button did.
    fn click_at(at: egui::Pos2, button: egui::PointerButton) -> (bool, bool, bool) {
        let ctx = egui::Context::default();
        let mut row_click = false;
        let mut row_secondary = false;
        let mut button_click = false;
        let frames = [
            vec![],
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            vec![egui::Event::PointerButton {
                pos: at,
                button,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for (n, events) in frames.into_iter().enumerate() {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 200.0),
                )),
                time: Some(n as f64 * 0.05),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::none())
                    .show(ctx, |ui| {
                        let (row, clicked) =
                            list_row(ui, egui::Id::new("row"), 40.0, true, |ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.set_min_width(0.0);
                                        let b = ui.button("Play").clicked();
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                row_text(ui, "A rather long title", 13.0, TEXT);
                                            },
                                        );
                                        b
                                    },
                                )
                                .inner
                            });
                        row_click |= row.clicked();
                        row_secondary |= row.secondary_clicked();
                        button_click |= clicked;
                    });
            });
        }
        (row_click, row_secondary, button_click)
    }

    /// The row's hit area is the whole row, its text included: a click on the
    /// title is a click on the row, not the start of a text selection.
    #[test]
    fn a_click_on_a_rows_text_or_its_empty_part_is_the_rows() {
        for x in [20.0, 300.0] {
            let (row, _, button) = click_at(egui::pos2(x, 20.0), egui::PointerButton::Primary);
            assert!(row, "a click at x={x} reaches the row");
            assert!(!button, "and not the button");
        }
    }

    /// A button on the row keeps its own click: Play on a row plays, it does not
    /// also open what the row opens.
    #[test]
    fn a_rows_button_keeps_its_own_click() {
        let (row, _, button) = click_at(egui::pos2(585.0, 20.0), egui::PointerButton::Primary);
        assert!(button, "the button took the click");
        assert!(!row, "the row did not");
    }

    /// A list cut at its first N says so, with the whole count; a list that fits
    /// says nothing.
    #[test]
    fn a_cut_list_says_how_much_of_it_is_shown() {
        assert_eq!(
            shown_of(24, 30).as_deref(),
            Some("showing the first 24 of 30")
        );
        assert_eq!(shown_of(24, 24), None);
        assert_eq!(shown_of(24, 8), None);
    }

    /// A right-click anywhere on the row is the row's, which is how its menu opens.
    #[test]
    fn a_right_click_on_a_row_is_the_rows() {
        let (_, secondary, _) = click_at(egui::pos2(20.0, 20.0), egui::PointerButton::Secondary);
        assert!(secondary);
    }
}

fn bar(ui: &mut egui::Ui, value: f32, max: f32, color: egui::Color32, x: f32) {
    let w = ui.available_width().min(x);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 6.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, egui::Rounding::same(3.0), PANEL_HI);
    let frac = if max <= 0.0 {
        0.0
    } else {
        (value / max).clamp(0.0, 1.0)
    };
    let mut r = rect;
    r.set_width(rect.width() * frac);
    p.rect_filled(r, egui::Rounding::same(3.0), color);
}

/// One labelled number on the Settings screen: the name on the left, a slider on
/// the right, and what the number does on the line under them (and on hover).
/// Every name column is one width (`account_ui::weight_columns`), so the
/// sliders start at the same x. Returns true the frame the person moves it, so
/// the caller can keep and apply the change.
fn tuning_slider(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    hover: &str,
) -> bool {
    tuning_row(ui, label, hover, |ui| {
        ui.add(egui::Slider::new(value, range).show_value(true))
    })
}

/// The integer form of `tuning_slider`, for the per-artist ceilings.
fn tuning_count(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut usize,
    range: std::ops::RangeInclusive<usize>,
    hover: &str,
) -> bool {
    tuning_row(ui, label, hover, |ui| {
        ui.add(egui::Slider::new(value, range).show_value(true))
    })
}

/// The row both of the above draw: a fixed-width name, the slider at the
/// width the card allows, and the explanation under them.
fn tuning_row(
    ui: &mut egui::Ui,
    label: &str,
    hover: &str,
    slider: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> bool {
    let full = ui.available_width();
    let (label_w, slider_w) = crate::account_ui::weight_columns(full);
    let changed = ui
        .horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(label_w, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(label_w);
                    ui.label(
                        egui::RichText::new(label)
                            .size(theme::SIZE_LEAD)
                            .color(TEXT),
                    )
                    .on_hover_text(hover);
                },
            );
            ui.spacing_mut().slider_width = slider_w;
            slider(ui).on_hover_text(hover)
        })
        .inner
        .changed();
    ui.scope(|ui| {
        ui.set_width(full);
        ui.add(
            egui::Label::new(
                egui::RichText::new(hover)
                    .size(crate::account_ui::HELP_SIZE)
                    .color(TEXT_DIM),
            )
            .wrap(),
        );
    });
    ui.add_space(theme::GAP_XS);
    changed
}

/// The shape of a shelf that has not arrived yet: cover blocks and two text
/// lines, with a light band drifting across them so the wait is visibly alive.
fn loading_skeleton(ui: &mut egui::Ui, rows: usize) {
    let block = egui::Color32::from_rgb(0x1b, 0x21, 0x2a);
    let shine = egui::Color32::from_rgb(0x25, 0x2d, 0x3a);
    let t = ui.input(|i| i.time) as f32;
    let width = ui.available_width().min(1050.0);
    for r in 0..rows {
        ui.horizontal(|ui| {
            let mut x = 0.0;
            while x + 220.0 <= width {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(210.0, 145.0), egui::Sense::hover());
                let p = ui.painter();
                p.rect_filled(rect, egui::Rounding::same(6.0), block);
                let sweep = ((t * 0.35 + (r as f32) * 0.21 + x / width) % 1.0) * 1.6 - 0.3;
                let band = rect.width() * 0.35;
                let bx = rect.left() + (rect.width() + band) * sweep - band;
                let band_rect = egui::Rect::from_min_max(
                    egui::pos2(bx.max(rect.left()), rect.top()),
                    egui::pos2((bx + band).min(rect.right()), rect.bottom()),
                );
                if band_rect.width() > 1.0 {
                    p.rect_filled(band_rect, egui::Rounding::same(6.0), shine);
                }
                x += 222.0;
            }
        });
        ui.add_space(8.0);
        let (r1, _) = ui.allocate_exact_size(egui::vec2(180.0, 10.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(r1, egui::Rounding::same(4.0), block);
        ui.add_space(4.0);
        let (r2, _) = ui.allocate_exact_size(egui::vec2(120.0, 8.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(r2, egui::Rounding::same(4.0), block);
        ui.add_space(18.0);
    }
}

impl eframe::App for ResonanceApp {
    /// The window is closing: the play that is running ends here too, so the
    /// last play of every session gets its outcome line (`end_listen`) instead
    /// of being restored next start as an unjudged half-weight liking — a
    /// track skipped just before closing would otherwise count *for* its
    /// artist and genre (review of 2026-12-14).
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.end_listen();
    }

    /// A sample-library screenshot runs on a pinned clock with no pointer, so
    /// it draws the same pixels every time (`crate::fixture::pin_input`).
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if crate::fixture::is_active() && self.screenshot.is_some() {
            crate::fixture::pin_input(self.frame_count, raw_input);
        }
        // While "Clear queue?" (or "Delete template …?") is open, Tab and the
        // arrows move between its two buttons only, never into the page under
        // it.
        self.queue_clear_keys = if self.question_open() {
            take_queue_clear_keys(raw_input)
        } else {
            Vec::new()
        };
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame_count += 1;
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        self.advance(dt);
        // The time-of-day signal: re-rank when the local hour turns (looked at
        // once a minute at most).
        self.check_hour();
        // A browser sign-in in progress is checked every frame; it is a
        // non-blocking peek at the loopback listener.
        self.poll_signin();
        // And a sign-in address the system opened this program with — a browser
        // handing the registered link back to the window that is already open.
        // Also a non-blocking peek, on its own port.
        self.poll_handoff();
        // The account's library is read on a worker thread; this only takes
        // whatever that worker finished, so drawing is never blocked on a call.
        self.poll_library();
        // Upstream candidates (album/suggest) arrive the same way.
        self.poll_upstream();
        // Low-rate MetaBrainz background trickle (zero startup burst; periodic
        // 30-minute cadence; 100% disabled under `--fixture` or when toggled off).
        self.poll_metabrainz();
        self.maybe_start_metabrainz_trickle(crate::plays::now_unix());
        // The search worker and the album/artist page workers are picked up
        // here, so no frame ever waits on the network.
        self.poll_page_fetches();
        let now_ms = (ctx.input(|i| i.time) * 1000.0) as u64;
        self.poll_remote_search(ctx, now_ms, false);
        // Whatever the audio side last said — the quality it is playing at, or
        // why there is no sound — takes the status line.
        let audio_msg = self.audio.take_status();
        if !audio_msg.is_empty() {
            self.status = audio_msg;
        }
        // Upload whatever covers the workers finished since the last frame.
        self.covers.pump(ctx);
        // `/` jumps to the search box from anywhere; Esc leaves it. Both are
        // ignored while another text field owns the keyboard.
        if ctx.input(|i| i.key_pressed(egui::Key::Slash))
            && !ctx.wants_keyboard_input()
            && !self.question_open()
        {
            ctx.memory_mut(|m| m.request_focus(search_id()));
            self.view = View::Search;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.memory_mut(|m| m.surrender_focus(search_id()));
        }
        // Ask for the next frame only when something is really moving: the
        // playhead, a worker the window is waiting on, a sign-in the browser is
        // still finishing, a cover still arriving, or a screenshot run that
        // counts frames. Asking for a repaint on every frame made the window
        // redraw at the display's own rate — two hundred times a second on a
        // fast monitor — whether or not anything on it had changed, and every
        // screen body (the search screen's included) ran on each of those
        // frames.
        let moving = self.screenshot.is_some()
            || self.playing
            || self.lib_state == LibState::Loading
            || self.upstream_rx.is_some()
            || self.pending.is_some()
            || self.remote_rx.is_some()
            || self.album_rx.is_some()
            || self.artist_rx.is_some()
            || self.search_throttle.is_in_flight()
            || self.search_throttle.has_pending()
            || self.covers.pending() > 0;
        if moving {
            ctx.request_repaint();
        }
        // A pending debounce is a timed wake, not a full-rate repaint: ask for
        // exactly the remaining wait, so the query is sent when it settles even
        // if the person stops moving the mouse.
        if !self.search_throttle.is_in_flight() {
            if let Some(wait) = self.search_throttle.wait_ms(now_ms) {
                ctx.request_repaint_after(std::time::Duration::from_millis(wait));
            }
        }
        // The hand-off port is only looked at while a frame is drawn, so the
        // window wakes twice a second to catch a sign-in address a browser is
        // handing back. Half a second is not visible to a person and costs
        // nothing like a full-rate repaint.
        if self.handoff.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }

        // The sample library (`--fixture`) holds the first frames until its
        // account has loaded, then sets its scene up once.
        if crate::fixture::hold(self, ctx) {
            return;
        }

        // Screenshot mode: draw, then ask for a capture, then save and quit.
        if self.screenshot.is_some() && !self.screenshot_saved {
            self.maybe_capture(ctx);
        }

        // The About screen explains the build itself, so it is drawn before the
        // sign-in gate: the reader who is unsure what got built has no account
        // yet by definition.
        if self.view == View::About {
            self.about(ctx);
            return;
        }

        // The engine's own settings, too, are drawn before the gate: they are
        // about how the app behaves, not about the Qobuz account, so they must be
        // reachable and shareable with nobody signed in.
        if self.view == View::Settings {
            self.settings_screen(ctx);
            // And "Delete template …?" over it, while it is asked.
            let keys = std::mem::take(&mut self.queue_clear_keys);
            self.template_delete_question(ctx, &keys);
            return;
        }

        // The gate. The app is a Qobuz client with no data of its own, so with
        // no account signed in there is nothing to show: every shelf, result
        // and stream URL comes from the account. Sign in first.
        if self.qobuz.is_none() {
            self.gate(ctx);
            return;
        }
        // Signed in — read the account's library once, on a worker thread.
        if self.lib_state == LibState::Idle {
            self.start_library_load();
        }

        // Space plays and pauses, as in every music player — unless it already
        // means something: a space typed into a text field, a press of the
        // control that has the focus, or an open row menu.
        if ctx.input(|i| i.key_pressed(egui::Key::Space))
            && shell::space_toggles_play(
                ctx.wants_keyboard_input(),
                ctx.memory(|m| m.focused().is_some()),
                self.menu.is_some() || self.question_open(),
            )
        {
            self.toggle_play();
        }

        self.top_bar(ctx);
        self.player_bar(ctx);
        self.side_bar(ctx);
        egui::CentralPanel::default().show(ctx, |ui| match self.view {
            View::Discover => self.discover(ui),
            View::Search => self.search_screen(ui),
            View::ForYou => self.for_you(ui),
            View::QuickPick => self.quick_pick_screen(ui),
            View::Queue => self.queue_screen(ui),
            View::Library => self.library(ui),
            View::Playlists => self.playlists(ui),
            View::Account => self.account(ui),
            View::Settings => self.settings_body(ui),
            View::About => self.about_body(ui),
        });
        // The open row menu last, so it is drawn over the screen that opened it
        // and can be acted on in the same frame.
        self.row_menu(ctx);
        // And "Clear queue?" (or "Delete template …?") over everything, while
        // it is asked.
        self.queue_clear_question(ctx);
    }
}

impl ResonanceApp {
    /// Whether a worker the window waits on is still running — the library
    /// read, the upstream pull, the live search (or its debounce), an album or
    /// artist page, or a cover. The sample library's screenshots wait for this
    /// to be false (`crate::fixture`).
    pub fn workers_busy(&self) -> bool {
        self.lib_state == LibState::Loading
            || self.upstream_rx.is_some()
            || self.remote_rx.is_some()
            || self.album_rx.is_some()
            || self.artist_rx.is_some()
            || self.search_throttle.is_in_flight()
            || self.search_throttle.has_pending()
            || self.covers.pending() > 0
    }

    /// The screenshot path: ask for a capture on the chosen frame, composite the
    /// image over the app background and write it out.
    fn maybe_capture(&mut self, ctx: &egui::Context) {
        // Draw about 120 frames, then ask for the picture. If the library is
        // still being read (a first run with no saved copy), keep drawing for a
        // few more seconds so the shot shows the app rather than its loading
        // state — then take it either way, so a shot is never withheld.
        let loaded = self.lib_state != LibState::Loading;
        let elapsed = ctx.input(|i| i.time);
        let waited_enough = elapsed >= 8.0;
        // A sample-library run decides for itself: its scene set up and
        // everything settled (`crate::fixture::capture_ready`).
        let ready = match crate::fixture::capture_ready(self) {
            Some(ready) => ready,
            None => self.frame_count >= self.screenshot_frame && (loaded || waited_enough),
        };
        if ready && !self.screenshot_asked {
            self.screenshot_asked = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            if let Some(path) = self.screenshot.clone() {
                let (w, h) = (img.width(), img.height());
                eprintln!(
                    "screenshot: image {}x{}, screen_rect {:?}, ppp {}, available {:?}",
                    w,
                    h,
                    ctx.screen_rect(),
                    ctx.pixels_per_point(),
                    ctx.available_rect()
                );
                let mut buf = Vec::with_capacity(w * h * 3);
                for px in img.pixels.iter() {
                    let [r, g, b, a] = px.to_array();
                    // composite over the app background so the file is never blank
                    let a = a as f32 / 255.0;
                    let bg = [0x0Eu8, 0x11, 0x16];
                    buf.push((r as f32 * a + bg[0] as f32 * (1.0 - a)) as u8);
                    buf.push((g as f32 * a + bg[1] as f32 * (1.0 - a)) as u8);
                    buf.push((b as f32 * a + bg[2] as f32 * (1.0 - a)) as u8);
                }
                match image::RgbImage::from_raw(w as u32, h as u32, buf) {
                    Some(im) => match im.save(&path) {
                        Ok(()) => {
                            self.status = format!("saved {w}x{h} to {path}");
                            self.screenshot_saved = true;
                        }
                        Err(e) => {
                            eprintln!("could not save screenshot: {e}");
                            self.screenshot_saved = true;
                        }
                    },
                    None => {
                        eprintln!("could not build image buffer");
                        self.screenshot_saved = true;
                    }
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

impl ResonanceApp {
    /// Read the account's library on a worker thread, so no screen ever blocks
    /// on a Qobuz call. `poll_library` picks the result up.
    pub fn start_library_load(&mut self) {
        if self.lib_state == LibState::Loading || self.qobuz.is_none() {
            return;
        }
        self.lib_state = LibState::Loading;
        self.library_status = "reading your Qobuz library…".to_string();
        let api = self.api();
        let cache = self.api_cache.clone();
        let now_s = crate::plays::now_unix();
        let (tx, rx) = std::sync::mpsc::channel();
        self.lib_rx = Some(rx);
        std::thread::spawn(move || {
            let lib = qobuz::QobuzLibrary::load_with_cache(&api, &cache, now_s);
            let _ = tx.send(lib);
        });
    }

    /// Drop the library and read the account again (the Refresh button).
    pub fn reload_library(&mut self) {
        if self.lib_state == LibState::Loading {
            return;
        }
        self.library = qobuz::QobuzLibrary::default();
        self.lib_state = LibState::Idle;
        self.start_library_load();
    }

    fn poll_library(&mut self) {
        let arrived = match &self.lib_rx {
            Some(rx) => match rx.try_recv() {
                Ok(lib) => Some(Ok(lib)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                // the worker died before it could send anything
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
            },
            None => None,
        };
        match arrived {
            Some(Ok(lib)) => {
                self.lib_rx = None;
                self.apply_library(lib);
            }
            Some(Err(())) => {
                self.lib_rx = None;
                self.lib_state = LibState::Idle;
                self.library_status =
                    "the library worker stopped — press Refresh from Qobuz to try again"
                        .to_string();
            }
            None => {}
        }
    }

    /// Rebuild the search index from the catalogue, and mark any cached result
    /// list stale so the next frame's search is built from the new index.
    fn rebuild_index(&mut self) {
        self.index = crate::search::build_index(&self.cat);
        self.index_gen = self.index_gen.wrapping_add(1);
    }

    /// The search screen's list, rebuilt when — and only when — an input it
    /// depends on changed: the query, the sort, the kind filter, the genre
    /// filter, or the index itself.
    ///
    /// This is the fix for "the list is being rebuilt 200 times a second". The
    /// window is redrawn at the display's own rate (200 Hz monitors are
    /// ordinary), so this screen's body runs on every frame; the search pass
    /// itself now runs once per change instead of once per frame. Unit-tested by
    /// `catalog::tests::the_result_list_is_built_once_however_many_frames_are_drawn`.
    fn refresh_search(&mut self) {
        let previous = self.search_cache.take();
        let before = previous.as_ref().map(|c| c.rebuilds).unwrap_or(0);
        let cache = SearchCache::refreshed(
            previous,
            &self.index,
            &self.cat,
            &self.query,
            self.sort,
            self.kind_filter,
            self.genre_filter.as_deref(),
            self.index_gen,
        );
        // The facet chips follow the list, so they are only replaced when the
        // list was actually rebuilt: the genre dimension and the author one.
        if cache.as_ref().map(|c| c.rebuilds).unwrap_or(0) != before {
            if let Some(c) = &cache {
                self.genre_chips = c.by_genre.clone();
                self.author_chips = c.by_author.clone();
            }
        }
        self.search_cache = cache;
    }

    /// The library arrived: the catalogue, the search index and the suggestion
    /// engine are all rebuilt from it, and the profile is seeded with what the
    /// account holds. Everything on every screen comes from this point.
    fn apply_library(&mut self, lib: qobuz::QobuzLibrary) {
        // The play running on the old catalogue ends here (its outcome line is
        // saved, so the restore below reads it back).
        self.end_listen();
        let now_s = crate::plays::now_unix();
        if let Some(uid) = self.qobuz.as_ref().and_then(|s| s.user_id.clone()) {
            if self.impressions.user_id != uid {
                self.impressions = crate::impressions::ImpressionStore::load(&uid, now_s);
            }
            if self.candidate_pool.user_id != uid {
                if let Some(pool) = crate::providers::CandidatePool::load(&uid, now_s) {
                    self.upstream_rows = pool.remote_tracks();
                    self.metabrainz_enriched_tracks = pool.enriched_track_ids.clone();
                    self.metabrainz_enriched_artist_mbids = pool.enriched_artist_mbids.clone();
                    self.candidate_pool = pool;
                } else {
                    self.candidate_pool = crate::providers::CandidatePool::new(&uid);
                }
            }
        }
        self.library = lib;
        self.cat = Catalog::from_qobuz_with_genres(
            &self.library,
            &self.candidate_pool.genre_parents,
        );
        // The upstream records this session or persistent candidate pool already
        // pulled go back in before anything is ranked or restored, so a re-read
        // library neither loses them nor drops the plays made of them.
        if !self.upstream_rows.is_empty() {
            self.cat.add_upstream_tracks_with_genres(
                &self.upstream_rows,
                &self.candidate_pool.genre_parents,
            );
        }
        let pooled_albums = self.candidate_pool.remote_albums();
        if !pooled_albums.is_empty() {
            self.cat.add_upstream_albums_with_genres(
                &pooled_albums,
                &self.candidate_pool.genre_parents,
            );
        }
        self.rebuild_index();
        self.rec = Recommender::with_settings(
            &self.cat,
            self.settings.tuning,
            crate::rating_prefs::rating_settings(),
        );
        self.sync_recommender_signals();
        // Nothing already queued or played survives: those ids belong to the
        // previous catalogue.
        self.favourites.clear();
        self.queue.clear();
        self.queue_suggested.clear();
        self.now_playing = None;
        self.playing = false;
        self.audio.stop();
        self.position_s = 0.0;
        self.open_album = None;
        self.history = self.seed_history_from_library();
        self.restore_saved_plays();
        self.lib_state = LibState::Ready;
        self.library_status = if self.library.is_empty() {
            let why = if self.library.notes.is_empty() {
                "is anything saved on the account?".to_string()
            } else {
                notes_brief(&self.library)
            };
            format!("your Qobuz library came back empty — {why}")
        } else {
            let mut s = format!("loaded {} from your Qobuz account", self.library.summary());
            if !self.library.notes.is_empty() {
                s.push_str(&format!(" · {}", notes_brief(&self.library)));
            }
            s
        };
        self.refresh_suggestions();
        // Keep a copy for the next start, so the window has something to draw
        // while the same four calls run again.
        if let Some(uid) = self.qobuz.as_ref().and_then(|s| s.user_id.clone()) {
            qobuz::save_library_cache(&uid, &self.library);
        }
        // ...and schedule a budgeted background top-up only if unshown fresh
        // candidates are below threshold or the pool is stale (>6h).
        self.maybe_start_background_topup(crate::plays::now_unix());
    }

    /// Check whether unshown fresh candidates are below floor or stale (>6h)
    /// and — respecting single-flight and `UPSTREAM_MIN_GAP_S` (45 s) — launch
    /// a budgeted background top-up without blocking or yanking the UI.
    pub fn maybe_start_background_topup(&mut self, now_s: u64) -> bool {
        if self.qobuz.is_none() || self.cat.is_empty() {
            return false;
        }
        let owned_albums: std::collections::HashSet<String> =
            self.library.albums.iter().map(|a| a.id.clone()).collect();
        let (unshown_tracks, unshown_albums) = self.impressions.count_unshown_upstream(
            &self.cat,
            &owned_albums,
            self.settings.tuning.include_eps_in_albums,
            now_s,
        );
        let last_pull_age_s = if self.candidate_pool.updated_at_s > 0 {
            Some(now_s.saturating_sub(self.candidate_pool.updated_at_s))
        } else {
            None
        };
        let since_last_attempt_s = self
            .upstream_last_s
            .map(|prev| now_s.saturating_sub(prev))
            .or_else(|| self.upstream_last.map(|t| t.elapsed().as_secs()));
        if !should_background_topup(
            unshown_tracks,
            unshown_albums,
            last_pull_age_s,
            since_last_attempt_s,
            self.upstream_rx.is_some(),
        ) {
            return false;
        }
        self.start_upstream_fetch(now_s)
    }

    /// Ask Qobuz for candidate records *outside* the account's library, seeded
    /// by what the account actually plays, on a worker thread. `poll_upstream`
    /// takes the result quietly without yanking the screen.
    pub fn start_upstream_fetch(&mut self, now_s: u64) -> bool {
        if self.upstream_rx.is_some() || self.qobuz.is_none() || self.cat.is_empty() {
            return false;
        }
        let since = self
            .upstream_last_s
            .map(|prev| now_s.saturating_sub(prev))
            .or_else(|| self.upstream_last.map(|t| t.elapsed().as_secs()));
        if let Some(waited) = since {
            if waited < UPSTREAM_MIN_GAP_S {
                return false;
            }
        }
        // The seed lists are built from the account's own plays and then cut to
        // the original's own shape by `taste::radio_seed_plan` (`Lthc;->k`:
        // at most twenty album-kind and twenty artist-kind seeds).
        //
        // Which records to ask about (2026-12-20): a fresh seeded draw over the
        // history on every pull (`resonance_taste::upstream_seed_order`),
        // leaning on recent plays and on plays made around this hour, so each
        // pull reaches other music instead of the same twenty newest records.
        let pull_seed = if self.variety_salt == 0 { 0 } else { fresh_salt() };
        let profile = self.profile();
        let seeds = crate::providers::qobuz::build_seed_snapshot(
            &self.library,
            &self.cat,
            &profile,
            &self.history,
            &std::collections::HashSet::new(),
            self.now_hour,
            pull_seed,
        );
        if seeds.album_seeds.is_empty()
            && seeds.artist_seeds.is_empty()
            && seeds.niche_label_seeds.is_empty()
        {
            return false;
        }
        self.upstream_last = Some(std::time::Instant::now());
        self.upstream_last_s = Some(now_s);
        self.upstream_status = format!(
            "topping up discoveries in the background ({} albums, {} artists, {} labels)…",
            seeds.album_seeds.len().min(crate::providers::qobuz::SUGGEST_SEEDS_PER_PULL),
            seeds.artist_seeds.len().min(crate::providers::qobuz::SIMILAR_SEEDS_PER_PULL),
            seeds.niche_label_seeds.len().min(crate::providers::qobuz::NICHE_LABELS_PER_PULL),
        );
        let api = self.api();
        let cache = self.api_cache.clone();
        let limiter = self.qobuz_limiter.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.upstream_rx = Some(rx);
        std::thread::spawn(move || {
            use crate::providers::TasteProvider;
            let provider = crate::providers::qobuz::QobuzTasteProvider::new(&api);
            let mut budget = resonance_search::PullBudget::qobuz_discovery();
            let output = provider.discover(&seeds, &cache, &limiter, &mut budget, now_s);
            let _ = tx.send(output);
        });
        true
    }

    /// The upstream worker finished: merge its candidates and provider signals
    /// into the persistent aging pool and catalogue without yanking the screen.
    fn poll_upstream(&mut self) {
        let arrived = match &self.upstream_rx {
            Some(rx) => match rx.try_recv() {
                Ok(v) => Some(Ok(v)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
            },
            None => None,
        };
        match arrived {
            Some(Ok(output)) => {
                self.upstream_rx = None;
                let now_s = crate::plays::now_unix();
                self.apply_upstream_output(output, now_s);
            }
            Some(Err(())) => {
                self.upstream_rx = None;
                self.upstream_status =
                    "the background top-up stopped — press Refresh all to try again".to_string();
            }
            None => {}
        }
    }

    /// Merge a completed background discovery pass into the persistent pool and
    /// catalogue. Never yanks an already-populated screen mid-browse: records a
    /// quiet banner instead, and only populates shelves when they are empty.
    fn apply_upstream_output(&mut self, output: crate::providers::ProviderOutput, now_s: u64) {
        if self.candidate_pool.user_id.is_empty() {
            if let Some(uid) = self.qobuz.as_ref().and_then(|s| s.user_id.clone()) {
                self.candidate_pool.user_id = uid;
            }
        }
        let owned_tracks: std::collections::HashSet<String> = self
            .library
            .tracks
            .iter()
            .chain(
                self.library
                    .playlist_tracks
                    .iter()
                    .flat_map(|(_, pts)| pts.iter()),
            )
            .map(|t| t.id.clone())
            .collect();
        let owned_albums: std::collections::HashSet<String> =
            self.library.albums.iter().map(|a| a.id.clone()).collect();
        self.candidate_pool
            .merge_output(&output, &owned_tracks, &owned_albums, now_s);
        let _ = self.candidate_pool.save();

        let before = self.cat.tracks.len();
        let added_tracks = self.cat.add_upstream_tracks_with_genres(
            &output.tracks,
            &self.candidate_pool.genre_parents,
        );
        let added_albums = self.cat.add_upstream_albums_with_genres(
            &output.albums,
            &self.candidate_pool.genre_parents,
        );
        self.upstream_rows = self.candidate_pool.remote_tracks();
        if self.upstream_rows.len() > UPSTREAM_ROWS_KEPT {
            let cut = self.upstream_rows.len() - UPSTREAM_ROWS_KEPT;
            self.upstream_rows.drain(0..cut);
        }
        let added_total = added_tracks + added_albums;
        let has_signals = !output.signals.is_empty()
            || output
                .extra_provider_signals
                .values()
                .any(|s| !s.is_empty());
        if added_total > 0 || has_signals {
            if added_tracks > 0 {
                self.restore_saved_plays_from(before);
            }
            self.rebuild_index();
            self.rec = Recommender::with_settings(
                &self.cat,
                self.settings.tuning,
                crate::rating_prefs::rating_settings(),
            );
            self.sync_recommender_signals();
            // Never yank an active screen mid-browse: only fill empty shelves
            // automatically; otherwise announce quietly for the next Refresh all.
            if self.suggestions.is_empty() || self.album_suggestions.is_empty() {
                self.refresh_suggestions();
            } else if added_total > 0 {
                self.pending_discoveries = self.pending_discoveries.saturating_add(added_total);
                self.topup_banner = format_topup_ready(self.pending_discoveries);
            }
        }
        let is_external_enrichment = output.provider_id
            == resonance_metabrainz::PROVIDER_LISTENBRAINZ
            || output.provider_id == resonance_metabrainz::PROVIDER_MUSICBRAINZ;
        if !is_external_enrichment {
            let mut s = if added_total > 0 {
                format!(
                    "{added_tracks} new tracks and {added_albums} new releases cached ({} cached, {} live)",
                    output.cache_hits, output.live_calls
                )
            } else if output.tracks.is_empty() && output.albums.is_empty() {
                "no new records came back from Qobuz this time".to_string()
            } else {
                "Qobuz had nothing new this time".to_string()
            };
            if let Some(note) = output.notes.first() {
                s.push_str(&format!(" · {note}"));
            }
            self.upstream_status = s;
        }
    }

    /// Launch a low-rate background MetaBrainz trickle pass (5–10 unenriched
    /// items per session, periodic 30-min cadence while open, zero startup
    /// burst, never in `--fixture` mode or when external metadata is off).
    pub fn maybe_start_metabrainz_trickle(&mut self, now_s: u64) -> bool {
        let uptime_s = now_s.saturating_sub(self.app_started_s);
        if !should_metabrainz_trickle(
            self.settings.external_metadata,
            self.qobuz.is_some(),
            crate::fixture::is_active(),
            self.lib_state == LibState::Ready && !self.cat.is_empty(),
            self.metabrainz_rx.is_some(),
            uptime_s,
            self.metabrainz_last_trickle_s,
            now_s,
        ) {
            return false;
        }
        let (items, artists, owned_names) =
            crate::providers::metabrainz::descriptors_from_library(&self.library);
        if items.is_empty() {
            return false;
        }
        let already_tracks = self.metabrainz_enriched_tracks.clone();
        let already_artists = self.metabrainz_enriched_artist_mbids.clone();
        if resonance_metabrainz::select_trickle_items(
            &items,
            &already_tracks,
            resonance_metabrainz::TRICKLE_ITEMS_PER_SESSION,
        )
        .is_empty()
        {
            self.metabrainz_last_trickle_s = Some(now_s);
            return false;
        }

        // Cross-provider corroboration names: artists already surfaced by Qobuz.
        let corroborated: std::collections::HashSet<String> = self
            .candidate_pool
            .albums
            .iter()
            .map(|a| a.album.artist.clone())
            .chain(self.candidate_pool.tracks.iter().map(|t| t.track.artist.clone()))
            .filter(|s| !s.trim().is_empty())
            .collect();

        let profile = self.profile();
        let seeds = crate::providers::qobuz::build_seed_snapshot(
            &self.library,
            &self.cat,
            &profile,
            &self.history,
            &std::collections::HashSet::new(),
            self.now_hour,
            self.variety_salt,
        );
        let api = self.api();
        let cache = self.api_cache.clone();
        let mb_lim = self.mb_limiter.clone();
        let lb_lim = self.lb_limiter.clone();
        let q_lim = self.qobuz_limiter.clone();

        self.metabrainz_last_trickle_s = Some(now_s);
        let (tx, rx) = std::sync::mpsc::channel();
        self.metabrainz_rx = Some(rx);
        std::thread::spawn(move || {
            let mb = crate::providers::metabrainz::MetaBrainzProvider::new(
                crate::providers::metabrainz::MetaBrainzConfig::default(),
            );
            let mut mb_budget = resonance_search::PullBudget::new(10);
            let mut lb_budget = resonance_search::PullBudget::new(15);
            let enriched = mb.enrich(
                &items,
                &artists,
                &owned_names,
                &corroborated,
                &already_tracks,
                &already_artists,
                &cache,
                &mb_lim,
                &lb_lim,
                &mut mb_budget,
                &mut lb_budget,
                now_s,
            );
            let done_tracks = enriched.enriched_track_ids.clone();
            let done_artists = enriched.enriched_artist_mbids.clone();
            let leads = enriched.artist_leads.clone();
            let mut merged = enriched.into_provider_output();

            // Budgeted resolution of top 3–5 unowned artist leads via active
            // catalog provider (QobuzTasteProvider, cached qobuz/resolve 14d neg).
            if !leads.is_empty() {
                let qobuz = crate::providers::qobuz::QobuzTasteProvider::new(&api);
                let mut q_budget = resonance_search::PullBudget::new(10);
                let resolved = qobuz.resolve_artist_leads(
                    &leads,
                    &seeds,
                    &cache,
                    &q_lim,
                    &mut q_budget,
                    now_s,
                    resonance_metabrainz::MAX_ARTIST_LEADS_PER_REFRESH,
                );
                merged.tracks.extend(resolved.tracks);
                merged.albums.extend(resolved.albums);
                merged.cache_hits += resolved.cache_hits;
                merged.live_calls += resolved.live_calls;
                merged.notes.extend(resolved.notes);
                if !resolved.signals.is_empty() {
                    merged
                        .extra_provider_signals
                        .entry(crate::providers::qobuz::PROVIDER_ID.to_string())
                        .or_default()
                        .merge_from(&resolved.signals);
                }
                for (prov, sigs) in resolved.extra_provider_signals {
                    if prov == merged.provider_id {
                        merged.signals.merge_from(&sigs);
                    } else {
                        merged
                            .extra_provider_signals
                            .entry(prov)
                            .or_default()
                            .merge_from(&sigs);
                    }
                }
            }
            let _ = tx.send((merged, done_tracks, done_artists));
        });
        true
    }

    fn poll_metabrainz(&mut self) {
        let arrived = match &self.metabrainz_rx {
            Some(rx) => match rx.try_recv() {
                Ok(v) => Some(Ok(v)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
            },
            None => None,
        };
        match arrived {
            Some(Ok((output, done_tracks, done_artists))) => {
                self.metabrainz_rx = None;
                // Respect toggling off mid-flight: discard cleanly.
                if !self.settings.external_metadata {
                    return;
                }
                for id in done_tracks {
                    self.candidate_pool.enriched_track_ids.insert(id.clone());
                    self.metabrainz_enriched_tracks.insert(id);
                }
                for mbid in done_artists {
                    self.candidate_pool
                        .enriched_artist_mbids
                        .insert(mbid.clone());
                    self.metabrainz_enriched_artist_mbids.insert(mbid);
                }
                let now_s = crate::plays::now_unix();
                let notes = output.notes.first().cloned().unwrap_or_default();
                let calls = output.live_calls;
                let hits = output.cache_hits;
                self.apply_upstream_output(output, now_s);
                self.metabrainz_status = if notes.is_empty() {
                    format!(
                        "metadata enriched ({} tracks trickled · {hits} cached, {calls} live)",
                        self.metabrainz_enriched_tracks.len()
                    )
                } else {
                    format!(
                        "metadata enriched ({} cached, {calls} live) · {notes}",
                        hits
                    )
                };
            }
            Some(Err(())) => {
                self.metabrainz_rx = None;
            }
            None => {}
        }
    }

    /// Real plays saved by earlier runs, matched back to the library by Qobuz
    /// track id. Library-seed rows for the same records are dropped, so a
    /// record that was played is weighted as a play rather than as a seed.
    fn restore_saved_plays(&mut self) {
        self.restore_saved_plays_from(0);
    }

    /// The same restore for the catalogue rows from `from_index` on — 0 after
    /// the library is read, the old catalogue length after an upstream pull
    /// added records (whose ids could not be matched before). Each row carries
    /// its outcome (completed / skipped, from the log's outcome lines) and the
    /// local hour it started, for the time-of-day signal.
    fn restore_saved_plays_from(&mut self, from_index: usize) {
        let uid = match self.qobuz.as_ref().and_then(|s| s.user_id.clone()) {
            Some(u) => u,
            None => return,
        };
        let rows = crate::plays::load(&uid);
        if rows.is_empty() {
            return;
        }
        let restored: Vec<PlayEvent> = crate::plays::restore_events(
            &rows,
            self.cat.tracks.iter().map(|t| t.qobuz_id.as_str()),
            from_index,
            crate::plays::now_unix(),
        );
        if restored.is_empty() {
            return;
        }
        let played: std::collections::HashSet<usize> =
            restored.iter().map(|e| e.track_id).collect();
        let mut seeds: Vec<PlayEvent> = self
            .history
            .drain(..)
            .filter(|e| !(e.is_library_seed() && played.contains(&e.track_id)))
            .collect();
        let mut history = restored;
        history.append(&mut seeds);
        self.history = history;
    }

    /// The `played_track` rows the profile starts from: one row per record the
    /// account holds, marked `LibrarySeed` so it is never counted as a play.
    /// Real plays are added on top as they happen.
    fn seed_history_from_library(&self) -> Vec<PlayEvent> {
        // Only what the account holds: the upstream records merged back in by
        // `apply_library` are candidates, never seeds. Library seeds carry a
        // flat age (0) — saved library ownership does not rot with catalog index.
        self.cat
            .tracks
            .iter()
            .filter(|t| t.in_library)
            .map(|t| PlayEvent {
                track_id: t.id,
                age_s: 0,
                completed: false,
                source: PlaySource::LibrarySeed,
                skipped: false,
                local_hour: None,
            })
            .collect()
    }

    /// The gate: the whole window while no Qobuz account is signed in. Nothing
    /// else is drawn, because nothing else can be filled.
    fn gate(&mut self, ctx: &egui::Context) {
        let maxw = ctx.available_rect().width() - 48.0;
        let inner_w = maxw.min(720.0);
        let mut flags = SignInFlags::default();
        let mut token_input = std::mem::take(&mut self.token_input);
        let mut paste_url = std::mem::take(&mut self.paste_url);
        let mut pw_user = std::mem::take(&mut self.pw_user);
        let mut pw_pass = std::mem::take(&mut self.pw_pass);
        let pending = self.pending.as_ref().map(|p| {
            (
                p.redirect_uri.clone(),
                p.authorize_url.clone(),
                p.state.clone(),
            )
        });
        let note = self.qobuz_note.clone();
        let note_tone = self.qobuz_note_tone;
        let creds_state = match &self.credentials {
            Some(c) => format!(
                "app_id {} · app_secret {} · signing key {} · private_key {}",
                c.app_id,
                if c.app_secret.is_empty() {
                    "missing"
                } else {
                    "found"
                },
                if c.signing_secret.is_empty() {
                    "missing"
                } else {
                    "found"
                },
                if c.private_key.is_empty() {
                    "missing"
                } else {
                    "found"
                }
            ),
            None => "read on demand from play.qobuz.com".to_string(),
        };

        egui::TopBottomPanel::top("gate-top")
            .exact_height(58.0)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Resonance")
                            .family(theme::display())
                            .size(22.0)
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new("music discovery · a Qobuz client")
                            .size(theme::SIZE_BODY)
                            .color(TEXT_DIM),
                    );
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("Sign in to Qobuz")
                                .family(theme::display())
                                .size(32.0)
                                .color(TEXT),
                        );
                        ui.add_space(theme::GAP_M);
                        wrapped(ui,
                            "This app keeps no collection of its own. Your library, your playlists, the Qobuz catalogue, the suggestions and every stream URL come from your Qobuz account — so it does nothing until one is signed in.",
                            theme::SIZE_LEAD, TEXT_DIM, inner_w);
                        ui.add_space(theme::GAP_SECTION);
                        egui::Frame::none()
                            .fill(PANEL)
                            .rounding(egui::Rounding::same(theme::RADIUS))
                            .inner_margin(egui::Margin::same(18.0))
                            .show(ui, |ui| {
                                ui.set_width(inner_w);
                                ui.vertical(|ui| {
                                    // The one way most people sign in, first
                                    // and filled; everything else is grouped
                                    // under it as the alternatives it is.
                                    match &pending {
                                        Some((redirect, authorize, state)) => {
                                            ui.label(egui::RichText::new("Waiting for Qobuz").size(15.0).strong().color(theme::ACCENT_TEXT));
                                            wrapped(ui,
                                                "Finish signing in in the browser tab that just opened — Qobuz redirects straight back to the listener below, so nothing is copied by hand.",
                                                account_ui::HELP_SIZE, TEXT_DIM, inner_w);
                                            ui.label(egui::RichText::new(format!("redirect  {redirect}")).size(theme::SIZE_SMALL).color(TEXT_DIM).monospace());
                                            ui.label(egui::RichText::new(format!("state     {state}  (checked against the redirect)")).size(theme::SIZE_SMALL).color(TEXT_DIM).monospace());
                                            ui.label(egui::RichText::new(authorize).size(theme::SIZE_SMALL).color(theme::ACCENT_TEXT).monospace());
                                            ui.add_space(theme::GAP_XS);
                                            ui.horizontal(|ui| {
                                                if shell::primary_button(ui, "Open the sign-in page again", theme::SIZE_LEAD).clicked() {
                                                    let _ = qobuz::open_in_browser(authorize);
                                                }
                                                if ui.button("Cancel").clicked() {
                                                    flags.cancel = true;
                                                }
                                            });
                                        }
                                        None => {
                                            if shell::primary_button_sized(
                                                ui,
                                                [inner_w * 0.72, 40.0],
                                                "Sign in with Qobuz (opens your browser)",
                                                theme::SIZE_ROW_TITLE,
                                            )
                                            .clicked()
                                            {
                                                flags.sign_in = true;
                                            }
                                        }
                                    }
                                    // What the last attempt said, right under
                                    // the button that most often caused it.
                                    if !note.is_empty() {
                                        ui.add_space(theme::GAP_S);
                                        account_ui::status_line(ui, note_tone, &note, inner_w);
                                    }
                                    ui.add_space(theme::GAP_L);
                                    ui.separator();
                                    ui.add_space(theme::GAP_XS);
                                    shell::group_caption(ui, "OTHER WAYS TO SIGN IN");
                                    ui.add_space(theme::GAP_S);

                                    ui.label(account_ui::subheading("Paste the address the browser ended on"));
                                    wrapped(ui,
                                        "This works on every device — the browser hands Qobuz's answer straight back to the app (a loopback listener on a desktop, the resonance://oauth link on a phone). If you started the sign-in somewhere the browser cannot reach back from, copy the whole address it ends on (it carries the code) and paste it here:",
                                        account_ui::HELP_SIZE, TEXT_DIM, inner_w);
                                    ui.horizontal(|ui| {
                                        let r = ui.add(
                                            egui::TextEdit::singleline(&mut paste_url)
                                                .hint_text("http://127.0.0.1:43051/callback?code=…  or  resonance://oauth?code=…")
                                                .desired_width((inner_w * 0.62).max(220.0)),
                                        );
                                        if ui.button("Finish this sign-in").clicked() || account_ui::submitted(ui, &r) {
                                            flags.paste_login = true;
                                        }
                                    });
                                    ui.add_space(theme::GAP_L);
                                    ui.label(account_ui::subheading("Paste a user_auth_token"));
                                    wrapped(ui,
                                        "Or paste a user_auth_token from a signed-in play.qobuz.com session (DevTools → Network → any api.json request → Request Headers → X-User-Auth-Token):",
                                        account_ui::HELP_SIZE, TEXT_DIM, inner_w);
                                    ui.horizontal(|ui| {
                                        let r = ui.add(
                                            egui::TextEdit::singleline(&mut token_input)
                                                .password(true)
                                                .hint_text("X-User-Auth-Token")
                                                .desired_width((inner_w * 0.5).max(180.0)),
                                        );
                                        if ui.button("Use this token").clicked() || account_ui::submitted(ui, &r) {
                                            flags.use_token = true;
                                        }
                                    });
                                    ui.add_space(theme::GAP_L);
                                    ui.label(account_ui::subheading("Email and password"));
                                    wrapped(ui,
                                        "Or sign in with your Qobuz email and password — the OAuth2 password grant (oauth2/login), for accounts or regions where the browser round-trip is not offered:",
                                        account_ui::HELP_SIZE, TEXT_DIM, inner_w);
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut pw_user)
                                                .hint_text("email")
                                                .desired_width(200.0),
                                        );
                                        let r = ui.add(
                                            egui::TextEdit::singleline(&mut pw_pass)
                                                .password(true)
                                                .hint_text("password")
                                                .desired_width(200.0),
                                        );
                                        if ui.button("Sign in").clicked() || account_ui::submitted(ui, &r) {
                                            flags.pw_signin = true;
                                        }
                                    });
                                    ui.add_space(theme::GAP_L);
                                    ui.separator();
                                    ui.add_space(theme::GAP_XS);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .button("Re-read the credentials from the player bundle")
                                            .on_hover_text("Fetch play.qobuz.com's player bundle again and read the app_id and secrets out of it.")
                                            .clicked()
                                        {
                                            flags.fetch_creds = true;
                                        }
                                        ui.label(egui::RichText::new(format!("player-bundle credentials: {creds_state}")).size(theme::SIZE_SMALL).color(TEXT_DIM));
                                    });
                                });
                            });
                        ui.add_space(14.0);
                        ui.label(
                            egui::RichText::new("Nothing is read from Qobuz while this screen is drawn; the sign-in is the only call it makes.")
                                .size(theme::SIZE_SMALL)
                                .color(TEXT_DIM),
                        );
                        ui.add_space(theme::GAP_L);
                        if ui
                            .button(egui::RichText::new("About this build — what it is, where the finished copies are").size(account_ui::HELP_SIZE))
                            .clicked()
                        {
                            flags.about = true;
                        }
                        ui.add_space(theme::GAP_SECTION);
                    });
                });
            });

        let open_about = flags.about;
        self.apply_signin(flags, token_input, pw_user, pw_pass, paste_url);
        if open_about {
            self.view = View::About;
        }
    }

    /// Set the sign-in status line and whether it reports a failure.
    fn note(&mut self, tone: StatusTone, text: impl Into<String>) {
        self.qobuz_note = text.into();
        self.qobuz_note_tone = tone;
    }

    /// Run whatever the sign-in form asked for. Shared by the gate and the
    /// Account screen, so the two can never drift apart.
    fn apply_signin(
        &mut self,
        flags: SignInFlags,
        mut token_input: String,
        pw_user: String,
        mut pw_pass: String,
        mut paste_url: String,
    ) {
        if flags.cancel {
            self.pending = None;
            self.note(StatusTone::Info, "sign-in cancelled");
        }
        if flags.fetch_creds {
            match qobuz::Credentials::fetch(&qobuz::agent()) {
                Ok(mut c) => {
                    if c.app_id.is_empty() {
                        c.app_id = qobuz::WEB_APP_ID.to_string();
                    }
                    self.qobuz_note_tone = StatusTone::Info;
                    self.qobuz_note =
                        format!(
                        "credentials: app_id {} · app_secret {} · signing key {} · private_key {}",
                        c.app_id,
                        if c.app_secret.is_empty() { "missing" } else { "found" },
                        if c.signing_secret.is_empty() { "missing" } else { "found" },
                        if c.private_key.is_empty() { "missing" } else { "found" }
                    );
                    if let Some(s) = &mut self.qobuz {
                        s.app_secret = c.app_secret.clone();
                        if !c.signing_secret.is_empty() {
                            s.signing_secret = c.signing_secret.clone();
                        }
                        let _ = s.save();
                    }
                    self.credentials = Some(c);
                }
                Err(e) => self.note(StatusTone::Failed, e),
            }
        }
        if flags.sign_in && self.pending.is_none() {
            let creds = match self.credentials.clone() {
                Some(c) => c,
                None => match qobuz::Credentials::fetch(&qobuz::agent()) {
                    Ok(mut c) => {
                        if c.app_id.is_empty() {
                            c.app_id = qobuz::WEB_APP_ID.to_string();
                        }
                        self.credentials = Some(c.clone());
                        c
                    }
                    Err(e) => {
                        // The player bundle could not be read — a machine
                        // offline, a phone on a mobile network that cannot reach
                        // play.qobuz.com. The original app never reads it: it
                        // carries its own app id and OAuth secret in native code
                        // and signs in with that pair (see
                        // `qobuz::native_credentials`). Sign in with the same
                        // pair instead of stopping at "could not read the
                        // credentials", which is what left the sign-in dead.
                        let c = qobuz::native_credentials();
                        self.note(
                            StatusTone::Info,
                            format!(
                                "could not read the player bundle ({e}) — signing in with the \
                                 original app's own credentials"
                            ),
                        );
                        self.credentials = Some(c.clone());
                        c
                    }
                },
            };
            match qobuz::PendingLogin::start(&creds) {
                Ok(p) => {
                    if let Err(e) = qobuz::open_in_browser(&p.authorize_url) {
                        self.note(StatusTone::Failed, e);
                    } else {
                        self.note(
                            StatusTone::Info,
                            format!(
                                "Waiting for the Qobuz redirect on {} — finish signing in in your browser.",
                                p.redirect_uri
                            ),
                        );
                    }
                    self.pending = Some(p);
                }
                Err(e) => self.note(StatusTone::Failed, e),
            }
        }
        if flags.use_token {
            let token = token_input.trim().to_string();
            if token.is_empty() {
                self.note(StatusTone::Failed, "paste a token first");
            } else {
                // Read the player bundle first when it has not been read yet:
                // the token alone is not enough to sign a stream URL. If the
                // bundle cannot be read, the original app's own pair still can
                // sign — the same fallback the sign-in uses.
                if self.credentials.is_none() {
                    self.credentials = Some(
                        qobuz::Credentials::fetch(&qobuz::agent())
                            .unwrap_or_else(|_| qobuz::native_credentials()),
                    );
                }
                let creds = self.credentials.clone().unwrap_or_default();
                let mut session = qobuz::Session {
                    app_id: if creds.app_id.is_empty() {
                        qobuz::WEB_APP_ID.to_string()
                    } else {
                        creds.app_id.clone()
                    },
                    app_secret: creds.app_secret.clone(),
                    signing_secret: creds.signing_secret.clone(),
                    token,
                    user_id: None,
                    display_name: None,
                    plan: None,
                };
                match session.api().account() {
                    Ok((name, id, plan)) => {
                        session.display_name = Some(name);
                        session.user_id = id;
                        session.plan = plan;
                        match session.save() {
                            Ok(p) => self.note(
                                StatusTone::Info,
                                format!("token accepted — session saved to {}", p.display()),
                            ),
                            Err(e) => self.note(
                                StatusTone::Failed,
                                format!("token accepted, but it could not be saved: {e}"),
                            ),
                        }
                        self.qobuz = Some(session);
                        token_input.clear();
                    }
                    Err(e) => self.note(StatusTone::Failed, format!("Qobuz rejected the token: {e}")),
                }
            }
        }
        if flags.sign_out {
            if let Some(uid) = self.qobuz.as_ref().and_then(|s| s.user_id.clone()) {
                crate::providers::CandidatePool::remove_for(&uid);
                crate::impressions::ImpressionStore::remove_for(&uid);
            }
            match qobuz::Session::clear() {
                Ok(()) => self.note(StatusTone::Info, "signed out"),
                Err(e) => self.note(StatusTone::Failed, e),
            }
            self.qobuz = None;
            self.stream = None;
            // the library belonged to the account that just left
            self.library = qobuz::QobuzLibrary::default();
            self.candidate_pool = crate::providers::CandidatePool::default();
            self.metabrainz_rx = None;
            self.metabrainz_enriched_tracks.clear();
            self.metabrainz_enriched_artist_mbids.clear();
            self.metabrainz_last_trickle_s = None;
            self.metabrainz_status.clear();
            self.impressions = crate::impressions::ImpressionStore::default();
            self.pending_discoveries = 0;
            self.topup_banner.clear();
            self.last_refresh_all_ms = None;
            self.upstream_last_s = None;
            self.cat = Catalog::empty();
            self.rebuild_index();
            self.rec = Recommender::with_settings(
                &self.cat,
                self.settings.tuning,
                crate::rating_prefs::rating_settings(),
            );
            self.history.clear();
            // the pulled records and the running play belonged to that account
            self.upstream_rows.clear();
            self.listen = None;
            self.suggestions.clear();
            self.favourites.clear();
            self.queue.clear();
            self.queue_suggested.clear();
            self.now_playing = None;
            self.playing = false;
            self.audio.stop();
            self.lib_state = LibState::Idle;
            self.library_status.clear();
        }
        if flags.pw_signin {
            let email = pw_user.trim().to_string();
            if email.is_empty() || pw_pass.is_empty() {
                self.note(StatusTone::Failed, "an email and a password are both needed");
            } else {
                if self.credentials.is_none() {
                    if let Ok(c) = qobuz::Credentials::fetch(&qobuz::agent()) {
                        self.credentials = Some(c);
                    }
                }
                let app_id = self
                    .credentials
                    .as_ref()
                    .map(|c| c.app_id.clone())
                    .filter(|a| !a.is_empty())
                    .unwrap_or_else(|| qobuz::WEB_APP_ID.to_string());
                let app_secret = self
                    .credentials
                    .as_ref()
                    .map(|c| c.app_secret.clone())
                    .unwrap_or_default();
                let signing_secret = self
                    .credentials
                    .as_ref()
                    .map(|c| c.signing_secret.clone())
                    .unwrap_or_default();
                match qobuz::password_grant(&app_id, &email, &pw_pass) {
                    Ok(mut session) => {
                        session.app_secret = app_secret;
                        session.signing_secret = signing_secret;
                        let api = session.api();
                        let mut account_err = None;
                        match api.account() {
                            Ok((name, id, plan)) => {
                                session.display_name = Some(name);
                                session.user_id = id;
                                session.plan = plan;
                            }
                            Err(e) => account_err = Some(e),
                        }
                        let saved = session.save();
                        self.qobuz_note_tone = if saved.is_ok() && account_err.is_none() {
                            StatusTone::Info
                        } else {
                            StatusTone::Failed
                        };
                        self.qobuz_note = match (&saved, &account_err) {
                            (Ok(p), None) => {
                                format!("signed in — session saved to {}", p.display())
                            }
                            (Ok(p), Some(e)) => {
                                format!("token saved to {} but user/get failed: {e}", p.display())
                            }
                            (Err(e), _) => {
                                format!("signed in, but the session could not be saved: {e}")
                            }
                        };
                        self.qobuz = Some(session);
                        pw_pass.clear();
                    }
                    Err(e) => self.note(
                        StatusTone::Failed,
                        format!("Qobuz refused the password grant: {e}"),
                    ),
                }
            }
        }
        if flags.refresh {
            if let Some(s) = &mut self.qobuz {
                let api = s.api();
                match api.account() {
                    Ok((name, id, plan)) => {
                        s.display_name = Some(name);
                        s.user_id = id;
                        s.plan = plan;
                        self.qobuz_note = "account refreshed".into();
                        self.qobuz_note_tone = StatusTone::Info;
                    }
                    Err(e) => {
                        self.qobuz_note = format!("re-check failed: {e}");
                        self.qobuz_note_tone = StatusTone::Failed;
                    }
                }
            }
        }
        if flags.paste_login {
            match self.finish_pasted_signin(&paste_url) {
                Ok((tone, note)) => {
                    self.note(tone, note);
                    paste_url.clear();
                }
                Err(e) => self.note(StatusTone::Failed, e),
            }
        }
        self.token_input = token_input;
        self.pw_user = pw_user;
        self.pw_pass = pw_pass;
        self.paste_url = paste_url;
    }

    /// The status line a sign-in from a pasted (or handed-over) address ends on:
    /// a session that could not be saved is a partial failure, as it is on the
    /// browser and password routes.
    fn pasted_signin_note(saved: &Result<std::path::PathBuf, String>) -> (StatusTone, String) {
        match saved {
            Ok(p) => (
                StatusTone::Info,
                format!(
                    "signed in from the pasted address — session saved to {}",
                    p.display()
                ),
            ),
            Err(e) => (
                StatusTone::Failed,
                format!("signed in, but the session could not be saved: {e}"),
            ),
        }
    }

    /// Finish a sign-in from an address the person pasted: the case the loopback
    /// listener cannot serve, i.e. the browser that finished the sign-in is on a
    /// different machine than this one. The browser round-trip works on every
    /// device — the person confirmed it — so this is the fallback, not the rule.
    /// The address is read by `parse_callback`, so
    /// any shape Qobuz leaves in the address bar works, and the code is swapped
    /// for a token exactly as the listener's path does.
    fn finish_pasted_signin(&mut self, raw: &str) -> Result<(StatusTone, String), String> {
        let cb = qobuz::parse_callback(raw)?;
        if let Some(err) = &cb.error {
            return Err(match &cb.error_description {
                Some(d) => format!("Qobuz refused the sign-in: {err} — {d}"),
                None => format!("Qobuz refused the sign-in: {err}"),
            });
        }
        let code = cb
            .code
            .clone()
            .ok_or_else(|| "that address carried no sign-in code".to_string())?;
        // A redirect for a different attempt must not be accepted: the state
        // this app sent is compared when it is still known.
        if let Some(p) = &self.pending {
            if let Some(seen) = &cb.state {
                if seen != &p.state {
                    return Err(
                        "that redirect belongs to a different sign-in (its state does not match) — start the sign-in again"
                            .to_string(),
                    );
                }
            }
        }
        if self.credentials.is_none() {
            if let Ok(c) = qobuz::Credentials::fetch(&qobuz::agent()) {
                self.credentials = Some(c);
            }
        }
        let creds = self.credentials.clone().unwrap_or_default();
        let app_id = if creds.app_id.is_empty() {
            qobuz::WEB_APP_ID.to_string()
        } else {
            creds.app_id.clone()
        };
        let mut session = qobuz::exchange_code(&app_id, &creds.private_key, &code)?;
        session.app_secret = creds.app_secret.clone();
        session.signing_secret = creds.signing_secret.clone();
        // The token is enough to be signed in; the name and plan are a bonus
        // and a failure there must not throw the token away.
        if let Ok((name, id, plan)) = session.api().account() {
            session.display_name = Some(name);
            session.user_id = id;
            session.plan = plan;
        }
        let note = Self::pasted_signin_note(&session.save());
        self.qobuz = Some(session);
        self.pending = None;
        Ok(note)
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top")
            .exact_height(60.0)
            .frame(egui::Frame::none().fill(PANEL).inner_margin(egui::Margin::symmetric(16.0, 10.0)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let avail = ui.available_width();
                    // 900 px wide is the floor this window may be drawn at (the
                    // screenshot check uses it); the full top bar does not fit
                    // there, so the subtitle and the account name step aside and
                    // the search box takes the room that is really left.
                    let narrow = avail < 1150.0;
                    ui.label(
                        egui::RichText::new("Resonance")
                            .family(theme::display())
                            .size(if narrow { 19.0 } else { 22.0 })
                            .color(TEXT),
                    );
                    if !narrow {
                        ui.label(
                            egui::RichText::new("music discovery")
                                .size(12.0)
                                .color(TEXT_DIM),
                        );
                    }
                    // The version, always in sight — narrow window or not: this
                    // is the one place the number is impossible to miss, and it
                    // is the way into the history of releases.
                    let vt = format!("v{}", version::VERSION_TEXT);
                    if shell::link(
                        ui,
                        egui::RichText::new(vt).size(theme::SIZE_SMALL).color(theme::ACCENT_TEXT),
                    )
                    .on_hover_text(format!(
                            "This build is version {} ({}). Click for every release and what changed.",
                            version::VERSION_TEXT,
                            version::current().date
                        ))
                        .clicked()
                    {
                        self.view = View::About;
                    }
                    ui.add_space(if narrow { 8.0 } else { 18.0 });
                    let reserve = if narrow { 300.0 } else { 540.0 };
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .id(search_id())
                            .hint_text(if narrow {
                                "search tracks, albums, artists   (press /)"
                            } else {
                                "search tracks, albums, artists, labels, genres   (press /)"
                            })
                            .desired_width((avail - reserve).clamp(140.0, 420.0))
                            .font(egui::TextStyle::Body),
                    );
                    let now_ms = (ui.input(|i| i.time) * 1000.0) as u64;
                    if resp.changed() {
                        self.on_query_edited(now_ms);
                        if let Some(wait) = self.search_throttle.wait_ms(now_ms) {
                            ctx.request_repaint_after(std::time::Duration::from_millis(wait));
                        }
                    }
                    let entered = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui
                        .button("Search")
                        .on_hover_text("Search your library and Qobuz for what is typed (Enter does the same).")
                        .clicked()
                        || entered
                    {
                        let q = self.query.clone();
                        if !q.trim().is_empty() {
                            self.view = View::Search;
                            self.poll_remote_search(ctx, now_ms, true);
                        }
                    }
                    let counted = if self.lib_state == LibState::Loading && self.cat.is_empty() {
                        "reading library…".to_string()
                    } else if narrow {
                        format!("{} tracks", self.cat.tracks.len())
                    } else {
                        format!(
                            "{} tracks · {} artists from Qobuz",
                            self.cat.tracks.len(),
                            self.cat.artists.len()
                        )
                    };
                    // The library count and the account sit at the bar's right
                    // end, away from the search box they have nothing to do with
                    // (right to left: the last one drawn is the leftmost).
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !narrow {
                            match &self.qobuz {
                                Some(s) => ui.label(
                                    egui::RichText::new(format!(
                                        "· Qobuz: {}",
                                        s.display_name.clone().unwrap_or_else(|| "signed in".into())
                                    ))
                                    .size(theme::SIZE_CAPTION)
                                    .color(theme::ACCENT_TEXT),
                                ),
                                None => ui.label(
                                    egui::RichText::new("· Qobuz: not signed in")
                                        .size(theme::SIZE_CAPTION)
                                        .color(TEXT_DIM),
                                ),
                            };
                        }
                        ui.label(egui::RichText::new(counted).size(theme::SIZE_CAPTION).color(TEXT_DIM));
                    });
                });
            });
    }

    fn side_bar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("nav")
            .exact_width(232.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12.0, 12.0)),
            )
            .show(ctx, |ui| {
                // A solid scroll bar, shown whenever the column is longer than
                // the window: egui's floating one only appears under the
                // pointer, and nothing else would say there is more below.
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                // The menu stays put and what is under it scrolls. Before, the
                // whole column was simply cut off by the player bar, so on a
                // 900-point-high window the recent searches, the status line and
                // the version at its foot could not be reached at all. On a very
                // short window even the menu does not leave room for a useful
                // scrolling part, and then the whole column scrolls as one.
                let menu_height = 10.0 * (shell::NAV_ROW_HEIGHT + 2.0);
                if ui.available_height() >= menu_height + 160.0 {
                    self.side_nav(ui);
                    ui.add_space(theme::GAP_L);
                    egui::ScrollArea::vertical()
                        .id_salt("nav-rest")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.side_rest(ui));
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("nav-all")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.side_nav(ui);
                            ui.add_space(theme::GAP_L);
                            self.side_rest(ui);
                        });
                }
            });
    }

    /// The side bar's menu: one full-width row per screen, its count at the end.
    fn side_nav(&mut self, ui: &mut egui::Ui) {
        let counts = shell::NavCounts {
            for_you: self.suggestions.len(),
            quick_pick: self.album_suggestions.len().min(crate::dial::DIAL_SLEEVES),
            queue: self.queue.len(),
            library: self.library.tracks.len(),
            playlists: self.library.playlists.len(),
            // An update this person has not read about yet.
            about_unseen: !self.version.unseen.is_empty(),
        };
        // Lit: the screen, or the one an open album or artist page came from.
        let lit = self.nav_view();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for item in shell::nav_items(&counts) {
                if shell::nav_item(ui, &item, lit == item.view).clicked() {
                    self.choose_view(item.view);
                }
            }
        });
    }

    /// Under the menu: the refresh, the taste bars, the library line, the
    /// recent searches and the version.
    fn side_rest(&mut self, ui: &mut egui::Ui) {
        if ui
            .button("Refresh from Qobuz")
            .on_hover_text(
                "Read the account's library again: saved tracks, albums, followed artists and playlists.",
            )
            .clicked()
        {
            self.reload_library();
        }
        ui.add_space(theme::GAP_SECTION);
        shell::group_caption(ui, "YOUR TASTE");
        let profile = self.profile();
        if profile.is_empty() {
            let (text, colour) = if self.lib_state == LibState::Loading {
                ("reading your Qobuz library…", theme::ACCENT_TEXT)
            } else {
                (
                    "your Qobuz library is empty — save something on the account",
                    TEXT_DIM,
                )
            };
            ui.label(egui::RichText::new(text).size(theme::SIZE_CAPTION).color(colour));
        } else {
            for (g, w) in profile.top_genres(5) {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(g).size(theme::SIZE_CAPTION).color(TEXT));
                    ui.label(
                        egui::RichText::new(format!("{:.2}", w))
                            .size(theme::SIZE_SMALL)
                            .color(TEXT_DIM),
                    );
                });
                bar(ui, w, 1.0, ACCENT, 200.0);
            }
            ui.add_space(theme::GAP_S);
            ui.label(
                egui::RichText::new(format!(
                    "{} played here, {} in the last {} days · the library seeds the rest",
                    profile.plays,
                    profile.window_plays,
                    resonance_taste::ROLLING_WINDOW_DAYS
                ))
                .size(theme::SIZE_SMALL)
                .color(TEXT_DIM),
            );
        }
        if !self.library_status.is_empty() {
            ui.add_space(theme::GAP_M);
            ui.label(
                egui::RichText::new(&self.library_status)
                    .size(theme::SIZE_XSMALL)
                    .color(theme::ACCENT_TEXT),
            );
        }
        ui.add_space(theme::GAP_SECTION);
        shell::group_caption(ui, format!("RECENT SEARCHES (cap {})", RECENT_SEARCH_CAP));
        let list = self.search_history.clone();
        if list.is_empty() {
            ui.label(
                egui::RichText::new("Nothing searched yet — press / to search.")
                    .size(theme::SIZE_CAPTION)
                    .color(TEXT_DIM),
            );
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for e in list.iter().take(8) {
                let label =
                    if e.subtitle.is_empty() || e.subtitle == "search" || e.subtitle == "typed" {
                        e.title.clone()
                    } else {
                        format!("{}  ({})", e.title, e.subtitle)
                    };
                let width = ui.available_width();
                if shell::menu_row(
                    ui,
                    egui::RichText::new(label).size(theme::SIZE_BODY).color(TEXT_DIM),
                    width,
                    true,
                    26.0,
                )
                .on_hover_text(format!(
                    "id {} · kind {} · super_title {}",
                    e.id, e.kind, e.super_title
                ))
                .clicked()
                {
                    self.query = e.title.clone();
                    self.view = View::Search;
                }
            }
        });
        ui.add_space(theme::GAP_SECTION);
        // Which version this is, at the foot of the menu, and a way into
        // the whole history of releases from anywhere in the app.
        let line = format!("v{} · {}", version::VERSION_TEXT, version::current().date);
        if shell::link(
            ui,
            egui::RichText::new(line)
                .size(theme::SIZE_XSMALL)
                .color(theme::ACCENT_TEXT),
        )
        .on_hover_text(format!(
            "version {} — {} — click for every release and what changed",
            version::VERSION_TEXT,
            version::current().title
        ))
        .clicked()
        {
            self.view = View::About;
            self.open_album = None;
        }
    }

    /// Play or pause what is loaded — the big button and the Space key.
    fn toggle_play(&mut self) {
        self.playing = !self.playing;
        // Drive the sound card with the same toggle the icon shows: pause
        // silences the sink, play lets it run again.
        if self.playing {
            self.audio.resume();
        } else {
            self.audio.pause();
        }
    }

    /// The player bar, in three zones (`shell::PlayerLayout`): what is playing on
    /// the left; the transport buttons over the seek bar in the middle; the volume
    /// and the status line on the right. The zones keep their widths down to the
    /// narrowest window, and the left one shortens its lines with "…" (the whole
    /// line on hover) instead of pushing the volume off the edge.
    fn player_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("player")
            .exact_height(86.0)
            .frame(egui::Frame::none().fill(PANEL_HI).inner_margin(egui::Margin::symmetric(16.0, 8.0)))
            .show(ctx, |ui| {
                let (title, artist, album, dur, hires, year, cover) = match self.now_playing {
                    Some(id) => {
                        let t = &self.cat.tracks[id];
                        (
                            t.title.clone(),
                            self.cat.artist_name(t.artist_id).to_string(),
                            self.cat.album_title(t.album_id).to_string(),
                            t.duration_s,
                            t.hires,
                            t.year,
                            t.cover.clone(),
                        )
                    }
                    None => (String::new(), String::new(), String::new(), 0, false, 0, None),
                };
                let layout = shell::PlayerLayout::for_width(ui.available_width());
                let height = ui.available_height();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;

                    // What is playing.
                    ui.allocate_ui_with_layout(
                        egui::vec2(layout.info, height),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_size(egui::vec2(layout.info, height));
                            ui.spacing_mut().item_spacing.x = theme::GAP_L;
                            if self.now_playing.is_some() {
                                art(ui, &self.covers, egui::vec2(58.0, 58.0), self.now_playing.unwrap_or(0), hires, cover.as_deref());
                            } else {
                                // Nothing loaded: an empty sleeve rather than
                                // the first record's cover.
                                let (rect, _) = ui.allocate_exact_size(egui::vec2(58.0, 58.0), egui::Sense::hover());
                                ui.painter().rect(
                                    rect,
                                    egui::Rounding::same(theme::RADIUS_SMALL),
                                    PANEL,
                                    egui::Stroke::new(1.0_f32, LINE),
                                );
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(theme::GAP_S, 3.0);
                                let width = ui.available_width();
                                ui.set_max_width(width);
                                if self.now_playing.is_none() {
                                    ui.label(
                                        egui::RichText::new("Nothing playing")
                                            .size(theme::SIZE_ROW_TITLE)
                                            .strong()
                                            .color(TEXT_DIM),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(
                                                "Play a track, a release or a Quick pick and it shows here.",
                                            )
                                            .size(theme::SIZE_BODY)
                                            .color(TEXT_DIM),
                                        )
                                        .truncate(),
                                    );
                                } else {
                                    ui.horizontal(|ui| {
                                        let saved = self.favourites.contains(&self.now_playing.unwrap_or(usize::MAX));
                                        // Room for the Hi-Res mark and the Save button.
                                        let marks = (if hires { 44.0 } else { 0.0 }) + 56.0;
                                        ui.allocate_ui_with_layout(
                                            egui::vec2((width - marks).max(60.0), 20.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(&title)
                                                            .size(theme::SIZE_ROW_TITLE)
                                                            .strong()
                                                            .color(TEXT),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                        if hires {
                                            ui.label(egui::RichText::new("Hi-Res").size(theme::SIZE_TINY).color(theme::ACCENT_TEXT));
                                        }
                                        // Save what is playing to the account's Qobuz
                                        // favourites, or take it out again: the same
                                        // button and words as on every track row.
                                        // The bar's own fill is the button's, so it gets
                                        // the darker panel fill the track rows show it on.
                                        let save = ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(if saved { "Saved" } else { "Save" })
                                                        .color(if saved { theme::ACCENT_TEXT } else { TEXT }),
                                                )
                                                .small()
                                                .fill(PANEL),
                                            )
                                            .on_hover_text(if saved {
                                                "In your Qobuz favourites — press to take it out."
                                            } else {
                                                "Add the playing track to your Qobuz favourites."
                                            });
                                        if save.clicked() {
                                            if let Some(id) = self.now_playing {
                                                self.toggle_favourite(id);
                                            }
                                        }
                                    });
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(format!("{artist} — {album} ({year})"))
                                                .size(theme::SIZE_BODY)
                                                .color(TEXT_DIM),
                                        )
                                        .truncate(),
                                    );
                                }
                                ui.horizontal(|ui| {
                                    // Where the playback came from: only while
                                    // a track is loaded.
                                    if let Some(line) = started_from_line(self.now_playing, self.last_started_from) {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(line)
                                                    .size(theme::SIZE_SMALL)
                                                    .color(TEXT_DIM),
                                            )
                                            .truncate(),
                                        );
                                    }
                                    // The wait the person actually feels, measured: the
                                    // original's own first play is their 5-second report,
                                    // and the rebuild starts on the first bytes instead
                                    // of on the last ones (see `src/stream.rs`).
                                    let first_sound_ms = self.audio.first_sound_ms();
                                    if first_sound_ms > 0 {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(format!(
                                                    "· first sound after {:.1} s",
                                                    first_sound_ms as f32 / 1000.0
                                                ))
                                                .size(theme::SIZE_SMALL)
                                                .color(theme::ACCENT_TEXT),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(
                                            "Measured from the moment you pressed play to the moment the sound started. \
                                             The track is still arriving while it plays — nothing waits for the whole file.",
                                        );
                                    }
                                });
                            });
                        },
                    );
                    ui.add_space(shell::PLAYER_GAP);

                    // The transport, over the seek bar.
                    ui.allocate_ui_with_layout(
                        egui::vec2(layout.controls, height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_size(egui::vec2(layout.controls, height));
                            ui.spacing_mut().item_spacing = egui::vec2(theme::GAP_M, 4.0);
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                // The three buttons sit in the middle of the zone.
                                let buttons = 30.0 + 38.0 + 30.0 + 2.0 * theme::GAP_M;
                                ui.add_space(((layout.controls - buttons) * 0.5).max(0.0));
                                if transport_button(ui, "prev", false)
                                    .on_hover_text("Previous track")
                                    .clicked()
                                {
                                    self.prev_track();
                                }
                                // While the track is being fetched the button shows a
                                // turning arc rather than a play or pause icon: an
                                // item that is buffering says so instead of looking
                                // like the play icon (the original's own state name
                                // for this is `isBuffering`).
                                let buffering = self.audio.is_buffering();
                                let icon = if buffering {
                                    "buffering"
                                } else if self.playing {
                                    "pause"
                                } else {
                                    "play"
                                };
                                let hint = match icon {
                                    "buffering" => "The track is still arriving — press to pause (Space)",
                                    "pause" => "Pause (Space)",
                                    _ => "Play (Space)",
                                };
                                if transport_button(ui, icon, true).on_hover_text(hint).clicked() {
                                    self.toggle_play();
                                }
                                if transport_button(ui, "next", false)
                                    .on_hover_text("Next track")
                                    .clicked()
                                {
                                    self.next_track();
                                }
                                if buffering {
                                    ui.label(egui::RichText::new("buffering…").size(theme::SIZE_SMALL).color(theme::ACCENT_TEXT));
                                }
                            });
                            ui.horizontal(|ui| {
                                let time = |ui: &mut egui::Ui, s: u32, align: egui::Align| {
                                    let layout = if align == egui::Align::Max {
                                        egui::Layout::right_to_left(egui::Align::Center)
                                    } else {
                                        egui::Layout::left_to_right(egui::Align::Center)
                                    };
                                    ui.allocate_ui_with_layout(egui::vec2(shell::TIME_WIDTH, 18.0), layout, |ui| {
                                        ui.set_min_width(shell::TIME_WIDTH);
                                        ui.label(
                                            egui::RichText::new(Catalog::fmt_duration(s))
                                                .size(theme::SIZE_SMALL)
                                                .color(TEXT_DIM),
                                        );
                                    });
                                };
                                time(ui, self.position_s as u32, egui::Align::Max);
                                let (_, input) = shell::level_bar(
                                    ui,
                                    shell::seek_fraction(self.position_s, dur),
                                    layout.seek_width(),
                                    "Seek",
                                    |f| format!("go to {}", Catalog::fmt_duration((f * dur as f32) as u32)),
                                );
                                let target = match input {
                                    Some(shell::BarInput::Point(f)) => Some(f * dur as f32),
                                    Some(shell::BarInput::Step(sign)) => {
                                        Some(shell::seek_by(self.position_s, dur, sign * shell::SEEK_STEP_S))
                                    }
                                    None => None,
                                };
                                if let Some(at) = target {
                                    self.position_s = at;
                                    self.audio.seek(self.position_s);
                                }
                                time(ui, dur, egui::Align::Min);
                            });
                        },
                    );
                    ui.add_space(shell::PLAYER_GAP);

                    // The volume, and under it the status line: the quality the
                    // sound plays at, or why there is none ("no sound — …").
                    // Both keep to the window's right edge.
                    ui.allocate_ui_with_layout(
                        egui::vec2(layout.volume, height),
                        egui::Layout::top_down(egui::Align::Max),
                        |ui| {
                            ui.set_min_size(egui::vec2(layout.volume, height));
                            ui.spacing_mut().item_spacing = egui::vec2(theme::GAP_M, 4.0);
                            // Level with the middle of the transport buttons.
                            ui.add_space(14.0);
                            let row = layout.volume.min(220.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(row, 18.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let width = row - 54.0;
                                    let (_, input) = shell::level_bar(ui, self.volume, width, "Volume", |f| {
                                        format!("volume {:.0} %", f * 100.0)
                                    });
                                    let set = match input {
                                        Some(shell::BarInput::Point(f)) => Some(f),
                                        Some(shell::BarInput::Step(sign)) => Some(self.volume + sign * shell::VOLUME_STEP),
                                        None => None,
                                    };
                                    if let Some(v) = set {
                                        self.volume = v.clamp(0.0, 1.0);
                                        self.audio.set_volume(self.volume);
                                    }
                                    ui.label(egui::RichText::new("volume").size(theme::SIZE_SMALL).color(TEXT_DIM));
                                },
                            );
                            ui.add_space(2.0);
                            shell::status_line(ui, &self.status, layout.volume.min(320.0));
                        },
                    );
                });
            });
    }

    fn discover(&mut self, ui: &mut egui::Ui) {
        let maxw = ui.available_width() - 24.0;
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            // An album or artist page is a list view: it ends where the other
            // lists end.
            if self.page_open() {
                ui.set_max_width(ui.available_width().min(LIST_MAX_W));
            }
            if self.remote_artist_page.is_some() {
                self.remote_artist_page_ui(ui);
                return;
            }
            if self.remote_album_page.is_some() {
                self.remote_album_page_ui(ui);
                return;
            }
            if let Some(aid) = self.open_artist {
                self.artist_page(ui, aid);
                return;
            }
            if let Some(aid) = self.open_album {
                self.album_page(ui, aid);
                return;
            }
            ui.add_space(6.0);
            let mut do_refresh_all = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(heading("Discover"));
                ui.add_space(theme::GAP_M);
                if shell::primary_button(ui, "Refresh all", theme::SIZE_BODY)
                    .on_hover_text(
                        "Rotate all recommendations immediately with 0% overlap and top up fresh discoveries in the background when needed.",
                    )
                    .clicked()
                {
                    do_refresh_all = true;
                }
            });
            if do_refresh_all {
                self.refresh_all();
            }
            wrapped(ui,
                "Your Qobuz library and what you play here, re-ranked by this app's own suggestion engine — plus fresh candidates pulled from Qobuz itself, so the list is not just the records you already hold. Below the track shelf, an album suggester offers whole releases rather than single tracks. No 'top 50 similar artists'.",
                12.5, TEXT_DIM, maxw);
            ui.add_space(4.0);
            if !self.library_status.is_empty() {
                ui.label(egui::RichText::new(self.library_status.clone()).size(11.5).color(theme::ACCENT_TEXT));
            }
            if !self.topup_banner.is_empty() {
                ui.label(
                    egui::RichText::new(self.topup_banner.clone())
                        .size(11.5)
                        .color(theme::ACCENT_TEXT),
                );
            } else if !self.upstream_status.is_empty() {
                ui.label(
                    egui::RichText::new(self.upstream_status.clone())
                        .size(11.5)
                        .color(TEXT_DIM),
                );
            }
            if self.cat.is_empty() {
                self.whats_new_card(ui, maxw);
                ui.add_space(10.0);
                if self.lib_state == LibState::Loading {
                    // First run, no saved copy yet: show the shape of what is
                    // coming instead of an empty screen, so the wait reads as
                    // work rather than as an app with nothing in it.
                    wrapped(
                        ui,
                        "Reading your library from Qobuz — the first read takes a few seconds. After that the library is kept on this computer, so the app opens with it already in place.",
                        12.5,
                        TEXT_DIM,
                        maxw,
                    );
                    ui.add_space(18.0);
                    loading_skeleton(ui, 2);
                } else if empty_note(
                    ui,
                    "Nothing is loaded yet. Your Qobuz library fills this screen; save a few records on the account and press Refresh from Qobuz on the Library screen.",
                    Some(("Open Library", "The Library screen, where Refresh from Qobuz reads the account again.")),
                    maxw,
                ) {
                    self.view = View::Library;
                }
                return;
            }
            ui.add_space(6.0);
            // The update notice, when this copy has run a version before this
            // one. It appears once, right under the welcome, until it is read.
            self.whats_new_card(ui, maxw);
            ui.add_space(6.0);

            // genre chips, the DiscoverGenreSelector of the original
            ui.scope(|ui| {
            ui.set_max_width((ui.available_width() - 20.0).max(240.0));
            ui.horizontal_wrapped(|ui| {
                if ui.selectable_label(self.genre_filter.is_none(), "all genres").clicked() {
                    self.genre_filter = None;
                    self.refresh_suggestions();
                }
                let genres = self.cat.genres.clone();
                for g in genres.iter() {
                    let sel = self.genre_filter.as_deref() == Some(g.as_str());
                    if ui.selectable_label(sel, g).clicked() {
                        self.genre_filter = if sel { None } else { Some(g.clone()) };
                        self.refresh_suggestions();
                        break;
                    }
                }
            });
            });
            ui.add_space(theme::GAP_SECTION);

            // "Your taste" — the DISCOVER_YOUR_TASTE shelf, from the engine
            self.suggestion_row(ui, "Your taste (from your Qobuz library and plays)", 6, true);

            section_break(ui, maxw);
            // The album suggester: the same engine, suggesting whole releases
            // rather than single tracks.
            self.album_suggestion_row(ui, "Albums to discover (full releases, not single tracks)", 8, true, maxw);

            for p in self.cat.playlists.clone() {
                let title = format!("{} — {}", p.title, p.tag);
                section_break(ui, maxw);
                // The title on its own line and the playlist's own description
                // under it: beside the title a long description would run off
                // the right edge.
                ui.label(shell::page_section(&title));
                if !p.description.is_empty() {
                    section_caption(ui, &p.description, maxw);
                }
                ui.add_space(theme::GAP_XS);
                if p.track_ids.is_empty() {
                    ui.label(
                        egui::RichText::new("its tracks were not expanded at load time — open it on the Library screen")
                            .size(theme::SIZE_CAPTION)
                            .color(TEXT_DIM),
                    );
                } else {
                    self.track_row(ui, &p.track_ids[..p.track_ids.len().min(8)], PlaySource::Library, false);
                }
            }
        });
    }

    fn suggestion_row(&mut self, ui: &mut egui::Ui, heading: &str, n: usize, explain: bool) {
        ui.horizontal(|ui| {
            ui.label(shell::page_section(heading));
            // The original's own name for the dynamic/suggest feature is
            // **Autoplay**: `Lcx8;->f` (classes3.dex @00cf–00e6) builds the
            // request's `TrackingPath` with the label "Autoplay" and the value
            // "1", and names the tracking source "Autoplay" too; its switch is
            // the string resource `settings_player_autoplay` = "Autoplay",
            // described by `settings_player_autoplay_desc` = "Continue playing
            // similar content at the end of the queue." Pressing this queues
            // the whole suggestion batch, which is that continuation.
            if ui
                .button("Autoplay")
                .on_hover_text("Continue playing similar content at the end of the queue.")
                .clicked()
            {
                // The original's own autoplay request asks for
                // `taste::AUTOPLAY_LIMIT` tracks (`Lcx8;->f`, `const/16 v6,
                // 0x32`), so that is how much it queues — the rest of the page
                // stays where it is.
                let ids: Vec<usize> = self
                    .suggestions
                    .iter()
                    .take(AUTOPLAY_LIMIT)
                    .map(|s| s.track_id)
                    .collect();
                let flags = vec![true; ids.len()];
                self.set_queue(ids, flags);
                if let Some(first) = self.queue.first().copied() {
                    self.play_track(first, true, PlaySource::Suggestion);
                }
            }
            if self.suggestions.is_empty() {
                // The original's own empty state for Autoplay:
                // `player_queue_autoplay_no_track_found_title` = "No autoplay
                // tracks found", `…_content` = "Try adding new tracks to your
                // queue." (res/values/strings.xml).
                ui.label(
                    egui::RichText::new("No autoplay tracks found")
                        .size(11.5)
                        .color(TEXT_DIM),
                )
                .on_hover_text("Try adding new tracks to your queue.");
            }
        });
        // Its own line, under the buttons: on the button row it had to give up
        // all its width to them, and a shelf should still say what it is doing.
        wrapped(
            ui,
            &format!(
                "up to {}% of each batch is a deliberate stretch, and only ever from music you have not listened to · {} from Qobuz, outside your library · new discoveries are offered as {}",
                (self.settings.tuning.exploration_share * 100.0).round(),
                self.cat.upstream_count(),
                if self.settings.tuning.album_level_new_discoveries {
                    "whole releases (an hour, not a song)"
                } else {
                    "single tracks"
                },
            ),
            theme::SIZE_CAPTION,
            TEXT_DIM,
            ui.available_width(),
        );
        ui.add_space(theme::GAP_XS);
        let items: Vec<Suggestion> = self.suggestions.iter().take(n).cloned().collect();
        let mut play: Option<usize> = None;
        // A new discovery offered as its whole release: the album to queue.
        let mut play_album: Option<usize> = None;
        let mut open: Option<usize> = None;
        let mut enqueue: Option<usize> = None;
        egui::ScrollArea::horizontal().id_salt(("sug", heading)).show(ui, |ui| {
            ui.with_layout(shelf_layout(), |ui| {
                for (i, s) in items.iter().enumerate() {
                    // The album-level treatment, on the track shelf: a
                    // **new-discovery** suggestion (a record from Qobuz the
                    // library does not hold) is offered as the whole release it
                    // came from, so one suggestion is something to listen to for
                    // an hour rather than a single song. A track the person
                    // already holds stays a track — the shelf is for discovery,
                    // not for re-listing the library. `track_offered_as_release`
                    // is the rule, kept in `taste` so it is tested without a window.
                    let as_release = resonance_taste::track_offered_as_release(
                        &self.cat,
                        &self.settings.tuning,
                        s.track_id,
                    );
                    // Everything the card draws is copied out of the catalogue
                    // before the card is built: the "menu" button opens a menu,
                    // which needs the app itself, and a borrow of the catalogue
                    // cannot be held across that.
                    let track_id = s.track_id;
                    let track_row = &self.cat.tracks[track_id];
                    let track_title = track_row.title.clone();
                    let artist_name = self.cat.artist_name(track_row.artist_id).to_string();
                    let album_id = track_row.album_id;
                    let hires = track_row.hires;
                    let cover = track_row.cover.clone();
                    let album_title = self.cat.album_title(album_id).to_string();
                    let album_artist = self
                        .cat
                        .artists
                        .get(self.cat.albums[album_id].artist_id)
                        .map(|a| a.name.clone())
                        .unwrap_or_default();
                    let album_size = match self.cat.albums[album_id].known_size() {
                        Some(1) => "1 track".to_string(),
                        Some(n) => format!("{n} tracks"),
                        None => "whole release".to_string(),
                    };
                    let why = crate::taste_text::first_reason(&s.reasons);
                    let why = if s.exploratory {
                        format!("stretch: {why}")
                    } else {
                        why
                    };
                    let why_colour = if s.exploratory { theme::ACCENT_TEXT } else { TEXT_DIM };
                    ui.allocate_ui(egui::vec2(178.0, 236.0), |ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width(170.0);
                            if art(ui, &self.covers, egui::vec2(154.0, 130.0), album_id, hires, cover.as_deref())
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(format!("Open {album_title}"))
                                .clicked()
                            {
                                open = Some(album_id);
                            }
                            if as_release {
                                card_line(ui, &album_title, 12.5, TEXT);
                                card_line(ui, &album_artist, 11.5, TEXT_DIM);
                                card_lines(
                                    ui,
                                    &format!("the release behind this discovery · {album_size}"),
                                    TEXT_DIM,
                                );
                                if explain {
                                    card_lines(ui, &why, why_colour);
                                }
                                ui.horizontal(|ui| {
                                    if card_button(ui, true, "Play release")
                                        .on_hover_text("Queue the release and the rest of this For you page behind it — an hour of listening, not one song.")
                                        .clicked()
                                    {
                                        play_album = Some(album_id);
                                    }
                                    if card_button(ui, true, "menu")
                                        .on_hover_text("This release's own menu.")
                                        .clicked()
                                    {
                                        let at = ui.min_rect().left_top();
                                        self.open_menu(MenuTarget::Album { id: album_id }, album_title.clone(), at);
                                    }
                                });
                            } else {
                                card_line(ui, &track_title, 12.5, TEXT);
                                card_line(ui, &artist_name, 11.5, TEXT_DIM);
                                // No release line on a track card: the same
                                // room is left, so its buttons stay level
                                // with a release card's beside it.
                                ui.add_space(card_lines_height(ui) + ui.spacing().item_spacing.y);
                                if explain {
                                    card_lines(ui, &why, why_colour);
                                }
                                ui.horizontal(|ui| {
                                    if card_button(ui, true, "Play")
                                        .on_hover_text("Play this one, and queue the rest of this For you page behind it.")
                                        .clicked()
                                    {
                                        play = Some(i);
                                    }
                                    if card_button(ui, true, "queue")
                                        .on_hover_text("options_action_addToQueue = \"Add to play queue\"")
                                        .clicked()
                                    {
                                        enqueue = Some(track_id);
                                    }
                                    if card_button(ui, true, "menu")
                                        .on_hover_text("This track's own menu: its release, its artist, and the queue actions.")
                                        .clicked()
                                    {
                                        let at = ui.min_rect().left_top();
                                        self.open_menu(MenuTarget::Track { id: track_id }, track_title.clone(), at);
                                    }
                                });
                            }
                        });
                    });
                }
            });
        });
        // A play from For you takes the whole batch with it — that is the person's
        // own report, turned into the rule: the rest of the suggestions are queued
        // behind the one that was pressed.
        if let Some(i) = play {
            self.play_page_from(i);
        }
        if let Some(a) = play_album {
            self.play_release_with_batch(a);
        }
        if let Some(id) = enqueue {
            let at = self.enqueue(id, true);
            self.queue_status = format!("Added to queue. (item {})", at + 1);
            self.status = "Added to queue.".to_string();
        }
        if let Some(a) = open {
            self.open_album_page(a);
        }
    }

    /// The album suggester's shelf: whole releases instead of single tracks.
    /// Each card is a release — its cover, its name, its artist, how many tracks
    /// it holds and why it was picked — with a button that queues the whole
    /// release and one that opens it. Built from the same taste profile and the
    /// same `album/suggest` records the track row is, so the two shelves agree
    /// about what the person likes.
    fn album_suggestion_row(
        &mut self,
        ui: &mut egui::Ui,
        heading: &str,
        n: usize,
        explain: bool,
        // The panel width, taken before any horizontal shelf widened the ui: a
        // paragraph drawn after one would otherwise wrap past the right edge.
        maxw: f32,
    ) {
        let upstream_releases = self
            .cat
            .albums
            .iter()
            .filter(|a| {
                !a.track_ids.is_empty()
                    && a.track_ids.iter().all(|&t| !self.cat.tracks[t].in_library)
            })
            .count();
        ui.scope(|ui| {
            ui.set_max_width(maxw);
            ui.horizontal(|ui| {
                ui.label(shell::page_section(heading));
            });
        });
        wrapped(
            ui,
            &format!(
                "whole releases · {} of them · singles are never offered: Qobuz's own release kind decides, never the number of tracks loaded here · EPs are {}{} · up to {}% of each batch is a deliberate stretch, and only ever from music you have not listened to · {} pulled from Qobuz, outside your library{}",
                self.cat.offerable_albums(self.settings.tuning.include_eps_in_albums),
                if self.settings.tuning.include_eps_in_albums { "included" } else { "left out" },
                if self.settings.tuning.include_eps_in_albums {
                    format!(" ({} in the catalogue)", self.cat.ep_releases())
                } else {
                    String::new()
                },
                (self.settings.tuning.exploration_share * 100.0).round(),
                upstream_releases,
                if self.cat.undescribed_releases() > 0 {
                    format!(
                        " · {} held back: Qobuz has not said what kind they are",
                        self.cat.undescribed_releases()
                    )
                } else {
                    String::new()
                }
            ),
            theme::SIZE_CAPTION,
            TEXT_DIM,
            maxw,
        );
        wrapped(ui,
            "A release is worth more than a track, so this shelf is not the track list re-drawn: every record is scored on its strongest fit, only one release per artist is offered at a time, and a release the account does not hold outranks one it does — the point is music you do not already have.",
            theme::SIZE_CAPTION, TEXT_DIM, maxw);
        ui.add_space(theme::GAP_XS);
        if self.album_suggestions.is_empty() {
            if empty_note(
                ui,
                "No release suggestions yet — play something, or press Refresh all, and this fills in.",
                Some(("Refresh all", "Rotate your recommendations now and top up fresh discoveries from Qobuz when needed.")),
                maxw,
            ) {
                self.refresh_all();
            }
            return;
        }
        let items: Vec<AlbumSuggestion> = self.album_suggestions.iter().take(n).cloned().collect();
        let mut play_album: Option<usize> = None;
        let mut open: Option<usize> = None;
        egui::ScrollArea::horizontal()
            .id_salt(("albumsug", heading))
            .show(ui, |ui| {
                ui.with_layout(shelf_layout(), |ui| {
                    for (i, s) in items.iter().enumerate() {
                        let a = self.cat.albums[s.album_id].clone();
                        let artist = self.cat.artist_name(a.artist_id).to_string();
                        ui.allocate_ui(egui::vec2(178.0, 268.0), |ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width(170.0);
                                let cover = a.cover.clone();
                                if art(
                                    ui,
                                    &self.covers,
                                    egui::vec2(154.0, 130.0),
                                    seed_of(&a.qobuz_id),
                                    a.hires,
                                    cover.as_deref(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(format!("Open {}", a.title))
                                .clicked()
                                {
                                    open = Some(a.id);
                                }
                                card_line(ui, &a.title, 12.5, TEXT);
                                card_line(ui, &artist, 11.5, TEXT_DIM);
                                // The release's own size, not the number of its tracks
                                // this app happens to hold (a nine-track album with one
                                // track saved here still reads "9 tracks"). The kind is
                                // only worth a word when it is not a plain album; singles
                                // are not on this shelf at all.
                                let kind = a.kind_label();
                                // The release's own size as Qobuz reported it.
                                // When Qobuz has not said, the card says so
                                // instead of printing a number it invented from
                                // the tracks loaded here — that invented "1
                                // track" is what the person kept seeing.
                                let size = match a.known_size() {
                                    Some(1) => "1 track".to_string(),
                                    Some(n) => format!("{n} tracks"),
                                    None => "size not given by Qobuz".to_string(),
                                };
                                card_line(
                                    ui,
                                    &format!(
                                        "{} · {}{} · {size}",
                                        a.year,
                                        if a.genre.is_empty() { "—" } else { a.genre.as_str() },
                                        if kind == "album" { String::new() } else { format!(" · {kind}") },
                                    ),
                                    theme::SIZE_CAPTION,
                                    TEXT_DIM,
                                );
                                if explain {
                                    let why = crate::taste_text::first_reason(&s.reasons);
                                    let text = if s.exploratory {
                                        format!("stretch: {why}")
                                    } else {
                                        why
                                    };
                                    card_lines(
                                        ui,
                                        &text,
                                        if s.exploratory { theme::ACCENT_TEXT } else { TEXT_DIM },
                                    );
                                }
                                ui.horizontal(|ui| {
                                    let has_tracks = !a.track_ids.is_empty();
                                    if card_button(ui, has_tracks, "Play album")
                                        .on_hover_text("Queue this release, and the rest of the album shelf behind it — so the play does not stop at one record.")
                                        .clicked()
                                    {
                                        play_album = Some(i);
                                    }
                                    if card_button(ui, true, "Open")
                                        .on_hover_text("The release's own page.")
                                        .clicked()
                                    {
                                        open = Some(a.id);
                                    }
                                    if card_button(ui, true, "menu")
                                        .on_hover_text("The release's own menu: play, queue, open, and its artist.")
                                        .clicked()
                                    {
                                        let at = ui.min_rect().left_top();
                                        self.open_menu(MenuTarget::Album { id: a.id }, a.title.clone(), at);
                                    }
                                });
                            });
                        });
                    }
                });
            });
        // A play from this shelf is where the listening starts: the chosen release
        // *and* the releases behind it on the shelf go into the queue, which is
        // what was missing when a For you play left nothing behind it.
        if let Some(i) = play_album {
            self.play_album_shelf_from(i);
        }
        if let Some(a) = open {
            self.open_album_page(a);
        }
    }

    /// A list of track rows (an album's or an artist's tracks, a playlist on
    /// Discover, the For you mix), in the one track-row pattern: the ▶ first,
    /// then the length, the cover, the title (a click opens its release), the
    /// artist, genre, Hi-Res and the Save button, and the ⋮ at the far end. A
    /// right-click or a held press anywhere on the row opens the same menu as
    /// the ⋮ (Play, Play next, Add to play queue, See Release, Go to artist
    /// page, Add to favorite).
    fn track_row(&mut self, ui: &mut egui::Ui, ids: &[usize], source: PlaySource, with_why: bool) {
        let mut play: Option<usize> = None;
        let mut fav: Option<usize> = None;
        let mut open: Option<usize> = None;
        let mut menu: Option<(usize, String, egui::Pos2)> = None;
        let highlight = self.highlight_track.clone();
        let mut matched_highlight = false;
        for id in ids {
            let t = self.cat.tracks[*id].clone();
            let is_now = self.now_playing == Some(*id);
            let chosen = highlight.as_deref() == Some(t.qobuz_id.as_str());
            if chosen {
                matched_highlight = true;
            }
            let fill = if is_now {
                Some(ACCENT.gamma_multiply(0.18))
            } else if chosen {
                Some(ACCENT.gamma_multiply(0.14))
            } else {
                None
            };
            let saved = self.favourites.contains(id);
            let artist = self.cat.artist_name(t.artist_id).to_string();
            let (row, ()) = list_row_filled(
                ui,
                egui::Id::new(("track-row", *id)),
                TRACK_ROW_H,
                true,
                fill,
                |ui| {
                    if row_play_mark(ui, Mark::Play, true, "Play this track.") {
                        play = Some(*id);
                    }
                    ui.label(
                        egui::RichText::new(format!("{:>4}", Catalog::fmt_duration(t.duration_s)))
                            .size(11.5)
                            .color(TEXT_DIM)
                            .monospace(),
                    );
                    ui.allocate_ui(egui::vec2(34.0, 18.0), |ui| {
                        art(ui, &self.covers, egui::vec2(30.0, 18.0), t.album_id, false, t.cover.as_deref());
                    });
                    // The ⋮ at the far end, then the rest from the left.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let more = row_menu_button(ui);
                        if more.clicked() {
                            menu = Some((*id, t.title.clone(), more.rect.left_bottom()));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let w = ui.available_width() - 300.0;
                            ui.allocate_ui(egui::vec2(w.max(180.0), 18.0), |ui| {
                                if ui
                                    .add(
                                        egui::Label::new(egui::RichText::new(t.title.clone()).size(13.0).color(TEXT))
                                            .truncate()
                                            .sense(egui::Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    open = Some(t.album_id);
                                }
                            });
                            ui.label(egui::RichText::new(artist.clone()).size(12.0).color(TEXT_DIM));
                            ui.label(egui::RichText::new(t.genre.clone()).size(11.0).color(TEXT_DIM));
                            if t.hires {
                                ui.label(egui::RichText::new("Hi-Res").size(10.0).color(theme::ACCENT_TEXT));
                            }
                            if ui
                                .small_button(if saved { "Saved" } else { "Save" })
                                .on_hover_text(if saved {
                                    "In your Qobuz favourites — press to take it out."
                                } else {
                                    "Add it to your Qobuz favourites."
                                })
                                .clicked()
                            {
                                fav = Some(*id);
                            }
                            if with_why {
                                ui.label(egui::RichText::new("suggested").size(10.0).color(theme::ACCENT_TEXT));
                            }
                        });
                    });
                },
            );
            let row = row.on_hover_text_at_pointer("▶ plays it · right-click, hold or ⋮ for its menu");
            if row.double_clicked() {
                play = Some(*id);
            }
            self.row_gesture(ui, &row, MenuTarget::Track { id: *id }, &t.title);
            if chosen {
                ui.scroll_to_rect(row.rect, Some(egui::Align::Center));
            }
        }
        if matched_highlight {
            self.highlight_track = None;
        }
        if let Some((id, title, at)) = menu {
            self.open_menu(MenuTarget::Track { id }, title, at);
        }
        if let Some(id) = play {
            self.play_track(id, false, source);
        }
        if let Some(id) = fav {
            self.toggle_favourite(id);
        }
        if let Some(a) = open {
            self.open_album_page(a);
        }
    }

    /// The update notice: what changed in this version since the one this
    /// computer last ran, and what changed in any version between them.
    ///
    /// It is drawn only when there is something to say — a copy that has run
    /// this version before shows nothing — and it goes away for good once the
    /// person says they have read it, because the same words are kept on About
    /// this build afterwards.
    fn whats_new_card(&mut self, ui: &mut egui::Ui, maxw: f32) {
        if self.version.unseen.is_empty() {
            return;
        }
        let unseen = self.version.unseen.clone();
        let previous = self.version.previous.map(|v| v.to_string());
        let w = (maxw.min(theme::CONTENT_MAX) - 34.0).max(240.0);
        let mut got_it = false;
        let mut read_all = false;

        egui::Frame::none()
            .fill(PANEL)
            .stroke(egui::Stroke::new(1.0_f32, ACCENT))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::same(14.0))
            .show(ui, |ui| {
                ui.set_max_width(w + 20.0);
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(format!("WHAT'S NEW IN {}", version::VERSION_TEXT))
                                .family(theme::bold())
                                .size(13.0)
                                .color(theme::ACCENT_TEXT),
                        );
                        let since = match &previous {
                            Some(p) => format!(
                                "· this computer last ran {} — {} release{} since",
                                p,
                                unseen.len(),
                                if unseen.len() == 1 { "" } else { "s" }
                            ),
                            None => format!(
                                "· {} release{} in this version",
                                unseen.len(),
                                if unseen.len() == 1 { "" } else { "s" }
                            ),
                        };
                        ui.label(egui::RichText::new(since).size(11.0).color(TEXT_DIM));
                    });
                    ui.add_space(6.0);
                    for (i, r) in unseen.iter().enumerate() {
                        if i > 0 {
                            ui.add_space(8.0);
                        }
                        ui.label(
                            egui::RichText::new(format!("{} — {} — {}", r.name(), r.date, r.title))
                                .size(13.0)
                                .strong()
                                .color(TEXT),
                        );
                        if i == 0 {
                            // This version: the changes themselves, a handful of
                            // them, with the rest one click away.
                            for c in r.changes.iter().take(4) {
                                change_line(ui, c.kind, &c.text, w, 2);
                            }
                            if r.changes.len() > 4 {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "… and {} more in this version",
                                        r.changes.len() - 4
                                    ))
                                    .size(11.5)
                                    .color(TEXT_DIM),
                                );
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(format!("  {}", r.tally_line()))
                                    .size(11.5)
                                    .color(TEXT_DIM),
                            );
                        }
                    }
                    ui.add_space(12.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Read the whole history").clicked() {
                            read_all = true;
                        }
                        if ui
                            .button("Got it — don't show this again")
                            .on_hover_text(format!(
                                "The notes stay on About this build; this only marks {} as read.",
                                version::VERSION_TEXT
                            ))
                            .clicked()
                        {
                            got_it = true;
                        }
                    });
                });
            });

        if got_it {
            self.version.acknowledge();
        }
        if read_all {
            self.view = View::About;
        }
    }

    /// An album opened from a result that the catalogue does not hold: the
    /// candidate's own title/artist/cover while `album/get` runs, then the normal
    /// release page as soon as its tracks are merged.
    fn remote_album_page_ui(&mut self, ui: &mut egui::Ui) {
        let Some(page) = self.remote_album_page.clone() else {
            return;
        };
        if self.page_back(ui) {
            return;
        }
        let mut retry = false;
        ui.horizontal(|ui| {
            art(
                ui,
                &self.covers,
                egui::vec2(150.0, 150.0),
                seed_of(&page.qobuz_id),
                false,
                page.cover.as_deref(),
            );
            ui.vertical(|ui| {
                ui.add_space(6.0);
                let title = if page.title.is_empty() {
                    "This release".to_string()
                } else {
                    page.title.clone()
                };
                ui.label(egui::RichText::new(title).size(24.0).strong().color(TEXT))
                    .on_hover_text(format!("qobuz album {}", page.qobuz_id));
                if !page.artist.is_empty() {
                    ui.label(
                        egui::RichText::new(&page.artist)
                            .size(theme::SIZE_LEAD)
                            .color(TEXT_DIM),
                    );
                }
                ui.label(
                    egui::RichText::new(
                        "not in your library yet · this page is being read from Qobuz",
                    )
                    .size(theme::SIZE_CAPTION)
                    .color(TEXT_DIM),
                );
                ui.add_space(theme::GAP_XS);
                if page.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("asking Qobuz for the release…")
                                .size(theme::SIZE_BODY)
                                .color(TEXT_DIM),
                        );
                    });
                }
            });
        });
        // A fetch that failed: the one empty state, under the header, in the
        // failure tone, with the way to ask again.
        if !page.error.is_empty() {
            ui.add_space(theme::GAP_M);
            retry = shell::empty_state(
                ui,
                shell::EmptyLook { tone: StatusTone::Failed, ..Default::default() },
                &page.error,
                &[("Try again", "Ask Qobuz for this release once more (album/get)")],
                LIST_MAX_W,
            )
            .pressed()
                == Some(0);
        }
        if retry {
            if let Some(p) = self.remote_album_page.as_mut() {
                if p.retry() {
                    let qid = p.qobuz_id.clone();
                    self.start_album_fetch(&qid);
                }
            }
        }
    }

    /// An artist opened from a result that the catalogue does not hold:
    /// `artist/get?extra=albums`, one call, with the releases it answered.
    fn remote_artist_page_ui(&mut self, ui: &mut egui::Ui) {
        let Some(page) = self.remote_artist_page.clone() else {
            return;
        };
        if self.page_back(ui) {
            return;
        }
        let mut retry = false;
        ui.horizontal(|ui| {
            art(
                ui,
                &self.covers,
                egui::vec2(120.0, 120.0),
                seed_of(&page.qobuz_id),
                false,
                page.cover.as_deref(),
            );
            ui.vertical(|ui| {
                ui.add_space(theme::GAP_XS);
                ui.label(
                    egui::RichText::new(if page.name.is_empty() {
                        "This artist"
                    } else {
                        &page.name
                    })
                    .size(24.0)
                    .strong()
                    .color(TEXT),
                )
                .on_hover_text(format!("qobuz artist {}", page.qobuz_id));
                ui.label(
                    egui::RichText::new(remote_artist_line(&page.genre, page.albums.len()))
                        .size(theme::SIZE_BODY_LARGE)
                        .color(TEXT_DIM),
                );
                ui.add_space(theme::GAP_XS);
                if page.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("asking Qobuz for this artist's releases…")
                                .size(theme::SIZE_BODY)
                                .color(TEXT_DIM),
                        );
                    });
                }
            });
        });
        // A fetch that failed: the one empty state, under the header, in the
        // failure tone, with the way to ask again.
        if !page.error.is_empty() {
            ui.add_space(theme::GAP_M);
            retry = shell::empty_state(
                ui,
                shell::EmptyLook { tone: StatusTone::Failed, ..Default::default() },
                &page.error,
                &[("Try again", "Ask Qobuz for this artist once more (artist/get?extra=albums)")],
                LIST_MAX_W,
            )
            .pressed()
                == Some(0);
        }
        if retry {
            if let Some(p) = self.remote_artist_page.as_mut() {
                if p.retry() {
                    let qid = p.qobuz_id.clone();
                    self.start_artist_fetch(&qid);
                }
            }
            return;
        }
        if page.albums.is_empty() {
            if !page.loading {
                ui.add_space(theme::GAP_M);
                empty_note(ui, "No releases came back for this artist.", None, LIST_MAX_W);
            }
            return;
        }
        ui.add_space(theme::GAP_SECTION);
        shell::section_header(ui, "Releases", Some(page.albums.len()));
        let mut open: Option<(String, Candidate)> = None;
        for a in &page.albums {
            let row = clickable_row(ui, ("remote-artist-album", &a.id), |ui| {
                ui.horizontal(|ui| {
                    art(
                        ui,
                        &self.covers,
                        egui::vec2(42.0, 42.0),
                        seed_of(&a.id),
                        a.hires,
                        a.cover.as_deref(),
                    );
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&a.title)
                                    .size(theme::SIZE_LEAD)
                                    .color(TEXT),
                            );
                            if a.hires {
                                ui.label(
                                    egui::RichText::new("Hi-Res")
                                        .size(theme::SIZE_TINY)
                                        .color(theme::ACCENT_TEXT),
                                );
                            }
                        });
                        let line = release_line(&a.artist, a.year, a.tracks_count);
                        if !line.is_empty() {
                            ui.label(
                                egui::RichText::new(line)
                                    .size(theme::SIZE_XSMALL)
                                    .color(TEXT_DIM),
                            );
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(a.kind_label())
                                .size(theme::SIZE_TINY)
                                .color(TEXT_DIM),
                        );
                    });
                });
            });
            let resp = row.response.on_hover_text_at_pointer(
                "Click to open this release · right-click or hold for its menu",
            );
            self.row_gesture(
                ui,
                &resp,
                MenuTarget::Remote {
                    kind: Kind::Album,
                    id: a.id.clone(),
                    album_id: a.id.clone(),
                    title: a.title.clone(),
                    artist: a.artist.clone(),
                    genre: a.genre.clone(),
                    cover: a.cover.clone(),
                },
                &a.title,
            );
            if resp.clicked() {
                open = Some((
                    a.id.clone(),
                    Candidate {
                        kind: Kind::Album,
                        id: a.id.clone(),
                        title: a.title.clone(),
                        artist: a.artist.clone(),
                        album: a.title.clone(),
                        album_id: a.id.clone(),
                        artist_id: page.qobuz_id.clone(),
                        label: a.label.clone(),
                        genre: a.genre.clone(),
                        year: a.year,
                        duration_s: 0,
                        hires: a.hires,
                        cover: a.cover.clone(),
                        in_library: false,
                        library_id: None,
                        plays: 0,
                        group_pos: None,
                        top_pos: None,
                    },
                ));
            }
        }
        if let Some((qid, c)) = open {
            // `open_album_qid` pushes the artist page (still open here) before it
            // clears it, so Back returns to this artist.
            self.open_album_qid(&qid, Some(c));
        }
    }

    /// The album and artist pages' way back, the same button on both and always
    /// on its own line above the page's header, where the eye looks for it. It
    /// returns to whatever opened the page — a screen, or another album or
    /// artist (`go_back`). `true` when it was pressed, so the page stops drawing.
    fn page_back(&mut self, ui: &mut egui::Ui) -> bool {
        let back = ui
            .add(
                egui::Button::new(egui::RichText::new("‹ Back").size(theme::SIZE_LEAD))
                    .min_size(egui::vec2(0.0, 26.0)),
            )
            .on_hover_text("Back to the screen, album or artist that opened this page.")
            .clicked();
        if back {
            self.go_back();
        }
        ui.add_space(theme::GAP_M);
        back
    }

    fn album_page(&mut self, ui: &mut egui::Ui, album_id: usize) {
        if self.page_back(ui) {
            return;
        }
        let a = self.cat.album(album_id).clone();
        let artist = self.cat.artist_name(a.artist_id).to_string();
        ui.horizontal(|ui| {
            art(ui, &self.covers, egui::vec2(150.0, 150.0), a.id, a.hires, a.cover.as_deref());
            ui.add_space(theme::GAP_S);
            ui.vertical(|ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(a.title.clone())
                            .size(theme::SIZE_PAGE_TITLE)
                            .strong()
                            .color(TEXT),
                    )
                    .wrap(),
                )
                .on_hover_text(format!("qobuz album {}", a.qobuz_id));
                ui.add_space(theme::GAP_XS);
                ui.label(
                    egui::RichText::new(format!("{artist} · {} · {}", a.year, a.genre))
                        .size(theme::SIZE_ROW_TITLE)
                        .color(TEXT),
                );
                // The release's own size comes from Qobuz's album object; the
                // tracks this app holds are only the ones that were loaded. A
                // one-track release is a single, which Qobuz lists as a
                // "release" beside its albums.
                let held = a.track_ids.len();
                let size = a.size() as usize;
                let here = if held < size {
                    format!(" · {held} of them loaded here")
                } else {
                    String::new()
                };
                ui.label(
                    egui::RichText::new(format!(
                        "label {} · {} · {} track{}{here}",
                        a.label,
                        a.kind_label(),
                        a.size(),
                        if a.size() == 1 { "" } else { "s" }
                    ))
                    .size(theme::SIZE_BODY)
                    .color(TEXT_DIM),
                );
                ui.add_space(theme::GAP_L);
                if a.track_ids.is_empty() {
                    // The one empty state, as on every other screen.
                    empty_note(
                        ui,
                        "none of this album's tracks are in the loaded library — open it on Qobuz, or search for it",
                        None,
                        LIST_MAX_W,
                    );
                    // The artist is still one click away when the release
                    // itself has nothing to play.
                    if ui
                        .add(page_button("See Artist"))
                        .on_hover_text("album_view_artist_button = \"See Artist\"")
                        .clicked()
                    {
                        self.open_artist_page(a.artist_id);
                    }
                } else {
                    // One bar of actions, the main one first and filled; it
                    // wraps onto a second line in a narrow window instead of
                    // running off it.
                    ui.horizontal_wrapped(|ui| {
                        if page_primary_button(ui, "Play album")
                            .on_hover_text("Queue this release's loaded tracks and start the first.")
                            .clicked()
                        {
                            let ids = a.track_ids.clone();
                            let flags = vec![false; ids.len()];
                            self.set_queue(ids, flags);
                            self.play_track(a.track_ids[0], false, PlaySource::Library);
                        }
                        if ui
                            .add(page_button("Add release to queue"))
                            .on_hover_text("Add this release's loaded tracks to the end of the play queue.")
                            .clicked()
                        {
                            for t in &a.track_ids {
                                self.enqueue(*t, false);
                            }
                            self.queue_status = format!("Added to queue. ({})", a.title);
                        }
                        if ui
                            .add(page_button("Radio from this album"))
                            .on_hover_text("Start this release's first track, with a fresh batch of suggestions queued after it.")
                            .clicked()
                        {
                            self.refresh_suggestions();
                            let ids: Vec<usize> = self.suggestions.iter().map(|s| s.track_id).collect();
                            if !ids.is_empty() {
                                self.set_queue(ids.clone(), vec![true; ids.len()]);
                            }
                            self.play_track(a.track_ids[0], true, PlaySource::Suggestion);
                        }
                        // The original's own button and its own words:
                        // `album_view_artist_button` = "See Artist" — the release
                        // carries you to its artist, which is the other half of the
                        // person's long-press ask.
                        if ui
                            .add(page_button("See Artist"))
                            .on_hover_text("album_view_artist_button = \"See Artist\"")
                            .clicked()
                        {
                            self.open_artist_page(a.artist_id);
                        }
                    });
                }
            });
        });
        ui.add_space(theme::GAP_SECTION);
        let ids = a.track_ids.clone();
        self.track_row(ui, &ids, PlaySource::Library, false);
    }

    fn search_screen(&mut self, ui: &mut egui::Ui) {
        let maxw = ui.available_width() - 24.0;
        ui.add_space(theme::GAP_S);
        ui.label(heading("Search"));
        wrapped(
            ui,
            "One results page: your library and Qobuz's whole catalogue, merged, de-duplicated and ranked by the same engine on both copies. A library copy wins and says so; a remote record opens its own album or artist page without joining the catalogue first.",
            theme::SIZE_BODY,
            TEXT_DIM,
            maxw,
        );
        ui.add_space(theme::GAP_S);
        let mut ask = false;
        // The box, its buttons, and nothing else on this row: the live status
        // gets a line of its own below, so a long summary never wraps the row
        // (it used to fold under the box at 900 px).
        ui.horizontal(|ui| {
            let field_w = (maxw - 150.0).clamp(240.0, 520.0);
            let resp = ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Albums, artists, articles…")
                        .desired_width(field_w),
                )
                .on_hover_text(
                    "the original's own search field hint (`search_hint` = \"Albums, artists, articles…\"); typos and prefixes are matched too",
                );
            let now_ms = (ui.input(|i| i.time) * 1000.0) as u64;
            if resp.changed() {
                self.on_query_edited(now_ms);
                if let Some(wait) = self.search_throttle.wait_ms(now_ms) {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(wait));
                }
            }
            let entered =
                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui
                .button("Search")
                .on_hover_text("Ask Qobuz now instead of waiting for typing to settle (Enter does the same)")
                .clicked()
                || entered
            {
                ask = true;
            }
            if !self.query.is_empty()
                && ui
                    .button("Clear")
                    .on_hover_text("Empty the search box (back to recent searches)")
                    .clicked()
            {
                self.query.clear();
                self.on_query_edited(now_ms);
            }
            if ask {
                self.poll_remote_search(ui.ctx(), now_ms, true);
            }
        });
        let asking = self.remote_rx.is_some() || self.search_throttle.has_pending();
        if !self.remote_status.is_empty() {
            let tone = remote_status_tone(&self.remote_status, asking);
            ui.horizontal_wrapped(|ui| {
                let colour = match tone {
                    SearchActivity::Busy => {
                        ui.spinner();
                        TEXT_DIM
                    }
                    SearchActivity::Failed => theme::ERROR_TEXT,
                    SearchActivity::Info => TEXT_DIM,
                };
                ui.label(
                    egui::RichText::new(self.remote_status.clone())
                        .size(theme::SIZE_SMALL)
                        .color(colour),
                );
            });
        }
        ui.add_space(theme::GAP_XS);
        self.search_filters(ui);
        ui.add_space(theme::GAP_M);

        if self.query.trim().is_empty() {
            ui.label(
                egui::RichText::new(format!(
                    "recent searches (kept: {}, cap {})",
                    self.search_history.len(),
                    RECENT_SEARCH_CAP
                ))
                .size(theme::SIZE_BODY)
                .color(TEXT_DIM),
            );
            if self.search_history.is_empty() {
                ui.add_space(theme::GAP_XS);
                ui.label(
                    egui::RichText::new(
                        "Nothing searched yet. Type a title, an artist, a label or a genre — press / from any screen to get to the box at the top.",
                    )
                    .size(theme::SIZE_CAPTION)
                    .color(TEXT_DIM),
                );
            }
            ui.add_space(theme::GAP_XS);
            let hist = self.search_history.clone();
            for e in hist.iter().take(20) {
                // A selectable label rather than a bare label: it lights up
                // under the pointer and takes keyboard focus (Tab, then
                // Enter/Space), so a recent search reads as something to press.
                if ui
                    .selectable_label(
                        false,
                        egui::RichText::new(format!("· {}", e.title)).size(theme::SIZE_LEAD),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Search for this again")
                    .clicked()
                {
                    self.query = e.title.clone();
                    let now_ms = (ui.input(|i| i.time) * 1000.0) as u64;
                    self.on_query_edited(now_ms);
                    self.poll_remote_search(ui.ctx(), now_ms, true);
                }
            }
            return;
        }

        // Local hits first (they are pure in-memory), then the merged page.
        self.refresh_search();
        self.refresh_search_page();
        let page = self.page().cloned().unwrap_or_default();
        let local_total = self
            .search_cache
            .as_ref()
            .map(|c| c.hits.len())
            .unwrap_or(0);
        ui.label(
            egui::RichText::new(format!(
                "{local_total} local hits · the Qobuz groups merge in when they arrive"
            ))
            .size(theme::SIZE_SMALL)
            .color(TEXT_DIM),
        )
        .on_hover_text(
            "the page is re-ranked only when the query, the index or a live reply changes",
        );
        ui.add_space(theme::GAP_XS);
        let empty_state = search_empty_state(&page, self.kind_filter, asking);
        let filters_on =
            active_search_filters(self.sort, self.kind_filter, self.genre_filter.as_deref());
        let mut clear_filters = false;

        let mut actions = SearchActions::default();
        let show_kind = self.kind_filter;
        egui::ScrollArea::vertical()
            .id_salt("search-results")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                // The results end where every list view ends.
                ui.set_max_width(ui.available_width().min(LIST_MAX_W));
                if let Some(top) = page.top.clone() {
                    self.search_top_card(ui, &top, &mut actions);
                    ui.add_space(theme::GAP_L);
                }

                if show_kind.is_none() || show_kind == Some(Kind::Track) {
                    self.search_section(
                        ui,
                        "Tracks",
                        Kind::Track,
                        &page.tracks,
                        if show_kind == Some(Kind::Track) {
                            usize::MAX
                        } else {
                            5
                        },
                        10,
                        &mut actions,
                    );
                }
                if show_kind.is_none() || show_kind == Some(Kind::Album) {
                    self.search_section(
                        ui,
                        "Albums",
                        Kind::Album,
                        &page.albums,
                        if show_kind == Some(Kind::Album) {
                            usize::MAX
                        } else {
                            8
                        },
                        100,
                        &mut actions,
                    );
                }
                if show_kind.is_none() || show_kind == Some(Kind::Artist) {
                    self.search_section(
                        ui,
                        "Artists",
                        Kind::Artist,
                        &page.artists,
                        if show_kind == Some(Kind::Artist) {
                            usize::MAX
                        } else {
                            6
                        },
                        200,
                        &mut actions,
                    );
                }
                if show_kind.is_none() || show_kind == Some(Kind::Playlist) {
                    self.search_section(
                        ui,
                        "Playlists",
                        Kind::Playlist,
                        &page.playlists,
                        if show_kind == Some(Kind::Playlist) {
                            usize::MAX
                        } else {
                            6
                        },
                        300,
                        &mut actions,
                    );
                }

                match empty_state {
                    None => {}
                    Some(SearchEmpty::Searching) => {
                        ui.add_space(theme::GAP_S);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new(format!(
                                    "Searching your library and Qobuz for « {} »…",
                                    self.query.trim()
                                ))
                                .size(theme::SIZE_BODY_LARGE)
                                .color(TEXT_DIM),
                            );
                        });
                    }
                    Some(SearchEmpty::NoResults) => {
                        ui.add_space(theme::GAP_S);
                        let title = format!("Unable to find « {} »", self.query);
                        let actions: &[(&str, &str)] = if filters_on > 0 {
                            &[("Clear filters", "Back to relevance order, every kind and every genre")]
                        } else {
                            &[]
                        };
                        if shell::empty_state(
                            ui,
                            shell::EmptyLook { title: Some(&title), ..Default::default() },
                            "Check spelling or use other key words.",
                            actions,
                            LIST_MAX_W,
                        )
                        .pressed()
                            == Some(0)
                        {
                            clear_filters = true;
                        }
                    }
                    Some(SearchEmpty::FilteredOut(k)) => {
                        ui.add_space(theme::GAP_S);
                        let kind = k.label().to_lowercase();
                        let title = format!("No {kind}s for « {} »", self.query.trim());
                        if shell::empty_state(
                            ui,
                            shell::EmptyLook { title: Some(&title), ..Default::default() },
                            &format!("The kind filter shows only {kind}s; the other groups have results."),
                            &[("Show all kinds", "")],
                            LIST_MAX_W,
                        )
                        .pressed()
                            == Some(0)
                        {
                            self.kind_filter = None;
                        }
                    }
                }

                if !page.stories.is_empty() {
                    // A group heading like Tracks and Albums (it was a small
                    // accent caption that read as a link).
                    shell::section_header(ui, "Magazine", Some(page.stories.len()))
                        .on_hover_text("search_history_story_subtitle = 'Magazine • %s'");
                    for s in &page.stories {
                        ui.horizontal(|ui| {
                            if let Some(image) = s.image.as_deref() {
                                art(
                                    ui,
                                    &self.covers,
                                    egui::vec2(30.0, 30.0),
                                    seed_of(&s.id),
                                    false,
                                    Some(image),
                                );
                            }
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new(&s.title).size(12.5).color(TEXT));
                                let by = match (s.authors.is_empty(), s.display_date.is_empty()) {
                                    (false, false) => format!("{} · {}", s.authors, s.display_date),
                                    (false, true) => s.authors.clone(),
                                    (true, false) => s.display_date.clone(),
                                    (true, true) => String::new(),
                                };
                                if !by.is_empty() {
                                    ui.label(egui::RichText::new(by).size(10.5).color(TEXT_DIM));
                                }
                            });
                        });
                    }
                }

            });

        if clear_filters {
            self.sort = Sort::Relevance;
            self.kind_filter = None;
            self.genre_filter = None;
        }
        if let Some(qid) = actions.highlight.take() {
            self.highlight_track = Some(qid);
        }
        if let Some(qid) = actions.play_after.take() {
            self.play_after_merge = Some(qid.clone());
            self.highlight_track = Some(qid);
        }
        if let Some(id) = actions.play.take() {
            self.play_track(id, false, PlaySource::Search);
        }
        if let Some((qid, c)) = actions.album.take() {
            self.open_album_qid(&qid, c);
        }
        if let Some((qid, c)) = actions.artist.take() {
            self.open_artist_qid(&qid, c);
        }
        if let Some(id) = actions.playlist.take() {
            if let Some(p) = self.cat.playlists.get(id).cloned() {
                if !p.track_ids.is_empty() {
                    self.set_queue(p.track_ids.clone(), vec![false; p.track_ids.len()]);
                    self.play_track(p.track_ids[0], false, PlaySource::Library);
                }
            }
        }
    }

    /// Sort, genre, author and kind, folded into one "Filters" row so the
    /// results keep the page instead of being pushed below a wall of chips.
    ///
    /// The fold's label counts the filters that are on ("Filters · 2 active"),
    /// so a closed fold cannot hide that rows are being left out; its id is
    /// fixed, so the changing label does not reset whether it is open.
    fn search_filters(&mut self, ui: &mut egui::Ui) {
        let active =
            active_search_filters(self.sort, self.kind_filter, self.genre_filter.as_deref());
        let label = egui::RichText::new(filters_header(active)).size(theme::SIZE_BODY);
        egui::CollapsingHeader::new(if active > 0 { label.color(TEXT) } else { label })
            .id_salt("search-filters")
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("sort").size(11.5).color(TEXT_DIM));
                    for s in Sort::ALL {
                        let r = ui
                            .selectable_label(self.sort == s, s.label())
                            .on_hover_text(format!("the original's own identifier: {}", s.key()));
                        if r.clicked() {
                            self.sort = s;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(self.kind_filter.is_none(), "all kinds")
                        .clicked()
                    {
                        self.kind_filter = None;
                    }
                    for k in [Kind::Track, Kind::Album, Kind::Artist, Kind::Playlist] {
                        if ui
                            .selectable_label(self.kind_filter == Some(k), k.label())
                            .clicked()
                        {
                            self.kind_filter = if self.kind_filter == Some(k) {
                                None
                            } else {
                                Some(k)
                            };
                        }
                    }
                });
                if !self.genre_chips.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{}s:", FACET_DIMENSIONS[2]))
                                .size(11.0)
                                .color(TEXT_DIM),
                        );
                        if ui
                            .selectable_label(self.genre_filter.is_none(), "all")
                            .clicked()
                        {
                            self.genre_filter = None;
                        }
                        for (g, n) in self.genre_chips.clone() {
                            let sel = self.genre_filter.as_deref() == Some(g.as_str());
                            if ui.selectable_label(sel, format!("{g} ({n})")).clicked() {
                                self.genre_filter = if sel { None } else { Some(g) };
                            }
                        }
                    });
                }
                if !self.author_chips.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{}s:", FACET_DIMENSIONS[1]))
                                .size(11.0)
                                .color(TEXT_DIM),
                        );
                        for (a, n) in self.author_chips.clone() {
                            if ui.selectable_label(false, format!("{a} ({n})")).clicked() {
                                self.query = a;
                                let now_ms = (ui.input(|i| i.time) * 1000.0) as u64;
                                self.on_query_edited(now_ms);
                            }
                        }
                    });
                }
            });
    }

    fn search_top_card(&mut self, ui: &mut egui::Ui, top: &Ranked, actions: &mut SearchActions) {
        let c = &top.candidate;
        let inner = egui::Frame::none()
            .fill(PANEL_HI)
            .rounding(egui::Rounding::same(10.0))
            .inner_margin(egui::Margin::same(theme::CARD_PADDING))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    art(
                        ui,
                        &self.covers,
                        egui::vec2(92.0, 92.0),
                        seed_of(&c.id),
                        c.hires,
                        c.cover.as_deref(),
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("TOP RESULT")
                                .size(theme::SIZE_XSMALL)
                                .color(theme::ACCENT_TEXT),
                        );
                        ui.label(
                            egui::RichText::new(&c.title)
                                .size(22.0)
                                .strong()
                                .color(TEXT),
                        );
                        let join = |a: &str, b: &str| {
                            if a.is_empty() {
                                b.to_string()
                            } else if b.is_empty() {
                                a.to_string()
                            } else {
                                format!("{a} · {b}")
                            }
                        };
                        let sub = match c.kind {
                            Kind::Track => join(
                                &c.artist,
                                if c.album.is_empty() {
                                    "track"
                                } else {
                                    &c.album
                                },
                            ),
                            Kind::Album => join(&c.artist, &c.genre),
                            Kind::Artist => join("Artist", &c.genre),
                            Kind::Playlist => join("Playlist", &c.artist),
                        };
                        ui.label(
                            egui::RichText::new(sub)
                                .size(theme::SIZE_BODY_LARGE)
                                .color(TEXT_DIM),
                        );
                        ui.horizontal(|ui| {
                            // The kind in the secondary text colour (7:1 on
                            // the card) rather than the accent (3.4:1): it is
                            // a fact, not a link.
                            ui.label(
                                egui::RichText::new(c.kind.label())
                                    .size(theme::SIZE_SMALL)
                                    .color(TEXT_DIM),
                            );
                            if c.in_library {
                                ui.label(
                                    egui::RichText::new("in library")
                                        .size(theme::SIZE_XSMALL)
                                        .color(theme::ACCENT_TEXT),
                                );
                            }
                            if c.hires {
                                ui.label(
                                    egui::RichText::new("Hi-Res")
                                        .size(theme::SIZE_XSMALL)
                                        .color(theme::ACCENT_TEXT),
                                );
                            }
                            if c.duration_s > 0 {
                                ui.label(
                                    egui::RichText::new(Catalog::fmt_duration(c.duration_s))
                                        .size(theme::SIZE_XSMALL)
                                        .color(TEXT_DIM),
                                );
                            }
                        });
                    });
                    // A track as the top result gets the same ▶ its row has.
                    if c.kind == Kind::Track {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            Some(reserve_row_button(ui))
                        })
                        .inner
                    } else {
                        None
                    }
                })
                .inner
            });
        let rect = inner.response.rect;
        let resp = ui
            .interact(
                rect,
                egui::Id::new(("search-top", &c.id)),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.contains_pointer() {
            ui.painter().rect_stroke(
                rect,
                egui::Rounding::same(10.0),
                egui::Stroke::new(1.0_f32, ACCENT),
            );
        }
        let play = inner
            .inner
            .map(|slot| row_play_mark_at(ui, slot, egui::Id::new(("search-top", &c.id)), Mark::Play, "Play this track"))
            .unwrap_or(false);
        // Right-click or a held press: the same menu its row has.
        self.row_gesture(ui, &resp, search_menu_target(c), &c.title);
        if play {
            play_candidate_action(c, actions);
        } else if resp.clicked() {
            open_candidate_action(c, actions);
        }
    }

    fn search_section(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        kind: Kind,
        items: &[Ranked],
        cap: usize,
        salt: u64,
        actions: &mut SearchActions,
    ) {
        if items.is_empty() {
            return;
        }
        shell::section_header_with(ui, title, Some(items.len()), |ui| {
            if cap != usize::MAX
                && items.len() > cap
                && ui
                    .small_button("Show all")
                    .on_hover_text(format!(
                        "Every {} result; the other groups fold away until you go back to all kinds",
                        kind.label().to_lowercase()
                    ))
                    .clicked()
            {
                self.kind_filter = Some(kind);
            }
            // The way back from "Show all", next to where it was pressed (it
            // was only in the folded Filters row before).
            if self.kind_filter == Some(kind)
                && ui
                    .small_button("All kinds")
                    .on_hover_text("Back to every group of results")
                    .clicked()
            {
                self.kind_filter = None;
            }
        });
        // Each row is told the header it sits under, so it need not say its
        // kind again (`search_kind_tag`).
        for (i, item) in items.iter().take(cap.min(items.len())).enumerate() {
            self.search_result_row(ui, item, Some(kind), salt + i as u64, actions);
        }
        ui.add_space(theme::GAP_L);
    }

    /// One result row. The whole row is the target — a left click opens the
    /// record, a right-click or a held press opens its menu — the two things the
    /// person asked a result to do. `Frame::show` responses only carry
    /// `Sense::hover()` in egui 0.29, so the click comes from an explicit
    /// `ui.interact` over the row's rectangle.
    fn search_result_row(
        &mut self,
        ui: &mut egui::Ui,
        item: &Ranked,
        header: Option<Kind>,
        salt: u64,
        actions: &mut SearchActions,
    ) {
        let c = &item.candidate;
        let target = search_menu_target(c);
        // The track-row pattern: ▶ first, ⋮ at the far end.
        let track = c.kind == Kind::Track;
        let row = clickable_row(ui, ("search-row", salt), |ui| {
            ui.horizontal(|ui| {
                let play_slot = track.then(|| reserve_row_button(ui));
                let _ = art(
                    ui,
                    &self.covers,
                    egui::vec2(38.0, 38.0),
                    seed_of(&c.id),
                    c.hires,
                    c.cover.as_deref(),
                );
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        highlighted(ui, &c.title, &self.query, 13.5, TEXT);
                        if c.in_library {
                            ui.label(
                                egui::RichText::new("in library")
                                    .size(theme::SIZE_TINY)
                                    .color(theme::ACCENT_TEXT),
                            );
                        }
                        if c.hires {
                            ui.label(
                                egui::RichText::new("Hi-Res")
                                    .size(theme::SIZE_TINY)
                                    .color(theme::ACCENT_TEXT),
                            );
                        }
                        if c.kind == Kind::Track && c.duration_s > 0 {
                            ui.label(
                                egui::RichText::new(Catalog::fmt_duration(c.duration_s))
                                    .size(theme::SIZE_XSMALL)
                                    .color(TEXT_DIM),
                            );
                        }
                    });
                    let sub = if c.artist.is_empty() {
                        c.genre.clone()
                    } else if c.album.is_empty() || c.kind != Kind::Track {
                        if c.artist == c.title {
                            String::new()
                        } else {
                            c.artist.clone()
                        }
                    } else {
                        format!("{} · {}", c.artist, c.album)
                    };
                    if !sub.is_empty() {
                        ui.label(
                            egui::RichText::new(sub)
                                .size(theme::SIZE_SMALL)
                                .color(TEXT_DIM),
                        );
                    }
                });
                let menu_slot = ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let slot = track.then(|| reserve_row_button(ui));
                        // The kind in the secondary text colour (7:1 on the row)
                        // rather than the accent (3.7:1): it is a fact, not a link.
                        // Only where no header above already says it.
                        if let Some(kind) = search_kind_tag(c.kind, header) {
                            ui.label(
                                egui::RichText::new(kind)
                                    .size(theme::SIZE_TINY)
                                    .color(TEXT_DIM),
                            );
                        }
                        slot
                    })
                    .inner;
                (play_slot, menu_slot)
            })
            .inner
        });
        // The menu differs per target (a Qobuz-only record offers only "Open
        // the release" / "Open the artist page"), so the hint names none of
        // its entries.
        let resp = row
            .response
            .on_hover_text_at_pointer("Click to open · right-click or hold for its menu");
        // The row's name for a screen reader, kind first (see `search_row_spoken`).
        let spoken = search_row_spoken(c);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &spoken));
        // The ▶ and the ⋮ go in after the row's click target, so they get
        // their own clicks.
        let (play_slot, menu_slot) = row.inner;
        let play = play_slot
            .map(|slot| row_play_mark_at(ui, slot, egui::Id::new(("search-row", salt)), Mark::Play, "Play this track"))
            .unwrap_or(false);
        let menu_at = menu_slot
            .map(|slot| row_menu_button_at(ui, slot))
            .filter(|r| r.clicked())
            .map(|r| r.rect.left_bottom());
        if let Some(at) = menu_at {
            self.open_menu(target.clone(), c.title.clone(), at);
        }
        self.row_gesture(ui, &resp, target, &c.title);
        if play {
            play_candidate_action(c, actions);
        } else if resp.clicked() {
            open_candidate_action(c, actions);
        }
    }

    /// The Quick pick dial — the iPod-style picker, on the desktop program.
    ///
    /// A wheel of the top suggested releases, with one in the middle: a tap on
    /// the middle plays that release, a tap near another sleeve brings it up.
    /// It is `crate::dial`, the same widget the phone draws from its own
    /// `ui/Dial.kt`, with the same five releases and the same geometry.
    ///
    /// This is the feature the person asked for on 2026-11-09 and asked for
    /// again on 2026-11-11 after it stopped being drawn. It is listed in
    /// `app/FEATURES.md`; `resonance --feature-check` and a unit test fail if
    /// either copy loses it.
    fn quick_pick_row(&mut self, ui: &mut egui::Ui, n: usize, side: f32) {
        let items = self.dial_items(n);
        if items.is_empty() {
            // The empty wheel offers the button its words point to, the way
            // the phone's empty wheel does.
            if empty_note(
                ui,
                "No release to put on the wheel yet — play something, or press Refresh all, and it fills in.",
                Some(("Refresh all", "Rotate your recommendations now and top up fresh discoveries from Qobuz when needed.")),
                side.max(ui.available_width().min(560.0)),
            ) {
                self.refresh_all();
            }
            return;
        }
        // The cover cache and the wheel's own state are borrowed apart from the
        // shelf the items were built from, so a sleeve can be drawn while the
        // wheel remembers which one is up.
        let covers = &self.covers;
        let state = &mut self.quick_pick;
        let action = crate::dial::quick_pick(ui, state, &items, side, dial_look(), &|item| {
            item.cover.as_deref().and_then(|url| covers.remote(url))
        });
        match action {
            crate::dial::DialAction::None => {}
            crate::dial::DialAction::Play(album) => self.play_album(album),
            crate::dial::DialAction::Open(album) => self.open_album_page(album),
            crate::dial::DialAction::ReplaceSuggestion(album) => self.replace_suggestion(album),
        }
    }

    /// The releases the wheel rides on, in the words and the order the wheel
    /// needs them. Same shelf, same order and same reasons as the "Albums for
    /// you" cards — the wheel is a second way into one list, not a second list.
    fn dial_items(&self, n: usize) -> Vec<crate::dial::DialItem> {
        self.album_suggestions
            .iter()
            .take(n)
            .map(|s| {
                let a = &self.cat.albums[s.album_id];
                let kind = a.kind_label();
                let size = match a.known_size() {
                    Some(1) => "1 track".to_string(),
                    Some(n) => format!("{n} tracks"),
                    None => "size not given by Qobuz".to_string(),
                };
                crate::dial::DialItem {
                    key: s.album_id,
                    title: a.title.clone(),
                    artist: self.cat.artist_name(a.artist_id).to_string(),
                    meta: format!(
                        "{} · {}{} · {size}",
                        a.year,
                        if a.genre.is_empty() {
                            "—"
                        } else {
                            a.genre.as_str()
                        },
                        if kind == "album" {
                            String::new()
                        } else {
                            format!(" · {kind}")
                        },
                    ),
                    why: crate::taste_text::first_reason(&s.reasons),
                    stretch: s.exploratory,
                    seed: seed_of(&a.qobuz_id),
                    cover: a.cover.clone(),
                }
            })
            .collect()
    }

    /// Queue a whole release and start it — what both the wheel's middle and
    /// the album cards' "Play album" do.
    fn play_album(&mut self, album_id: usize) {
        let ids = self.cat.album(album_id).track_ids.clone();
        if ids.is_empty() {
            return;
        }
        let flags = vec![true; ids.len()];
        self.set_queue(ids.clone(), flags);
        self.play_track(ids[0], true, PlaySource::Suggestion);
    }

    /// The queue as a page of its own.
    ///
    /// The person asked for a queue that can be navigated and ordered. It is laid
    /// out in the original's own three groups — "Previous", "Current",
    /// "Upcoming" (`player_queue_previous_items`, `player_queue_current_item`,
    /// `player_queue_next_items`; the page is `player_queue_tab_title` = "Queue")
    /// — and every upcoming row can be jumped into, moved up or down, or taken
    /// out. The original's gesture for the move is a drag
    /// (`player_content_desc_drag` = "Drag queue item"); a window gets buttons
    /// and the keyboard.
    fn queue_screen(&mut self, ui: &mut egui::Ui) {
        let maxw = ui.available_width() - 24.0;
        // The rows, the controls above them and the empty state share one
        // width: the whole page up to `LIST_MAX_W` (the width every list view
        // ends at), so on a wide window a
        // row's buttons stay near its title instead of across the screen.
        let width = maxw.min(LIST_MAX_W);
        ui.add_space(theme::GAP_S);
        ui.label(heading("Queue"));
        wrapped(ui,
            "What is playing now, what is coming, and what has already been played. A row can be jumped into, moved up or down, or taken out; the whole queue can be emptied in one go. A play from For you queues its whole batch here, so something always follows.",
            theme::SIZE_BODY, TEXT_DIM, maxw);
        ui.add_space(theme::GAP_M);

        let buffering = self.audio.is_buffering();
        let position = self.queue_position();
        let total = self.queue.len();
        let left = queue_count_line(position, total);
        ui.allocate_ui_with_layout(
            egui::vec2(width, 38.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let (icon, name) = if buffering {
                    ("buffering", "Buffering…")
                } else if self.playing {
                    ("pause", "Pause")
                } else {
                    ("play", "Play")
                };
                let play = transport_button(ui, icon, true);
                queue_name_button(&play, true, name);
                theme::focus_ring(ui, &play, 19.0);
                if play.on_hover_text(name).clicked() {
                    self.playing = !self.playing;
                    if self.playing {
                        self.audio.resume();
                    } else {
                        self.audio.pause();
                    }
                }
                let prev = transport_button(ui, "prev", false);
                queue_name_button(&prev, true, "Previous");
                theme::focus_ring(ui, &prev, 15.0);
                if prev.on_hover_text("Previous").clicked() {
                    self.prev_track();
                }
                let next = transport_button(ui, "next", false);
                queue_name_button(&next, true, "Next");
                theme::focus_ring(ui, &next, 15.0);
                if next.on_hover_text("Next").clicked() {
                    self.next_track();
                }
                ui.label(egui::RichText::new(left).size(theme::SIZE_CAPTION).color(TEXT_DIM));
                if buffering {
                    ui.label(
                        egui::RichText::new("buffering…")
                            .size(theme::SIZE_CAPTION)
                            .color(theme::ACCENT_TEXT),
                    );
                }
                ui.add_space(theme::GAP_M);
                let suggest_count = self.suggestions.len();
                if suggest_count > 0
                    && ui
                        .button(format!("Queue the For you playlist ({suggest_count})"))
                        .on_hover_text("Puts this For you page in the queue, in place of what is there, and plays its first track.")
                        .clicked()
                {
                    let ids: Vec<usize> = self.suggestions.iter().map(|s| s.track_id).collect();
                    let flags = vec![true; ids.len()];
                    self.set_queue(ids.clone(), flags);
                    self.queue_status = format!("Added to queue. (this For you page, {})", ids.len());
                    if let Some(f) = ids.first().copied() {
                        self.play_track(f, true, PlaySource::Suggestion);
                    }
                }
                // Throws the whole queue away, so it stands apart at the far end
                // of the controls and is drawn in the warning colour. It asks
                // "Clear queue?" first, as the original does; with nothing in
                // the queue and nothing playing it is drawn disabled and does
                // nothing (a track played straight from a search result plays
                // with the queue empty, and this still stops it).
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // The original's own wording for this button and its
                    // confirmation: `player_queue_clear_title` = "Clear queue?",
                    // `options_action_empty` = "Clear play queue",
                    // `player_queue_clear_positive_button` = "Clear queue".
                    let enabled = queue_clear_enabled(self.queue.len(), self.queue_clear_stops_a_play());
                    // Disabled, egui's own fade alone is too faint on the dark
                    // page to read as "off", so the warning colour is halved too.
                    let (text, edge) = if enabled { (1.0, 0.6) } else { (0.45, 0.3) };
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(
                                egui::RichText::new("Clear play queue")
                                    .color(theme::ERROR_TEXT.gamma_multiply(text)),
                            )
                            .fill(egui::Color32::TRANSPARENT)
                            .stroke(egui::Stroke::new(1.0_f32, theme::ERROR_TEXT.gamma_multiply(edge))),
                        )
                        .on_hover_text(queue_clear_tooltip(true))
                        .on_disabled_hover_text(queue_clear_tooltip(false))
                        .clicked()
                    {
                        self.ask_queue_clear();
                    }
                });
            },
        );
        if !self.queue_status.is_empty() {
            ui.add_space(theme::GAP_XS);
            ui.label(
                egui::RichText::new(self.queue_status.clone())
                    .size(theme::SIZE_SMALL)
                    .color(theme::ACCENT_TEXT),
            );
        }
        ui.add_space(theme::GAP_L);

        if self.queue.is_empty() {
            self.queue_empty_state(ui, width);
            return;
        }

        let queue = self.queue.clone();
        let suggested_flags = self.queue_suggested.clone();
        let has_next = self.queue_ahead().is_some();
        let mut jump: Option<usize> = None;
        let mut moved: Option<(usize, isize)> = None;
        let mut removed: Option<usize> = None;

        // Everything a row shows, read before the rows are drawn so drawing one
        // can open its menu.
        let row_of = |app: &Self, i: Option<usize>, id: usize, current: bool| -> QueueRowView {
            let t = &app.cat.tracks[id];
            let here_buffering = buffering && app.now_playing == Some(id);
            let mark = if here_buffering {
                Mark::Buffering
            } else if app.now_playing == Some(id) && app.playing {
                Mark::Pause
            } else {
                Mark::Play
            };
            let (meta, meta_accent) = if current && buffering {
                ("buffering…".to_string(), true)
            } else if current {
                (
                    format!(
                        "{} / {}",
                        Catalog::fmt_duration(app.position_s as u32),
                        Catalog::fmt_duration(t.duration_s)
                    ),
                    false,
                )
            } else {
                (Catalog::fmt_duration(t.duration_s), false)
            };
            QueueRowView {
                index: i,
                id,
                title: t.title.clone(),
                subtitle: format!(
                    "{} — {}",
                    app.cat.artist_name(t.artist_id),
                    app.cat.album_title(t.album_id)
                ),
                meta,
                meta_accent,
                cover: t.cover.clone(),
                album_id: t.album_id,
                suggested: i.and_then(|i| suggested_flags.get(i).copied()).unwrap_or(false),
                mark,
                current,
            }
        };
        let upcoming: Vec<QueueRowView> = upcoming_positions(position, queue.len())
            .into_iter()
            .map(|i| row_of(self, Some(i), queue[i], false))
            .collect();
        let current: Option<QueueRowView> = self.now_playing.map(|id| row_of(self, position, id, true));
        let before: Vec<(usize, usize)> = match position {
            Some(p) => (0..p).map(|i| (i, queue[i])).collect(),
            None => Vec::new(),
        };
        let played = self.queue_played.clone();
        let len = queue.len();

        egui::ScrollArea::vertical().id_salt("queue-rows").auto_shrink([false; 2]).show(ui, |ui| {
            ui.set_max_width(width);
            ui.spacing_mut().item_spacing.y = theme::GAP_XS;

            // ── Upcoming ────────────────────────────────────────────────────
            // The original's end-of-queue line, once, in the group it belongs to.
            let end_line = queue_end_line_group(upcoming.is_empty(), has_next, current.is_some());
            shell::section_header(ui, "UPCOMING", Some(upcoming.len()));
            if end_line == Some(QueueGroup::Upcoming) {
                ui.label(
                    egui::RichText::new("Nothing else is queued up")
                        .size(theme::SIZE_CAPTION)
                        .color(TEXT_DIM),
                );
            }
            for row in &upcoming {
                let out = self.queue_row(ui, row, len);
                if let Some(i) = row.index {
                    if out.jump {
                        jump = Some(i);
                    }
                    if let Some(by) = out.moved {
                        moved = Some((i, by));
                    }
                    if out.removed {
                        removed = Some(i);
                    }
                }
            }

            // ── Current ─────────────────────────────────────────────────────
            ui.add_space(theme::GAP_SECTION);
            shell::section_header(ui, "CURRENT", Some(if position.is_some() { 1 } else { 0 }));
            match &current {
                Some(row) => {
                    let out = self.queue_row(ui, row, len);
                    if let Some(i) = row.index {
                        if let Some(by) = out.moved {
                            moved = Some((i, by));
                        }
                        if out.removed {
                            removed = Some(i);
                        }
                    }
                    if end_line == Some(QueueGroup::Current) {
                        // The original's own line at the end of a queue.
                        ui.label(
                            egui::RichText::new("Nothing else is queued up")
                                .size(theme::SIZE_XSMALL)
                                .color(TEXT_DIM),
                        );
                    }
                }
                None => {
                    ui.label(
                        egui::RichText::new("Nothing is playing.")
                            .size(theme::SIZE_CAPTION)
                            .color(TEXT_DIM),
                    );
                }
            }

            // ── Previous ────────────────────────────────────────────────────
            ui.add_space(theme::GAP_SECTION);
            shell::section_header(ui, "PREVIOUS", Some(before.len().max(played.len())));
            if before.is_empty() && played.is_empty() {
                ui.label(
                    egui::RichText::new("Nothing played from this queue yet.")
                        .size(theme::SIZE_CAPTION)
                        .color(TEXT_DIM),
                );
            }
            for (i, id) in before.iter().copied() {
                if self.queue_previous_row(ui, Some(i), id) {
                    jump = Some(i);
                }
            }
            for id in played {
                if id < self.cat.tracks.len() {
                    self.queue_previous_row(ui, None, id);
                }
            }
            ui.add_space(theme::GAP_SECTION);
        });

        if let Some((i, by)) = moved {
            self.queue_move(i, by);
        }
        if let Some(i) = removed {
            self.queue_remove(i);
        }
        if let Some(i) = jump {
            self.queue_jump(i);
        }
    }

    /// The queue with nothing in it: the original's own empty-state lines
    /// (`player_history_empty_title` = "Nothing here yet." and
    /// `error_message_end_of_playlist` = "Nothing else is queued up"), in a card
    /// with the two places a track can be queued from.
    fn queue_empty_state(&mut self, ui: &mut egui::Ui, width: f32) {
        let mark: &dyn Fn(&mut egui::Ui) = &queue_empty_mark;
        let pressed = shell::empty_state(
            ui,
            shell::EmptyLook { title: Some("Nothing here yet."), mark: Some(mark), ..Default::default() },
            "Nothing else is queued up — play something from a shelf, or use a row's menu to add it here.",
            &[
                // The same moves as the side bar's entries.
                ("Browse Discover", "Its shelves: play a record or a track, and it is queued here."),
                ("Open Library", "A row's menu there has \"Play next\" and \"Add to play queue\"."),
            ],
            width,
        )
        .pressed();
        match pressed {
            Some(0) => self.choose_view(View::Discover),
            Some(1) => self.choose_view(View::Library),
            _ => {}
        }
    }

    /// One upcoming row, or the current one: its place, a play mark that is also
    /// the jump button, the cover, the title over its artist and record, and the
    /// row's buttons — up, down, out, and its menu — at the right end. The whole
    /// row answers a right-click or a held button with its menu, like every
    /// other track row.
    fn queue_row(&mut self, ui: &mut egui::Ui, row: &QueueRowView, len: usize) -> QueueRowOutcome {
        let mut out = QueueRowOutcome::default();
        let height = if row.current { 52.0 } else { 44.0 };
        let (rect, bg) = queue_row_surface(ui, height, row.current);
        self.row_gesture(ui, &bg, MenuTarget::Track { id: row.id }, &row.title);

        let mut rui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(egui::vec2(theme::GAP_L, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        rui.spacing_mut().item_spacing.x = theme::GAP_M;
        let place = match row.index {
            Some(i) => format!("{:>3}", i + 1),
            None => "   ".to_string(),
        };
        rui.add(
            egui::Label::new(
                egui::RichText::new(place)
                    .size(theme::SIZE_CAPTION)
                    .color(TEXT_DIM)
                    .monospace(),
            )
            .selectable(false),
        );
        if row_play_mark(&mut rui, row.mark, !row.current, "Click to play this queue item now.") {
            out.jump = true;
        }
        let side = if row.current { 36.0 } else { 32.0 };
        // The cover and the length below answer clicks of their own, so they
        // carry the row's right-click and long press too.
        let cover = art(&mut rui, &self.covers, egui::vec2(side, side), row.album_id, false, row.cover.as_deref());
        self.row_gesture(&rui, &cover, MenuTarget::Track { id: row.id }, &row.title);

        let mut menu_at: Option<egui::Pos2> = None;
        rui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // Up, down and out work on a place in the queue; a track playing
            // from outside the queue has only its menu.
            let menu = row_menu_button(ui);
            if menu.clicked() {
                menu_at = Some(menu.rect.left_bottom());
            }
            if let Some(i) = row.index {
                let (up, down) = queue_row_moves(i, len);
                if queue_icon_button(ui, QueueRowAction::Remove, true).clicked() {
                    out.removed = true;
                }
                if queue_icon_button(ui, QueueRowAction::Down, down).clicked() {
                    out.moved = Some(1);
                }
                if queue_icon_button(ui, QueueRowAction::Up, up).clicked() {
                    out.moved = Some(-1);
                }
            }
            ui.add_space(theme::GAP_M);
            let meta = ui.label(
                egui::RichText::new(&row.meta)
                    .size(theme::SIZE_SMALL)
                    .color(if row.meta_accent { theme::ACCENT_TEXT } else { TEXT_DIM })
                    .monospace(),
            );
            self.row_gesture(ui, &meta, MenuTarget::Track { id: row.id }, &row.title);
            if row.suggested {
                ui.add_space(theme::GAP_XS);
                queue_chip(ui, "suggested");
            }
            ui.add_space(theme::GAP_S);

            // The title over its artist and record, cut with "…" when the
            // window is narrow; the whole block is the click that plays it.
            let w = ui.available_width().max(40.0);
            let title_size = if row.current { theme::SIZE_ROW_TITLE } else { theme::SIZE_LEAD };
            let mut title = egui::RichText::new(&row.title).size(title_size).color(TEXT);
            if row.current {
                title = title.strong();
            }
            let title = egui::WidgetText::from(title).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                w,
                egui::TextStyle::Body,
            );
            let sub = egui::WidgetText::from(
                egui::RichText::new(&row.subtitle)
                    .size(if row.current { theme::SIZE_BODY } else { theme::SIZE_CAPTION })
                    .color(TEXT_DIM),
            )
            .into_galley(ui, Some(egui::TextWrapMode::Truncate), w, egui::TextStyle::Body);
            let block_h = title.size().y + 2.0 + sub.size().y;
            // Clicked, not a keyboard stop: the play mark beside it is the
            // same jump, and is one.
            let sense = if row.current {
                egui::Sense::hover()
            } else {
                egui::Sense {
                    click: true,
                    drag: false,
                    focusable: false,
                }
            };
            let (block, resp) = ui.allocate_exact_size(egui::vec2(w, block_h), sense);
            let top = block.left_top();
            ui.painter().galley(top, title, TEXT);
            ui.painter()
                .galley(egui::pos2(top.x, block.bottom() - sub.size().y), sub, TEXT_DIM);
            if !row.current {
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let resp = resp.on_hover_text("Click to play this queue item now.");
                if resp.clicked() {
                    out.jump = true;
                }
                self.row_gesture(ui, &resp, MenuTarget::Track { id: row.id }, &row.title);
            }
        });
        if let Some(at) = menu_at {
            self.open_menu(MenuTarget::Track { id: row.id }, row.title.clone(), at);
        }
        out
    }

    /// One row of the "Previous" group. A row still in the queue (`place`) is
    /// played again by a click anywhere on it; a track the queue has already
    /// given up (`queue_played`) is marked "played" and offers its menu.
    /// Answers whether the row was clicked.
    fn queue_previous_row(&mut self, ui: &mut egui::Ui, place: Option<usize>, id: usize) -> bool {
        let t = &self.cat.tracks[id];
        let title = t.title.clone();
        let artist = self.cat.artist_name(t.artist_id).to_string();
        // A row that can be played again is a keyboard stop of its own; a
        // "played" row only answers its menu.
        let (rect, resp) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 26.0),
            egui::Sense {
                click: true,
                drag: false,
                focusable: place.is_some(),
            },
        );
        if place.is_some() {
            queue_name_button(&resp, true, &format!("Play again: {title}"));
            theme::focus_ring(ui, &resp, theme::RADIUS_SMALL);
        }
        if place.is_some() && ui.rect_contains_pointer(rect) {
            ui.painter()
                .rect_filled(rect, egui::Rounding::same(theme::RADIUS_SMALL), theme::HOVER_FILL);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let mut rui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(egui::vec2(theme::GAP_L, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        rui.spacing_mut().item_spacing.x = theme::GAP_M;
        let lead = match place {
            Some(i) => egui::RichText::new(format!("{:>3}", i + 1))
                .size(theme::SIZE_CAPTION)
                .monospace(),
            None => egui::RichText::new("played").size(theme::SIZE_XSMALL),
        };
        // One column for the place and for "played", so every title starts at
        // the same x.
        rui.allocate_ui_with_layout(
            egui::vec2(40.0, 26.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| ui.add(egui::Label::new(lead.color(TEXT_DIM)).selectable(false)),
        );
        rui.add(
            egui::Label::new(
                egui::RichText::new(title.clone())
                    .size(theme::SIZE_BODY_LARGE)
                    .color(TEXT_DIM),
            )
            .selectable(false)
            .truncate(),
        );
        rui.add(
            egui::Label::new(
                egui::RichText::new(artist)
                    .size(theme::SIZE_CAPTION)
                    .color(TEXT_DIM),
            )
            .selectable(false)
            .truncate(),
        );
        self.row_gesture(ui, &resp, MenuTarget::Track { id }, &title);
        match place {
            Some(_) => resp.on_hover_text("Play this one again.").clicked(),
            None => false,
        }
    }
}



/// The line beside the queue's transport buttons: the place of what is
/// playing, or how many items there are when nothing in the queue plays.
pub fn queue_count_line(position: Option<usize>, total: usize) -> String {
    match position {
        Some(p) => format!("item {} of {total}", p + 1),
        None => format!("{total} item{}", if total == 1 { "" } else { "s" }),
    }
}

/// A group of the queue page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueGroup {
    Upcoming,
    Current,
}

/// Where the original's end-of-queue line (`error_message_end_of_playlist` =
/// "Nothing else is queued up") goes, drawn once: under Upcoming when nothing
/// is coming, else under Current when a track is current and none will play
/// after it, else nowhere.
pub fn queue_end_line_group(upcoming_empty: bool, has_next: bool, current: bool) -> Option<QueueGroup> {
    if upcoming_empty {
        Some(QueueGroup::Upcoming)
    } else if current && !has_next {
        Some(QueueGroup::Current)
    } else {
        None
    }
}

/// Whether a pending "play this track once its release is merged" wish
/// (`play_after_merge`) is kept after a release lands: while its page is still
/// open (`still_wanted`) the merge takes it; once the page was left, a wish whose
/// track is now in the catalogue (`in_catalogue`) belonged to the release just
/// filed and is dropped, so it cannot start that track when some other release
/// merges later.
pub fn keep_play_after(want: Option<&str>, still_wanted: bool, in_catalogue: impl Fn(&str) -> bool) -> bool {
    match want {
        None => false,
        Some(_) if still_wanted => true,
        Some(q) => !in_catalogue(q),
    }
}

/// The player bar's "started from …" line: where the playback came from, so
/// only while a track is loaded.
pub fn started_from_line(now_playing: Option<usize>, source: &str) -> Option<String> {
    now_playing.map(|_| format!("started from {source}"))
}

/// The height of a list that shows exactly `rows` rows `row_h` high with
/// `gap` between them, so its last visible row is never cut.
pub fn list_height_for_rows(rows: usize, row_h: f32, gap: f32) -> f32 {
    if rows == 0 {
        return 0.0;
    }
    rows as f32 * row_h + (rows - 1) as f32 * gap
}

/// The Library's saved-tracks list: this many whole rows show before it
/// scrolls, each this high.
pub const SAVED_TRACK_ROWS: usize = 5;
pub const SAVED_TRACK_ROW_H: f32 = 40.0;

/// Whether the row at `index` of a queue `len` long can move up and down —
/// the same rule `move_queue_entry` follows, asked before the button is drawn so
/// a move that would do nothing is shown disabled.
pub fn queue_row_moves(index: usize, len: usize) -> (bool, bool) {
    if index >= len {
        return (false, false);
    }
    (index > 0, index + 1 < len)
}

/// The buttons at the end of a queue row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QueueRowAction {
    Up,
    Down,
    Remove,
    Menu,
}

impl QueueRowAction {
    #[cfg(test)]
    pub const ALL: [QueueRowAction; 4] = [
        QueueRowAction::Up,
        QueueRowAction::Down,
        QueueRowAction::Remove,
        QueueRowAction::Menu,
    ];

    /// The button's name for a screen reader: the phone's content descriptions
    /// for the same four buttons.
    pub fn label(self) -> &'static str {
        match self {
            QueueRowAction::Up => "Move up",
            QueueRowAction::Down => "Move down",
            QueueRowAction::Remove => "Remove from queue",
            QueueRowAction::Menu => "More options",
        }
    }

    /// The tooltip, in the desktop's own words.
    pub fn hint(self) -> &'static str {
        match self {
            QueueRowAction::Up => "Move up (a drag does this on the phone: \"Drag queue item\")",
            QueueRowAction::Down => "Move down",
            QueueRowAction::Remove => "Take it out of the queue",
            QueueRowAction::Menu => {
                "The row's own menu: the release it came from, its artist, and the queue actions."
            }
        }
    }

    /// The tooltip while the button cannot do anything.
    fn disabled_hint(self) -> &'static str {
        match self {
            QueueRowAction::Up => "Already first in the queue.",
            QueueRowAction::Down => "Already last in the queue.",
            _ => "",
        }
    }

    /// The tooltip as drawn: `hint`, and on a disabled button the reason
    /// first, with `hint` kept under it word for word.
    pub fn tooltip(self, enabled: bool) -> String {
        if enabled || self.disabled_hint().is_empty() {
            self.hint().to_string()
        } else {
            format!("{}\n{}", self.disabled_hint(), self.hint())
        }
    }
}

/// What one queue row shows.
struct QueueRowView {
    /// The row's place in the queue; `None` for a track playing from outside
    /// the queue.
    index: Option<usize>,
    id: usize,
    title: String,
    /// "artist — record".
    subtitle: String,
    /// The length, or "position / length" on the current row.
    meta: String,
    /// `meta` is the "buffering…" note.
    meta_accent: bool,
    cover: Option<String>,
    album_id: usize,
    suggested: bool,
    mark: Mark,
    current: bool,
}

/// What was asked of one queue row this frame.
#[derive(Default)]
struct QueueRowOutcome {
    jump: bool,
    moved: Option<isize>,
    removed: bool,
}

/// A queue row's surface: `height` points of the full width, filled (the
/// current row lighter, with the accent bar at its left edge; another row
/// lighter while the pointer is on it). It answers clicks — a right-click or a
/// held button opens the row's menu — and is allocated before anything drawn
/// on it, so those take their own clicks first. It is no keyboard stop: Enter
/// on it would do nothing, and its buttons are the stops.
fn queue_row_surface(ui: &mut egui::Ui, height: f32, current: bool) -> (egui::Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense {
            click: true,
            drag: false,
            focusable: false,
        },
    );
    let fill = if current {
        PANEL_HI
    } else if ui.rect_contains_pointer(rect) {
        theme::HOVER_FILL
    } else {
        PANEL
    };
    ui.painter()
        .rect_filled(rect, egui::Rounding::same(theme::RADIUS_SMALL), fill);
    if current {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(3.0, height)),
            egui::Rounding {
                nw: theme::RADIUS_SMALL,
                sw: theme::RADIUS_SMALL,
                ne: 0.0,
                se: 0.0,
            },
            ACCENT,
        );
    }
    (rect, resp)
}


/// The "Clear queue?" question, asked before "Clear play queue" empties the
/// queue. The original asks it too: `player_queue_clear_title` = "Clear
/// queue?", `player_queue_clear_desc` = "This will empty your queue, stop
/// playback, and close the player.", `player_queue_clear_positive_button` =
/// "Clear queue". Only that button asks; whatever empties the queue as part of
/// something else (a For you playlist put in its place, a sign-out) does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueueClearAsk {
    open: bool,
}

/// How the "Clear queue?" question was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueClearAnswer {
    Cancel,
    Clear,
}

impl QueueClearAsk {
    /// "Clear play queue" was pressed with `queued` tracks in the queue and a
    /// play `playing` (or not) in the player bar: the question opens, unless
    /// there is nothing to clear or stop. It clears nothing.
    pub fn press(&mut self, queued: usize, playing: bool) {
        if queue_clear_enabled(queued, playing) {
            self.open = true;
        }
    }

    pub fn is_open(self) -> bool {
        self.open
    }

    /// Put the question away with `answer`. True only when the queue is to be
    /// cleared now: the question was open, the answer was "Clear queue", and
    /// there is still something in the queue or playing.
    pub fn answer(&mut self, answer: QueueClearAnswer, queued: usize, playing: bool) -> bool {
        let was_open = std::mem::take(&mut self.open);
        was_open && answer == QueueClearAnswer::Clear && queue_clear_enabled(queued, playing)
    }
}

/// Whether "Clear play queue" has anything to do: tracks to clear, or a play
/// to stop. `queue_clear` stops whatever plays, and a track played straight
/// from a search result or a library row plays with the queue empty, so an
/// empty queue alone does not disable it.
pub fn queue_clear_enabled(queued: usize, playing: bool) -> bool {
    queued > 0 || playing
}

/// The question's title and its destructive button, in the original's words.
pub const QUEUE_CLEAR_TITLE: &str = "Clear queue?";
pub const QUEUE_CLEAR_CONFIRM: &str = "Clear queue";

/// The "Clear play queue" button's tooltip, as it has always read.
const QUEUE_CLEAR_HINT: &str = "Clear queue? This will empty your queue and stop playback.";

/// The tooltip of "Clear play queue"; drawn disabled, it says why first.
pub fn queue_clear_tooltip(enabled: bool) -> String {
    if enabled {
        QUEUE_CLEAR_HINT.to_string()
    } else {
        format!("Nothing to clear: the queue is already empty.\n{QUEUE_CLEAR_HINT}")
    }
}

/// The question's one line: how much goes, and what `queue_clear` really does
/// to the track in the player bar. The original's "and close the player" is
/// left out because this window has no player to close: the track stays
/// loaded in the player bar, stopped, where Play starts it again.
pub fn queue_clear_body(queued: usize) -> String {
    if queued == 0 {
        // Enabled with nothing queued only while a play runs (see
        // `queue_clear_enabled`): all it still does is stop that play.
        return "Your queue is already empty; this will stop playback. The current track stays in the player bar, stopped."
            .to_string();
    }
    let what = if queued == 1 {
        "the one track".to_string()
    } else {
        format!("all {queued} tracks")
    };
    format!(
        "This will take {what} out of your queue and stop playback. The current track stays in the player bar, stopped."
    )
}

/// A key that moves the focus inside the open "Clear queue?" question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueClearKey {
    /// Tab or Shift+Tab: the other of the two buttons.
    Toggle,
    /// Left arrow (or Up): Cancel.
    Cancel,
    /// Right arrow (or Down): "Clear queue".
    Clear,
}

/// Take the keys that would move the focus out of the open question out of
/// `raw`, before egui sees them — Tab, Shift+Tab and the arrow keys — and
/// answer them as moves between the question's two buttons. egui 0.29 has no
/// modal of its own, and its focus walk would otherwise carry on into the page
/// under the dimmed screen.
pub fn take_queue_clear_keys(raw: &mut egui::RawInput) -> Vec<QueueClearKey> {
    let mut keys = Vec::new();
    raw.events.retain(|e| {
        let egui::Event::Key { key, pressed, .. } = e else {
            return true;
        };
        let mv = match key {
            egui::Key::Tab => QueueClearKey::Toggle,
            egui::Key::ArrowLeft | egui::Key::ArrowUp => QueueClearKey::Cancel,
            egui::Key::ArrowRight | egui::Key::ArrowDown => QueueClearKey::Clear,
            _ => return true,
        };
        if *pressed {
            keys.push(mv);
        }
        false
    });
    keys
}

/// What one frame of the "Clear queue?" question showed and was answered with.
/// The window reads the answer; the tests read where it was drawn and which
/// button has the focus.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(test), allow(dead_code))]
pub struct QueueClearShown {
    pub answer: Option<QueueClearAnswer>,
    pub dialog: egui::Rect,
    pub cancel: egui::Rect,
    pub clear: egui::Rect,
    pub cancel_focused: bool,
    pub clear_focused: bool,
}

/// Draw the "Clear queue?" question for `queued` tracks: a card in the middle
/// of the window over a dimmed screen that takes every click meant for the
/// page beneath. Cancel is the default (it holds the focus when the question
/// opens, so Enter cancels; Esc and a click on the dimmed screen cancel too);
/// "Clear queue", in the warning colour, clears only when it is clicked or
/// has the focus (Tab) when Enter is pressed. Tab and Shift+Tab stay on the
/// two buttons.
pub fn queue_clear_dialog(ctx: &egui::Context, queued: usize, keys: &[QueueClearKey]) -> QueueClearShown {
    confirm_dialog(
        ctx,
        &ConfirmQuestion {
            id: "resonance-queue-clear",
            title: QUEUE_CLEAR_TITLE,
            body: &queue_clear_body(queued),
            confirm: QUEUE_CLEAR_CONFIRM,
            cancel_hint: "Keep the queue as it is (Esc).",
            confirm_hint: "Empties the queue now (player_queue_clear_positive_button = \"Clear queue\").",
        },
        keys,
    )
}

/// The words of one "are you sure?" question drawn by `confirm_dialog`: its
/// egui id prefix (`-dim`, `-card`, `-cancel` and `-confirm` are added), its
/// title, its one-line consequence, the label of its destructive button, and
/// the two buttons' tooltips.
pub struct ConfirmQuestion<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub confirm: &'a str,
    pub cancel_hint: &'a str,
    pub confirm_hint: &'a str,
}

/// Draw an "are you sure?" question — first "Clear queue?", now also "Delete
/// template …?" — as one card in the middle of the window over a dimmed screen
/// that takes every click meant for the page beneath. Cancel is the default (it
/// holds the focus when the question opens, so Enter cancels; Esc and a click
/// on the dimmed screen cancel too); the destructive button, in the warning
/// colour, answers `QueueClearAnswer::Clear` only when it is clicked or has the
/// focus (Tab) when Enter is pressed. Tab and Shift+Tab stay on the two
/// buttons. The answer type keeps the queue's names: `Clear` is "the
/// question's destructive button", whatever it is labelled.
pub fn confirm_dialog(ctx: &egui::Context, q: &ConfirmQuestion<'_>, keys: &[QueueClearKey]) -> QueueClearShown {
    let cancel_id = egui::Id::new(format!("{}-cancel", q.id));
    let clear_id = egui::Id::new(format!("{}-confirm", q.id));
    let screen = ctx.screen_rect();

    let dim = egui::Area::new(egui::Id::new(format!("{}-dim", q.id)))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(150));
            resp
        });

    let mut answer = None;
    let mut cancel = egui::Rect::NOTHING;
    let mut clear = egui::Rect::NOTHING;
    let mut cancel_focused = false;
    let mut clear_focused = false;
    let card = egui::Area::new(egui::Id::new(format!("{}-card", q.id)))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::same(theme::CARD_PADDING + 4.0))
                .show(ui, |ui| {
                    let width = 380.0_f32.min(screen.width() - 48.0).max(200.0);
                    ui.set_width(width);
                    ui.label(
                        egui::RichText::new(q.title)
                            .size(theme::SIZE_SECTION)
                            .strong()
                            .color(TEXT),
                    );
                    ui.add_space(theme::GAP_S);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(q.body)
                                .size(theme::SIZE_BODY)
                                .color(TEXT_DIM),
                        )
                        .wrap(),
                    );
                    ui.add_space(theme::GAP_L);
                    ui.horizontal(|ui| {
                        // Right-aligned, Cancel first and "Clear queue" at the
                        // far right, so Tab goes Cancel, then Clear queue.
                        let gap = ui.spacing().item_spacing.x;
                        let cancel_w = 84.0_f32;
                        let confirm_w = shell::text_width(ui, q.confirm) + 28.0;
                        ui.add_space((width - cancel_w - confirm_w - 2.0 * gap).max(0.0));
                        let c = ui
                            .push_id(cancel_id, |ui| {
                                ui.add(
                                    egui::Button::new(egui::RichText::new("Cancel").color(TEXT))
                                        .min_size(egui::vec2(cancel_w, 30.0)),
                                )
                            })
                            .inner
                            .on_hover_text(q.cancel_hint);
                        let k = ui
                            .push_id(clear_id, |ui| {
                                ui.add(
                                    egui::Button::new(
                                        egui::RichText::new(q.confirm).color(theme::ERROR_TEXT),
                                    )
                                    .fill(egui::Color32::TRANSPARENT)
                                    .stroke(egui::Stroke::new(1.0_f32, theme::ERROR_TEXT))
                                    .min_size(egui::vec2(confirm_w, 30.0)),
                                )
                            })
                            .inner
                            .on_hover_text(q.confirm_hint);
                        if c.clicked() {
                            answer = Some(QueueClearAnswer::Cancel);
                        }
                        if k.clicked() {
                            answer = Some(QueueClearAnswer::Clear);
                        }
                        // The focus stays on the question's two buttons: on
                        // Cancel when it opens, and moved by the keys the
                        // window's input hook kept from egui.
                        let mut on_clear = if k.has_focus() {
                            Some(true)
                        } else if c.has_focus() {
                            Some(false)
                        } else {
                            None
                        };
                        for key in keys {
                            on_clear = Some(match key {
                                QueueClearKey::Toggle => on_clear == Some(false),
                                QueueClearKey::Cancel => false,
                                QueueClearKey::Clear => true,
                            });
                        }
                        match on_clear {
                            Some(true) if !k.has_focus() => k.request_focus(),
                            Some(false) | None if !c.has_focus() => c.request_focus(),
                            _ => {}
                        }
                        for resp in [&c, &k] {
                            if resp.has_focus() {
                                ui.painter().rect_stroke(
                                    resp.rect.expand(2.0),
                                    egui::Rounding::same(6.0),
                                    theme::FOCUS_RING,
                                );
                            }
                        }
                        cancel = c.rect;
                        clear = k.rect;
                        cancel_focused = c.has_focus();
                        clear_focused = k.has_focus();
                    });
                });
        });
    // The card above the dimmed screen, whichever was touched last.
    ctx.move_to_top(dim.response.layer_id);
    ctx.move_to_top(card.response.layer_id);

    if answer.is_none() {
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if esc || dim.inner.clicked() {
            answer = Some(QueueClearAnswer::Cancel);
        }
    }
    QueueClearShown {
        answer,
        dialog: card.response.rect,
        cancel,
        clear,
        cancel_focused,
        clear_focused,
    }
}

/// The question Settings › Templates "Delete" asks before a template goes.
/// Until it asked, one click on "Delete" (beside "Use", in a row of three)
/// threw a hand-made set of knobs away at once, with no undo; the person had
/// already decided that "Clear queue" must ask first on both apps, and a
/// template is the same kind of loss. It holds the name of the template asked
/// about while the question is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateDeleteAsk {
    asked: Option<String>,
}

impl TemplateDeleteAsk {
    /// "Delete" was pressed on the template `name`: the question opens. It
    /// removes nothing.
    pub fn press(&mut self, name: &str) {
        self.asked = Some(name.to_string());
    }

    pub fn is_open(&self) -> bool {
        self.asked.is_some()
    }

    /// The template the open question is about.
    pub fn asked(&self) -> Option<&str> {
        self.asked.as_deref()
    }

    /// Put the question away with `answer`. Only the question's own "Delete"
    /// (`QueueClearAnswer::Clear`) removes the template, and only one still
    /// in `settings`; the name removed is returned, for the caller to save
    /// the settings and say so. Cancel leaves every template as it was.
    pub fn answer(&mut self, answer: QueueClearAnswer, settings: &mut Settings) -> Option<String> {
        let name = self.asked.take()?;
        if answer != QueueClearAnswer::Clear || !settings.templates.iter().any(|t| t.name == name) {
            return None;
        }
        settings.remove(&name);
        Some(name)
    }
}

/// The template question's title: the name, in quotes, as the Settings
/// screen's own notes quote it ("switched to \"Balanced\"").
pub fn template_delete_title(name: &str) -> String {
    format!("Delete template \"{name}\"?")
}

/// The template question's one line: what goes, and — for the one in use —
/// what stays (`Settings::remove` only forgets its name; the settings in use
/// are not touched).
pub fn template_delete_body(active: bool) -> &'static str {
    if active {
        "It goes from your list and can't be brought back. You keep listening the way you do now; those settings just lose their name."
    } else {
        "It goes from your list and can't be brought back, unless you kept a shared copy."
    }
}

/// Draw "Delete template …?" for the template `name` (`active`: the one in
/// use), the same card as "Clear queue?" (`confirm_dialog`): Cancel is the
/// default, "Delete" in the warning colour.
pub fn template_delete_dialog(
    ctx: &egui::Context,
    name: &str,
    active: bool,
    keys: &[QueueClearKey],
) -> QueueClearShown {
    confirm_dialog(
        ctx,
        &ConfirmQuestion {
            id: "resonance-template-delete",
            title: &template_delete_title(name),
            body: template_delete_body(active),
            confirm: "Delete",
            cancel_hint: "Keep the template (Esc).",
            confirm_hint: "Deletes this template from the list now.",
        },
        keys,
    )
}

/// Give a drawn button its name for a screen reader.
fn queue_name_button(resp: &egui::Response, enabled: bool, name: &str) {
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name));
}


/// The row's play mark, which is also its "play this now" button: the state
/// mark (play, pause, or the turning arc while it is fetched) in a circle that
/// fills on hover. On the current row it is the mark alone. Answers whether it
/// was clicked.
///
/// It is the one ▶ of every track row (the queue, an album's and an artist's
/// tracks, the Library's saved tracks, the search results): `hover` says what
/// a click on it does there.
fn row_play_mark(ui: &mut egui::Ui, mark: Mark, clickable: bool, hover: &str) -> bool {
    let side = 28.0;
    let sense = if clickable { egui::Sense::click() } else { egui::Sense::hover() };
    let (_, resp) = ui.allocate_exact_size(egui::vec2(side, side), sense);
    paint_row_play_mark(ui, &resp, mark, clickable, hover)
}

/// The ▶ drawn over `resp` (its rect), answering whether it was clicked.
fn paint_row_play_mark(ui: &egui::Ui, resp: &egui::Response, mark: Mark, clickable: bool, hover: &str) -> bool {
    let rect = resp.rect;
    let side = rect.width().min(rect.height());
    let lit = clickable && (resp.hovered() || resp.has_focus());
    if lit {
        ui.painter().circle_filled(rect.center(), side * 0.5, ACCENT);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let colour = if lit { egui::Color32::WHITE } else { ACCENT };
    paint_state_mark(ui, egui::Rect::from_center_size(rect.center(), egui::vec2(18.0, 18.0)), mark, colour);
    if !clickable {
        return false;
    }
    queue_name_button(resp, true, "Play now");
    theme::focus_ring(ui, resp, side * 0.5);
    resp.clone().on_hover_text(hover).clicked()
}

/// [`row_play_mark`] in the room [`reserve_row_button`] kept inside a
/// [`clickable_row`], placed after the row so it gets its own click. `id` is
/// the row's own, so the mark keeps its hover and focus from frame to frame.
fn row_play_mark_at(ui: &mut egui::Ui, slot: egui::Rect, id: egui::Id, mark: Mark, hover: &str) -> bool {
    let resp = ui.interact(slot, id.with("row-play"), egui::Sense::click());
    paint_row_play_mark(ui, &resp, mark, true, hover)
}

/// The ⋮ every track row ends with: the row's own menu, the same one a
/// right-click or a held press on the row opens.
fn row_menu_button(ui: &mut egui::Ui) -> egui::Response {
    queue_icon_button(ui, QueueRowAction::Menu, true)
}

/// [`row_menu_button`] in a kept slot of a [`clickable_row`].
fn row_menu_button_at(ui: &mut egui::Ui, slot: egui::Rect) -> egui::Response {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(slot)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row_menu_button(&mut child)
}

/// One of a queue row's buttons: a drawn icon on a 28-point square that lights
/// on hover, named for a screen reader, with its tooltip. A move that cannot
/// happen is drawn faint and says why.
fn queue_icon_button(ui: &mut egui::Ui, action: QueueRowAction, enabled: bool) -> egui::Response {
    let side = 28.0;
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), sense);
    queue_name_button(&resp, enabled, action.label());
    let lit = enabled && (resp.hovered() || resp.has_focus());
    let p = ui.painter();
    if lit {
        p.rect_filled(
            rect,
            egui::Rounding::same(theme::RADIUS_SMALL),
            egui::Color32::from_rgba_unmultiplied(0xE8, 0xEC, 0xF2, 24),
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let colour = if !enabled {
        TEXT_DIM.gamma_multiply(0.35)
    } else if lit && action == QueueRowAction::Remove {
        theme::ERROR_TEXT
    } else if lit {
        TEXT
    } else if action == QueueRowAction::Menu {
        theme::ACCENT_TEXT
    } else {
        TEXT_DIM
    };
    let c = rect.center();
    let stroke = egui::Stroke::new(1.8_f32, colour);
    match action {
        QueueRowAction::Up | QueueRowAction::Down => {
            let dy = if action == QueueRowAction::Up { 2.5 } else { -2.5 };
            p.add(egui::Shape::line(
                vec![
                    egui::pos2(c.x - 5.0, c.y + dy),
                    egui::pos2(c.x, c.y - dy),
                    egui::pos2(c.x + 5.0, c.y + dy),
                ],
                stroke,
            ));
        }
        QueueRowAction::Remove => {
            let r = 4.5;
            p.line_segment([c + egui::vec2(-r, -r), c + egui::vec2(r, r)], stroke);
            p.line_segment([c + egui::vec2(-r, r), c + egui::vec2(r, -r)], stroke);
        }
        QueueRowAction::Menu => {
            for dy in [-5.0, 0.0, 5.0] {
                p.circle_filled(c + egui::vec2(0.0, dy), 1.7, colour);
            }
        }
    }
    theme::focus_ring(ui, &resp, theme::RADIUS_SMALL);
    resp.on_hover_text(action.tooltip(enabled))
}

/// A small outlined tag, such as "suggested" on a row For you queued.
fn queue_chip(ui: &mut egui::Ui, text: &str) {
    let galley = egui::WidgetText::from(
        egui::RichText::new(text)
            .size(theme::SIZE_XSMALL)
            .color(theme::ACCENT_TEXT),
    )
    .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
    let pad = egui::vec2(theme::GAP_S, 2.0);
    let (rect, _) = ui.allocate_exact_size(galley.size() + pad * 2.0, egui::Sense::hover());
    ui.painter().rect_stroke(
        rect,
        egui::Rounding::same(rect.height() * 0.5),
        egui::Stroke::new(1.0_f32, theme::ACCENT_TEXT.gamma_multiply(0.5)),
    );
    ui.painter().galley(rect.min + pad, galley, theme::ACCENT_TEXT);
}

/// The empty queue's mark: three lines of a list, the last one short, and a
/// play triangle — drawn, like the other marks, rather than shipped.
fn queue_empty_mark(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
    let p = ui.painter();
    p.circle_filled(rect.center(), 22.0, PANEL_HI);
    let stroke = egui::Stroke::new(2.0_f32, TEXT_DIM);
    let x0 = rect.left() + 12.0;
    for (k, len) in [(0.0, 20.0), (1.0, 20.0), (2.0, 10.0)] {
        let y = rect.top() + 15.0 + k * 7.0;
        p.line_segment([egui::pos2(x0, y), egui::pos2(x0 + len, y)], stroke);
    }
    let t = egui::pos2(x0 + 14.0, rect.top() + 29.0);
    p.add(egui::Shape::convex_polygon(
        vec![t + egui::vec2(0.0, -4.0), t + egui::vec2(0.0, 4.0), t + egui::vec2(6.5, 0.0)],
        ACCENT,
        egui::Stroke::NONE,
    ));
}

impl ResonanceApp {

    /// The artist page: who this is, everything of theirs the catalogue holds, and
    /// one way back. It exists because the person asked to be able to reach the
    /// artist from a search result (the original's `library_go_to_artist_page`,
    /// "Go to artist page"), and a name you cannot open is not a way to reach
    /// anyone.
    fn artist_page(&mut self, ui: &mut egui::Ui, artist_id: usize) {
        let Some(artist) = self.cat.artists.get(artist_id).cloned() else {
            self.open_artist = None;
            return;
        };
        let albums: Vec<usize> = self
            .cat
            .albums
            .iter()
            .filter(|a| a.artist_id == artist_id)
            .map(|a| a.id)
            .collect();
        let tracks: Vec<usize> = self
            .cat
            .tracks
            .iter()
            .filter(|t| t.artist_id == artist_id)
            .map(|t| t.id)
            .collect();
        if self.page_back(ui) {
            return;
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(&artist.name)
                    .size(theme::SIZE_PAGE_TITLE)
                    .strong()
                    .color(TEXT),
            )
            .wrap(),
        )
        .on_hover_text(format!("qobuz artist {}", artist.qobuz_id));
        ui.add_space(theme::GAP_XS);
        ui.label(
            egui::RichText::new(format!(
                "{} · {} release(s) here · {} track(s) here",
                artist.main_genre,
                albums.len(),
                tracks.len()
            ))
            .size(theme::SIZE_LEAD)
            .color(TEXT_DIM),
        );
        ui.add_space(theme::GAP_L);
        ui.horizontal_wrapped(|ui| {
            if page_primary_button(ui, "Play their tracks")
                .on_hover_text("Queue every track of theirs the catalogue holds and start it.")
                .clicked()
            {
                self.apply_menu_action(
                    MenuAction::PlayArtist,
                    MenuTarget::Artist { id: artist_id },
                );
            }
            if ui
                .add(page_button("Add their tracks to the queue"))
                .on_hover_text("Add every track of theirs the catalogue holds to the end of the play queue.")
                .clicked()
            {
                self.apply_menu_action(
                    MenuAction::QueueArtist,
                    MenuTarget::Artist { id: artist_id },
                );
            }
            let more = ui
                .add(page_button("More…"))
                .on_hover_text("The artist's own menu, the same one a long press opens.");
            if more.clicked() {
                // Opened under the button that asked for it.
                self.open_menu(
                    MenuTarget::Artist { id: artist_id },
                    artist.name.clone(),
                    more.rect.left_bottom(),
                );
            }
        });
        ui.add_space(theme::GAP_SECTION);
        shell::section_header(ui, "RELEASES", Some(albums.len()));
        ui.add_space(theme::GAP_XS);
        let mut open_release: Option<usize> = None;
        for a in &albums {
            let album = self.cat.albums[*a].clone();
            // The whole line opens the release; its buttons keep their own
            // clicks, and a right-click or a long press opens the release's menu
            // (Play, Add to play queue, Open the release, See Artist).
            let (row, ()) = list_row(
                ui,
                egui::Id::new(("artist-release", album.id)),
                48.0,
                true,
                |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("Add to queue")
                            .on_hover_text("Add this release's loaded tracks to the end of the play queue.")
                            .clicked()
                        {
                            for t in &album.track_ids {
                                self.enqueue(*t, false);
                            }
                            self.queue_status = format!("Added to queue. ({})", album.title);
                        }
                        if ui
                            .small_button("Play release")
                            .on_hover_text("Queue this release's loaded tracks and start the first.")
                            .clicked()
                        {
                            self.set_queue(album.track_ids.clone(), vec![true; album.track_ids.len()]);
                            if let Some(f) = album.track_ids.first().copied() {
                                self.play_track(f, false, PlaySource::Library);
                            }
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            art(
                                ui,
                                &self.covers,
                                egui::vec2(40.0, 40.0),
                                album.id,
                                album.hires,
                                album.cover.as_deref(),
                            );
                            row_lines(ui, |ui| {
                                row_text(ui, &album.title, theme::SIZE_LEAD, TEXT);
                                row_text(
                                    ui,
                                    &format!(
                                        "{} · {} · {}",
                                        album.year,
                                        album.kind_label(),
                                        album.label
                                    ),
                                    theme::SIZE_CAPTION,
                                    TEXT_DIM,
                                );
                            });
                        });
                    });
                },
            );
            let row = row
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Open the release.");
            // A press held long enough to open the menu is not also a click
            // that leaves the page (egui still counts a release within 0.8 s as
            // one); and while a menu is open, the first click only closes it.
            if row.clicked() && self.menu.is_none() {
                open_release = Some(album.id);
            }
            self.row_gesture(
                ui,
                &row,
                MenuTarget::Album { id: album.id },
                &album.title,
            );
        }
        if let Some(id) = open_release {
            self.open_album_page(id);
        }
        ui.add_space(theme::GAP_SECTION);
        shell::section_header(ui, "TRACKS", Some(tracks.len()));
        ui.add_space(theme::GAP_XS);
        self.track_row(ui, &tracks, PlaySource::Library, false);
    }

    fn quick_pick_screen(&mut self, ui: &mut egui::Ui) {
        let maxw = ui.available_width() - 24.0;
        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.add_space(6.0);
                let mut do_refresh_all = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label(heading("Quick pick"));
                    ui.add_space(theme::GAP_M);
                    if shell::primary_button(ui, "Refresh all", theme::SIZE_BODY)
                        .on_hover_text(
                            "Rotate all recommendations immediately with 0% overlap and top up fresh discoveries in the background when needed.",
                        )
                        .clicked()
                    {
                        do_refresh_all = true;
                    }
                });
                if do_refresh_all {
                    self.refresh_all();
                }
                wrapped(ui,
                    "The wheel of the releases picked for you: turn it, bring one to the middle, and it plays. It is one gesture away from music, which is the point — the phone app has the same wheel, and both copies keep it.",
                    12.5, TEXT_DIM, maxw);
                if !self.topup_banner.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(self.topup_banner.clone())
                            .size(11.5)
                            .color(theme::ACCENT_TEXT),
                    );
                }
                ui.add_space(theme::GAP_M);
                self.quick_pick_lead(ui, maxw);
                ui.add_space(theme::GAP_SECTION);
                egui::Frame::none()
                    .fill(PANEL)
                    .rounding(egui::Rounding::same(10.0))
                    .inner_margin(egui::Margin::same(14.0))
                    .show(ui, |ui| {
                        self.quick_pick_row(ui, crate::dial::DIAL_SLEEVES, DIAL_SIDE);
                    });
                section_break(ui, maxw);
                self.album_suggestion_row(ui, "Albums for you", 12, true, maxw);
            });
    }

    /// What the wheel is showing, and where each entry came from — the same
    /// honesty the shelves carry, in one line.
    fn quick_pick_lead(&mut self, ui: &mut egui::Ui, maxw: f32) {
        let on_wheel = self.album_suggestions.len().min(crate::dial::DIAL_SLEEVES);
        wrapped(ui,
            &format!(
                "{} of the {} releases on the shelf ride the wheel at once ({}) · whole releases, not single tracks · each scored on its strongest fit, one release per artist, and a record you do not already hold comes first · up to {}% of each batch is a deliberate stretch, and only ever from music you have not listened to",
                on_wheel,
                self.album_suggestions.len(),
                if self.album_suggestions.len() > crate::dial::DIAL_SLEEVES {
                    "the rest follow it on the shelf under the wheel"
                } else {
                    "that is the whole shelf"
                },
                (self.settings.tuning.exploration_share * 100.0).round(),
            ),
            theme::SIZE_CAPTION, TEXT_DIM, maxw);
    }

    fn for_you(&mut self, ui: &mut egui::Ui) {
        let maxw = ui.available_width() - 24.0;
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.add_space(6.0);
            let mut do_refresh_all = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(heading("For you"));
                ui.add_space(theme::GAP_M);
                if shell::primary_button(ui, "Refresh all", theme::SIZE_BODY)
                    .on_hover_text(
                        "Rotate all recommendations immediately with 0% overlap and top up fresh discoveries in the background when needed.",
                    )
                    .clicked()
                {
                    do_refresh_all = true;
                }
            });
            if do_refresh_all {
                self.refresh_all();
            }
            wrapped(ui,
                "Not a similar-artist list. A taste profile is built from your Qobuz library and your plays — genre, parent genre, artist, label and era — weighted by how recently and how fully you listened, then every record the account holds is scored against it with rarity weighting, a played-again penalty and a diversity pass.",
                12.5, TEXT_DIM, maxw);
            if !self.topup_banner.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(self.topup_banner.clone())
                        .size(11.5)
                        .color(theme::ACCENT_TEXT),
                );
            } else if self.upstream_rx.is_some() && !self.upstream_status.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(self.upstream_status.clone())
                        .size(11.5)
                        .color(TEXT_DIM),
                );
            }
            ui.add_space(theme::GAP_M);

            // The page's sections, named once under its title: a long page
            // with seven sections, and a press here scrolls one to the top.
            let mut jump: Option<ForYouSection> = None;
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(maxw);
                // The buttons' own height, so the label sits on their line.
                ui.set_row_height(24.0);
                ui.label(egui::RichText::new("On this page").size(theme::SIZE_CAPTION).color(TEXT_DIM));
                for sec in ForYouSection::ALL {
                    if card_button(ui, true, sec.short())
                        .on_hover_text(format!("Scroll to {}", sec.title()))
                        .clicked()
                    {
                        jump = Some(sec);
                    }
                }
            });
            // Called where a section starts: when the index named it this
            // frame, the page scrolls so the section's top is the window's.
            let anchor = |ui: &mut egui::Ui, jump: &mut Option<ForYouSection>, sec: ForYouSection| {
                if take_jump(jump, sec) {
                    let at = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(1.0, 1.0));
                    ui.scroll_to_rect(at, Some(egui::Align::TOP));
                }
            };
            section_break(ui, maxw);

            // The picker first, before any list: one gesture from the wheel to
            // music. Asked for on 2026-11-09, kept in app/FEATURES.md, drawn on
            // both copies. Its how-to sits under the title, on its own line,
            // instead of squeezed beside it.
            anchor(ui, &mut jump, ForYouSection::QuickPick);
            ui.label(shell::page_section("Quick pick"));
            section_caption(
                ui,
                "the dial — with the button held down, move to bring each suggestion to the middle; tap the middle to play",
                maxw,
            );
            ui.add_space(theme::GAP_M);
            self.quick_pick_row(ui, crate::dial::DIAL_SLEEVES, DIAL_SIDE_IN_SHELF);
            section_break(ui, maxw);
            anchor(ui, &mut jump, ForYouSection::Playlist);

            // ── The For you playlist, and the pages you can step between ────
            // The person asked for two things here: that a play from For you
            // queues the rest of the batch (below, in `suggestion_row` and
            // `album_suggestion_row`), and that the For you playlists are visible
            // and can be gone back and forth through. This is that: the batch is
            // a numbered playlist you can read, queue or play as a whole, and the
            // batches already built are pages you can step between. The
            // original's own mixes — `daily_mix_title` = "DailyQ",
            // `weekly_mix_title` = "WeeklyQ", `welcome_mix_title` = "WelcomeQ",
            // `custom_mix_title` = "Custom Mix" — are listed under it when the
            // account holds them, with the original's own note about them: "It
            // updates over time, but you can keep the current tracks by creating
            // a playlist" (`tip_add_mix_to_playlists_subtitle`).
            let mut step: Option<isize> = None;
            let mut queue_page = false;
            let mut play_page = false;
            let mut refresh_from_empty = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(shell::page_section("For you playlist"));
                let pages = self.pages.len().max(1);
                if ui
                    .add_enabled(self.page > 0, egui::Button::new("◀ back"))
                    .on_hover_text("The batch built before this one.")
                    .clicked()
                {
                    step = Some(-1);
                }
                ui.label(
                    egui::RichText::new(format!(
                        "page {} of {pages} · {} track(s) · {pages} batch(es) kept",
                        self.page + 1,
                        self.suggestions.len()
                    ))
                    .size(11.5)
                    .color(TEXT_DIM),
                );
                if ui
                    .add_enabled(
                        self.page + 1 < self.pages.len(),
                        egui::Button::new("forward ▶"),
                    )
                    .on_hover_text("A batch you have already been shown, kept here.")
                    .clicked()
                {
                    step = Some(1);
                }
                if ui
                    .add_enabled(!self.suggestions.is_empty(), egui::Button::new("Play the playlist"))
                    .on_hover_text("Play this page from its first track, with the whole page queued behind it.")
                    .clicked()
                {
                    play_page = true;
                }
                if ui
                    .add_enabled(!self.suggestions.is_empty(), egui::Button::new("Queue it"))
                    .on_hover_text("Put the whole page in the queue without starting it.")
                    .clicked()
                {
                    queue_page = true;
                }
            });
            wrapped(ui,
                "One page is one batch of suggestions — it updates as you listen, and the pages before it are kept so you can go back and forth between what you were offered.",
                11.5, TEXT_DIM, maxw);
            ui.add_space(theme::GAP_XS);
            if self.suggestions.is_empty() {
                if empty_note(
                    ui,
                    "Nothing on this page yet — press Refresh all, or play something and it fills in.",
                    Some(("Refresh all", "Rotate your recommendations now and top up fresh discoveries from Qobuz when needed.")),
                    maxw,
                ) {
                    refresh_from_empty = true;
                }
            } else {
                let page_ids: Vec<usize> = self.suggestions.iter().map(|s| s.track_id).collect();
                let mut play_at: Option<usize> = None;
                let mut queue_one: Option<usize> = None;
                let mut open_album: Option<usize> = None;
                // The rows as columns — number, mark, title, "artist —
                // release", length, actions — so the eye runs down one edge
                // instead of hunting for where each title ends. A long title or
                // source is cut with "…" and shown whole on hover.
                let (title_w, source_w) = playlist_columns(maxw.min(ui.available_width()));
                // Tall enough for about seven rows before the list scrolls.
                egui::ScrollArea::vertical()
                    .id_salt("for-you-playlist")
                    .max_height(260.0)
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        for (i, id) in page_ids.iter().enumerate() {
                            let t = &self.cat.tracks[*id];
                            let title = t.title.clone();
                            let artist = self.cat.artist_name(t.artist_id).to_string();
                            let album = self.cat.album_title(t.album_id).to_string();
                            let dur = t.duration_s;
                            let album_id = t.album_id;
                            let is_now = self.now_playing == Some(*id);
                            // The row's fill is decided after the row is laid
                            // out, so it can light up under the pointer.
                            let fill_at = ui.painter().add(egui::Shape::Noop);
                            let row = egui::Frame::none()
                                .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        fixed_cell(ui, 22.0, |ui| {
                                            ui.label(
                                                egui::RichText::new(format!("{:>2}", i + 1))
                                                    .size(11.5)
                                                    .color(TEXT_DIM)
                                                    .monospace(),
                                            );
                                        });
                                        state_mark(
                                            ui,
                                            16.0,
                                            if is_now && self.audio.is_buffering() {
                                                Mark::Buffering
                                            } else if is_now && self.playing {
                                                Mark::Pause
                                            } else {
                                                Mark::Play
                                            },
                                            ACCENT,
                                        );
                                        fixed_cell(ui, title_w, |ui| {
                                            if ui
                                                .add(
                                                    egui::Label::new(egui::RichText::new(title).size(13.0).color(TEXT))
                                                        .truncate()
                                                        .sense(egui::Sense::click()),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text("Play this one, with the rest of the page queued behind it.")
                                                .clicked()
                                            {
                                                play_at = Some(i);
                                            }
                                        });
                                        fixed_cell(ui, source_w, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!("{artist} — {album}"))
                                                        .size(11.5)
                                                        .color(TEXT_DIM),
                                                )
                                                .truncate(),
                                            );
                                        });
                                        fixed_cell(ui, 40.0, |ui| {
                                            ui.label(
                                                egui::RichText::new(Catalog::fmt_duration(dur))
                                                    .size(11.5)
                                                    .color(TEXT_DIM)
                                                    .monospace(),
                                            );
                                        });
                                        if card_button(ui, true, "queue")
                                            .on_hover_text("options_action_addToQueue = \"Add to play queue\"")
                                            .clicked()
                                        {
                                            queue_one = Some(*id);
                                        }
                                        if card_button(ui, true, "release")
                                            .on_hover_text("See Release — the release this track came from")
                                            .clicked()
                                        {
                                            open_album = Some(album_id);
                                        }
                                    });
                                });
                            let rect = row.response.rect;
                            let fill = if is_now {
                                ACCENT.gamma_multiply(0.18)
                            } else if ui.rect_contains_pointer(rect) {
                                theme::HOVER_FILL.gamma_multiply(0.7)
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            ui.painter().set(
                                fill_at,
                                egui::Shape::rect_filled(rect, egui::Rounding::same(4.0), fill),
                            );
                        }
                    });
                if let Some(i) = play_at {
                    self.play_page_from(i);
                }
                if let Some(id) = queue_one {
                    let at = self.enqueue(id, true);
                    self.queue_status = format!("Added to queue. (item {})", at + 1);
                }
                if let Some(a) = open_album {
                    self.open_album_page(a);
                }
            }
            if let Some(by) = step {
                self.step_page(by);
            }
            if queue_page {
                let ids: Vec<usize> = self.suggestions.iter().map(|s| s.track_id).collect();
                let flags = vec![true; ids.len()];
                self.set_queue(ids.clone(), flags);
                self.queue_status = format!("Added to queue. (this For you page, {})", ids.len());
            }
            if play_page {
                self.play_page_from(0);
            }
            if refresh_from_empty {
                self.refresh_all();
            }
            section_break(ui, maxw);
            anchor(ui, &mut jump, ForYouSection::Mixes);

            // The account's own For-you playlists — Qobuz's mixes — when it has
            // them, so the same idea is visible from the account side too.
            let mixes: Vec<(usize, String, usize)> = self
                .cat
                .playlists
                .iter()
                .filter(|p| {
                    let t = p.title.to_lowercase();
                    t.contains("dailyq")
                        || t.contains("weeklyq")
                        || t.contains("welcomeq")
                        || t.contains("custom mix")
                        || p.tag.to_lowercase().contains("mix")
                })
                .map(|p| (p.id, p.title.clone(), p.track_ids.len()))
                .collect();
            ui.label(shell::page_section("Your Qobuz mixes"));
            ui.add_space(theme::GAP_XS);
            if mixes.is_empty() {
                empty_note(
                    ui,
                    "None on this account yet — the original's own are DailyQ, WeeklyQ, WelcomeQ and Custom Mix, and they appear here when Qobuz has built them for you.",
                    None,
                    maxw,
                );
            } else {
                for (id, title, count) in mixes {
                    ui.horizontal(|ui| {
                        if ui
                            .button("Play")
                            .on_hover_text("Queue it and start it.")
                            .clicked()
                        {
                            self.apply_menu_action(MenuAction::PlayPlaylist, MenuTarget::Playlist { id });
                        }
                        if ui
                            .button("queue")
                            .on_hover_text("options_action_addToQueue")
                            .clicked()
                        {
                            self.apply_menu_action(MenuAction::QueuePlaylist, MenuTarget::Playlist { id });
                        }
                        if ui
                            .add(
                                egui::Label::new(egui::RichText::new(title).size(13.0).color(TEXT))
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_text("Playlist · it updates over time, but you can keep the current tracks by creating a playlist.")
                            .clicked()
                        {
                            self.view = View::Playlists;
                        }
                        ui.label(
                            egui::RichText::new(format!("· {count} track(s) loaded here"))
                                .size(theme::SIZE_CAPTION)
                                .color(TEXT_DIM),
                        );
                    });
                }
            }

            let profile = self.profile();
            let artists_heard = {
                let mut seen = std::collections::HashSet::new();
                for e in &self.history {
                    seen.insert(self.cat.tracks[e.track_id].artist_id);
                }
                seen.len()
            };
            section_break(ui, maxw);
            anchor(ui, &mut jump, ForYouSection::Suggested);
            if artists_heard < resonance_taste::ARTISTS_TO_UNLOCK {
                wrapped(ui,
                    &format!("Follow {} or more artists on Qobuz to unlock your For You section — you have {}. Until then this list is the account's own favourites, not your taste.",
                        resonance_taste::ARTISTS_TO_UNLOCK, artists_heard),
                    12.0, theme::ACCENT_TEXT, maxw);
                ui.add_space(theme::GAP_S);
            }
            self.suggestion_row(ui, "Suggested for you", 12, true);
            section_break(ui, maxw);
            anchor(ui, &mut jump, ForYouSection::Albums);
            // The album suggester, on the same screen: the tracks are single
            // records, these are whole releases worth sitting with.
            self.album_suggestion_row(ui, "Albums for you", 12, true, maxw);
            section_break(ui, maxw);
            anchor(ui, &mut jump, ForYouSection::Mix);
            // The original's own list builder, read out of the bytecode this
            // pass: Lllc;->b(…) orders the played rows, groups them by artist and
            // lets each artist contribute at most MIX_TRACKS_PER_ARTIST tracks,
            // drawn at random from that artist's MIX_ARTIST_POOL newest; Lllc;->f
            // is the query that feeds it, cut to PLAYED_TRACK_QUERY_CAP rows.
            let mix = resonance_taste::mix_from_history(&self.cat, &self.history, &[], 12, 0x5EED_2026);
            // The title alone, its provenance line under it (word for word).
            ui.label(shell::page_section("Your mix"));
            section_caption(ui, "the original's own builder — Lllc;->b, off Lllc;->f's query", maxw);
            wrapped(ui,
                &format!("Newest plays first, at most {} tracks by any one artist, each drawn at random from that artist's {} most recent, off the {} played rows the original's genre query reads before it builds a list.", resonance_taste::MIX_TRACKS_PER_ARTIST, resonance_taste::MIX_ARTIST_POOL, resonance_taste::PLAYED_TRACK_QUERY_CAP),
                12.0, TEXT_DIM, maxw);
            ui.add_space(theme::GAP_S);
            if mix.is_empty() {
                empty_note(ui, "Nothing to mix yet — play something and this fills in.", None, maxw);
            } else {
                self.track_row(ui, &mix, PlaySource::Suggestion, false);
            }
            section_break(ui, maxw);
            anchor(ui, &mut jump, ForYouSection::Why);
            ui.label(shell::page_section("Why this is not 'top 50 similar artists'"));
            wrapped(ui,
                "A similar-artist list can only ever hand you records next to records you already know. Here every candidate is scored against your whole profile, so a rare label or a neighbouring decade you have been drifting towards can outrank a famous record by an artist you already have.",
                12.0, TEXT_DIM, maxw);
            ui.add_space(14.0);
            egui::CollapsingHeader::new(
                egui::RichText::new("How this list is built, if you want the details").size(13.0).color(TEXT_DIM),
            )
            .default_open(false)
            .show(ui, |ui| {
                self.taste_panel(ui, &profile);
                ui.add_space(10.0);
                self.scoring_panel(ui);
            });
        });
    }

    fn taste_panel(&mut self, ui: &mut egui::Ui, profile: &TasteProfile) {
        egui::Frame::none()
            .fill(PANEL)
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(300.0);
                    ui.set_max_width(360.0);
                    ui.label(
                        egui::RichText::new("TASTE PROFILE")
                            .size(12.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "{} plays · {} in the rolling {} day window",
                            profile.plays,
                            profile.window_plays,
                            resonance_taste::ROLLING_WINDOW_DAYS
                        ))
                        .size(11.0)
                        .color(TEXT_DIM),
                    );
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("genres").size(11.5).color(theme::ACCENT_TEXT));
                    for (g, w) in profile.top_genres(6) {
                        ui.horizontal(|ui| {
                            ui.allocate_ui(egui::vec2(120.0, 16.0), |ui| {
                                ui.label(egui::RichText::new(g).size(11.5).color(TEXT));
                            });
                            bar(ui, w, 1.0, ACCENT, 140.0);
                        });
                    }
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("artists").size(11.5).color(theme::ACCENT_TEXT));
                    for (a, w) in profile.top_artists(&self.cat, 5) {
                        ui.horizontal(|ui| {
                            ui.allocate_ui(egui::vec2(140.0, 16.0), |ui| {
                                ui.label(egui::RichText::new(a).size(11.5).color(TEXT));
                            });
                            bar(ui, w, 1.0, ACCENT_DIM, 120.0);
                        });
                    }
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("labels").size(11.5).color(theme::ACCENT_TEXT));
                    for (l, w) in profile.top_labels(4) {
                        ui.horizontal(|ui| {
                            ui.allocate_ui(egui::vec2(140.0, 16.0), |ui| {
                                ui.label(egui::RichText::new(l).size(11.5).color(TEXT));
                            });
                            bar(ui, w, 1.0, ACCENT_DIM, 120.0);
                        });
                    }
                    ui.add_space(6.0);
                    if let Some((era, w)) = profile.top_era() {
                        ui.label(
                            egui::RichText::new(format!("strongest era: {era}s ({:.2})", w))
                                .size(11.5)
                                .color(TEXT_DIM),
                        );
                    }
                });
            });
    }

    fn scoring_panel(&mut self, ui: &mut egui::Ui) {
        egui::Frame::none()
            .fill(PANEL)
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(320.0);
                    ui.set_max_width(420.0);
                    ui.label(egui::RichText::new("HOW IT SCORES").size(12.0).strong().color(TEXT));
                    wrapped(ui,
                        "Every record is matched against your taste profile: genre 34%, artist 30%, label 14%, parent genre 12%, era 10%. A value that is rare in your library counts for more than a common one, so an unusual label can matter more than the genre.",
                        11.0, TEXT_DIM, 396.0);
                    wrapped(ui,
                        &format!(
                            "Already-played penalty: a track's rating is 4×recency + 2×launches/{} + 3×plays/{} out of {:.0}, with recency decaying over {} days. The −{:.2} penalty is multiplied by that share, so a record you wore out is pushed down and one you played once is barely touched.",
                            resonance_taste::MAX_LAUNCHES,
                            resonance_taste::MAX_PLAYS,
                            resonance_taste::RATING_CEILING,
                            resonance_taste::LAUNCH_DECAY_DAYS,
                            resonance_taste::ALREADY_PLAYED_PENALTY
                        ),
                        11.0, TEXT_DIM, 396.0);
                    wrapped(ui,
                        &format!(
                            "For example: a track played once a week ago scores {}; five launches and thirty plays today score {}.",
                            resonance_taste::item_rating_breakdown(
                                crate::rating_prefs::rating_settings(),
                                7 * 86_400,
                                0,
                                0,
                            ),
                            resonance_taste::item_rating_breakdown(
                                crate::rating_prefs::rating_settings(),
                                0,
                                5,
                                30,
                            )
                        ),
                        11.0, TEXT_DIM, 396.0);
                    // The original's own ranked list, under its own name for it.
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("TOP RATED ITEMS").size(11.5).strong().color(TEXT));
                    wrapped(ui,
                        &format!(
                            "The original's own ranked list — its Lab screen calls it \"Top rated items\". It is your rated history ordered by that rating, highest first, because `Lsc6;->compare`'s selector-2 arm hands the two ratings to `compareValues` in reverse. The {} highest are shown, each with the rating's working.",
                            TOP_RATED_SHOWN
                        ),
                        11.0, TEXT_DIM, 396.0);
                    let top = resonance_taste::top_rated_items(
                        &self.cat,
                        &self.history,
                        TOP_RATED_SHOWN,
                        crate::rating_prefs::rating_settings(),
                    );
                    if top.is_empty() {
                        wrapped(ui, "Nothing has been played here yet, so nothing is rated.", 11.0, TEXT_DIM, 396.0);
                    }
                    for it in &top {
                        let name = self
                            .cat
                            .tracks
                            .get(it.track_id)
                            .map(|t| t.title.clone())
                            .unwrap_or_else(|| format!("#{}", it.track_id));
                        ui.horizontal(|ui| {
                            ui.allocate_ui(egui::vec2(200.0, 16.0), |ui| {
                                ui.label(egui::RichText::new(name).size(11.5).color(TEXT));
                            });
                            ui.label(
                                egui::RichText::new(format!("{}  ({})", it.rating, it.breakdown))
                                    .size(11.0)
                                    .color(TEXT_DIM),
                            );
                        });
                    }
                    wrapped(ui,
                        &format!("Novelty bonus: +{:.2} × how unfamiliar the artist or genre is.", resonance_taste::NOVELTY_WEIGHT),
                        11.0, TEXT_DIM, 396.0);
                    wrapped(ui,
                        &format!("New-to-you bonus: +{:.2} for a record Qobuz suggested that your library does not hold, so music you do not own can outrank music you do.", resonance_taste::UPSTREAM_NOVELTY_WEIGHT),
                        11.0, TEXT_DIM, 396.0);
                    wrapped(ui,
                        &format!("Diversity pass: −{:.2} × the closest match to something already picked, and −{:.2} for every earlier pick by the same artist (at most {} per artist in a batch).", resonance_taste::DIVERSITY_WEIGHT, resonance_taste::ARTIST_REPEAT_PENALTY, resonance_taste::MAX_PER_ARTIST),
                        11.0, TEXT_DIM, 396.0);
                    // The report of 2026-12-14: fewer saved records, a
                    // batch that flows, the hour of the day, and skips.
                    wrapped(ui,
                        &format!(
                            "Library share: at most {:.0}% of a batch is music your library already holds (Settings → library share); the rest is music you do not have yet, and only when nothing else is left is a batch filled from the library. Your saved records seed the profile at {:.2} each, fading as you play: after {:.0} plays here they count half.",
                            resonance_taste::LIBRARY_SHARE * 100.0,
                            resonance_taste::LIBRARY_SEED_WEIGHT,
                            resonance_taste::SEED_FADE_PLAYS
                        ),
                        11.0, TEXT_DIM, 396.0);
                    wrapped(ui,
                        &format!(
                            "Flow ({:.2}): the batch is put in a listening order — each track close to the one before it in genre, era, label and length, starting from what you played last, never one artist twice in a row — while no track moves more than {} places from its rank.",
                            resonance_taste::FLOW_WEIGHT,
                            resonance_taste::FLOW_WINDOW - 1
                        ),
                        11.0, TEXT_DIM, 396.0);
                    wrapped(ui,
                        &format!(
                            "Time of day: a play started near this hour weighs up to {:.0}% more than one started twelve hours away (TIME_OF_DAY_WEIGHT {:.1}), so the morning batch leans on what you play in the morning.",
                            resonance_taste::TIME_OF_DAY_WEIGHT / (1.0 - resonance_taste::TIME_OF_DAY_WEIGHT) * 100.0,
                            resonance_taste::TIME_OF_DAY_WEIGHT
                        ),
                        11.0, TEXT_DIM, 396.0);
                    wrapped(ui,
                        &format!(
                            "Skips: a track left before {} s or before half of it is a skip, not a liking. A skipped track drops by up to −{:.2}, its artist by −{:.2} and its genre by −{:.2}, scaled by how often you skipped against how often you finished them; a track played to the end from a taste playlist counts as much as one you picked yourself.",
                            resonance_taste::SKIP_EARLY_S,
                            resonance_taste::SKIPPED_TRACK_PENALTY,
                            resonance_taste::SKIPPED_ARTIST_PENALTY,
                            resonance_taste::SKIPPED_GENRE_PENALTY
                        ),
                        11.0, TEXT_DIM, 396.0);
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("THE ALBUM SUGGESTER").size(11.5).strong().color(TEXT));
                    wrapped(ui,
                        &format!(
                            "Same profile, whole releases. A record is scored on {} — so a release with one track that fits is offered even when its filler does not; a saved album with no tracks expanded still scores from its own genre, artist, label and year. One release per artist per batch (a batch holds {}), a −{:.2} penalty for one whose tracks you have worn out, and +{:.2} for a release the account does not hold, so music you do not already have can lead the shelf.",
                            resonance_taste::ALBUM_FIT_AGGREGATE,
                            resonance_taste::ALBUM_SUGGESTION_BATCH,
                            resonance_taste::ALBUM_ALREADY_PLAYED_PENALTY,
                            resonance_taste::ALBUM_UPSTREAM_BONUS
                        ),
                        11.0, TEXT_DIM, 396.0);
                    let window = resonance_taste::suggestion_window(self.queue.len());
                    ui.label(egui::RichText::new(format!(
                        "Each batch holds {} tracks · up to {} queue tracks are analysed (yours: entries {}..{}) · the last {} listened rows and a {} day window feed the profile · Autoplay queues the first {} of a batch",
                        SUGGESTION_BATCH, resonance_taste::TRACKS_TO_ANALYSE, window.start, window.end, resonance_taste::LISTENED_WINDOW, resonance_taste::ROLLING_WINDOW_DAYS, AUTOPLAY_LIMIT
                    )).size(11.0).color(TEXT_DIM));
                    if resonance_taste::EXCLUDE_QUEUED_TRACKS {
                        ui.label(egui::RichText::new(
                            "A track that is already in the play queue, or playing, is never offered back as a suggestion — the original's own filter on the list it gets back (Lfr4;->a).",
                        ).size(11.0).color(TEXT_DIM));
                    }
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("stretch share").size(11.5).color(theme::ACCENT_TEXT));
                    if ui
                        .add(
                            egui::Slider::new(
                                &mut self.settings.tuning.exploration_share,
                                0.0..=resonance_taste::MAX_EXPLORATION,
                            )
                            .show_value(true),
                        )
                        .on_hover_text("How much of each batch is drawn from outside your profile, up to all of it.")
                        .changed()
                    {
                        // A hand-moved setting is no longer the template it came
                        // from; the Settings screen keeps and shares it.
                        self.settings.active.clear();
                        self.settings_changed();
                    }
                });
            });
    }

    /// A setting changed by hand: keep it on disk, put it on the engine and
    /// refresh the shelves, so the change is visible at once and survives the
    /// next launch. The active template name is cleared first by the caller,
    /// because a hand-moved setting is no longer exactly the template it came
    /// from.
    fn settings_changed(&mut self) {
        self.rec.tuning = self.settings.tuning;
        let _ = self.settings.save();
        self.refresh_suggestions();
    }

    /// Play through another output (`id` from `audio::list_outputs`, empty for
    /// the automatic choice): saved, and the track that is playing moves over
    /// and carries on where it was, paused if it was paused.
    fn choose_audio_output(&mut self, id: String) {
        if self.settings.audio_output == id {
            return;
        }
        self.settings.audio_output = id;
        let _ = self.settings.save();
        self.audio.set_output(&self.settings.audio_output);
        if let Some(now) = self.now_playing {
            self.audio.resume_at(self.position_s);
            self.begin_playback(now);
            if !self.playing {
                self.audio.pause();
            }
        }
    }

    /// Settings → Sound output: which output the music goes to. The person's
    /// ask of 2026-12-21 ("this should just be settable in the settings"),
    /// after a Linux computer whose system default was a USB microphone played
    /// the music into that microphone's headphone socket.
    fn sound_output_section(&mut self, ui: &mut egui::Ui, inner: f32) {
        shell::section_header(ui, "SOUND OUTPUT", None);
        ui.add_space(theme::GAP_XS);
        if self.audio_outputs.is_none() {
            self.audio_outputs = Some(crate::audio::list_outputs());
        }
        let outputs = self.audio_outputs.clone().unwrap_or_default();
        let chosen = self.settings.audio_output.clone();
        let chosen_label = sound_output_label(&outputs, &chosen);
        let mut pick: Option<String> = None;
        let mut look_again = false;
        theme::card_frame().show(ui, |ui| {
            ui.set_width(inner);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Play through").size(theme::SIZE_LEAD));
                egui::ComboBox::from_id_salt("sound-output")
                    .selected_text(chosen_label.clone())
                    .width((inner - 220.0).clamp(200.0, 520.0))
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(chosen.is_empty(), SOUND_OUTPUT_AUTOMATIC).clicked() {
                            pick = Some(String::new());
                        }
                        for o in &outputs {
                            if ui.selectable_label(o.id == chosen, &o.label).clicked() {
                                pick = Some(o.id.clone());
                            }
                        }
                    });
                if ui
                    .button("Look again")
                    .on_hover_text("Read the list of outputs again, after plugging in or switching on a sound card.")
                    .clicked()
                {
                    look_again = true;
                }
            });
            ui.add_space(theme::GAP_XS);
            wrapped(
                ui,
                "Automatic plays through the sound server (PipeWire, then PulseAudio) when this computer has one, so the music follows the speakers chosen in the system's sound settings; otherwise the system's default output. Choose an output here to send the music somewhere else. A track that is playing moves over and carries on where it was.",
                account_ui::HELP_SIZE,
                TEXT_DIM,
                inner,
            );
            if let Some(note) = sound_output_missing_note(&outputs, &chosen) {
                ui.add_space(theme::GAP_XS);
                account_ui::status_line(ui, StatusTone::Info, &note, inner);
            }
        });
        ui.add_space(theme::GAP_SECTION);
        if look_again {
            self.audio_outputs = Some(crate::audio::list_outputs());
        }
        if let Some(id) = pick {
            self.choose_audio_output(id);
        }
    }

    /// The Settings screen, drawn before the sign-in gate — it is about the
    /// app's behaviour, not about the Qobuz account, and must be reachable and
    /// shareable with nobody signed in. A top strip carries the way back; the
    /// body is below it.
    fn settings_screen(&mut self, ctx: &egui::Context) {
        let back = if self.qobuz.is_some() {
            "Back to Discover"
        } else {
            "Back to sign-in"
        };
        // Esc goes back too, unless it was pressed in one of the page's fields.
        let mut go_back = account_ui::escape_leaves(ctx);
        egui::TopBottomPanel::top("settings-top")
            .exact_height(58.0)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Resonance")
                            .family(theme::display())
                            .size(22.0)
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new("settings")
                            .size(theme::SIZE_BODY)
                            .color(TEXT_DIM),
                    );
                    ui.add_space(theme::GAP_SECTION);
                    if ui
                        .button(format!("← {back}"))
                        .on_hover_text("Esc")
                        .clicked()
                    {
                        go_back = true;
                    }
                });
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(24.0, 18.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        self.settings_body(ui);
                    });
            });
        account_ui::remember_focus(ctx);
        if go_back {
            self.view = View::Discover;
        }
    }

    /// Set the Settings screen's status line and whether it reports a failure.
    fn settings_note(&mut self, tone: StatusTone, text: impl Into<String>) {
        self.settings_status = text.into();
        self.settings_tone = tone;
    }

    /// The body of the Settings screen: the two switches the person asked for by
    /// name, the engine's weights, the named templates that can be switched
    /// between, and the file that makes a template shareable.
    ///
    /// Every group is one card of the same width; each control carries its
    /// explanation under it (and still on hover), and the template in use is
    /// named at the top, where the question "which settings am I on?" starts.
    fn settings_body(&mut self, ui: &mut egui::Ui) {
        let maxw = ui.available_width().min(theme::CONTENT_MAX);
        // The content width inside a card (`theme::card_frame`, 12 a side).
        let inner = maxw - 2.0 * theme::CARD_PADDING;
        ui.add_space(theme::GAP_XS);
        ui.label(heading("Settings"));
        wrapped(ui,
            "Everything here changes how suggestions are built. The switches and the numbers are the engine's own knobs; a named set of them is a template, so a few ways of listening can be kept side by side and switched between without losing the one you had. A template can be written to a file and handed to somebody else, and a file somebody hands you can be read back in.",
            theme::SIZE_BODY, TEXT_DIM, maxw);
        ui.add_space(theme::GAP_S);
        ui.label(
            egui::RichText::new(format!(
                "in use: {} · {} template(s) kept",
                if self.settings.active.is_empty() {
                    "hand-set (no template)".to_string()
                } else {
                    self.settings.active.clone()
                },
                self.settings.templates.len()
            ))
            .size(account_ui::HELP_SIZE)
            .color(theme::ACCENT_TEXT),
        );
        ui.add_space(theme::GAP_L);

        // ── The two switches ────────────────────────────────────────────────
        shell::section_header(ui, "THE TWO SWITCHES", None);
        ui.add_space(theme::GAP_XS);
        theme::card_frame().show(ui, |ui| {
            ui.set_width(inner);
            // The explanation lines up with the switch's words, not its box.
            let indent = ui.spacing().icon_width + ui.spacing().icon_spacing;
            let mut changed = false;
            let ep = ui
                .checkbox(
                    &mut self.settings.tuning.include_eps_in_albums,
                    egui::RichText::new("Include EP suggestions in albums").size(theme::SIZE_LEAD),
                )
                .on_hover_text(
                    "Off: the album shelf offers Qobuz's own albums only. On: EPs join \
                     it beside them. Singles are never offered either way — Qobuz's own \
                     release kind decides, never the number of tracks loaded here.",
                );
            changed |= ep.changed();
            ui.horizontal(|ui| {
                ui.add_space(indent);
                wrapped(
                    ui,
                    &format!(
                        "The catalogue holds {} release(s) Qobuz calls an EP; with this on, the \
                         album shelf may offer them too.",
                        self.cat.ep_releases()
                    ),
                    account_ui::HELP_SIZE,
                    TEXT_DIM,
                    inner - indent,
                );
            });
            ui.add_space(theme::GAP_M);
            let al = ui
                .checkbox(
                    &mut self.settings.tuning.album_level_new_discoveries,
                    egui::RichText::new(
                        "New discoveries on the track shelf offered as the whole release",
                    )
                    .size(theme::SIZE_LEAD),
                )
                .on_hover_text(
                    "Off: a new-discovery suggestion on the track shelf is one song. On: \
                     it is the whole release it came from — something to listen to for \
                     an hour rather than a single track.",
                );
            changed |= al.changed();
            ui.horizontal(|ui| {
                ui.add_space(indent);
                wrapped(
                    ui,
                    "This is the album-level treatment the album shelf already had, applied \
                     to the track shelf: a record you do not hold is offered as its release, \
                     not as one of its tracks.",
                    account_ui::HELP_SIZE,
                    TEXT_DIM,
                    inner - indent,
                );
            });
            if changed {
                self.settings.active.clear();
                self.settings_changed();
            }
        });
        ui.add_space(theme::GAP_SECTION);

        // ── Discovery sources (External music metadata) ─────────────────────
        shell::section_header(ui, "DISCOVERY SOURCES", None);
        ui.add_space(theme::GAP_XS);
        theme::card_frame().show(ui, |ui| {
            ui.set_width(inner);
            let indent = ui.spacing().icon_width + ui.spacing().icon_spacing;
            let mut ext = self.settings.external_metadata;
            let cb = ui
                .checkbox(
                    &mut ext,
                    egui::RichText::new(
                        "External music metadata (MusicBrainz & ListenBrainz)",
                    )
                    .size(theme::SIZE_LEAD),
                )
                .on_hover_text(
                    "On by default. Trickles artist names, track ISRCs, and release titles \
                     (never Qobuz credentials or user identity) in small cached batches to \
                     MusicBrainz and ListenBrainz for fine-grained tags, band connections, \
                     and co-listen discovery.",
                );
            ui.horizontal(|ui| {
                ui.add_space(indent);
                wrapped(
                    ui,
                    "Sends artist names, track ISRCs, and release titles (never Qobuz credentials or account identity) in small cached batches for community tags, band-member links, and co-listen discovery. Turning this off stops requests and removes those signals immediately.",
                    account_ui::HELP_SIZE,
                    TEXT_DIM,
                    inner - indent,
                );
            });
            if cb.changed() {
                self.set_external_metadata(ext);
            }
        });
        ui.add_space(theme::GAP_SECTION);

        // ── The weights ─────────────────────────────────────────────────────
        shell::section_header(ui, "THE ENGINE'S WEIGHTS", None);
        ui.add_space(theme::GAP_XS);
        theme::card_frame().show(ui, |ui| {
            ui.set_width(inner);
            let mut c = false;
            c |= tuning_slider(
                ui,
                "stretch share",
                &mut self.settings.tuning.exploration_share,
                0.0..=resonance_taste::MAX_EXPLORATION,
                "How much of each batch is drawn from outside your profile, up to all of it.",
            );
            c |= tuning_slider(
                ui,
                "novelty bonus",
                &mut self.settings.tuning.novelty_weight,
                0.0..=1.0,
                "How strongly an unfamiliar artist or genre is rewarded.",
            );
            c |= tuning_slider(
                ui,
                "already-played penalty",
                &mut self.settings.tuning.already_played_penalty,
                0.0..=1.0,
                "How hard a track you have already played is pushed down the list.",
            );
            c |= tuning_slider(
                ui,
                "upstream bonus (track)",
                &mut self.settings.tuning.upstream_track_bonus,
                0.0..=1.5,
                "The bonus for a track from Qobuz that your library does not hold.",
            );
            c |= tuning_slider(
                ui,
                "diversity weight",
                &mut self.settings.tuning.diversity_weight,
                0.0..=1.5,
                "How strongly a pick is pushed away from the ones already chosen.",
            );
            c |= tuning_slider(
                ui,
                "upstream bonus (album)",
                &mut self.settings.tuning.album_upstream_bonus,
                0.0..=1.5,
                "The bonus for a whole release your library does not hold.",
            );
            c |= tuning_slider(
                ui,
                "album already-played penalty",
                &mut self.settings.tuning.album_already_played_penalty,
                0.0..=1.0,
                "How hard a release whose tracks are worn out is pushed down the album shelf.",
            );
            // The report of 2026-12-14: less of what the account already
            // holds, and a batch that flows.
            c |= tuning_slider(
                ui,
                "library share",
                &mut self.settings.tuning.library_share,
                0.0..=1.0,
                "The most of a batch (tracks and albums) that may be music your library already holds. The rest is music you do not have yet; a batch is only filled from the library past this when nothing else is left.",
            );
            c |= tuning_slider(
                ui,
                "flow",
                &mut self.settings.tuning.flow,
                0.0..=1.0,
                "How strongly a track batch is put in a listening order — each track close in genre, era, label and length to the one before it, never the same artist twice in a row — against keeping the best-scored tracks first. 0 keeps the score order.",
            );
            c |= tuning_count(
                ui,
                "max tracks per artist",
                &mut self.settings.tuning.max_per_artist,
                1..=5,
                "The most tracks by one artist a track batch may hold.",
            );
            c |= tuning_count(
                ui,
                "max albums per artist",
                &mut self.settings.tuning.max_albums_per_artist,
                1..=3,
                "The most releases by one artist an album batch may hold.",
            );
            if c {
                self.settings.active.clear();
                self.settings_changed();
            }
        });
        ui.add_space(theme::GAP_SECTION);

        // ── Templates: keep several, switch between them ────────────────────
        shell::section_header(ui, "TEMPLATES — SWITCH BETWEEN WAYS OF LISTENING", None);
        ui.add_space(theme::GAP_XS);
        theme::card_frame().show(ui, |ui| {
            ui.set_width(inner);
            let rows: Vec<(String, String, bool)> = self
                .settings
                .templates
                .iter()
                .map(|t| {
                    (
                        t.name.clone(),
                        t.note.clone(),
                        t.name == self.settings.active,
                    )
                })
                .collect();
            let mut apply: Option<String> = None;
            let mut remove: Option<String> = None;
            // One column for the names, so the buttons and notes line up.
            let name_w = 150.0;
            for (name, note, active) in &rows {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(name_w, 24.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(name_w);
                            if ui
                                .selectable_label(
                                    *active,
                                    egui::RichText::new(name).size(theme::SIZE_LEAD),
                                )
                                .on_hover_text("Click to switch to this template.")
                                .clicked()
                            {
                                apply = Some(name.clone());
                            }
                        },
                    );
                    if ui
                        .button("Use")
                        .on_hover_text("Switch to this template.")
                        .clicked()
                    {
                        apply = Some(name.clone());
                    }
                    if account_ui::danger_button(ui, "Delete")
                        .on_hover_text("Delete this template from the list (asks first).")
                        .clicked()
                    {
                        remove = Some(name.clone());
                    }
                    let note_text = if *active {
                        format!("in use · {note}")
                    } else {
                        note.clone()
                    };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(note_text)
                                .size(account_ui::HELP_SIZE)
                                .color(TEXT_DIM),
                        )
                        .wrap(),
                    );
                });
            }
            if let Some(name) = apply {
                if self.settings.apply(&name) {
                    let _ = self.settings.save();
                    self.rec.tuning = self.settings.tuning;
                    self.refresh_suggestions();
                    self.settings_note(StatusTone::Info, format!("switched to \"{name}\""));
                }
            }
            // "Delete" asks first ("Delete template …?", drawn over the window
            // by `template_delete_question`); the template goes only when
            // that question is answered "Delete".
            if let Some(name) = remove {
                self.ask_template_delete(&name);
            }
            ui.add_space(theme::GAP_M);
            ui.separator();
            ui.add_space(theme::GAP_XS);
            let mut save = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("save the settings above as")
                        .size(theme::SIZE_BODY)
                        .color(TEXT),
                );
                let a = ui.add(
                    egui::TextEdit::singleline(&mut self.template_name)
                        .desired_width(170.0)
                        .hint_text("a name, e.g. Late-night"),
                );
                let b = ui.add(
                    egui::TextEdit::singleline(&mut self.template_note)
                        .desired_width(240.0)
                        .hint_text("a note (optional)"),
                );
                save |= account_ui::submitted(ui, &a) || account_ui::submitted(ui, &b);
                save |=
                    shell::primary_button(ui, "Save as template", theme::SIZE_BODY).clicked();
            });
            if save {
                let name = self.template_name.clone();
                let note = self.template_note.clone();
                if self.settings.save_current_as(&name, &note) {
                    let _ = self.settings.save();
                    self.settings_note(StatusTone::Info, format!("saved \"{}\"", name.trim()));
                } else {
                    self.settings_note(StatusTone::Failed, "give the template a name first");
                }
            }
        });
        // What the last template or file action did, between the two cards
        // whose buttons cause it.
        if !self.settings_status.is_empty() {
            ui.add_space(theme::GAP_S);
            account_ui::status_line(ui, self.settings_tone, &self.settings_status.clone(), maxw);
        }
        ui.add_space(theme::GAP_SECTION);

        // ── Share: write a template out, read one back in ───────────────────
        shell::section_header(ui, "SHARE — WRITE A TEMPLATE OUT, READ ONE BACK IN", None);
        ui.add_space(theme::GAP_XS);
        theme::card_frame().show(ui, |ui| {
            ui.set_width(inner);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("file").size(theme::SIZE_BODY).color(TEXT));
                ui.add(
                    egui::TextEdit::singleline(&mut self.share_path)
                        .desired_width((inner - 60.0).min(560.0))
                        .hint_text("where to write the file, or the file to read"),
                );
            });
            ui.add_space(theme::GAP_XS);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Write the settings in use here")
                    .on_hover_text("Write a small JSON file that can be sent to anyone.")
                    .clicked()
                {
                    let path = std::path::PathBuf::from(self.share_path.trim());
                    let name = if self.template_name.trim().is_empty() {
                        if self.settings.active.is_empty() {
                            "shared settings".to_string()
                        } else {
                            self.settings.active.clone()
                        }
                    } else {
                        self.template_name.clone()
                    };
                    let note = self.template_note.clone();
                    match self.settings.export_current(&name, &note, &path) {
                        Ok(p) => self.settings_note(
                            StatusTone::Info,
                            format!(
                                "wrote {} — send that file to anyone; they read it in with the button beside this one",
                                p.display()
                            ),
                        ),
                        Err(e) => self.settings_note(StatusTone::Failed, format!("could not write: {e}")),
                    }
                }
                if ui
                    .button("Read a template from this file")
                    .on_hover_text("Read a settings file and switch to it, keeping it as a template.")
                    .clicked()
                {
                    let path = std::path::PathBuf::from(self.share_path.trim());
                    match self.settings.import(&path) {
                        Ok(name) => {
                            let _ = self.settings.save();
                            self.rec.tuning = self.settings.tuning;
                            self.refresh_suggestions();
                            self.settings_note(
                                StatusTone::Info,
                                format!("read \"{name}\" in and switched to it"),
                            );
                        }
                        Err(e) => self.settings_note(StatusTone::Failed, format!("could not read: {e}")),
                    }
                }
            });
            ui.add_space(theme::GAP_XS);
            wrapped(
                ui,
                &format!(
                    "The file is ordinary JSON — a name, a note and the settings — so it \
                     can also be pasted into a message. The settings on this computer are \
                     kept at {} and are applied the moment the app opens.",
                    crate::settings::Settings::path().display()
                ),
                account_ui::HELP_SIZE,
                TEXT_DIM,
                inner,
            );
        });
        ui.add_space(theme::GAP_SECTION);

        // ── Storage & cache ─────────────────────────────────────────────────
        // The person asked to be able to clear the cached songs, and to clear
        // everything cached except the sign-in. Both are here, under the
        // original's own heading: `settings_player_storage_title` = "Storage &
        // cache", with its own button ("Clear cache") and its own promise
        // ("This will free up space by removing temporary files. Your downloads
        // and library won't be affected.").
        self.sound_output_section(ui, inner);

        shell::section_header(ui, "STORAGE & CACHE", None);
        ui.add_space(theme::GAP_XS);
        theme::card_frame().show(ui, |ui| {
            ui.set_width(inner);
            let (song_files, song_bytes) = crate::cache::songs_usage();
            let (all_files, all_bytes) = crate::cache::all_usage();
            wrapped(
                ui,
                &format!(
                    "songs kept here: {} file(s), {} of the original's own {}-byte limit — a track played once is played from the disk the next time, so the Qobuz API is not asked about it again.\ncached in all: {} file(s), {} — the songs, the covers and the saved copy of your library.",
                    song_files,
                    crate::cache::human_bytes(song_bytes),
                    crate::cache::SONG_CACHE_BYTES,
                    all_files,
                    crate::cache::human_bytes(all_bytes),
                ),
                account_ui::HELP_SIZE,
                TEXT_DIM,
                inner,
            );
            ui.add_space(theme::GAP_M);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Clear cache")
                    .on_hover_text(
                        "Clear app cache? This will free up space by removing temporary files. Your downloads and library won't be affected.",
                    )
                    .clicked()
                {
                    self.clear_song_cache();
                }
                if ui
                    .button("Clear all cached data (keeps you signed in)")
                    .on_hover_text(format!(
                        "Removes every cached copy — the songs, the covers, the saved library and the kept search replies. The sign-in is not cached data: it lives in {} and is left exactly as it is.",
                        crate::paths::config_dir().display()
                    ))
                    .clicked()
                {
                    self.clear_every_cache();
                }
            });
            ui.add_space(theme::GAP_XS);
            wrapped(
                ui,
                "Clearing all cached data does not sign you out and does not forget what you have played: your taste profile is kept in the app's data folder, not in the cache.",
                account_ui::HELP_SIZE,
                TEXT_DIM,
                inner,
            );
            if !self.storage_status.is_empty() {
                ui.add_space(theme::GAP_XS);
                account_ui::status_line(ui, StatusTone::Info, &self.storage_status.clone(), inner);
            }
        });
        ui.add_space(theme::GAP_SECTION);
    }

    /// A section on the Library screen: the one list header
    /// (`shell::section_header`, the same as the queue's, the search groups'
    /// and the artist page's), its count, and a quieter note beside it when
    /// there is one.
    fn library_section(ui: &mut egui::Ui, title: &str, count: usize, note: Option<String>) {
        ui.add_space(theme::GAP_SECTION);
        shell::section_header_with(ui, title, Some(count), |ui| {
            if let Some(note) = note {
                ui.label(
                    egui::RichText::new(note)
                        .size(theme::SIZE_CAPTION)
                        .color(TEXT_DIM),
                );
            }
        });
        ui.add_space(theme::GAP_XS);
    }


    /// The line under a list drawn only in part ("showing the first 24 of 30").
    fn cut_note(ui: &mut egui::Ui, shown: usize, total: usize) {
        if let Some(note) = shown_of(shown, total) {
            ui.label(
                egui::RichText::new(note)
                    .size(theme::SIZE_SMALL)
                    .color(TEXT_DIM),
            );
        }
    }

    /// The account's own library, straight from Qobuz: what it saved and the
    /// artists it follows (`favorite/getUserFavorites`), its playlists
    /// (`playlist/getUserPlaylists`), and the `played_track` rows recorded here.
    fn library(&mut self, ui: &mut egui::Ui) {
        // The whole screen scrolls: its sections (saved tracks, albums,
        // followed artists, playlists, what was played here) are taller than the
        // window, and without this the lower ones could not be reached at all.
        egui::ScrollArea::vertical()
            .id_salt("library-page")
            .auto_shrink([false; 2])
            .show(ui, |ui| self.library_page(ui));
    }

    fn library_page(&mut self, ui: &mut egui::Ui) {
        let maxw = ui.available_width() - 24.0;
        ui.add_space(6.0);
        let refresh = ui
            .horizontal(|ui| {
                ui.label(heading("Library"));
                ui.add(page_button("Refresh from Qobuz"))
                    .on_hover_text("Read your saved tracks, albums, followed artists and playlists from Qobuz again.")
                    .clicked()
            })
            .inner;
        if refresh {
            self.reload_library();
        }
        wrapped(ui,
            "Everything on this screen is read from your Qobuz account — your saved tracks, albums and followed artists (favorite/getUserFavorites) and your playlists (playlist/getUserPlaylists) — plus the plays recorded here.",
            12.0, TEXT_DIM, maxw);
        if !self.library_status.is_empty() {
            ui.label(
                egui::RichText::new(self.library_status.clone())
                    .size(11.5)
                    .color(theme::ACCENT_TEXT),
            );
        }

        if self.lib_state == LibState::Loading {
            ui.add_space(theme::GAP_SECTION);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                spinner(ui, r, theme::ACCENT_TEXT);
                ui.label(
                    egui::RichText::new("reading your Qobuz library…")
                        .size(12.0)
                        .color(TEXT_DIM),
                );
            });
            return;
        }

        // -- saved tracks ----------------------------------------------------
        let saved = self.library.tracks.clone();
        Self::library_section(ui, "SAVED TRACKS", saved.len(), None);
        if saved.is_empty() {
            empty_note(
                ui,
                "nothing saved on the account yet — a Qobuz result's ♡ save button adds one",
                None,
                LIST_MAX_W,
            );
        } else {
            let mut play: Option<usize> = None;
            let mut menu: Option<(egui::Response, usize, String)> = None;
            let mut more_at: Option<(usize, String, egui::Pos2)> = None;
            egui::ScrollArea::vertical()
                .id_salt("lib-tracks")
                .max_height(list_height_for_rows(
                    SAVED_TRACK_ROWS,
                    SAVED_TRACK_ROW_H,
                    ui.spacing().item_spacing.y,
                ))
                .max_width(LIST_MAX_W)
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    for (n, t) in saved.iter().take(200).enumerate() {
                        let idx = self.cat.index_of_qobuz_track(&t.id);
                        let (row, ()) = list_row(
                            ui,
                            egui::Id::new(("lib-saved", n)),
                            SAVED_TRACK_ROW_H,
                            idx.is_some(),
                            |ui| {
                                // The track-row pattern: ▶ first, ⋮ at the far
                                // end (a saved track the catalogue does not
                                // hold yet has neither, as it had no Play).
                                if idx.is_some() && row_play_mark(ui, Mark::Play, true, "Play this track.") {
                                    play = idx;
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if let Some(id) = idx {
                                        let more = row_menu_button(ui);
                                        if more.clicked() {
                                            more_at = Some((id, t.title.clone(), more.rect.left_bottom()));
                                        }
                                    }
                                    if t.hires {
                                        row_text(ui, "Hi-Res", theme::SIZE_TINY, theme::ACCENT_TEXT);
                                    }
                                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                        art(
                                            ui,
                                            &self.covers,
                                            egui::vec2(28.0, 28.0),
                                            seed_of(&t.id),
                                            t.hires,
                                            t.cover.as_deref(),
                                        );
                                        row_lines(ui, |ui| {
                                            row_text(ui, &t.title, theme::SIZE_BODY_LARGE, TEXT);
                                            let genre = if t.genre.is_empty() {
                                                "no genre"
                                            } else {
                                                t.genre.as_str()
                                            };
                                            row_text(
                                                ui,
                                                &format!("{} · {} · {genre}", t.artist, t.album),
                                                theme::SIZE_SMALL,
                                                TEXT_DIM,
                                            );
                                        });
                                    });
                                });
                            },
                        );
                        if let Some(id) = idx {
                            let row = row.on_hover_text("Double-click to play · right-click or ⋮ for more");
                            if row.double_clicked() {
                                play = Some(id);
                            }
                            if row.secondary_clicked() || row.is_pointer_button_down_on() {
                                menu = Some((row, id, t.title.clone()));
                            }
                        }
                    }
                });
            if let Some((row, id, title)) = menu {
                self.row_gesture(ui, &row, MenuTarget::Track { id }, &title);
            }
            if let Some((id, title, at)) = more_at {
                self.open_menu(MenuTarget::Track { id }, title, at);
            }
            if let Some(id) = play {
                self.play_track(id, false, PlaySource::Library);
            }
        }

        // -- saved albums and followed artists --------------------------------
        let albums = self.library.albums.clone();
        // Qobuz calls a single a "release" too, so the account's saved list is
        // mostly singles unless they are named. The word here follows Qobuz's own
        // description of each release (`release_type` / `product_type`) first,
        // and only falls back to the release's own count of exactly 1 — never to
        // the number of its tracks loaded here.
        let singles = albums.iter().filter(|a| a.is_single_or_ep()).count();
        Self::library_section(
            ui,
            "SAVED ALBUMS",
            albums.len(),
            (singles > 0).then(|| format!("{singles} of them singles or EPs by Qobuz's own kind")),
        );
        let mut open_album: Option<usize> = None;
        for a in albums.iter().take(24) {
            let held = self.cat.albums.iter().position(|x| x.qobuz_id == a.id);
            // The release's own size, straight from Qobuz's album object:
            // never the number of its tracks this app happens to hold. A
            // twelve-track record of which one track is saved here used to
            // read "1 track" — the thing that made whole albums look like
            // singles. An empty `release_type` (which is what Qobuz's saved
            // albums come back with) still reads as an album, because the
            // count, not the type, is what a single is decided by.
            let size = match a.known_size() {
                Some(1) => "1 track".to_string(),
                Some(n) => format!("{n} tracks"),
                None => "size not given by Qobuz".to_string(),
            };
            let (row, ()) = list_row(
                ui,
                egui::Id::new(("lib-album", &a.id)),
                40.0,
                held.is_some(),
                |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if a.hires {
                            row_text(ui, "Hi-Res", theme::SIZE_TINY, theme::ACCENT_TEXT);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            art(
                                ui,
                                &self.covers,
                                egui::vec2(30.0, 30.0),
                                seed_of(&a.id),
                                a.hires,
                                a.cover.as_deref(),
                            );
                            row_lines(ui, |ui| {
                                row_text(ui, &a.title, theme::SIZE_LEAD, TEXT);
                                row_text(
                                    ui,
                                    &format!(
                                        "{} · {size} · {} · {}",
                                        a.artist,
                                        a.kind_label(),
                                        a.release_date
                                    ),
                                    theme::SIZE_SMALL,
                                    TEXT_DIM,
                                );
                            });
                        });
                    });
                },
            );
            // A saved album the catalogue holds opens on its own page, and its
            // right-click or long press is the release's menu, as on every
            // other release row.
            if let Some(id) = held {
                let row = row
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Open the release · right-click for more");
                if row.clicked() && self.menu.is_none() {
                    open_album = Some(id);
                }
                self.row_gesture(ui, &row, MenuTarget::Album { id }, &a.title);
            }
        }
        Self::cut_note(ui, 24, albums.len());
        if let Some(id) = open_album {
            self.open_album_page(id);
        }

        let followed = self.library.artists.clone();
        Self::library_section(ui, "ARTISTS YOU FOLLOW", followed.len(), None);
        if followed.is_empty() {
            empty_note(ui, "no artists followed on the account", None, LIST_MAX_W);
        } else {
            let mut open_artist: Option<usize> = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(theme::GAP_S, theme::GAP_S);
                for a in followed.iter().take(40) {
                    let held = self.cat.artists.iter().position(|x| x.qobuz_id == a.id);
                    let chip = egui::Button::new(
                        egui::RichText::new(format!("{} ({})", a.name, a.albums_count))
                            .size(11.5)
                            .color(TEXT),
                    )
                    .rounding(egui::Rounding::same(12.0))
                    .min_size(egui::vec2(0.0, 24.0));
                    match held {
                        // An artist the catalogue holds is a way to their page,
                        // with their menu on a right-click or long press.
                        Some(id) => {
                            let r = ui
                                .add(chip)
                                .on_hover_text("Open the artist's page · right-click for more");
                            if r.clicked() && self.menu.is_none() {
                                open_artist = Some(id);
                            }
                            self.row_gesture(ui, &r, MenuTarget::Artist { id }, &a.name);
                        }
                        None => {
                            ui.add(chip.sense(egui::Sense::hover()).fill(PANEL))
                                .on_hover_text("None of this artist's records are in the loaded library, so there is no page for them here.");
                        }
                    }
                }
            });
            Self::cut_note(ui, 40, followed.len());
            if let Some(id) = open_artist {
                self.open_artist_page(id);
            }
        }

        // -- the account's playlists -------------------------------------------
        let lists = self.library.playlists.clone();
        Self::library_section(ui, "YOUR PLAYLISTS", lists.len(), None);
        if lists.is_empty() {
            empty_note(ui, "no playlists on the account", None, LIST_MAX_W);
        }
        let mut play_list: Option<(Vec<usize>, usize)> = None;
        for p in lists.iter().take(24) {
            let held = self
                .cat
                .playlists
                .iter()
                .position(|cp| cp.qobuz_id == p.id && !cp.track_ids.is_empty());
            let (row, ()) = list_row(
                ui,
                egui::Id::new(("lib-playlist", &p.id)),
                44.0,
                held.is_some(),
                |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(i) = held {
                            let cp = &self.cat.playlists[i];
                            if ui
                                .small_button("Play")
                                .on_hover_text("Queue this playlist's loaded tracks and start the first.")
                                .clicked()
                            {
                                play_list = Some((cp.track_ids.clone(), cp.track_ids[0]));
                            }
                            row_text(
                                ui,
                                &format!("{} of them loaded", cp.track_ids.len()),
                                10.5,
                                theme::ACCENT_TEXT,
                            );
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            art(
                                ui,
                                &self.covers,
                                egui::vec2(32.0, 32.0),
                                seed_of(&p.id),
                                false,
                                p.cover.as_deref(),
                            );
                            row_lines(ui, |ui| {
                                row_text(ui, &p.title, theme::SIZE_ROW_TITLE, TEXT);
                                row_text(
                                    ui,
                                    &format!("{} · {} tracks", p.owner, p.tracks_count),
                                    theme::SIZE_SMALL,
                                    TEXT_DIM,
                                );
                            });
                        });
                    });
                },
            );
            if let Some(i) = held {
                let row = row.on_hover_text("Double-click to play · right-click for more");
                if row.double_clicked() {
                    let ids = self.cat.playlists[i].track_ids.clone();
                    play_list = Some((ids.clone(), ids[0]));
                }
                self.row_gesture(ui, &row, MenuTarget::Playlist { id: i }, &p.title);
            }
        }
        Self::cut_note(ui, 24, lists.len());
        if let Some((ids, first)) = play_list {
            self.set_queue(ids.clone(), vec![false; ids.len()]);
            self.play_track(first, false, PlaySource::Library);
        }

        // -- what was actually played here -------------------------------------
        let seeds = self.history.iter().filter(|e| e.is_library_seed()).count();
        let played = self.history.iter().filter(|e| !e.is_library_seed()).count();
        Self::library_section(ui, "PLAYED HERE", played, None);
        ui.label(
            egui::RichText::new(format!(
                "{seeds} records from your Qobuz library also seed the taste profile; plays here are added on top of them."
            ))
            .size(11.0)
            .color(TEXT_DIM),
        );
        ui.add_space(theme::GAP_XS);
        let rows: Vec<(usize, u64, bool, &'static str)> = self
            .history
            .iter()
            .rev()
            .filter(|e| !e.is_library_seed())
            .take(40)
            .map(|e| {
                (
                    e.track_id,
                    e.age_s,
                    e.completed,
                    match e.source {
                        PlaySource::Library => "library",
                        PlaySource::Suggestion => "suggested",
                        PlaySource::Search => "search",
                        PlaySource::LibrarySeed => "your Qobuz library",
                    },
                )
            })
            .collect();
        let mut replay: Option<usize> = None;
        for (n, (id, age, done, src)) in rows.into_iter().enumerate() {
            let t = self.cat.tracks[id].clone();
            let artist = self.cat.artist_name(t.artist_id).to_string();
            let (row, ()) = list_row(ui, egui::Id::new(("lib-played", n)), 26.0, true, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if done {
                        row_text(ui, "finished", 10.5, TEXT_DIM);
                    }
                    row_text(ui, src, 10.5, theme::ACCENT_TEXT);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let _ = art(
                            ui,
                            &self.covers,
                            egui::vec2(18.0, 18.0),
                            t.album_id,
                            false,
                            t.cover.as_deref(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!("{:>6}", format!("{}m", age / 60)))
                                    .size(11.0)
                                    .color(TEXT_DIM)
                                    .monospace(),
                            )
                            .selectable(false),
                        );
                        row_text(ui, &t.title, 12.5, TEXT);
                        row_text(ui, &artist, 11.5, TEXT_DIM);
                        row_text(ui, &format!("{} · {}", t.genre, t.label), 11.0, TEXT_DIM);
                    });
                });
            });
            let row = row.on_hover_text("Double-click to play again · right-click for more");
            if row.double_clicked() {
                replay = Some(id);
            }
            self.row_gesture(ui, &row, MenuTarget::Track { id }, &t.title);
        }
        if let Some(id) = replay {
            self.play_track(id, false, PlaySource::Library);
        }
        ui.add_space(theme::GAP_SECTION);
    }

    fn playlists(&mut self, ui: &mut egui::Ui) {
        // The whole screen scrolls, so a long list of playlists is never cut
        // off at the player bar.
        egui::ScrollArea::vertical()
            .id_salt("playlists-page")
            .auto_shrink([false; 2])
            .show(ui, |ui| self.playlists_page(ui));
    }

    fn playlists_page(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.label(heading("Playlists"));
        ui.label(
            egui::RichText::new("The playlists on your Qobuz account (playlist/getUserPlaylists), plus a playlist built from the current suggestion batch.")
                .size(12.0)
                .color(TEXT_DIM),
        );
        ui.add_space(theme::GAP_L);
        if ui
            .add(page_button("Turn the current batch into a playlist"))
            .on_hover_text("Put the current suggestion batch in the play queue, in place of what is queued now.")
            .clicked()
        {
            let ids: Vec<usize> = self.suggestions.iter().map(|s| s.track_id).collect();
            self.set_queue(ids.clone(), vec![true; ids.len()]);
            self.status = format!("queue now holds {} suggested tracks", ids.len());
        }
        ui.add_space(theme::GAP_SECTION);
        let playlists = self.cat.playlists.clone();
        if playlists.is_empty() {
            empty_note(
                ui,
                "no playlists on the account — the Library screen's Refresh reads them again",
                None,
                LIST_MAX_W,
            );
        }
        let mut play: Option<Vec<usize>> = None;
        for (i, p) in playlists.iter().enumerate() {
            let loaded = !p.track_ids.is_empty();
            let (row, ()) = list_row(
                ui,
                egui::Id::new(("playlist-row", i)),
                50.0,
                loaded,
                |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if loaded
                            && ui
                                .add(page_button("Play"))
                                .on_hover_text("Queue this playlist's loaded tracks and start the first.")
                                .clicked()
                        {
                            play = Some(p.track_ids.clone());
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            art(
                                ui,
                                &self.covers,
                                egui::vec2(36.0, 36.0),
                                p.id + 100,
                                false,
                                p.cover.as_deref(),
                            );
                            row_lines(ui, |ui| {
                                row_text(ui, &p.title, 15.0, TEXT);
                                row_text(
                                    ui,
                                    &format!(
                                        "{} · {} tracks loaded here · {}",
                                        p.description,
                                        p.track_ids.len(),
                                        p.tag
                                    ),
                                    11.5,
                                    TEXT_DIM,
                                );
                            });
                        });
                    });
                },
            );
            if loaded {
                let row = row.on_hover_text("Double-click to play · right-click for more");
                if row.double_clicked() {
                    play = Some(p.track_ids.clone());
                }
                self.row_gesture(ui, &row, MenuTarget::Playlist { id: i }, &p.title);
            }
        }
        if let Some(ids) = play {
            self.set_queue(ids.clone(), vec![false; ids.len()]);
            if let Some(f) = ids.first() {
                self.play_track(*f, false, PlaySource::Library);
            }
        }
    }

    /// A client for whichever account is loaded, or an anonymous one.
    fn api(&self) -> qobuz::Api {
        match &self.qobuz {
            Some(s) => s.api(),
            None => qobuz::Api::anonymous(qobuz::WEB_APP_ID),
        }
    }

    /// A sign-in address the system opened this program with, arriving while
    /// the window is open: the browser handed the registered link back, and the
    /// sign-in is finished right here. This is the desktop answer to the
    /// person's report that on the phone "the return intent does not seem to
    /// trigger actual signin in the app": here it does — the account appears,
    /// and a failure says why in the box that is already on the screen instead
    /// of leaving a page that renders nothing.
    ///
    /// Called once a frame, so it waits only milliseconds.
    fn poll_handoff(&mut self) {
        let address = match self.handoff.as_ref() {
            Some(h) => h.poll(),
            None => None,
        };
        let Some(address) = address else {
            return;
        };
        match self.finish_pasted_signin(&address) {
            Ok((tone, note)) => {
                self.note(
                    tone,
                    format!("{note} · handed over by the browser that finished the sign-in"),
                );
            }
            Err(e) => {
                self.note(
                    StatusTone::Failed,
                    format!(
                        "the address the browser handed over did not finish the sign-in: {e} — it is in the box below"
                    ),
                );
                self.paste_url = address;
            }
        }
        self.view = View::Account;
    }

    /// While a browser sign-in is open, look for Qobuz's redirect on the
    /// loopback listener. Called once a frame, so it waits only milliseconds.
    fn poll_signin(&mut self) {
        if self.pending.is_none() {
            return;
        }
        let polled = self
            .pending
            .as_ref()
            .map(|p| p.poll(std::time::Duration::from_millis(2)));
        match polled {
            Some(Ok(Some(code))) => {
                let pending = match self.pending.take() {
                    Some(p) => p,
                    None => return,
                };
                match qobuz::exchange_code(&pending.app_id, &pending.private_key, &code) {
                    Ok(mut session) => {
                        session.app_secret = pending.app_secret.clone();
                        let api = session.api();
                        let mut account_err = None;
                        match api.account() {
                            Ok((name, id, plan)) => {
                                session.display_name = Some(name);
                                session.user_id = id;
                                session.plan = plan;
                            }
                            Err(e) => account_err = Some(e),
                        }
                        let saved = session.save();
                        self.qobuz_note_tone = if saved.is_ok() && account_err.is_none() {
                            StatusTone::Info
                        } else {
                            StatusTone::Failed
                        };
                        self.qobuz_note = match (&saved, &account_err) {
                            (Ok(p), None) => {
                                format!("signed in — session saved to {}", p.display())
                            }
                            (Ok(p), Some(e)) => {
                                format!("token saved to {} but user/get failed: {e}", p.display())
                            }
                            (Err(e), _) => {
                                format!("signed in, but the session could not be saved: {e}")
                            }
                        };
                        self.qobuz = Some(session);
                    }
                    Err(e) => self.note(StatusTone::Failed, format!("sign-in failed: {e}")),
                }
            }
            Some(Ok(None)) => {}
            Some(Err(e)) => {
                self.pending = None;
                self.note(StatusTone::Failed, format!("sign-in stopped: {e}"));
            }
            None => {}
        }
    }

    /// The plain-language "About this build" screen.
    ///
    /// It exists because a build log leaves a reader asking four things: what
    /// is this, is there a phone version, where is the finished program, and
    /// which of the finished copies is which. It is drawn even with no account
    /// signed in, since that is exactly who needs it.
    fn about(&mut self, ctx: &egui::Context) {
        let back = if self.qobuz.is_some() {
            "Back to Discover"
        } else {
            "Back to sign-in"
        };
        // Esc goes back too (`account_ui::escape_leaves`).
        let mut go_back = account_ui::escape_leaves(ctx);
        egui::TopBottomPanel::top("about-top")
            .exact_height(58.0)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Resonance")
                            .family(theme::display())
                            .size(22.0)
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new("about this build")
                            .size(theme::SIZE_BODY)
                            .color(TEXT_DIM),
                    );
                    ui.label(
                        egui::RichText::new(format!("v{}", version::VERSION_TEXT))
                            .size(theme::SIZE_BODY)
                            .color(theme::ACCENT_TEXT),
                    );
                    ui.add_space(theme::GAP_SECTION);
                    if ui
                        .button(format!("← {back}"))
                        .on_hover_text("Esc")
                        .clicked()
                    {
                        go_back = true;
                    }
                });
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(24.0, 18.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        self.about_body(ui);
                    });
            });
        account_ui::remember_focus(ctx);
        if go_back {
            self.view = View::Discover;
        }
    }

    /// Which version this is, what changed in it, every release before it, and
    /// what this copy of the program has done since it was first opened.
    ///
    /// The points worth making plainly: the number comes from one place, the
    /// notes are a text file anyone can add to, and the copy keeps its own small
    /// record so "what changed since I last used this?" has an answer.
    fn version_section(&mut self, ui: &mut egui::Ui, w: f32) {
        let now = version::current();
        shell::section_header(ui, "VERSION", None);
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(format!("Resonance {}", now.name()))
                    .family(theme::display())
                    .size(26.0)
                    .color(TEXT),
            );
            ui.label(
                egui::RichText::new(format!("released {} · {}", now.date, now.title))
                    .size(theme::SIZE_BODY_LARGE)
                    .color(theme::ACCENT_TEXT),
            );
            // Which step this release was: the number alone says it, but only
            // the previous version makes it readable.
            if let Some(prev) = self.version.previous {
                if prev != now.version {
                    ui.label(
                        egui::RichText::new(format!(
                            "· {} step from {}",
                            now.version.step_from(prev),
                            prev
                        ))
                        .size(11.5)
                        .color(TEXT_DIM),
                    );
                }
            }
        });
        ui.add_space(4.0);
        wrapped(
            ui,
            &format!(
                "The number is in one place in the project (the version line of the program's own build file), so the window, the release list and this screen can never disagree. A release note is a line of text in a file named {}, next to the program: writing one needs no code, and the whole history travels inside the copy you are running.",
                version::CHANGELOG_FILE
            ),
            12.5,
            TEXT_DIM,
            w,
        );
        ui.add_space(4.0);
        wrapped(
            ui,
            "Numbers work like this: a change that alters the shape of the app or removes something raises the first number; a feature you can see raises the second; a fix raises the third. The entries before 1.12.0 were written when this history was added, from the project's own build log — they mark milestones, not separate installers.",
            12.5,
            TEXT_DIM,
            w,
        );

        ui.add_space(10.0);
        shell::section_header(ui, "WHAT CHANGED IN THIS VERSION", None);
        ui.add_space(4.0);
        for c in &now.changes {
            change_line(ui, c.kind, &c.text, w - 16.0, 0);
        }
        ui.add_space(6.0);
        if !self.version.unseen.is_empty() {
            if ui
                .button(format!(
                    "I have read the notes for {} — stop showing them",
                    version::VERSION_TEXT
                ))
                .on_hover_text(
                    "The notes stay here; this only tells the app you have seen what is new.",
                )
                .clicked()
            {
                self.version.acknowledge();
            }
            ui.add_space(6.0);
        }
        wrapped(
            ui,
            &format!(
                "Anything changed in the newest release is also shown once, on the Discover screen, the first time you open this version — never again after that."
            ),
            11.5,
            TEXT_DIM,
            w,
        );

        ui.add_space(14.0);
        shell::section_header(ui, "THIS COPY OF THE PROGRAM", None);
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(self.version.use_line())
                .size(12.5)
                .color(TEXT),
        );
        ui.label(
            egui::RichText::new(format!(
                "  the record is kept in   {}",
                version::log_path().display()
            ))
            .monospace()
            .size(11.0)
            .color(TEXT_DIM),
        );
        ui.add_space(4.0);
        if !self.version.log.runs.is_empty() {
            ui.label(
                egui::RichText::new("versions this computer has run, newest first:")
                    .size(11.5)
                    .color(TEXT_DIM),
            );
            let runs = self.version.log.runs.clone();
            for r in runs {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{:<9}", r.version))
                            .monospace()
                            .size(12.0)
                            .color(if r.version == version::VERSION_TEXT {
                                theme::ACCENT_TEXT
                            } else {
                                TEXT
                            }),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "first opened {} · opened {} time{}",
                            version::date_of_ms(r.first_ms),
                            r.opens,
                            if r.opens == 1 { "" } else { "s" }
                        ))
                        .size(11.5)
                        .color(TEXT_DIM),
                    );
                });
            }
        }
        ui.add_space(4.0);
        wrapped(
            ui,
            &format!(
                "A run that only takes a picture for the build check is not counted as a use, so these numbers stay honest. The same number is printed without opening a window: run the program with --version, and with --version-history for every release."
            ),
            11.5,
            TEXT_DIM,
            w,
        );

        ui.add_space(14.0);
        shell::section_header(ui, "EVERY RELEASE, NEWEST FIRST", None);
        ui.add_space(6.0);
        let current_version = now.version;
        for r in version::releases() {
            let is_here = r.version == current_version;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(format!("{:<8}", r.name()))
                        .monospace()
                        .size(13.0)
                        .color(if is_here { theme::ACCENT_TEXT } else { TEXT }),
                );
                ui.label(egui::RichText::new(&r.date).size(11.5).color(TEXT_DIM));
                ui.label(egui::RichText::new(&r.title).size(12.5).color(if is_here {
                    theme::ACCENT_TEXT
                } else {
                    TEXT
                }));
                if is_here {
                    ui.label(
                        egui::RichText::new("← you are here")
                            .size(account_ui::HELP_SIZE)
                            .color(theme::ACCENT_TEXT),
                    );
                }
            });
            for c in &r.changes {
                change_line(ui, c.kind, &c.text, w - 16.0, 0);
            }
            ui.add_space(10.0);
        }
    }

    /// The words of the About screen. Kept apart from the panel so the same
    /// text is reachable however the screen was opened.
    fn about_body(&mut self, ui: &mut egui::Ui) {
        let w = (ui.available_width() - 24.0).min(theme::CONTENT_MAX);
        ui.label(heading("About this build"));
        ui.add_space(6.0);
        wrapped(ui,
            "Resonance is a music-discovery program rebuilt from the Qobuz phone app you pointed at. It keeps that app's core parts — a Discover home, Search, For you, Library, Playlists and a player — and rebuilds the two you asked about: the search and the suggestions. The same engine also runs on an Android phone, and answers a car's dashboard through Android Auto.",
            13.0, TEXT, w);
        ui.add_space(18.0);

        self.version_section(ui, w);
        ui.add_space(18.0);

        shell::section_header(ui, "WHAT WAS ASKED FOR, AND WHAT IS HERE", None);
        wrapped(ui,
            "Search matches on title, artist, album, label and genre, forgives typing mistakes (\"neon harbur\" still finds \"Under the Harbour\"), gives an exact phrase a bonus, counts how many of each kind it found, and offers the same sort orders as the original.",
            12.5, TEXT_DIM, w);
        ui.add_space(4.0);
        wrapped(ui,
            "Suggestions come from your own listening, not from a fixed chart of similar artists: what you play feeds a taste profile of genres, artists, labels and eras; each candidate is weighted by how rare its genre and label are for you; what you have just played is pushed down; no artist takes more than a couple of slots; and part of every batch is deliberately kept for records outside your usual listening, so new music keeps arriving.",
            12.5, TEXT_DIM, w);
        ui.add_space(18.0);

        shell::section_header(ui, "IS THERE A PHONE (ANDROID) VERSION OF THIS?", None);
        wrapped(ui,
            "Yes. There is a phone app in this project, built from the same engine as the window you are looking at: the same local search index with typo tolerance, the same taste-based suggestions from your own library and plays, and the same Qobuz sign-in. It runs on Android 6 (2015) and newer, and it was installed and opened on an Android emulator here to check it draws and searches.",
            12.5, TEXT_DIM, w);
        ui.add_space(6.0);
        match apk_path() {
            Some(p) => {
                ui.label(
                    egui::RichText::new(format!("  the installable file is   {}", p.display()))
                        .monospace()
                        .size(11.0)
                        .color(TEXT),
                );
            }
            None => {
                wrapped(ui,
                    "  (The installable phone file is not next to this copy — open the project's \"android\" folder in Android Studio and press Run.)",
                    11.5, TEXT_DIM, w);
            }
        }
        ui.add_space(6.0);
        wrapped(ui,
            "The car is part of that same phone app, not a second one. Android Auto never draws an app's screen: the dashboard asks the app for a list of music, draws it itself, and plays what it is handed. The phone app answers that with the media service the original declares, so the car's menu lists For You, New for you, Your library and Artists — For You being the same taste picks, not a chart.",
            12.5, TEXT_DIM, w);
        ui.add_space(4.0);
        wrapped(ui,
            "What is not checked: the car side has not been tried on a real dashboard or in Android's Desktop Head Unit. The browse list is built and the service is declared the way the original declares it, but a car is the honest place to prove it.",
            12.5, TEXT_DIM, w);
        ui.add_space(18.0);

        shell::section_header(ui, "WHERE THE FINISHED PROGRAM IS", None);
        wrapped(ui,
            "The window you are looking at was built straight from the project's own source. Ready-to-copy versions of the same program also sit in a folder named \"dist\", inside the project folder, next to the source — three for Linux, one for Windows, and the phone copy beside them:",
            12.5, TEXT_DIM, w);
        ui.add_space(6.0);
        if let Ok(exe) = std::env::current_exe() {
            ui.label(
                egui::RichText::new(format!("  this program is running from  {}", exe.display()))
                    .monospace()
                    .size(11.0)
                    .color(TEXT_DIM),
            );
        }
        match dist_dir() {
            Some(d) => {
                ui.label(
                    egui::RichText::new(format!("  the copies are in   {}", d.display()))
                        .monospace()
                        .size(11.0)
                        .color(TEXT),
                );
            }
            None => {
                wrapped(ui,
                    "  (The copies are not next to this program — it was moved away from the project folder.)",
                    11.5, TEXT_DIM, w);
            }
        }
        ui.add_space(8.0);
        // A two-column table, so every description starts at the same x and
        // the file names read as a list.
        egui::Grid::new("about-copies")
            .num_columns(2)
            .spacing(egui::vec2(16.0, 6.0))
            .max_col_width((w - 200.0).max(240.0))
            .show(ui, |ui| {
                for (name, what) in [
            ("resonance-baseline", "the Linux copy that starts on any 64-bit Intel or AMD processor — the safe one"),
            ("resonance-v3", "the Linux AVX2 copy: Intel from 2013 (Haswell) or AMD from 2015, and newer"),
            ("resonance-v4", "the Linux AVX-512 copy: Intel Skylake-X (2017) or AMD Zen 4 (2022), and newer"),
            ("resonance.exe", "the Windows copy — one file, for any 64-bit Windows 10 or newer"),
            ("android/…/app-debug.apk", "the phone and car copy, under \"android\" in the project folder — the same app for a phone, and it answers Android Auto"),
                ] {
                    ui.label(egui::RichText::new(name).monospace().size(12.0).color(TEXT));
                    ui.add(egui::Label::new(egui::RichText::new(what).size(12.0).color(TEXT_DIM)).wrap());
                    ui.end_row();
                }
            });
        ui.add_space(8.0);
        wrapped(ui,
            "So the copy built for the newest processors is the file named \"resonance-v4\", and the copy built for AVX2 is \"resonance-v3\". If you are not sure what your other computer is, start with v4: if it does not start — nothing happens when you run it — use v3; if that also does not start, use baseline. Any copy can be asked what it was built for; it prints the answer and the kind of processor it needs.",
            12.5, TEXT_DIM, w);
        ui.add_space(6.0);
        wrapped(ui,
            "\"resonance.exe\" is the same app for Windows, and it is a single file: copy it to the Windows computer and run it, with nothing else to install beside it. There are no processor variants of it — one file covers any 64-bit Intel or AMD machine on Windows 10 or newer. It has not been run on a real Windows computer from here, only under a compatibility layer, so that is the one thing left to confirm on yours.",
            12.5, TEXT_DIM, w);
        ui.add_space(6.0);
        wrapped(ui,
            "Any of these copies can be asked its version without opening a window: run it with \"--version\" and it prints the number, the date and what changed in it — and \"--version-history\" prints every release. A copy takes its number from the same place as this window, so the number in the top corner here and the number a copy prints are the same thing.",
            12.5, TEXT_DIM, w);
        ui.add_space(6.0);
        wrapped(ui,
            "The phone copy carries that same number, from one place of its own, so the number this window shows, the number a Linux or Windows copy prints and the number on the phone all move together: when one copy gains something, all of them are rebuilt and the number goes up for all of them. Nothing is left behind on an older number.",
            12.5, TEXT_DIM, w);
        ui.add_space(6.0);
        wrapped(ui,
            "The phone copy is built by a different toolchain from this one — Gradle and Kotlin, the way the original's own platform expects — so it is rebuilt and reported separately, but the settings, the release rules and the version number are the same on both.",
            12.5, TEXT_DIM, w);
        ui.add_space(18.0);

        shell::section_header(ui, "WHAT EVERY COPY OF THIS APP MUST KEEP", None);
        wrapped(ui,
            "The same app is built twice: this window, and a phone app that also answers a car. Twice now, something the person had already been given stopped being drawn on one of the copies — an iPod-style picker of suggested releases, then a shelf of whole releases on the phone — because the feature was not written down anywhere and the next pass over that copy had no way to know it had to be kept.",
            12.5, TEXT_DIM, w);
        ui.add_space(6.0);
        wrapped(ui,
            "So the list is written down once, in the project folder, and every build checks itself against it. A feature comes off a copy only when the person asks for it, and then the written row says so rather than disappearing. The list is:",
            12.5, TEXT_DIM, w);
        ui.add_space(4.0);
        for line in crate::features::about_lines() {
            ui.label(
                egui::RichText::new(format!("   ·  {line}"))
                    .size(12.0)
                    .color(TEXT),
            );
        }
        ui.add_space(6.0);
        wrapped(ui,
            &format!(
                "That is {} features in all, {} of them carried by both copies. Running this program with \"--feature-check\" prints the same list with a verdict for every copy and says what is missing; a test does the same on every build, so a copy that loses one of these fails the build instead of failing you.",
                crate::features::REQUIRED_FEATURES,
                crate::features::shared_count()
            ),
            12.5, TEXT_DIM, w);
        ui.add_space(18.0);

        shell::section_header(ui, "WHICH VERSION EACH COPY STATES", None);
        wrapped(ui,
            "The other half of that promise is the number itself. Every copy states the same version, and the program reads each copy's own files back rather than trusting the number it was built with — this window's version, the phone app's version, and the phone's whole store number (a phone wants one rising number, so the version is also written that way).",
            12.5, TEXT_DIM, w);
        ui.add_space(4.0);
        for line in crate::version::parity_lines() {
            ui.label(
                egui::RichText::new(format!("   ·  {}", line.trim()))
                    .size(12.0)
                    .color(TEXT),
            );
        }
        ui.add_space(6.0);
        wrapped(ui,
            "Running this program with \"--version-check\" prints the same thing with the file each number was read out of, and the day the phone package on disk was built. The one build command runs this check before it builds anything, and refuses to carry on while a copy is behind — so a copy left on an older version stops the build instead of being found later.",
            12.5, TEXT_DIM, w);
        ui.add_space(18.0);

        shell::section_header(ui, "WHY THERE ARE THREE LINUX COPIES AT ALL", None);
        wrapped(ui,
            "A program decides at build time which processor instructions it may use. A copy built for a newer instruction set will not start on an older processor: the system stops it before it draws anything. The three Linux files above are the same app compiled for three different ages of processor.",
            12.5, TEXT_DIM, w);
        ui.add_space(18.0);

        shell::section_header(ui, "WHERE THINGS STAND RIGHT NOW", None);
        wrapped(ui,
            "With a Qobuz account signed in, the app reads your library, searches the real catalogue, plays real audio, and draws suggested music from two of Qobuz's own sources — an album's \"more like this\" and an artist's radio — re-ranked by your own listening instead of being handed over as a top-fifty list. Without an account it shows only the sign-in screen, because it keeps no collection of its own. The on-screen look is this project's own reading of the phone app's design rather than a copy of its screens.",
            12.5, TEXT_DIM, w);
        ui.add_space(18.0);

        shell::section_header(ui, "WANT THE COPIES REBUILT?", None);
        wrapped(ui,
            "They are refreshed by building the project again. A plain release build makes the Linux safe copy. The first build script in the project folder makes the AVX2 copy by default and also accepts v2, v4, baseline or native, printing which processor each result needs. The second one makes the Windows file: it fetches what it needs the first time it runs, and then produces a single Windows program.",
            12.5, TEXT_DIM, w);
        ui.add_space(24.0);
    }

    /// The Qobuz screen: the stored account and the OIDC/OAuth2 sign-in.
    ///
    /// Three cards, in the order they are needed: the account itself with what
    /// can be done to it (and the line saying what the last attempt did), the
    /// other ways to sign in, and the technical details — the credentials, the
    /// original's own settings, the cover cache and the calls the app makes —
    /// all still on screen, grouped where a person looking for them expects
    /// them.
    fn account(&mut self, ui: &mut egui::Ui) {
        // Running text and cards stop at a readable width rather than the
        // whole window; at the 900-point minimum this is the full column.
        let maxw = (ui.available_width() - 24.0).min(theme::CONTENT_MAX);
        let inner = maxw - 2.0 * 14.0;
        // Taken out of `self` so the drawing closures never borrow it.
        let mut token_input = std::mem::take(&mut self.token_input);
        let mut paste_url = std::mem::take(&mut self.paste_url);
        let mut pw_user = std::mem::take(&mut self.pw_user);
        let mut pw_pass = std::mem::take(&mut self.pw_pass);
        let session = self.qobuz.clone();
        let pending = self.pending.as_ref().map(|p| {
            (
                p.redirect_uri.clone(),
                p.authorize_url.clone(),
                p.state.clone(),
            )
        });
        let note = self.qobuz_note.clone();
        let note_tone = self.qobuz_note_tone;
        let stream = self.stream.clone();
        // The port this window answers a browser's return on, and whether it
        // could take it. Shown so the address can be checked by hand, which is
        // also how a link handler is set up to open the program with it.
        let handoff_line = match &self.handoff {
            Some(h) => format!(
                "a browser handing this address back opens the app and finishes the sign-in here — this window is listening on 127.0.0.1:{} (or run: resonance 'resonance://oauth?code=…')",
                h.port()
            ),
            None => format!(
                "another window is already listening on 127.0.0.1:{} and will take a sign-in address handed back by a browser",
                self.handoff_port
            ),
        };
        let creds_state = match &self.credentials {
            Some(c) => format!(
                "app_id {} · app_secret {} · private_key {}",
                c.app_id,
                if c.app_secret.is_empty() {
                    "missing"
                } else {
                    "found"
                },
                if c.private_key.is_empty() {
                    "missing"
                } else {
                    "found"
                }
            ),
            None => "not read yet (read on demand — nothing is fetched while a screen is drawn)"
                .to_string(),
        };
        let covers = self.covers.stats();
        let cover_dir = self.covers.dir().display().to_string();

        let mut flags = SignInFlags::default();
        let card = || {
            egui::Frame::none()
                .fill(PANEL)
                .rounding(egui::Rounding::same(theme::RADIUS_SMALL))
                .inner_margin(egui::Margin::same(14.0))
        };

        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.add_space(theme::GAP_S);
            ui.label(heading("Qobuz"));
            wrapped(ui,
                "The original is a thin client for www.qobuz.com/api.json/0.2 — every shelf, every search result and every stream URL comes from there, behind an app_id and a per-user user_auth_token. This rebuild signs in the same way: Qobuz's OIDC/OAuth2 browser round-trip, caught on a loopback redirect, then the same endpoints.",
                theme::SIZE_BODY_LARGE, TEXT_DIM, maxw);
            ui.add_space(theme::GAP_L);

            // ── The account ─────────────────────────────────────────────────
            card().show(ui, |ui| {
                ui.set_width(inner);
                ui.vertical(|ui| {
                    match &session {
                        Some(s) => {
                            ui.label(egui::RichText::new(format!(
                                "Signed in as {}",
                                s.display_name.clone().unwrap_or_else(|| "your Qobuz account".into())
                            )).size(16.0).strong().color(theme::ACCENT_TEXT));
                            wrapped(ui, &format!(
                                "user {} · {} · app_id {} · token …{}",
                                s.user_id.clone().unwrap_or_else(|| "?".into()),
                                s.plan.clone().unwrap_or_else(|| "plan not reported".into()),
                                s.app_id,
                                &s.token[s.token.len().saturating_sub(6)..]
                            ), account_ui::HELP_SIZE, TEXT_DIM, inner);
                        }
                        None => {
                            ui.label(egui::RichText::new("Not signed in").size(16.0).strong().color(TEXT));
                            wrapped(ui,
                                "Without an account the app shows nothing at all — it has no catalogue of its own. Sign in and its screens are built from your saved music, your playlists and the live Qobuz catalogue.",
                                account_ui::HELP_SIZE, TEXT_DIM, inner);
                        }
                    }
                    ui.add_space(theme::GAP_M);
                    ui.horizontal_wrapped(|ui| {
                        if session.is_none() {
                            if shell::primary_button(ui, "Sign in with Qobuz (opens your browser)", theme::SIZE_LEAD).clicked() {
                                flags.sign_in = true;
                            }
                        } else {
                            if ui
                                .button("Re-check the account")
                                .on_hover_text("Ask Qobuz (user/get) for the account's name and plan again.")
                                .clicked()
                            {
                                flags.refresh = true;
                            }
                            if ui
                                .button("Sign out")
                                .on_hover_text("Forget the saved session on this computer. The library shown here belonged to it and is cleared too.")
                                .clicked()
                            {
                                flags.sign_out = true;
                            }
                        }
                    });
                    if !note.is_empty() {
                        ui.add_space(theme::GAP_S);
                        account_ui::status_line(ui, note_tone, &note, inner);
                    }
                    if let Some(f) = &stream {
                        ui.label(egui::RichText::new(format!("last signed stream · {}", f.quality_label()))
                            .size(theme::SIZE_SMALL).color(TEXT_DIM));
                    }
                });
            });
            ui.add_space(theme::GAP_L);

            if let Some((redirect, authorize, state)) = &pending {
                egui::Frame::none().fill(PANEL_HI).rounding(egui::Rounding::same(theme::RADIUS_SMALL))
                    .inner_margin(egui::Margin::same(14.0)).show(ui, |ui| {
                        ui.set_width(inner);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new("Waiting for Qobuz").size(15.0).strong().color(theme::ACCENT_TEXT));
                            wrapped(ui,
                                "Finish signing in in the browser tab that just opened — Qobuz then redirects straight back to the listener below, so nothing is copied by hand.",
                                account_ui::HELP_SIZE, TEXT_DIM, inner);
                            ui.label(egui::RichText::new(format!("redirect  {redirect}"))
                                .size(theme::SIZE_SMALL).color(TEXT_DIM).monospace());
                            ui.label(egui::RichText::new(format!("state     {state}  (checked against the redirect)"))
                                .size(theme::SIZE_SMALL).color(TEXT_DIM).monospace());
                            ui.add_space(theme::GAP_XS);
                            ui.add(egui::Label::new(egui::RichText::new(authorize.as_str()).size(theme::SIZE_SMALL).color(theme::ACCENT_TEXT).monospace()).wrap());
                            ui.horizontal(|ui| {
                                if shell::primary_button(ui, "Open the sign-in page again", theme::SIZE_LEAD).clicked() {
                                    let _ = qobuz::open_in_browser(authorize);
                                }
                                if ui.button("Cancel").clicked() {
                                    flags.cancel = true;
                                }
                            });
                        });
                    });
                ui.add_space(theme::GAP_L);
            }

            // ── Other ways to sign in ───────────────────────────────────────
            shell::section_header(
                ui,
                if session.is_some() { "SIGN IN ANOTHER WAY" } else { "OTHER WAYS TO SIGN IN" },
                None,
            );
            ui.add_space(theme::GAP_XS);
            card().show(ui, |ui| {
                ui.set_width(inner);
                ui.vertical(|ui| {
                    let field_w = (inner - 160.0).clamp(220.0, 420.0);
                    ui.label(account_ui::subheading("Paste the address the browser ended on"));
                    wrapped(ui,
                        "Or paste the address the browser ended on — the fallback for a sign-in started on another device, where the redirect cannot reach this machine's loopback listener. Any shape works: the localhost callback, resonance://oauth?code=…, or just the code.",
                        account_ui::HELP_SIZE, TEXT_DIM, inner);
                    ui.horizontal(|ui| {
                        let r = ui.add(egui::TextEdit::singleline(&mut paste_url)
                            .hint_text("http://127.0.0.1:43051/callback?code=…")
                            .desired_width(field_w));
                        if ui.button("Finish this sign-in").clicked() || account_ui::submitted(ui, &r) {
                            flags.paste_login = true;
                        }
                    });
                    ui.add_space(theme::GAP_L);
                    ui.label(account_ui::subheading("Paste a user_auth_token"));
                    wrapped(ui,
                        "Or paste a user_auth_token from a signed-in play.qobuz.com session (DevTools → Network → any api.json request → Request Headers → X-User-Auth-Token):",
                        account_ui::HELP_SIZE, TEXT_DIM, inner);
                    ui.horizontal(|ui| {
                        let r = ui.add(egui::TextEdit::singleline(&mut token_input)
                            .password(true)
                            .hint_text("X-User-Auth-Token")
                            .desired_width(field_w));
                        if ui.button("Use this token").clicked() || account_ui::submitted(ui, &r) {
                            flags.use_token = true;
                        }
                    });
                    ui.add_space(theme::GAP_L);
                    ui.label(account_ui::subheading("Email and password"));
                    wrapped(ui,
                        "Or sign in with your Qobuz email and password — the OAuth2 password grant (oauth2/login), the fallback for accounts or regions where the browser round-trip is not offered:",
                        account_ui::HELP_SIZE, TEXT_DIM, inner);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut pw_user)
                            .hint_text("email")
                            .desired_width(220.0));
                        let r = ui.add(egui::TextEdit::singleline(&mut pw_pass)
                            .password(true)
                            .hint_text("password")
                            .desired_width(220.0));
                        if ui.button("Sign in").clicked() || account_ui::submitted(ui, &r) {
                            flags.pw_signin = true;
                        }
                    });
                });
            });
            ui.add_space(theme::GAP_SECTION);

            // ── Technical details ───────────────────────────────────────────
            shell::section_header(ui, "TECHNICAL DETAILS", None);
            ui.add_space(theme::GAP_XS);
            card().show(ui, |ui| {
                ui.set_width(inner);
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button("Re-read the credentials from the player bundle")
                            .on_hover_text("Fetch play.qobuz.com's player bundle again and read the app_id and secrets out of it.")
                            .clicked()
                        {
                            flags.fetch_creds = true;
                        }
                    });
                    wrapped(ui, &format!("player-bundle credentials: {creds_state}"),
                        theme::SIZE_SMALL, TEXT_DIM, inner);
                    ui.add_space(theme::GAP_XS);
                    // The original's own settings, not hand-written here: its
                    // `RemoteConfiguration` (`Lkm3;->u()Lhuc;`) is four string
                    // resources plus the three native secrets, and these are
                    // two of them. Shown so the endpoints this build talks to
                    // can be compared with the phone app's own.
                    let original = qobuz::remote_configuration();
                    wrapped(ui, &format!(
                        "the original's own settings, read out of its resources: base_url {} · ws_version {} · editorial cdn {}",
                        original.api_base_url, original.api_version, original.api_arc_xp_url
                    ), theme::SIZE_SMALL, TEXT_DIM, inner);
                    ui.add_space(theme::GAP_XS);
                    wrapped(ui, &format!(
                        "cover cache: {} textures in memory · {} files in {} · {} fetched, {} read from disk, {} texture hits, {} misses, {} loading, {} failed",
                        covers.memory,
                        covers.disk_files,
                        cover_dir,
                        covers.disk_writes,
                        covers.disk_hits,
                        covers.hits,
                        covers.misses,
                        covers.pending,
                        covers.errors
                    ), theme::SIZE_SMALL, TEXT_DIM, inner);
                    ui.add_space(theme::GAP_XS);
                    wrapped(ui, &handoff_line, theme::SIZE_SMALL, theme::ACCENT_TEXT, inner);
                    ui.add_space(theme::GAP_M);
                    shell::group_caption(ui, "WHAT THE APP CALLS");
                    for line in [
                        "catalog/search?query=…&limit=…&offset=… — the original's own search call; the rebuild keeps its Meilisearch-style ranker for the local index.",
                        "album/get · track/get · artist/get · playlist/get · discover/index",
                        "user/get — the account and plan shown above",
                        "track/getFileUrl?track_id=…&format_id=…&intent=stream&request_ts=…&request_sig=… — signed with md5(app_secret); formats 5 MP3, 6 CD, 7 96k, 27 192k",
                        "favorite/getUserFavorites?type=tracks|albums|artists · playlist/getUserPlaylists · playlist/get — the account's own library, which feeds every screen",
                        "favorite/create · favorite/delete",
                        "signin/oauth → oauth/callback (OIDC/OAuth2 authorization code), with oauth2/login (password grant) as a fallback",
                    ] {
                        wrapped(ui, &format!("· {line}"), theme::SIZE_SMALL, TEXT_DIM, inner);
                    }
                });
            });
            ui.add_space(theme::GAP_SECTION);
        });

        // Everything the form raised is applied by the shared handler, the
        // same one the sign-in gate uses.
        self.apply_signin(flags, token_input, pw_user, pw_pass, paste_url);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The UX audit of 2026-12-21: under "TRACKS 12" every search row also
    /// said "Track" at its right end. A row under a header of its own kind
    /// draws no kind label; the top result (no kind header above it) and any
    /// list that mixes kinds without a header keep theirs.
    #[test]
    fn a_search_row_names_its_kind_only_where_no_header_does() {
        for kind in [Kind::Track, Kind::Album, Kind::Artist, Kind::Playlist] {
            assert_eq!(search_kind_tag(kind, Some(kind)), None, "{kind:?} under its own header");
            assert_eq!(search_kind_tag(kind, None), Some(kind.label()), "{kind:?} with no header");
        }
        assert_eq!(search_kind_tag(Kind::Album, Some(Kind::Track)), Some("Album"));
    }

    /// The kind a row no longer draws is still in what a screen reader
    /// announces for the row.
    #[test]
    fn a_search_row_still_says_its_kind_to_a_screen_reader() {
        let c = Candidate {
            kind: Kind::Track,
            title: "Lantern Frequencies".into(),
            artist: "Juniper Static".into(),
            ..Default::default()
        };
        assert_eq!(search_row_spoken(&c), "Track: Lantern Frequencies, Juniper Static");
        let a = Candidate {
            kind: Kind::Artist,
            title: "Juniper Static".into(),
            artist: "Juniper Static".into(),
            ..Default::default()
        };
        assert_eq!(search_row_spoken(&a), "Artist: Juniper Static");
    }

    /// A sign-in from a pasted address that could not keep its session is a
    /// partial failure, coloured like the same outcome of the browser and
    /// password routes; a saved session is good news.
    #[test]
    fn a_pasted_sign_in_that_could_not_be_saved_reads_as_a_failure() {
        let saved: Result<std::path::PathBuf, String> = Ok("/x/qobuz.json".into());
        let (tone, text) = ResonanceApp::pasted_signin_note(&saved);
        assert_eq!(tone, StatusTone::Info);
        assert_eq!(
            text,
            "signed in from the pasted address — session saved to /x/qobuz.json"
        );
        let (tone, text) = ResonanceApp::pasted_signin_note(&Err("disk full".to_string()));
        assert_eq!(tone, StatusTone::Failed);
        assert_eq!(text, "signed in, but the session could not be saved: disk full");
    }

    /// The long press the person asked for: half a second with the button down on
    /// a row opens its menu, and nothing else does — a quick click is a click, and
    /// a press that has already been let go is over.
    #[test]
    fn a_row_opens_its_menu_after_a_held_press_and_not_before() {
        let down_at = 10.0;
        assert!(
            !long_press_fires(Some(down_at), down_at, true),
            "straight away"
        );
        assert!(
            !long_press_fires(Some(down_at), down_at + 0.2, true),
            "a fifth of a second"
        );
        assert!(
            !long_press_fires(Some(down_at), down_at + LONG_PRESS_S - 0.001, true),
            "just under the hold"
        );
        assert!(
            long_press_fires(Some(down_at), down_at + LONG_PRESS_S, true),
            "held for the whole hold"
        );
        assert!(
            long_press_fires(Some(down_at), down_at + 3.0, true),
            "held longer still"
        );
        // Let go before the hold is over: no menu, just a click.
        assert!(!long_press_fires(Some(down_at), down_at + 0.4, false));
        // And with no button down at all there is nothing to fire.
        assert!(!long_press_fires(None, down_at + 5.0, true));
    }

    /// A queue row's move buttons say before they are pressed whether they can do
    /// anything: the first row has nothing above it and the last nothing below,
    /// so those buttons are drawn disabled instead of doing nothing. The answer
    /// must agree with the move itself (`move_queue_entry`) for every row.
    #[test]
    fn a_queue_row_can_move_only_where_there_is_a_row_to_swap_with() {
        assert_eq!(queue_row_moves(0, 3), (false, true));
        assert_eq!(queue_row_moves(1, 3), (true, true));
        assert_eq!(queue_row_moves(2, 3), (true, false));
        assert_eq!(queue_row_moves(0, 1), (false, false));
        assert_eq!(queue_row_moves(0, 0), (false, false));
        assert_eq!(queue_row_moves(5, 3), (false, false));
        for len in 0..5usize {
            for i in 0..6usize {
                let (up, down) = queue_row_moves(i, len);
                for (by, allowed) in [(-1isize, up), (1, down)] {
                    let mut queue: Vec<usize> = (0..len).collect();
                    let mut flags = vec![false; len];
                    assert_eq!(
                        move_queue_entry(&mut queue, &mut flags, i, by),
                        allowed,
                        "row {i} of {len}, by {by}"
                    );
                }
            }
        }
    }

    /// Every button on a queue row has a name a screen reader can read (the
    /// phone's own content descriptions) and keeps the tooltip the desktop
    /// already had, provenance and all.
    #[test]
    fn queue_row_buttons_are_named_and_keep_their_tooltips() {
        let names: Vec<&str> = QueueRowAction::ALL.iter().map(|a| a.label()).collect();
        assert_eq!(names, ["Move up", "Move down", "Remove from queue", "More options"]);
        assert_eq!(
            QueueRowAction::Up.hint(),
            "Move up (a drag does this on the phone: \"Drag queue item\")"
        );
        assert_eq!(QueueRowAction::Down.hint(), "Move down");
        assert_eq!(QueueRowAction::Remove.hint(), "Take it out of the queue");
        assert_eq!(
            QueueRowAction::Menu.hint(),
            "The row's own menu: the release it came from, its artist, and the queue actions."
        );
    }

    /// A move button drawn disabled says why, and still carries its own
    /// tooltip word for word, so the "Drag queue item" provenance stays
    /// readable on the first and last rows (and on a queue of one).
    #[test]
    fn a_disabled_move_button_says_why_and_keeps_its_own_tooltip() {
        for action in QueueRowAction::ALL {
            assert_eq!(action.tooltip(true), action.hint());
        }
        assert_eq!(
            QueueRowAction::Up.tooltip(false),
            "Already first in the queue.\nMove up (a drag does this on the phone: \"Drag queue item\")"
        );
        assert_eq!(
            QueueRowAction::Down.tooltip(false),
            "Already last in the queue.\nMove down"
        );
    }

    /// Draw one queue row's surface with its four buttons over it, as the queue
    /// page does, and feed the window `events`. Answers the surface's response
    /// and the buttons' (up, down, remove, menu).
    fn queue_row_frame(
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        up_enabled: bool,
    ) -> (egui::Response, Vec<egui::Response>) {
        let mut out = None;
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 400.0))),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (rect, surface) = queue_row_surface(ui, 44.0, false);
                let mut row = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                );
                let buttons = vec![
                    queue_icon_button(&mut row, QueueRowAction::Menu, true),
                    queue_icon_button(&mut row, QueueRowAction::Remove, true),
                    queue_icon_button(&mut row, QueueRowAction::Down, true),
                    queue_icon_button(&mut row, QueueRowAction::Up, up_enabled),
                ];
                out = Some((surface, buttons));
            });
        });
        out.expect("drawn")
    }

    fn click_at(at: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// A click on a row's button is the button's, not the row's, although the
    /// row under it answers clicks too (its right-click menu); and a move that
    /// cannot happen takes no click at all.
    #[test]
    fn a_queue_row_button_takes_its_own_click_and_a_disabled_one_none() {
        let ctx = egui::Context::default();
        let (_, buttons) = queue_row_frame(&ctx, vec![], true);
        let remove = buttons[1].rect.center();
        queue_row_frame(&ctx, vec![egui::Event::PointerMoved(remove)], true);
        queue_row_frame(&ctx, vec![click_at(remove, true)], true);
        let (surface, buttons) = queue_row_frame(&ctx, vec![click_at(remove, false)], true);
        assert!(buttons[1].clicked(), "the remove button was clicked");
        assert!(!surface.clicked(), "the row did not take the button's click");

        let ctx = egui::Context::default();
        let (_, buttons) = queue_row_frame(&ctx, vec![], false);
        let up = buttons[3].rect.center();
        queue_row_frame(&ctx, vec![egui::Event::PointerMoved(up)], false);
        queue_row_frame(&ctx, vec![click_at(up, true)], false);
        let (_, buttons) = queue_row_frame(&ctx, vec![click_at(up, false)], false);
        assert!(!buttons[3].clicked(), "a disabled move does nothing");
    }

    /// Tab walks the row's buttons, not the row's surface (which has nothing to
    /// do on Enter), and Enter on a focused button presses it.
    #[test]
    fn tab_reaches_a_queue_row_button_and_enter_presses_it() {
        let ctx = egui::Context::default();
        queue_row_frame(&ctx, vec![], true);
        let (surface, buttons) = queue_row_frame(&ctx, vec![key(egui::Key::Tab)], true);
        assert!(!surface.has_focus(), "the row surface is not a stop on the way");
        assert!(
            buttons.iter().any(|b| b.has_focus()),
            "the first Tab lands on one of the row's buttons"
        );
        let focused = buttons.iter().position(|b| b.has_focus()).expect("focused");
        let (_, buttons) = queue_row_frame(&ctx, vec![key(egui::Key::Enter)], true);
        assert!(buttons[focused].clicked(), "Enter presses the focused button");
    }

    fn page_entry(view: View, album: Option<usize>) -> NavEntry {
        NavEntry { view, album, artist: None, remote_album: None, remote_artist: None }
    }

    /// The side bar lights the screen a page was opened from, not Discover
    /// (where the pages are drawn): a page opened from Search lights Search,
    /// and so does an artist opened from that page in turn.
    #[test]
    fn the_side_bar_lights_the_screen_a_page_was_opened_from() {
        // No page open: the screen itself.
        assert_eq!(nav_highlight(View::Library, false, &[]), View::Library);
        assert_eq!(
            nav_highlight(View::Discover, false, &[page_entry(View::Search, None)]),
            View::Discover
        );
        // An album opened from Search, then its artist from the album.
        let from_search = [page_entry(View::Search, None)];
        assert_eq!(nav_highlight(View::Discover, true, &from_search), View::Search);
        let deeper = [page_entry(View::Search, None), page_entry(View::Discover, Some(3))];
        assert_eq!(nav_highlight(View::Discover, true, &deeper), View::Search);
        // The newest screen wins: Library, after an older Search trail.
        let later = [
            page_entry(View::Search, None),
            page_entry(View::Discover, Some(3)),
            page_entry(View::Library, None),
        ];
        assert_eq!(nav_highlight(View::Discover, true, &later), View::Library);
        // A page opened from Discover still lights Discover.
        assert_eq!(
            nav_highlight(View::Discover, true, &[page_entry(View::Discover, None)]),
            View::Discover
        );
        // A trail with no screen left in it (cut at 64 entries): the view.
        assert_eq!(
            nav_highlight(View::Discover, true, &[page_entry(View::Discover, Some(1))]),
            View::Discover
        );
    }

    /// A ▶ on a search result that is not in the catalogue opens its release
    /// and plays the track once the release is merged. When the person leaves
    /// that page first (Back, a side-bar entry, the empty queue's buttons) the
    /// release is still filed, and the wish to play goes with the page: it must
    /// not fire later, when some other release is merged.
    #[test]
    fn a_play_wish_for_a_page_that_was_left_is_dropped_when_its_release_lands() {
        let filed = |q: &str| q == "T1";
        // The page is still open: the wish stays for the merge to take.
        assert!(keep_play_after(Some("T1"), true, filed));
        // The page was left and its track has just been filed: dropped.
        assert!(!keep_play_after(Some("T1"), false, filed));
        // The page was left, but the wish names a track of another release
        // that has not landed yet: it stays for that one.
        assert!(keep_play_after(Some("T9"), false, filed));
        // No wish: nothing to keep.
        assert!(!keep_play_after(None, true, filed));
    }

    /// The original's end-of-queue line ("Nothing else is queued up") is
    /// drawn once: under Upcoming when nothing is coming, and under Current
    /// only when Upcoming has rows but none will play next.
    #[test]
    fn the_end_of_queue_line_is_drawn_once() {
        assert_eq!(queue_end_line_group(true, false, true), Some(QueueGroup::Upcoming));
        assert_eq!(queue_end_line_group(true, false, false), Some(QueueGroup::Upcoming));
        assert_eq!(queue_end_line_group(false, false, true), Some(QueueGroup::Current));
        assert_eq!(queue_end_line_group(false, true, true), None);
        assert_eq!(queue_end_line_group(false, false, false), None);
    }

    /// "started from …" tells where the current playback came from, so it is
    /// shown while a track is loaded and not under "Nothing playing".
    #[test]
    fn started_from_shows_only_while_a_track_is_loaded() {
        assert_eq!(started_from_line(None, "library"), None);
        assert_eq!(started_from_line(Some(4), "library").as_deref(), Some("started from library"));
    }

    /// The Library's saved-tracks list is as high as a whole number of rows,
    /// so its last visible row is never cut in half.
    #[test]
    fn the_saved_tracks_list_ends_on_a_row() {
        let gap = 8.0;
        let h = list_height_for_rows(SAVED_TRACK_ROWS, SAVED_TRACK_ROW_H, gap);
        let pitch = SAVED_TRACK_ROW_H + gap;
        assert_eq!(h, SAVED_TRACK_ROWS as f32 * pitch - gap);
        assert!(SAVED_TRACK_ROWS >= 5, "at least as many rows as before");
        assert_eq!(list_height_for_rows(0, 40.0, 8.0), 0.0);
    }

    /// The count beside the transport buttons reads the same as before.
    #[test]
    fn the_queue_count_line_names_the_place_or_the_size() {
        assert_eq!(queue_count_line(Some(2), 8), "item 3 of 8");
        assert_eq!(queue_count_line(None, 8), "8 items");
        assert_eq!(queue_count_line(None, 1), "1 item");
        assert_eq!(queue_count_line(None, 0), "0 items");
    }

    /// The queue page's small text reaches WCAG AA (4.5:1) on every surface it
    /// is drawn on. The accent blue it used for the status line and the
    /// "suggested" tag does not, which is why those are drawn in
    /// `theme::ACCENT_TEXT` now (the one small-accent-text colour); "Clear play queue" is drawn in `ERROR_TEXT`.
    #[test]
    fn queue_text_colours_reach_wcag_aa() {
        assert!((theme::contrast_ratio(egui::Color32::BLACK, egui::Color32::WHITE) - 21.0).abs() < 0.01);
        for surface in [BG, PANEL, PANEL_HI, theme::HOVER_FILL] {
            for (name, text) in [
                ("theme::ACCENT_TEXT", theme::ACCENT_TEXT),
                ("TEXT_DIM", TEXT_DIM),
                ("TEXT", TEXT),
                ("ERROR_TEXT", theme::ERROR_TEXT),
            ] {
                let ratio = theme::contrast_ratio(text, surface);
                assert!(ratio >= 4.5, "{name} on {surface:?} is only {ratio:.2}:1");
            }
        }
        assert!(theme::contrast_ratio(ACCENT_DIM, PANEL) < 4.5);
        assert!(theme::contrast_ratio(ACCENT, PANEL) < 4.5);
    }

    /// The queue the person asked for: an entry can be moved up and down, and its
    /// "suggested" flag travels with it so a reordered queue still knows where its
    /// tracks came from.
    #[test]
    fn a_queue_entry_moves_up_and_down_with_its_own_flag() {
        let mut queue = vec![10, 11, 12];
        let mut flags = vec![false, true, false];
        assert!(move_queue_entry(&mut queue, &mut flags, 2, -1));
        assert_eq!(queue, vec![10, 12, 11]);
        assert_eq!(flags, vec![false, false, true]);
        assert!(move_queue_entry(&mut queue, &mut flags, 0, 1));
        assert_eq!(queue, vec![12, 10, 11]);
        // Off either end there is nowhere to go, and nothing changes.
        assert!(!move_queue_entry(&mut queue, &mut flags, 0, -1));
        assert!(!move_queue_entry(&mut queue, &mut flags, 2, 1));
        assert_eq!(queue, vec![12, 10, 11]);
    }

    /// Taking an entry out leaves the rest, and the playing track, alone.
    #[test]
    fn an_entry_can_be_taken_out_of_the_queue() {
        let mut queue = vec![4, 5, 6];
        let mut flags = vec![true, true, true];
        assert!(remove_queue_entry(&mut queue, &mut flags, 1));
        assert_eq!(queue, vec![4, 6]);
        assert_eq!(flags.len(), queue.len());
        assert!(
            !remove_queue_entry(&mut queue, &mut flags, 9),
            "nothing there to remove"
        );
    }

    /// The queue page's groups: what is playing is "Current", what comes after it
    /// is "Upcoming", and everything before it has been played (or skipped past).
    #[test]
    fn upcoming_is_what_comes_after_the_current_item() {
        assert_eq!(upcoming_positions(None, 3), vec![0, 1, 2]);
        assert_eq!(upcoming_positions(Some(0), 3), vec![1, 2]);
        assert_eq!(upcoming_positions(Some(2), 3), Vec::<usize>::new());
        assert_eq!(upcoming_positions(Some(5), 3), Vec::<usize>::new());
    }

    /// The brakes the person asked for are the numbers the sheet states: a search
    /// box that waits before it calls, a pull from Qobuz that is not repeated, and
    /// a cache of replies so the same query is never asked twice.
    #[test]
    fn the_api_brakes_are_the_numbers_the_sheet_states() {
        assert!((SEARCH_DEBOUNCE_S - 0.3).abs() < f64::EPSILON);
        assert_eq!(MIN_REMOTE_QUERY, 2);
        assert_eq!(REMOTE_CACHE_QUERIES, 32);
        assert_eq!(UPSTREAM_MIN_GAP_S, 45);
        assert_eq!(REFRESH_DEBOUNCE_MS, 500);
        assert_eq!(UNSHOWN_TRACK_FLOOR, 250);
        assert_eq!(UNSHOWN_ALBUM_FLOOR, 60);
        assert_eq!(UPSTREAM_TOPUP_MAX_AGE_S, 6 * 3_600);
        assert_eq!(SUGGESTION_PAGES_KEPT, 8);
        assert!((LONG_PRESS_S - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn background_topup_thresholds_respect_floors_age_min_gap_and_single_flight() {
        // Sufficient unshown pool & recent pull -> no top-up.
        assert!(!should_background_topup(250, 60, Some(3_600), Some(120), false));
        // Tracks below floor -> top-up.
        assert!(should_background_topup(249, 60, Some(3_600), Some(120), false));
        // Albums below floor -> top-up.
        assert!(should_background_topup(250, 59, Some(3_600), Some(120), false));
        // Pull age exactly 6h -> no top-up; 6h + 1s -> top-up; None -> top-up.
        assert!(!should_background_topup(300, 80, Some(UPSTREAM_TOPUP_MAX_AGE_S), Some(120), false));
        assert!(should_background_topup(300, 80, Some(UPSTREAM_TOPUP_MAX_AGE_S + 1), Some(120), false));
        assert!(should_background_topup(300, 80, None, None, false));
        // Respects UPSTREAM_MIN_GAP_S (45 s): 44 s blocked, 45 s allowed.
        assert!(!should_background_topup(0, 0, None, Some(44), false));
        assert!(should_background_topup(0, 0, None, Some(45), false));
        // Single-flight guard blocks concurrent top-ups even when pool is empty.
        assert!(!should_background_topup(0, 0, None, Some(600), true));
    }

    #[test]
    fn topup_ready_banner_wording() {
        assert_eq!(format_topup_ready(0), "");
        assert_eq!(
            format_topup_ready(1),
            "1 new discovery ready for your next Refresh all"
        );
        assert_eq!(
            format_topup_ready(48),
            "48 new discoveries ready for your next Refresh all"
        );
    }

    fn build_refresh_test_app() -> ResonanceApp {
        let dir = std::env::temp_dir().join(format!(
            "resonance-refresh-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let api_cache = crate::search_cache::ApiCache::new(dir.join("api-cache"));
        let search_disk = crate::search_cache::DiskCache::from_api_cache(
            &api_cache,
            resonance_search::CacheTiers::QOBUZ_SEARCH,
        );
        let album_disk = crate::search_cache::DiskCache::from_api_cache(
            &api_cache,
            resonance_search::CacheTiers::QOBUZ_ALBUM,
        );
        let artist_disk = crate::search_cache::DiskCache::from_api_cache(
            &api_cache,
            resonance_search::CacheTiers::QOBUZ_ARTIST,
        );

        let mut cat = Catalog::empty();
        // 10 library artists/albums/tracks + 260 upstream artists/albums/tracks so
        // two consecutive batches of SUGGESTION_BATCH (100) and ALBUM_SUGGESTION_BATCH (16)
        // have ample room for strict 0% overlap.
        for i in 0..270usize {
            let in_lib = i < 10;
            let genre = match i % 3 {
                0 => "Indie Rock",
                1 => "Jazz",
                _ => "Electronic",
            };
            cat.artists.push(crate::catalog::Artist {
                id: i,
                qobuz_id: format!("ar-{i}"),
                name: format!("Artist {i}"),
                main_genre: genre.into(),
                plays: if in_lib { 5 } else { 0 },
                cover: None,
            });
            cat.albums.push(crate::catalog::Album {
                id: i,
                qobuz_id: format!("al-{i}"),
                title: format!("Album {i}"),
                artist_id: i,
                genre: genre.into(),
                parent_genre: genre.into(),
                label: format!("Label {}", i % 25),
                year: 2015 + (i % 10) as u16,
                hires: false,
                track_ids: vec![i],
                plays: 0,
                popularity: 10.0,
                cover: None,
                tracks_count: 10,
                release_type: "album".into(),
                product_type: "album".into(),
            });
            cat.tracks.push(crate::catalog::Track {
                id: i,
                qobuz_id: format!("tr-{i}"),
                title: format!("Track {i}"),
                artist_id: i,
                album_id: i,
                genre: genre.into(),
                parent_genre: genre.into(),
                label: format!("Label {}", i % 25),
                year: 2015 + (i % 10) as u16,
                duration_s: 210,
                hires: false,
                plays: 0,
                cover: None,
                in_library: in_lib,
            });
        }
        let history: Vec<PlayEvent> = (0..10)
            .map(|i| PlayEvent {
                track_id: i,
                age_s: (i as u64 + 1) * 3_600,
                completed: true,
                source: PlaySource::Library,
                skipped: false,
                local_hour: Some(20),
            })
            .collect();

        let settings = Settings::default();
        let index = SearchIndex::build(&cat);
        let rec = Recommender::with_settings(
            &cat,
            settings.tuning,
            crate::rating_prefs::rating_settings(),
        );
        let mut app = ResonanceApp {
            cat,
            index,
            rec,
            history,
            search_history: Vec::new(),
            clock: 1_700_000_000,
            query: String::new(),
            view: View::ForYou,
            kind_filter: None,
            genre_filter: None,
            sort: Sort::Relevance,
            genre_chips: Vec::new(),
            author_chips: Vec::new(),
            search_cache: None,
            index_gen: 0,
            now_playing: None,
            playing: false,
            position_s: 0.0,
            volume: crate::audio::GAIN_DEFAULT,
            audio: crate::audio::AudioEngine::silent(crate::audio::GAIN_DEFAULT),
            queue: Vec::new(),
            queue_suggested: Vec::new(),
            last_started_from: "for you",
            queue_status: String::new(),
            queue_clear_ask: QueueClearAsk::default(),
            template_delete_ask: TemplateDeleteAsk::default(),
            queue_clear_keys: Vec::new(),
            favourites: Vec::new(),
            suggestions: Vec::new(),
            album_suggestions: Vec::new(),
            quick_pick: crate::dial::QuickPick::default(),
            settings,
            template_name: String::new(),
            template_note: String::new(),
            share_path: dir.join("share.json").to_string_lossy().into_owned(),
            settings_status: String::new(),
            settings_tone: StatusTone::Info,
            open_album: None,
            open_artist: None,
            menu: None,
            remote_cache: Vec::new(),
            remote_asked: Vec::new(),
            search_throttle: resonance_search::Throttle::new(300, 2),
            remote_rx: None,
            search_disk,
            album_disk,
            artist_disk,
            api_cache,
            qobuz_limiter: std::sync::Arc::new(std::sync::Mutex::new(
                resonance_search::HostRateLimiter::for_host(
                    resonance_search::HostKind::QobuzDiscovery,
                ),
            )),
            mb_limiter: std::sync::Arc::new(std::sync::Mutex::new(
                resonance_search::HostRateLimiter::for_host(
                    resonance_search::HostKind::MusicBrainz,
                ),
            )),
            lb_limiter: std::sync::Arc::new(std::sync::Mutex::new(
                resonance_search::HostRateLimiter::for_host(
                    resonance_search::HostKind::ListenBrainz,
                ),
            )),
            metabrainz_rx: None,
            metabrainz_enriched_tracks: std::collections::HashSet::new(),
            metabrainz_enriched_artist_mbids: std::collections::HashSet::new(),
            metabrainz_last_trickle_s: None,
            metabrainz_status: String::new(),
            app_started_s: crate::plays::now_unix(),
            candidate_pool: crate::providers::CandidatePool::default(),
            impressions: crate::impressions::ImpressionStore::default(),
            last_refresh_all_ms: None,
            upstream_last_s: None,
            pending_discoveries: 0,
            topup_banner: String::new(),
            nav: Vec::new(),
            remote_album_page: None,
            remote_artist_page: None,
            album_rx: None,
            artist_rx: None,
            highlight_track: None,
            play_after_merge: None,
            page_gen: 0,
            page_cache: None,
            pages: Vec::new(),
            page: 0,
            queue_played: Vec::new(),
            storage_status: String::new(),
            audio_outputs: None,
            frame_count: 0,
            screenshot: None,
            screenshot_frame: 120,
            screenshot_asked: false,
            screenshot_saved: false,
            status: String::new(),
            covers: ArtworkCache::new(),
            qobuz: None,
            pending: None,
            handoff: None,
            handoff_port: handoff::HANDOFF_PORT,
            credentials: None,
            qobuz_note: String::new(),
            qobuz_note_tone: StatusTone::Info,
            token_input: String::new(),
            paste_url: String::new(),
            remote: None,
            remote_status: String::new(),
            stream: None,
            remote_favs: std::collections::HashSet::new(),
            pw_user: String::new(),
            pw_pass: String::new(),
            library: qobuz::QobuzLibrary::default(),
            lib_state: LibState::Ready,
            library_status: String::new(),
            lib_rx: None,
            upstream_rx: None,
            upstream_status: String::new(),
            upstream_last: None,
            upstream_rows: Vec::new(),
            listen: None,
            now_hour: Some(20),
            hour_checked: None,
            variety_salt: 11,
            version: Tracker::open(false),
            scene_run: crate::fixture::SceneRun::new(None),
            scene_started: std::time::Instant::now(),
        };
        app.refresh_suggestions();
        app
    }

    #[test]
    fn refresh_all_debounces_rotates_with_zero_overlap_logs_impressions_and_keeps_back() {
        let mut app = build_refresh_test_app();
        let now_s = 1_760_000_000;
        let first_tracks: Vec<usize> = app.suggestions.iter().map(|s| s.track_id).collect();
        let first_albums: Vec<usize> = app.album_suggestions.iter().map(|a| a.album_id).collect();
        assert!(!first_tracks.is_empty());
        assert!(!first_albums.is_empty());
        assert_eq!(app.pages.len(), 1);

        // First Refresh all at t = 1000 ms succeeds.
        let r1 = app.refresh_all_at(1_000, now_s);
        assert!(matches!(r1, RefreshAllOutcome::Rotated { .. }));
        assert_eq!(app.pages.len(), 2);
        assert_eq!(app.page, 1);

        let second_tracks: Vec<usize> = app.suggestions.iter().map(|s| s.track_id).collect();
        let second_albums: Vec<usize> = app.album_suggestions.iter().map(|a| a.album_id).collect();
        let first_t_set: std::collections::HashSet<usize> = first_tracks.iter().copied().collect();
        let first_a_set: std::collections::HashSet<usize> = first_albums.iter().copied().collect();
        assert!(
            second_tracks.iter().all(|id| !first_t_set.contains(id)),
            "Refresh all must yield 0% track overlap with previous batch"
        );
        assert!(
            second_albums.iter().all(|id| !first_a_set.contains(id)),
            "Refresh all must yield 0% album overlap with previous batch"
        );
        // Persistent impressions logged the previous batch and fed into recommender.
        assert!(!app.impressions.tracks.is_empty());
        assert!(!app.impressions.albums.is_empty());
        assert!(!app.impressions.artists.is_empty());
        assert!(!app.rec.impressions.is_empty());

        // Rapid double-tap at +499 ms is debounced cleanly.
        assert_eq!(
            app.refresh_all_at(1_499, now_s),
            RefreshAllOutcome::Debounced
        );
        assert_eq!(app.pages.len(), 2);
        assert_eq!(
            app.suggestions.iter().map(|s| s.track_id).collect::<Vec<_>>(),
            second_tracks
        );

        // Tap at +500 ms succeeds.
        assert!(matches!(
            app.refresh_all_at(1_500, now_s + 1),
            RefreshAllOutcome::Rotated { .. }
        ));
        assert_eq!(app.pages.len(), 3);

        // `◀ back` steps cleanly back to batch 2, then exact batch 1 (tracks & albums).
        assert!(app.step_page(-1));
        assert_eq!(
            app.suggestions.iter().map(|s| s.track_id).collect::<Vec<_>>(),
            second_tracks
        );
        assert!(app.step_page(-1));
        assert_eq!(
            app.suggestions.iter().map(|s| s.track_id).collect::<Vec<_>>(),
            first_tracks
        );
        assert_eq!(
            app.album_suggestions
                .iter()
                .map(|a| a.album_id)
                .collect::<Vec<_>>(),
            first_albums
        );
    }

    #[test]
    fn background_topup_never_yanks_active_screen_and_clears_on_next_refresh_all() {
        let mut app = build_refresh_test_app();
        let now_s = 1_760_000_000;
        let before_tracks: Vec<usize> = app.suggestions.iter().map(|s| s.track_id).collect();
        let before_albums: Vec<usize> = app.album_suggestions.iter().map(|a| a.album_id).collect();
        let before_pages = app.pages.len();

        let output = crate::providers::ProviderOutput {
            provider_id: "qobuz".into(),
            tracks: vec![qobuz::RemoteTrack {
                id: "fresh-tr-1".into(),
                title: "Fresh Discovery Track".into(),
                artist: "Fresh Artist".into(),
                artist_id: "fresh-ar-1".into(),
                album: "Fresh Album".into(),
                album_id: "fresh-al-1".into(),
                label: "Small Indie".into(),
                label_id: "lbl-fresh".into(),
                label_albums_count: 15,
                genre: "Indie Rock".into(),
                genre_id: 1,
                genre_path: vec![1],
                year: 2025,
                duration_s: 200,
                hires: false,
                cover: None,
                isrc: String::new(),
                performers: String::new(),
                composer: String::new(),
                artist_albums_count: 2,
                streamable: true,
                album_tracks_count: 10,
                album_release_type: "album".into(),
                album_product_type: "album".into(),
            }],
            albums: vec![qobuz::RemoteAlbum {
                id: "fresh-al-2".into(),
                title: "Fresh Unexpanded Album".into(),
                artist: "Fresh Artist 2".into(),
                artist_id: "fresh-ar-2".into(),
                label: "Small Indie".into(),
                label_id: "lbl-fresh".into(),
                label_albums_count: 15,
                genre: "Indie Rock".into(),
                genre_id: 1,
                genre_path: vec![1],
                year: 2025,
                release_date: "2025-03-01".into(),
                tracks_count: 9,
                hires: false,
                release_type: "album".into(),
                product_type: "album".into(),
                cover: None,
                upc: String::new(),
                artist_albums_count: 1,
            }],
            genre_parents: std::collections::HashMap::new(),
            signals: crate::providers::SavedProviderSignals::default(),
            extra_provider_signals: std::collections::BTreeMap::new(),
            notes: Vec::new(),
            cache_hits: 1,
            live_calls: 2,
        };

        app.apply_upstream_output(output, now_s);

        // Screen was NOT yanked!
        assert_eq!(
            app.suggestions.iter().map(|s| s.track_id).collect::<Vec<_>>(),
            before_tracks
        );
        assert_eq!(
            app.album_suggestions
                .iter()
                .map(|a| a.album_id)
                .collect::<Vec<_>>(),
            before_albums
        );
        assert_eq!(app.pages.len(), before_pages);
        // Quiet banner informs the user how many new discoveries await Refresh all.
        assert!(app.pending_discoveries >= 2);
        assert!(app
            .topup_banner
            .ends_with("new discoveries ready for your next Refresh all"));

        // Next Refresh all consumes them and clears the quiet banner.
        assert!(matches!(
            app.refresh_all_at(2_000, now_s + 10),
            RefreshAllOutcome::Rotated { .. }
        ));
        assert_eq!(app.pending_discoveries, 0);
        assert!(app.topup_banner.is_empty());
    }

    #[test]
    fn background_topup_populates_empty_screen_without_requiring_extra_click() {
        let mut app = build_refresh_test_app();
        app.suggestions.clear();
        app.album_suggestions.clear();
        app.pages.clear();
        let now_s = 1_760_000_000;
        let output = crate::providers::ProviderOutput {
            provider_id: "qobuz".into(),
            tracks: vec![qobuz::RemoteTrack {
                id: "empty-fill-tr-1".into(),
                title: "First Discovery".into(),
                artist: "Fresh Artist".into(),
                artist_id: "fresh-ar-99".into(),
                album: "Fresh LP".into(),
                album_id: "fresh-al-99".into(),
                label: "Small Indie".into(),
                label_id: "lbl-99".into(),
                label_albums_count: 10,
                genre: "Indie Rock".into(),
                genre_id: 1,
                genre_path: vec![1],
                year: 2025,
                duration_s: 200,
                hires: false,
                cover: None,
                isrc: String::new(),
                performers: String::new(),
                composer: String::new(),
                artist_albums_count: 2,
                streamable: true,
                album_tracks_count: 10,
                album_release_type: "album".into(),
                album_product_type: "album".into(),
            }],
            albums: Vec::new(),
            genre_parents: std::collections::HashMap::new(),
            signals: crate::providers::SavedProviderSignals::default(),
            extra_provider_signals: std::collections::BTreeMap::new(),
            notes: Vec::new(),
            cache_hits: 0,
            live_calls: 1,
        };
        app.apply_upstream_output(output, now_s);
        assert!(!app.suggestions.is_empty());
        assert!(!app.album_suggestions.is_empty());
        assert_eq!(app.pending_discoveries, 0);
        assert!(app.topup_banner.is_empty());
    }

    #[test]
    fn empty_seeds_do_not_burn_upstream_min_gap_timer() {
        let mut app = build_refresh_test_app();
        app.qobuz = Some(qobuz::Session {
            app_id: "app".into(),
            app_secret: "sec".into(),
            signing_secret: String::new(),
            token: "tok".into(),
            user_id: Some("u-test".into()),
            display_name: Some("Tester".into()),
            plan: None,
        });
        app.history.clear();
        app.library = qobuz::QobuzLibrary::default();
        let now_s = 1_760_000_000;
        assert!(!app.start_upstream_fetch(now_s));
        assert!(
            app.upstream_last_s.is_none() && app.upstream_last.is_none(),
            "failed empty-seed fetch must not burn UPSTREAM_MIN_GAP_S"
        );
    }

    fn fixture_groups(raw: &str) -> (String, RemoteGroups) {
        let v: serde_json::Value = serde_json::from_str(raw).unwrap();
        let query = v
            .get("query")
            .and_then(|q| q.as_str())
            .unwrap_or("")
            .to_string();
        let r = qobuz::SearchResults::from_json(&query, &v);
        let mut top = std::collections::HashMap::new();
        for (pos, m) in r.most_popular.iter().enumerate() {
            // Qobuz spells the group names in the plural here ("albums",
            // "tracks", "artists"); the singular is this app's own key.
            let kind = m.kind.to_lowercase();
            let kind = kind.trim_end_matches('s').to_string();
            top.insert((kind, m.id.clone()), pos);
        }
        let top_of = |kind: &str, id: &str| top.get(&(kind.to_string(), id.to_string())).copied();
        let groups = RemoteGroups {
            tracks: r
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| Candidate {
                    kind: Kind::Track,
                    id: t.id.clone(),
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    album: t.album.clone(),
                    album_id: t.album_id.clone(),
                    artist_id: t.artist_id.clone(),
                    label: t.label.clone(),
                    genre: t.genre.clone(),
                    year: t.year,
                    duration_s: t.duration_s,
                    hires: t.hires,
                    cover: t.cover.clone(),
                    in_library: false,
                    library_id: None,
                    plays: 0,
                    group_pos: Some(i),
                    top_pos: top_of("track", &t.id),
                })
                .collect(),
            albums: r
                .albums
                .iter()
                .enumerate()
                .map(|(i, a)| Candidate {
                    kind: Kind::Album,
                    id: a.id.clone(),
                    title: a.title.clone(),
                    artist: a.artist.clone(),
                    album: a.title.clone(),
                    album_id: a.id.clone(),
                    artist_id: a.artist_id.clone(),
                    label: a.label.clone(),
                    genre: a.genre.clone(),
                    year: a.year,
                    duration_s: 0,
                    hires: a.hires,
                    cover: a.cover.clone(),
                    in_library: false,
                    library_id: None,
                    plays: 0,
                    group_pos: Some(i),
                    top_pos: top_of("album", &a.id),
                })
                .collect(),
            artists: r
                .artists
                .iter()
                .enumerate()
                .map(|(i, a)| Candidate {
                    kind: Kind::Artist,
                    id: a.id.clone(),
                    title: a.name.clone(),
                    artist: a.name.clone(),
                    album: String::new(),
                    album_id: String::new(),
                    artist_id: a.id.clone(),
                    label: String::new(),
                    genre: String::new(),
                    year: 0,
                    duration_s: 0,
                    hires: false,
                    cover: a.cover.clone(),
                    in_library: false,
                    library_id: None,
                    plays: 0,
                    group_pos: Some(i),
                    top_pos: top_of("artist", &a.id),
                })
                .collect(),
            playlists: r
                .playlists
                .iter()
                .enumerate()
                .map(|(i, p)| Candidate {
                    kind: Kind::Playlist,
                    id: p.id.clone(),
                    title: p.title.clone(),
                    artist: p.owner.clone(),
                    album: String::new(),
                    album_id: String::new(),
                    artist_id: String::new(),
                    label: String::new(),
                    genre: String::new(),
                    year: 0,
                    duration_s: 0,
                    hires: false,
                    cover: p.cover.clone(),
                    in_library: false,
                    library_id: None,
                    plays: 0,
                    group_pos: Some(i),
                    top_pos: top_of("playlist", &p.id),
                })
                .collect(),
            stories: Vec::new(),
            top: r
                .most_popular
                .iter()
                .enumerate()
                .filter_map(|(pos, m)| {
                    let kind = match m.kind.to_lowercase().trim_end_matches('s') {
                        "track" => Kind::Track,
                        "album" => Kind::Album,
                        "artist" => Kind::Artist,
                        "playlist" => Kind::Playlist,
                        _ => return None,
                    };
                    Some(Candidate {
                        kind,
                        id: m.id.clone(),
                        title: m.title.clone(),
                        artist: m.subtitle.clone(),
                        top_pos: Some(pos),
                        ..Default::default()
                    })
                })
                .collect(),
        };
        (query, groups)
    }

    /// The captured replies, through the same ranker the screen runs: both
    /// spellings find the backslash album, "i/o" finds the 2023 album, and a
    /// performer is the top result for their own name.
    #[test]
    fn the_captured_search_replies_rank_the_way_the_person_asked() {
        for raw in [
            include_str!("../tests/fixtures/search_o_slash_i.json"),
            include_str!("../tests/fixtures/search_o_backslash_i.json"),
        ] {
            let (q, groups) = fixture_groups(raw);
            let page = resonance_search::rank(&q, &[], &groups);
            assert_eq!(
                page.top.map(|t| t.candidate.title),
                Some("o\\i".to_string()),
                "query {q}"
            );
        }
        let (q, groups) = fixture_groups(include_str!("../tests/fixtures/search_i_o.json"));
        let page = resonance_search::rank(&q, &[], &groups);
        assert_eq!(page.top.map(|t| t.candidate.title), Some("i/o".to_string()));
        let (q, groups) =
            fixture_groups(include_str!("../tests/fixtures/search_peter_gabriel.json"));
        let page = resonance_search::rank(&q, &[], &groups);
        assert_eq!(page.top.map(|t| t.candidate.kind), Some(Kind::Artist));
    }

    /// Run one egui pass over `draw` in a 600×200 window, with `events` as the
    /// input of that pass. The clock moves 1/60 s per pass, like a frame.
    fn egui_pass(
        ctx: &egui::Context,
        frame: u32,
        events: Vec<egui::Event>,
        draw: &mut dyn FnMut(&mut egui::Ui),
    ) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 200.0),
            )),
            time: Some(frame as f64 / 60.0),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| draw(ui));
        });
    }

    /// A left click at `at`, as three passes: move there, press, let go. Returns
    /// what `draw` reported on the pass the button came up: (row, ▶, ⋮).
    fn click_in_row_at(at: egui::Pos2) -> (bool, bool, bool) {
        let ctx = egui::Context::default();
        let mut row_clicked = false;
        let mut play_clicked = false;
        let mut menu_clicked = false;
        let mut draw = |ui: &mut egui::Ui| {
            // The track-row pattern: ▶ first, the words, ⋮ at the far end.
            let row = clickable_row(ui, "test-row", |ui| {
                ui.horizontal(|ui| {
                    let play = reserve_row_button(ui);
                    ui.label("Lantern Frequencies");
                    let menu = ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            reserve_row_button(ui)
                        })
                        .inner;
                    (play, menu)
                })
                .inner
            });
            let (play, menu) = row.inner;
            play_clicked = row_play_mark_at(ui, play, egui::Id::new("test-row"), Mark::Play, "Play this track");
            menu_clicked = row_menu_button_at(ui, menu).clicked();
            row_clicked = row.response.clicked();
        };
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        egui_pass(&ctx, 0, vec![], &mut draw);
        egui_pass(&ctx, 1, vec![egui::Event::PointerMoved(at)], &mut draw);
        // A pass with the pointer resting, as a hand does before it clicks: a
        // tooltip opened by the move is laid out (its first pass is a sizing
        // pass that can cover the pointer) before the button goes down.
        egui_pass(&ctx, 2, vec![], &mut draw);
        egui_pass(&ctx, 3, vec![press(true)], &mut draw);
        egui_pass(&ctx, 4, vec![press(false)], &mut draw);
        (row_clicked, play_clicked, menu_clicked)
    }

    /// The ▶ on a track row plays it, the ⋮ opens its menu, and the rest of the
    /// row opens the record. The row's own click target used to be registered
    /// after (so on top of) the ▶ button, so the button never saw its click
    /// and ▶ opened the album instead of playing.
    #[test]
    fn the_play_and_menu_buttons_in_a_result_row_get_their_own_clicks() {
        // The ▶ sits at the left edge (8-point margin, 28-point mark).
        let (row, play, menu) = click_in_row_at(egui::pos2(22.0, 22.0));
        assert!(play, "a click on ▶ reaches the ▶ button");
        assert!(!row && !menu, "a click on ▶ does not also open the record");
        // The ⋮ sits at the right edge of the 600-wide row (right-to-left).
        let (row, play, menu) = click_in_row_at(egui::pos2(575.0, 22.0));
        assert!(menu, "a click on ⋮ reaches the ⋮ button");
        assert!(!row && !play, "a click on ⋮ does not also open the record");
        // The title is the row's.
        let (row, play, menu) = click_in_row_at(egui::pos2(120.0, 22.0));
        assert!(row, "a click on the title opens the record");
        assert!(!play && !menu);
    }

    fn ranked(kind: Kind, title: &str) -> Ranked {
        Ranked {
            candidate: Candidate {
                kind,
                title: title.to_string(),
                ..Default::default()
            },
            quality: 1.0,
            score: 1.0,
        }
    }

    /// The results area never sits blank: while Qobuz is being asked it says
    /// so, when nothing matches it says that, and when a filter hides every row
    /// it says which filter and offers the way back.
    #[test]
    fn the_results_area_names_why_it_is_empty() {
        let empty = RankPage::default();
        assert_eq!(
            search_empty_state(&empty, None, true),
            Some(SearchEmpty::Searching)
        );
        assert_eq!(
            search_empty_state(&empty, None, false),
            Some(SearchEmpty::NoResults)
        );
        // A reply for an older query used to hide "Unable to find"; what counts
        // is only whether a request is still out.
        assert_eq!(
            search_empty_state(&empty, Some(Kind::Album), false),
            Some(SearchEmpty::NoResults)
        );

        let mut page = RankPage::default();
        page.tracks.push(ranked(Kind::Track, "Lantern Fish"));
        assert_eq!(search_empty_state(&page, None, false), None);
        assert_eq!(
            search_empty_state(&page, None, true),
            None,
            "rows already show"
        );
        assert_eq!(search_empty_state(&page, Some(Kind::Track), false), None);
        assert_eq!(
            search_empty_state(&page, Some(Kind::Artist), false),
            Some(SearchEmpty::FilteredOut(Kind::Artist))
        );
        assert_eq!(
            search_empty_state(&page, Some(Kind::Artist), true),
            Some(SearchEmpty::Searching),
            "the artists may still be on their way"
        );
    }

    /// The folded "Filters" row says how many filters are narrowing the page,
    /// so a closed row cannot hide that results are being left out.
    #[test]
    fn the_filters_row_counts_what_narrows_the_page() {
        assert_eq!(active_search_filters(Sort::Relevance, None, None), 0);
        assert_eq!(active_search_filters(Sort::ReleaseDate, None, None), 1);
        assert_eq!(
            active_search_filters(Sort::Relevance, Some(Kind::Album), None),
            1
        );
        assert_eq!(
            active_search_filters(Sort::MostStreamed, Some(Kind::Track), Some("Jazz")),
            3
        );
        assert_eq!(filters_header(0), "Filters");
        assert_eq!(filters_header(2), "Filters · 2 active");
    }

    /// The live status line: a request in flight, a failure, or the plain
    /// summary of the last reply.
    #[test]
    fn the_search_status_line_tells_busy_failed_and_done_apart() {
        assert_eq!(
            remote_status_tone("\"lantern\" — asking Qobuz…", true),
            SearchActivity::Busy
        );
        assert_eq!(
            remote_status_tone("\"lantern\" — catalog/search failed: 500", false),
            SearchActivity::Failed
        );
        assert_eq!(
            remote_status_tone("the search worker stopped — type again to retry", false),
            SearchActivity::Failed
        );
        assert_eq!(
            remote_status_tone("\"lantern\" — 5 tracks, 3 albums · page 0..5 of 5", false),
            SearchActivity::Info
        );
    }

    /// The remote artist's header line used to start with a stray "· " and
    /// kept an empty genre as "·  ·".
    #[test]
    fn the_remote_artist_line_joins_only_what_is_there() {
        assert_eq!(
            remote_artist_line("Ambient", 1),
            "Ambient · 1 release · not in your library yet"
        );
        assert_eq!(
            remote_artist_line("", 12),
            "12 releases · not in your library yet"
        );
        assert_eq!(remote_artist_line("", 0), "not in your library yet");
    }

    /// A release row leaves out a year or a track count Qobuz did not send.
    #[test]
    fn a_release_line_leaves_out_what_qobuz_did_not_send() {
        assert_eq!(
            release_line("Halcyon Bureau", 2021, 4),
            "Halcyon Bureau · 2021 · 4 tracks"
        );
        assert_eq!(
            release_line("Halcyon Bureau", 0, 1),
            "Halcyon Bureau · 1 track"
        );
        assert_eq!(release_line("", 2021, 0), "2021");
    }

    /// "Try again" on a remote page that failed: it goes back to loading and
    /// asks once; a page that is loading or did not fail is left alone.
    #[test]
    fn a_failed_remote_page_can_be_asked_again() {
        let mut album = RemoteAlbumPage {
            qobuz_id: "sa15".into(),
            error: "404 — no album sa15".into(),
            ..Default::default()
        };
        assert!(album.retry());
        assert!(album.loading && album.error.is_empty());
        assert!(!album.retry(), "already asking");

        let mut artist = RemoteArtistPage {
            qobuz_id: "910012".into(),
            error: "timed out".into(),
            ..Default::default()
        };
        assert!(artist.retry());
        assert!(artist.loading && artist.error.is_empty());
        let mut fine = RemoteArtistPage::default();
        assert!(!fine.retry(), "nothing failed");
    }

    // ── "Clear queue?" ──────────────────────────────────────────────────────

    /// Pressing "Clear play queue" only asks: the question opens and nothing is
    /// cleared until it is answered "Clear queue". An empty queue has nothing to
    /// clear, so its button is drawn disabled and a press there asks nothing.
    #[test]
    fn clear_play_queue_asks_first_and_an_empty_queue_asks_nothing() {
        let mut ask = QueueClearAsk::default();
        assert!(!ask.is_open());
        ask.press(7, false);
        assert!(ask.is_open(), "the press opens the question");

        let mut empty = QueueClearAsk::default();
        empty.press(0, false);
        assert!(!empty.is_open(), "nothing to clear, nothing to ask");
        assert!(queue_clear_enabled(1, false));
        assert!(!queue_clear_enabled(0, false));
    }

    /// A track played straight from a search result, a library row or a row
    /// menu plays without entering the queue, so the queue can be empty while
    /// the player bar still plays. "Clear play queue" stopped that play before
    /// it asked (`queue_clear` stops whatever plays, queue or not), so it stays
    /// enabled then, asks, and "Clear queue" still stops it; only with nothing
    /// queued and nothing playing is it disabled.
    #[test]
    fn an_empty_queue_with_a_track_still_playing_can_still_be_stopped() {
        assert!(queue_clear_enabled(0, true), "something plays: something to stop");
        assert!(queue_clear_enabled(3, false));
        assert!(!queue_clear_enabled(0, false), "nothing queued, nothing playing");

        let mut ask = QueueClearAsk::default();
        ask.press(0, true);
        assert!(ask.is_open(), "the press asks");
        assert!(ask.answer(QueueClearAnswer::Clear, 0, true), "Clear queue stops the play");

        ask.press(0, true);
        assert!(!ask.answer(QueueClearAnswer::Cancel, 0, true), "Cancel leaves it playing");

        ask.press(0, true);
        assert!(!ask.answer(QueueClearAnswer::Clear, 0, false), "it stopped some other way");

        assert_eq!(
            queue_clear_body(0),
            "Your queue is already empty; this will stop playback. The current track stays in the player bar, stopped."
        );
    }

    /// Cancel keeps the queue; "Clear queue" clears it; either answer puts the
    /// question away. A question still open when the queue was emptied some
    /// other way (a sign-out, say) clears nothing.
    #[test]
    fn only_clear_queue_answers_the_question_with_a_clear() {
        let mut ask = QueueClearAsk::default();
        ask.press(7, true);
        assert!(!ask.answer(QueueClearAnswer::Cancel, 7, true), "Cancel keeps the queue");
        assert!(!ask.is_open());

        ask.press(7, true);
        assert!(ask.answer(QueueClearAnswer::Clear, 7, true), "Clear queue clears it");
        assert!(!ask.is_open());

        ask.press(7, true);
        assert!(!ask.answer(QueueClearAnswer::Clear, 0, false), "already empty");
        assert!(!ask.is_open());

        // A question that is not open has nothing to answer.
        assert!(!ask.answer(QueueClearAnswer::Clear, 7, true));
    }

    /// The question's words: the original's title and button, and a body that
    /// says how much goes and what really happens to the track in the player
    /// bar (it stays there, stopped). The Clear button keeps its tooltip, and
    /// a disabled one says why first.
    #[test]
    fn the_clear_question_says_how_much_goes() {
        assert_eq!(QUEUE_CLEAR_TITLE, "Clear queue?");
        assert_eq!(QUEUE_CLEAR_CONFIRM, "Clear queue");
        assert_eq!(
            queue_clear_body(7),
            "This will take all 7 tracks out of your queue and stop playback. The current track stays in the player bar, stopped."
        );
        assert_eq!(
            queue_clear_body(1),
            "This will take the one track out of your queue and stop playback. The current track stays in the player bar, stopped."
        );
        assert_eq!(queue_clear_tooltip(true), "Clear queue? This will empty your queue and stop playback.");
        assert_eq!(
            queue_clear_tooltip(false),
            "Nothing to clear: the queue is already empty.\nClear queue? This will empty your queue and stop playback."
        );
    }

    /// Draw the open question over an 800×600 window and feed it `events`.
    /// The keys go through `take_queue_clear_keys` first, as the window's
    /// input hook sends them; the page beneath has a button of its own, so a
    /// focus that leaks out of the question has somewhere to go.
    fn clear_question_frame(ctx: &egui::Context, events: Vec<egui::Event>) -> QueueClearShown {
        let mut input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
            ..Default::default()
        };
        let keys = take_queue_clear_keys(&mut input);
        let mut shown = None;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("the page under the question");
                let _ = ui.button("a button under the question");
            });
            shown = Some(queue_clear_dialog(ctx, 7, &keys));
        });
        shown.expect("drawn")
    }

    /// A click on the question's "Clear queue" button answers Clear; a click on
    /// its Cancel, or on the dimmed window around it, answers Cancel; a click
    /// on the question's own text answers nothing.
    #[test]
    fn the_clear_question_answers_to_the_pointer() {
        let click = |at: egui::Pos2| {
            let ctx = egui::Context::default();
            clear_question_frame(&ctx, vec![]);
            clear_question_frame(&ctx, vec![egui::Event::PointerMoved(at)]);
            clear_question_frame(&ctx, vec![click_at(at, true)]);
            clear_question_frame(&ctx, vec![click_at(at, false)]).answer
        };
        let ctx = egui::Context::default();
        clear_question_frame(&ctx, vec![]);
        let first = clear_question_frame(&ctx, vec![]);
        assert!(first.dialog.contains(egui::pos2(400.0, 300.0)), "centred in the window");
        assert!(first.dialog.contains_rect(first.clear) && first.dialog.contains_rect(first.cancel));

        assert_eq!(click(first.clear.center()), Some(QueueClearAnswer::Clear));
        assert_eq!(click(first.cancel.center()), Some(QueueClearAnswer::Cancel));
        assert_eq!(click(egui::pos2(10.0, 10.0)), Some(QueueClearAnswer::Cancel), "outside");
        assert_eq!(click(first.dialog.left_top() + egui::vec2(12.0, 12.0)), None, "its own text");
    }

    /// Cancel is the default: it has the focus as soon as the question opens,
    /// so Enter cancels, and Esc cancels too. Enter clears only once the
    /// "Clear queue" button has the focus (Tab), and Tab stays inside the
    /// question.
    #[test]
    fn the_clear_question_defaults_to_cancel_on_the_keyboard() {
        let ctx = egui::Context::default();
        let first = clear_question_frame(&ctx, vec![]);
        assert_eq!(first.answer, None, "opening it answers nothing");
        assert!(first.cancel_focused, "Cancel has the focus");
        assert_eq!(
            clear_question_frame(&ctx, vec![key(egui::Key::Enter)]).answer,
            Some(QueueClearAnswer::Cancel)
        );

        let ctx = egui::Context::default();
        clear_question_frame(&ctx, vec![]);
        assert_eq!(
            clear_question_frame(&ctx, vec![key(egui::Key::Escape)]).answer,
            Some(QueueClearAnswer::Cancel)
        );

        let ctx = egui::Context::default();
        clear_question_frame(&ctx, vec![]);
        let tabbed = clear_question_frame(&ctx, vec![key(egui::Key::Tab)]);
        assert_eq!(tabbed.answer, None);
        assert!(tabbed.clear_focused, "Tab moves to Clear queue");
        assert_eq!(
            clear_question_frame(&ctx, vec![key(egui::Key::Enter)]).answer,
            Some(QueueClearAnswer::Clear)
        );

        // Tab past the last button comes back round to Cancel.
        let ctx = egui::Context::default();
        clear_question_frame(&ctx, vec![]);
        clear_question_frame(&ctx, vec![key(egui::Key::Tab)]);
        clear_question_frame(&ctx, vec![key(egui::Key::Tab)]);
        let back = clear_question_frame(&ctx, vec![]);
        assert!(back.cancel_focused, "the focus stays in the question");
        assert_eq!(back.answer, None);

        // Shift+Tab from Cancel goes round to Clear queue; the arrows pick a
        // side; and in no frame does the focus sit on the page beneath.
        let ctx = egui::Context::default();
        clear_question_frame(&ctx, vec![]);
        let shift_tab = egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        };
        for (events, on_clear) in [
            (vec![shift_tab.clone()], true),
            (vec![], true),
            (vec![shift_tab], false),
            (vec![key(egui::Key::ArrowRight)], true),
            (vec![key(egui::Key::ArrowDown)], true),
            (vec![key(egui::Key::ArrowLeft)], false),
            (vec![key(egui::Key::Tab)], true),
            (vec![key(egui::Key::Tab)], false),
            (vec![], false),
        ] {
            let shown = clear_question_frame(&ctx, events);
            assert_eq!(shown.answer, None);
            assert_eq!(
                (shown.cancel_focused, shown.clear_focused),
                (!on_clear, on_clear),
                "the focus is on exactly one of the question's buttons"
            );
        }
    }

    /// Settings › Templates "Delete" asks first, as "Clear play queue" does: a
    /// press opens "Delete template …?" and removes nothing; only its own
    /// Delete removes the template, and Cancel leaves the list as it was.
    #[test]
    fn deleting_a_template_asks_first_and_only_delete_removes_it() {
        let mut settings = Settings::default();
        let names = |s: &Settings| s.templates.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        let before = names(&settings);
        assert!(before.contains(&"Adventurous".to_string()));

        let mut ask = TemplateDeleteAsk::default();
        assert!(!ask.is_open());
        ask.press("Adventurous");
        assert_eq!(ask.asked(), Some("Adventurous"));
        assert_eq!(names(&settings), before, "a press alone removes nothing");

        assert_eq!(ask.answer(QueueClearAnswer::Cancel, &mut settings), None);
        assert!(!ask.is_open(), "Cancel puts the question away");
        assert_eq!(names(&settings), before, "Cancel keeps every template");

        ask.press("Adventurous");
        assert_eq!(
            ask.answer(QueueClearAnswer::Clear, &mut settings),
            Some("Adventurous".to_string())
        );
        assert!(!ask.is_open());
        assert!(settings.templates.iter().all(|t| t.name != "Adventurous"), "Delete removes it");
        assert_eq!(names(&settings).len(), before.len() - 1);
        assert_eq!(settings.active, "Balanced", "the one in use is not touched");

        // An answer with nothing asked, or about a template already gone,
        // removes nothing.
        assert_eq!(ask.answer(QueueClearAnswer::Clear, &mut settings), None);
        ask.press("Adventurous");
        assert_eq!(ask.answer(QueueClearAnswer::Clear, &mut settings), None);
        assert_eq!(names(&settings).len(), before.len() - 1);
    }

    /// The question names the template and says what goes; deleting the one
    /// in use says the settings themselves stay.
    #[test]
    fn the_template_delete_question_names_the_template() {
        assert_eq!(template_delete_title("Late-night"), "Delete template \"Late-night\"?");
        assert!(template_delete_body(false).contains("can't be brought back"));
        assert!(template_delete_body(true).contains("lose their name"));
    }

    /// The template question is drawn the way "Clear queue?" is: a click on
    /// its Delete answers Clear, a click on Cancel or outside answers Cancel,
    /// and Cancel holds the focus when it opens, so Enter cancels.
    #[test]
    fn the_template_delete_question_answers_like_the_clear_question() {
        let frame = |ctx: &egui::Context, events: Vec<egui::Event>| {
            let mut input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                ..Default::default()
            };
            let keys = take_queue_clear_keys(&mut input);
            let mut shown = None;
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = ui.button("a button under the question");
                });
                shown = Some(template_delete_dialog(ctx, "Adventurous", false, &keys));
            });
            shown.expect("drawn")
        };
        let click = |at: egui::Pos2| {
            let ctx = egui::Context::default();
            frame(&ctx, vec![]);
            frame(&ctx, vec![egui::Event::PointerMoved(at)]);
            frame(&ctx, vec![click_at(at, true)]);
            frame(&ctx, vec![click_at(at, false)]).answer
        };
        let ctx = egui::Context::default();
        frame(&ctx, vec![]);
        let first = frame(&ctx, vec![]);
        assert!(first.cancel_focused, "Cancel has the focus");
        assert_eq!(first.answer, None);
        assert_eq!(click(first.clear.center()), Some(QueueClearAnswer::Clear));
        assert_eq!(click(first.cancel.center()), Some(QueueClearAnswer::Cancel));
        assert_eq!(click(egui::pos2(10.0, 10.0)), Some(QueueClearAnswer::Cancel), "outside");
        assert_eq!(frame(&ctx, vec![key(egui::Key::Enter)]).answer, Some(QueueClearAnswer::Cancel));
    }

    #[test]
    fn metabrainz_trickle_respects_startup_grace_30min_cadence_toggle_and_fixture_isolation() {
        let t0 = 1_760_000_000u64;
        // Zero startup burst during the grace window.
        assert!(!should_metabrainz_trickle(true, true, false, true, false, 0, None, t0));
        assert!(!should_metabrainz_trickle(
            true,
            true,
            false,
            true,
            false,
            METABRAINZ_STARTUP_GRACE_S - 1,
            None,
            t0
        ));
        // Eligible once settled.
        assert!(should_metabrainz_trickle(
            true,
            true,
            false,
            true,
            false,
            METABRAINZ_STARTUP_GRACE_S,
            None,
            t0
        ));
        // Disabled under --fixture, when toggle is off, when signed out, or while in flight.
        assert!(!should_metabrainz_trickle(true, true, true, true, false, 120, None, t0));
        assert!(!should_metabrainz_trickle(false, true, false, true, false, 120, None, t0));
        assert!(!should_metabrainz_trickle(true, false, false, true, false, 120, None, t0));
        assert!(!should_metabrainz_trickle(true, true, false, true, true, 120, None, t0));
        // Enforces 30-minute periodic cadence after a trickle ran.
        assert!(!should_metabrainz_trickle(
            true,
            true,
            false,
            true,
            false,
            300,
            Some(t0),
            t0 + resonance_metabrainz::TRICKLE_INTERVAL_S - 1
        ));
        assert!(should_metabrainz_trickle(
            true,
            true,
            false,
            true,
            false,
            2_000,
            Some(t0),
            t0 + resonance_metabrainz::TRICKLE_INTERVAL_S
        ));
    }

    #[test]
    fn toggling_external_metadata_off_immediately_retracts_metabrainz_signals() {
        let mut app = build_refresh_test_app();
        assert!(app.settings.external_metadata, "must default ON");

        let mut mb_sigs = crate::providers::SavedProviderSignals::default();
        mb_sigs.labels.push(resonance_taste::LabelMetadata {
            label_key: "Polydor".into(),
            total_releases: None,
            parent_group: Some("Universal Music Group".into()),
            is_conglomerate: Some(true),
        });
        let mut lb_sigs = crate::providers::SavedProviderSignals::default();
        let first_artist_qid = app.cat.artists[0].qobuz_id.clone();
        lb_sigs.entity_tags.push(crate::providers::SavedEntityTags {
            target: crate::providers::SavedEntityRef::Artist {
                qid: first_artist_qid,
            },
            tags: vec![resonance_taste::WeightedTag {
                name: "krautrock".into(),
                weight: 1.0,
            }],
        });
        app.candidate_pool.provider_signals.insert(
            resonance_metabrainz::PROVIDER_MUSICBRAINZ.to_string(),
            mb_sigs,
        );
        app.candidate_pool.provider_signals.insert(
            resonance_metabrainz::PROVIDER_LISTENBRAINZ.to_string(),
            lb_sigs,
        );
        app.sync_recommender_signals();
        assert!(app
            .rec
            .signals
            .provider_names()
            .contains(&resonance_metabrainz::PROVIDER_MUSICBRAINZ));
        assert!(app
            .rec
            .signals
            .provider_names()
            .contains(&resonance_metabrainz::PROVIDER_LISTENBRAINZ));

        app.set_external_metadata(false);
        assert!(!app.settings.external_metadata);
        assert!(!app
            .rec
            .signals
            .provider_names()
            .contains(&resonance_metabrainz::PROVIDER_MUSICBRAINZ));
        assert!(!app
            .rec
            .signals
            .provider_names()
            .contains(&resonance_metabrainz::PROVIDER_LISTENBRAINZ));
        assert!(!app
            .candidate_pool
            .provider_signals
            .contains_key(resonance_metabrainz::PROVIDER_MUSICBRAINZ));
        assert!(!app
            .candidate_pool
            .provider_signals
            .contains_key(resonance_metabrainz::PROVIDER_LISTENBRAINZ));
        assert!(app.metabrainz_enriched_tracks.is_empty());
        assert!(app.candidate_pool.enriched_track_ids.is_empty());
    }

    #[test]
    fn metabrainz_only_extra_signals_sync_without_clobbering_qobuz_status_or_staleness() {
        let mut app = build_refresh_test_app();
        app.candidate_pool.updated_at_s = 10_000;
        app.upstream_status = "5 new tracks cached".to_string();

        let mut mb_sigs = crate::providers::SavedProviderSignals::default();
        mb_sigs.labels.push(resonance_taste::LabelMetadata {
            label_key: "Polydor".into(),
            total_releases: None,
            parent_group: Some("Universal Music Group".into()),
            is_conglomerate: Some(true),
        });
        let mut extra = std::collections::BTreeMap::new();
        extra.insert(
            resonance_metabrainz::PROVIDER_MUSICBRAINZ.to_string(),
            mb_sigs,
        );
        let output = crate::providers::ProviderOutput {
            provider_id: resonance_metabrainz::PROVIDER_LISTENBRAINZ.to_string(),
            tracks: Vec::new(),
            albums: Vec::new(),
            genre_parents: std::collections::HashMap::new(),
            signals: crate::providers::SavedProviderSignals::default(),
            extra_provider_signals: extra,
            notes: Vec::new(),
            cache_hits: 1,
            live_calls: 1,
        };

        app.apply_upstream_output(output, 50_000);

        // MusicBrainz-only extra signals must reach self.rec immediately.
        assert!(app
            .rec
            .signals
            .provider_names()
            .contains(&resonance_metabrainz::PROVIDER_MUSICBRAINZ));
        // Qobuz staleness timestamp & status must NOT be clobbered by MetaBrainz trickle.
        assert_eq!(app.candidate_pool.updated_at_s, 10_000);
        assert_eq!(app.upstream_status, "5 new tracks cached");
    }
}

/// A random, non-zero salt for the variety seed, or 0 under `--fixture` (whose
/// screenshots keep the fixed ranking). No `rand` dependency: the standard
/// library's randomly keyed hasher, mixed with the clock.
fn fresh_salt() -> u64 {
    if crate::fixture::is_active() {
        return 0;
    }
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    h.finish() | 1
}
