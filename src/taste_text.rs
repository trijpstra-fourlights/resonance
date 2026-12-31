//! Render the engine's structured reasons into the desktop's English.
//!
//! The core returns [`resonance_taste::Reason`]s; each UI owns its own wording.
//! These strings are the exact ones the desktop build printed before the engine
//! became shared, in the same order, so the cards read identically.

use resonance_taste::Reason;

fn format_provider(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "" => String::new(),
        "qobuz" => "Qobuz".to_string(),
        "listenbrainz" => "ListenBrainz".to_string(),
        "musicbrainz" => "MusicBrainz".to_string(),
        _ => trimmed.to_string(),
    }
}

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
        } => {
            let label = label.trim();
            if label.is_empty() {
                "independent label matching your taste".to_string()
            } else {
                match releases_count {
                    Some(1) => format!("small label {label} (1 release) matching your taste"),
                    Some(c) if *c > 1 => {
                        format!("small label {label} ({c} releases) matching your taste")
                    }
                    _ => format!("independent label {label} matching your taste"),
                }
            }
        }
        Reason::SharedCollaborator {
            name,
            role,
            via_artist,
        } => {
            let name = name.trim();
            let role = role.trim();
            let role = if role.is_empty() { "collaborator" } else { role };
            let via = via_artist.trim();
            if name.is_empty() {
                format!("shared {role} with artists you play")
            } else if via.is_empty() {
                format!("shared {role} {name}")
            } else {
                format!("shared {role} {name} (with {via})")
            }
        }
        Reason::BandConnection { member, via_artist } => {
            let member = member.trim();
            let via = via_artist.trim();
            match (member.is_empty(), via.is_empty()) {
                (true, true) => "band connection to an artist you play".to_string(),
                (true, false) => format!("band connection to {via}"),
                (false, true) => format!("band connection via {member}"),
                (false, false) => format!("band connection: {member} (from {via})"),
            }
        }
        Reason::CoListenedWith {
            via_artists,
            provider,
        } => {
            let names: Vec<&str> = via_artists
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            let prov = format_provider(provider);
            let prov_suffix = if prov.is_empty() {
                String::new()
            } else {
                format!(" ({prov})")
            };
            match names.as_slice() {
                [] => format!("fans of your artists also listen to this{prov_suffix}"),
                [a] => format!("fans of {a} also listen to this{prov_suffix}"),
                [a, b] => format!("fans of {a} and {b} also listen to this{prov_suffix}"),
                [a, b, c] => format!("fans of {a}, {b} and {c} also listen to this{prov_suffix}"),
                [a, b, rest @ ..] => format!(
                    "fans of {a}, {b} and {} more also listen to this{prov_suffix}",
                    rest.len()
                ),
            }
        }
        Reason::TagMatch { tags } => {
            let clean: Vec<&str> = tags
                .iter()
                .map(|t| t.trim())
                .filter(|t| !t.is_empty())
                .take(3)
                .collect();
            match clean.as_slice() {
                [] => "matches your subgenre tags".to_string(),
                [only] => format!("matches your tag: {only}"),
                many => format!("matches your tags: {}", many.join(", ")),
            }
        }
        Reason::EditorialPick {
            shelf,
            genre,
            provider,
        } => {
            let shelf = shelf.trim();
            let shelf = if shelf.is_empty() {
                "editorial pick"
            } else {
                shelf
            };
            let genre = genre.trim();
            let g = if genre.is_empty() {
                String::new()
            } else {
                format!(" ({genre})")
            };
            let prov = format_provider(provider);
            if prov.is_empty() {
                format!("{shelf}{g}")
            } else {
                format!("{shelf}{g} · {prov}")
            }
        }
    }
}

/// The first reason as the card shows it, or an empty line when there is none.
pub fn first_reason(reasons: &[Reason]) -> String {
    reasons.first().map(reason_text).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_rich_discovery_reasons_naturally() {
        assert_eq!(
            reason_text(&Reason::NicheLabel {
                label: "Upset The Rhythm".into(),
                releases_count: Some(25),
            }),
            "small label Upset The Rhythm (25 releases) matching your taste"
        );
        assert_eq!(
            reason_text(&Reason::NicheLabel {
                label: "Tiny Press".into(),
                releases_count: Some(1),
            }),
            "small label Tiny Press (1 release) matching your taste"
        );
        assert_eq!(
            reason_text(&Reason::NicheLabel {
                label: "Warp".into(),
                releases_count: None,
            }),
            "independent label Warp matching your taste"
        );
        assert_eq!(
            reason_text(&Reason::NicheLabel {
                label: "Warp".into(),
                releases_count: Some(0),
            }),
            "independent label Warp matching your taste"
        );

        assert_eq!(
            reason_text(&Reason::SharedCollaborator {
                name: "Conny Plank".into(),
                role: "producer".into(),
                via_artist: "Neu!".into(),
            }),
            "shared producer Conny Plank (with Neu!)"
        );
        assert_eq!(
            reason_text(&Reason::SharedCollaborator {
                name: "Brian Eno".into(),
                role: "".into(),
                via_artist: "".into(),
            }),
            "shared collaborator Brian Eno"
        );

        assert_eq!(
            reason_text(&Reason::BandConnection {
                member: "Alice Coltrane".into(),
                via_artist: "John Coltrane".into(),
            }),
            "band connection: Alice Coltrane (from John Coltrane)"
        );
        assert_eq!(
            reason_text(&Reason::BandConnection {
                member: "Thom Yorke".into(),
                via_artist: "".into(),
            }),
            "band connection via Thom Yorke"
        );

        assert_eq!(
            reason_text(&Reason::CoListenedWith {
                via_artists: vec!["Can".into(), "Neu!".into()],
                provider: "listenbrainz".into(),
            }),
            "fans of Can and Neu! also listen to this (ListenBrainz)"
        );
        assert_eq!(
            reason_text(&Reason::CoListenedWith {
                via_artists: vec!["Can".into()],
                provider: "qobuz".into(),
            }),
            "fans of Can also listen to this (Qobuz)"
        );
        assert_eq!(
            reason_text(&Reason::CoListenedWith {
                via_artists: vec![],
                provider: "qobuz".into(),
            }),
            "fans of your artists also listen to this (Qobuz)"
        );

        assert_eq!(
            reason_text(&Reason::TagMatch {
                tags: vec!["krautrock".into(), "motorik".into()],
            }),
            "matches your tags: krautrock, motorik"
        );
        assert_eq!(
            reason_text(&Reason::TagMatch {
                tags: vec!["dub-techno".into()],
            }),
            "matches your tag: dub-techno"
        );
        assert_eq!(
            reason_text(&Reason::TagMatch { tags: vec![] }),
            "matches your subgenre tags"
        );

        assert_eq!(
            reason_text(&Reason::EditorialPick {
                shelf: "Press Awards".into(),
                genre: "Jazz".into(),
                provider: "qobuz".into(),
            }),
            "Press Awards (Jazz) · Qobuz"
        );
        assert_eq!(
            reason_text(&Reason::EditorialPick {
                shelf: "Qobuzissims".into(),
                genre: "".into(),
                provider: "".into(),
            }),
            "Qobuzissims"
        );
    }
}
