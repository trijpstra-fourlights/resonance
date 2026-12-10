//! The pure catalogue model the engine scores over.
//!
//! These types carry no IO and no Qobuz knowledge. The desktop app converts its
//! signed-in Qobuz library into them (`catalog::Catalog::from_qobuz`, which
//! lives in the app because that conversion talks to Qobuz), and the phone sends
//! the same shape across the FFI. The album-kind rules (`Album::is_ep`, …) are
//! the ones that decide what may appear on the album shelf; they were read out
//! of Qobuz's own `release_type` / `product_type` / `tracks_count` fields and are
//! kept here so both apps apply them identically.

use serde::{Deserialize, Serialize};

/// One recording.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: usize,
    /// The real Qobuz track id (`favorite/create`, `track/getFileUrl`, …).
    pub qobuz_id: String,
    pub title: String,
    pub artist_id: usize,
    pub album_id: usize,
    pub genre: String,
    pub parent_genre: String,
    pub label: String,
    pub year: u16,
    pub duration_s: u32,
    pub hires: bool,
    /// catalogue-wide popularity, the tie-break the original gets from the server
    pub plays: u32,
    /// The cover Qobuz serves for this record, if it carries one.
    pub cover: Option<String>,
    /// True when the record came from the account's own Qobuz library; `false`
    /// when it was pulled in from an *upstream* Qobuz source (`album/suggest`)
    /// as a candidate. An upstream record is music the person does not already
    /// hold, so the suggestion engine can treat it as novel by construction.
    pub in_library: bool,
}

/// One release.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Album {
    pub id: usize,
    pub qobuz_id: String,
    pub title: String,
    pub artist_id: usize,
    pub genre: String,
    pub parent_genre: String,
    pub label: String,
    pub year: u16,
    pub hires: bool,
    /// The catalogue indices of the release's tracks this app holds.
    pub track_ids: Vec<usize>,
    pub plays: u32,
    /// `popularity` — the album ranking column the original's own `album` table
    /// carries (classes3.dex DDL @0x7f965e). Read out of the APK this session.
    pub popularity: f64,
    pub cover: Option<String>,
    /// How many tracks the *release* holds, as Qobuz reports it on the album
    /// object (`tracks_count`). This is not `track_ids.len()`, which is only
    /// how many of those tracks this app happens to have loaded — the account
    /// may hold one track of a twelve-track record. 0 when no count came back.
    pub tracks_count: u32,
    /// Qobuz's own `release_type` for this release: `album`, `single`, `epmini`, …
    /// Qobuz calls all of them "releases", so this is what separates a single
    /// from an album. Empty when the reply did not say.
    pub release_type: String,
    /// Qobuz's own `product_type` for this release: `album` or `single`. This is
    /// the field the original app's own two buckets are built from —
    /// `release_type_albums` ("Albums") beside `release_type_ep_single`
    /// ("EPs & Singles"), read out of the APK's resources — so it is the one
    /// that decides which shelf a release belongs on. Empty when the reply did
    /// not say (the account's own saved albums are the usual case: Qobuz sends
    /// `favorite/getUserFavorites` without it).
    pub product_type: String,
}

impl Album {
    /// The release's real size: Qobuz's own count when it gave one, otherwise
    /// the number of its tracks this app holds. Never smaller than what is
    /// here, since a track the app holds is on the release by definition.
    pub fn size(&self) -> u32 {
        self.tracks_count.max(self.track_ids.len() as u32)
    }

    /// True when this release is a **single or an EP** — the bucket the original
    /// app keeps beside its albums (`release_type_ep_single` = "EPs & Singles",
    /// read out of the APK's own string resources). Decided from Qobuz's own
    /// metadata first, because counting the tracks this app holds is exactly the
    /// mistake that made whole albums look like singles:
    ///
    /// * `product_type = "single"` is a single — it is Qobuz's own product kind
    ///   and the field the original's two buckets are actually built from;
    /// * `release_type = "single" | "ep" | "epmini"` is one too, in Qobuz's finer
    ///   vocabulary (a five-track `epmini` is an EP, and the original files EPs
    ///   with singles);
    /// * with **no** kind at all, only Qobuz's own size of the *release* decides,
    ///   and only an exact **1** makes a single. A size Qobuz never gave (0) is
    ///   never treated as one. The number of tracks this app happens to hold is
    ///   never consulted here.
    pub fn is_single_or_ep(&self) -> bool {
        if self.product_type.trim().eq_ignore_ascii_case("single") {
            return true;
        }
        match self.release_type.trim().to_ascii_lowercase().as_str() {
            "single" | "ep" | "epmini" => true,
            "" | "unknown" => self.tracks_count == 1,
            _ => false,
        }
    }

