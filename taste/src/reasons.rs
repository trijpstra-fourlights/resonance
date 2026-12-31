//! Why the engine put a track or a release in front of the person.
//!
//! The core returns these as data; each UI renders its own wording. The desktop
//! app's English strings live in `src/taste_text.rs`, and the phone maps them to
//! the strings its own screens have always carried.

use serde::{Deserialize, Serialize};

/// One reason a suggestion was made. The order the engine pushes them in is the
/// order the card should show them: the most interesting reason first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reason {
    // ── track shelf ─────────────────────────────────────────────────────────
    /// The record was pulled in from an upstream Qobuz source, not the library.
    UpstreamTrack,
    /// A label the person keeps returning to.
    LabelReturning { label: String },
    /// An artist the person plays.
    ArtistPlayed { artist: String },
    /// A record from a decade the person listens to.
    Era { decade: u16 },
    /// A genre affinity, with the profile's own weight on it.
    GenreAffinity { genre: String, affinity: f32 },
    /// Nothing in the profile touched the record.
    OutsideUsual,
    /// Cold start: the catalogue's own popularity.
    PopularInCatalogue,
    /// Cold start on the album shelf: a release the catalogue carries.
    CatalogueRelease,
    /// Track-shelf stretch: a deliberate step outside the person's listening.
    StretchOutside,
    /// Track-shelf stretch drawn from a Qobuz record like the ones they play.
    StretchFromQobuzTrack,

    // ── album shelf ─────────────────────────────────────────────────────────
    /// A whole release Qobuz suggested, not in the library.
    UpstreamRelease,
    /// A label the person keeps returning to (album wording).
    ReleaseLabelReturning { label: String },
    /// An artist the person plays (album wording).
    ReleaseArtistPlayed { artist: String },
    /// A release from a decade the person listens to.
    ReleaseEra { decade: u16 },
    /// A genre affinity for a whole release.
    ReleaseGenreAffinity { genre: String, affinity: f32 },
    /// How many tracks the release holds, when it is more than one.
    ReleaseTracksToExplore { count: u32 },
    /// The artist or genre of a release the person waved off the wheel.
    LessLikeWavedAway,
    /// Album-shelf stretch drawn from a Qobuz release.
    StretchFromQobuzRelease,

    // ── the collapsing track shelf (FFI / phone) ─────────────────────────────
    /// A new-discovery track offered as the whole release it came from.
    WholeReleaseOfTrack,

    // ── provider-agnostic multi-signal reasons ───────────────────────────────
    /// A small or independent label matching the listener's taste.
    NicheLabel {
        label: String,
        #[serde(default)]
        releases_count: Option<u32>,
    },
    /// Shared producer, engineer, composer, or collaborator with an artist the listener plays.
    SharedCollaborator {
        name: String,
        role: String,
        via_artist: String,
    },
    /// Band member or side-project connection to an artist the listener plays.
    BandConnection {
        member: String,
        via_artist: String,
    },
    /// Endorsed by co-listening or similar-artist signals from one or more providers.
    CoListenedWith {
        via_artists: Vec<String>,
        provider: String,
    },
    /// Matched fine-grained subgenre or community tags.
    TagMatch { tags: Vec<String> },
    /// Featured on an editorial shelf matching the listener's taste.
    EditorialPick {
        shelf: String,
        genre: String,
        provider: String,
    },
}

impl Reason {
    /// True for the two stretch reasons. The phone and the desktop both use this
    /// to avoid printing the word "stretch" on a record the person already plays.
    pub fn is_stretch(&self) -> bool {
        matches!(
            self,
            Reason::StretchOutside | Reason::StretchFromQobuzTrack | Reason::StretchFromQobuzRelease
        )
    }
}
