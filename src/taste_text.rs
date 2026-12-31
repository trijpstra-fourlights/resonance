//! Render the engine's structured reasons into the desktop's English.
//!
//! The core returns [`resonance_taste::Reason`]s; each UI owns its own wording.
//! These strings are the exact ones the desktop build printed before the engine
//! became shared, in the same order, so the cards read identically.

use resonance_taste::Reason;

pub fn reason_text(reason: &Reason) -> String {
    match reason {
        // ── track shelf ─────────────────────────────────────────────────────
        Reason::UpstreamTrack => "new to you — from Qobuz, not in your library".to_string(),
        Reason::LabelReturning { label } => format!("label {label} you keep returning to"),
        Reason::ArtistPlayed { artist } => format!("artist you play ({artist})"),
        Reason::Era { decade } => format!("{decade} record"),
        Reason::GenreAffinity { genre, affinity } => {
            format!("you listen to {genre} (affinity {affinity:.2})")
        }
        Reason::OutsideUsual => "outside your usual listening".to_string(),
        Reason::PopularInCatalogue => {
            "popular in the catalogue — play something and this list re-ranks".to_string()
        }
        Reason::CatalogueRelease => {
            "a release in the catalogue — play something and this re-ranks".to_string()
        }
        Reason::StretchOutside => "outside your usual listening — a deliberate stretch".to_string(),
        Reason::StretchFromQobuzTrack => {
            "new to you — picked from a Qobuz record like the ones you play".to_string()
        }

        // ── album shelf ─────────────────────────────────────────────────────
        Reason::UpstreamRelease => {
            "new to you — a whole release from Qobuz, not in your library".to_string()
        }
        Reason::ReleaseLabelReturning { label } => {
            format!("label {label} you keep returning to")
        }
        Reason::ReleaseArtistPlayed { artist } => format!("an artist you play ({artist})"),
        Reason::ReleaseEra { decade } => format!("a {decade} release"),
        Reason::ReleaseGenreAffinity { genre, affinity } => {
            format!("you listen to {genre} (affinity {affinity:.2})")
        }
        Reason::ReleaseTracksToExplore { count } => format!("{count} tracks to explore"),
        Reason::LessLikeWavedAway => "less like the release you waved away".to_string(),
        Reason::StretchFromQobuzRelease => {
            "new to you — a whole release picked from a Qobuz record like the ones you play"
                .to_string()
        }

        // ── the collapsing shelf ────────────────────────────────────────────
        Reason::WholeReleaseOfTrack => {
            "new to you — the whole release this track came from".to_string()
        }

        // ── multi-signal / provider-agnostic reasons ────────────────────────
        Reason::NicheLabel {
            label,
            releases_count,
        } => match releases_count {
            Some(c) => format!("small label {label} ({c} releases) matching your taste"),
            None => format!("independent label {label} matching your taste"),
        },
        Reason::SharedCollaborator {
            name,
            role,
            via_artist,
        } => {
            if via_artist.is_empty() {
                format!("{role} {name}")
            } else {
                format!("{role} {name} (from {via_artist})")
            }
        }
        Reason::BandConnection { member, via_artist } => {
            if via_artist.is_empty() {
                format!("band connection via {member}")
            } else {
                format!("{member} (from {via_artist})")
            }
        }
        Reason::CoListenedWith {
            via_artists,
            provider,
        } => {
            let names = via_artists.join(", ");
            if provider.is_empty() {
                format!("co-listened with {names}")
            } else {
                format!("co-listened with {names} ({provider})")
            }
        }
        Reason::TagMatch { tags } => format!("matching tags: {}", tags.join(", ")),
        Reason::EditorialPick {
            shelf,
            genre,
            provider,
        } => {
            let g = if genre.is_empty() {
                String::new()
            } else {
                format!(" ({genre})")
            };
            if provider.is_empty() {
                format!("{shelf}{g}")
            } else {
                format!("{shelf}{g} · {provider}")
            }
        }
    }
}

/// The first reason as the card shows it, or an empty line when there is none.
pub fn first_reason(reasons: &[Reason]) -> String {
    reasons.first().map(reason_text).unwrap_or_default()
}