    /// True when this release may be offered on the **album** shelf. Decided
    /// entirely from Qobuz's own description of the release, never from how many
    /// of its tracks this app happens to hold — the person asked for it in
    /// exactly those terms: *"albums that only have a single track should be
    /// included … it's about having actual released albums suggested only, not
    /// singles"*.
    ///
    /// * a single or an EP is never offered (`is_single_or_ep`);
    /// * a release Qobuz **names** a kind for, and that is not a single or an EP,
    ///   is offered — including a genuine album that carries one track;
    /// * a release Qobuz has **not** described at all is offered only when its
    ///   own size says it is more than a single. A release whose size Qobuz never
    ///   gave is held back rather than guessed at. That guess is what put cards
    ///   reading "1 track" on this shelf: the radio half of the suggestion engine
    ///   answers with tracks whose nested album carries no `release_type` and no
    ///   `tracks_count` at all (measured live, 2026-11-10 — see the file
    ///   `checks/deep19/live_radio.json`), so every one of those releases had
    ///   both "no kind" and "one loaded track".
    pub fn is_released_album(&self) -> bool {
        if self.is_single_or_ep() {
            return false;
        }
        let rt = self.release_type.trim().to_ascii_lowercase();
        if (!rt.is_empty() && rt != "unknown") || !self.product_type.trim().is_empty() {
            return true;
        }
        self.tracks_count > 1
    }

    /// True when Qobuz's own `release_type` calls this an **EP** — `ep` or
    /// `epmini` in Qobuz's finer vocabulary. Qobuz files EPs with singles in its
    /// own two buckets ("EPs & Singles"), so this is what keeps an EP apart from
    /// a single: a person may ask for EPs on the album shelf (`Tuning::
    /// include_eps_in_albums`) without the shelf filling with one-track singles.
    /// Never decided from the number of tracks loaded here.
    pub fn is_ep(&self) -> bool {
        matches!(
            self.release_type.trim().to_ascii_lowercase().as_str(),
            "ep" | "epmini"
        )
    }

    /// True when this release may be offered on the **album** shelf, given
    /// whether EPs are wanted there: a released album always
    /// (`is_released_album`), an EP only when asked for, a single never.
    pub fn offers_on_album_shelf(&self, include_eps: bool) -> bool {
        self.is_released_album() || (include_eps && self.is_ep())
    }

    /// Qobuz's size for this release, or `None` when Qobuz never gave one. The
    /// number of tracks this app happens to hold is not a size: it is never
    /// reported as one.
    pub fn known_size(&self) -> Option<u32> {
        if self.tracks_count == 0 {
            None
        } else {
            Some(self.tracks_count.max(self.track_ids.len() as u32))
        }
    }

    /// The word to show beside the release: `single`, `EP`, `album`, … from
    /// Qobuz's own `release_type`, its `product_type` and, only when Qobuz said
    /// nothing at all, whether it really is a one-track release. Never claims
    /// `single` from a missing count.
    pub fn kind_label(&self) -> &'static str {
        match self.release_type.trim().to_ascii_lowercase().as_str() {
            "single" => "single",
            "ep" | "epmini" => "EP",
            "compilation" => "compilation",
            "live" => "live",
            "soundtrack" => "soundtrack",
            _ if self.is_single_or_ep() => "single",
            _ => "album",
        }
    }
}

/// One artist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Artist {
    pub id: usize,
    pub qobuz_id: String,
    pub name: String,
    pub main_genre: String,
    pub plays: u32,
    pub cover: Option<String>,
}

/// What the engine needs from a catalogue. Both apps implement this over their
/// own catalogue type, so the desktop app keeps its playlists and genre chips
/// and the phone keeps its own model without copying the engine's data.
pub trait Catalogue {
    fn tracks(&self) -> &[Track];
    fn albums(&self) -> &[Album];
    fn artists(&self) -> &[Artist];

    /// The name shown for an artist index, or an em dash when the id is unknown.
    fn artist_name(&self, id: usize) -> &str {
        self.artists().get(id).map(|a| a.name.as_str()).unwrap_or("—")
    }
}

/// A self-contained catalogue: what the FFI sends and what the engine's tests
/// build. The apps use their own catalogue types and implement [`Catalogue`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
}

impl Catalogue for Catalog {
    fn tracks(&self) -> &[Track] {
        &self.tracks
    }
    fn albums(&self) -> &[Album] {
        &self.albums
    }
    fn artists(&self) -> &[Artist] {
        &self.artists
    }
}
