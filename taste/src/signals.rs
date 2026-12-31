//! Provider-agnostic signal contract for `resonance-taste`.
//!
//! `resonance-taste` has zero knowledge of Qobuz, MusicBrainz, ListenBrainz, or
//! any other external service. Every data source — whether a streaming catalog,
//! a community metadata graph, or a downstream `:taste` AAR consumer's own
//! backend — emits the same [`SignalContribution`] records keyed by an opaque
//! `provider` string. Multiple providers merge cleanly in [`SignalStore`],
//! corroborate shared candidates, and retract cleanly when removed.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::model::Catalogue;

// ── Constants (all this rebuild's own choices, estimated; see mechanics.json) ─

/// Multiplicative dampening factor applied to major conglomerates, their
/// regional imprints, and bulk aggregators/distributors in
/// [`label_specificity`]. An independent label receives `1.0`.
pub const CONGLOMERATE_DAMPING: f32 = 0.25;

/// Reference release count in `1 / (1 + ln(1 + albums_count / LABEL_SPECIFICITY_PIVOT))`.
/// Labels around or below ~30 releases stay near maximum specificity; catalogs
/// in the thousands decay smoothly.
pub const LABEL_SPECIFICITY_PIVOT: f32 = 30.0;

/// Neutral release-count prior when no provider reports `total_releases` for
/// an independent label.
pub const DEFAULT_LABEL_RELEASES: u32 = 150;

/// Assumed release-count prior when no provider reports `total_releases` for a
/// known conglomerate imprint.
pub const DEFAULT_CONGLOMERATE_RELEASES: u32 = 5_000;

/// Maximum number of impression entries retained per entity map (tracks,
/// albums, artists) after pruning.
pub const IMPRESSIONS_CAP: usize = 2_000;

/// Maximum impression age retained (14 days, in seconds).
pub const IMPRESSIONS_MAX_AGE_S: u64 = 14 * 86_400;

/// E-folding decay for impression fatigue (5 days).
pub const IMPRESSION_DECAY_DAYS: u64 = 5;

/// Maximum penalty subtracted for a track or album shown just now.
pub const SHOWN_RECENTLY_PENALTY: f32 = 0.45;

/// Share of [`SHOWN_RECENTLY_PENALTY`] applied at the artist level so showing
/// one track by an artist softly cools other tracks by that artist.
pub const SHOWN_ARTIST_PENALTY_SHARE: f32 = 0.45;

/// Relative weight of an already-expanded saved album in [`LibrarySignals`].
/// Unexpanded saved albums (0 loaded tracks) get `1.0` × seed weight.
pub const LIBRARY_EXPANDED_ALBUM_BOOST: f64 = 0.35;

/// Relative weight per playlist membership count (`weight * (1 + ln(count))`).
pub const LIBRARY_PLAYLIST_WEIGHT: f64 = 0.25;

// ── Wire / FFI-friendly signal records ───────────────────────────────────────

/// An entity inside a [`Catalogue`], referenced by its catalogue index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EntityTarget {
    Track { id: usize },
    Album { id: usize },
    Artist { id: usize },
}

/// Catalog size and corporate-parent metadata for a record label.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LabelMetadata {
    /// Label name, matched case-insensitively against `Track::label` / `Album::label`.
    pub label_key: String,
    /// Total releases on this label in the provider's catalog, if known.
    #[serde(default)]
    pub total_releases: Option<u32>,
    /// Parent corporate group or umbrella label, if known (e.g. `"Universal Music Group"`).
    #[serde(default)]
    pub parent_group: Option<String>,
    /// Explicit conglomerate flag supplied by a provider (overrides name heuristics when set).
    #[serde(default)]
    pub is_conglomerate: Option<bool>,
}

/// One weighted folksonomy tag, subgenre, or mood.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeightedTag {
    pub name: String,
    /// Relative strength (positive; normalised per entity during compilation).
    pub weight: f32,
}

/// Fine-grained tags attached to a track, album, or artist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntityTags {
    pub target: EntityTarget,
    pub tags: Vec<WeightedTag>,
}

/// Role of a person or group linked to an entity via [`CreditLink`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CreditRole {
    Producer,
    Engineer,
    Composer,
    BandMember,
    Founder,
    Collaborator,
    Other { role: String },
}

impl CreditRole {
    /// Human-readable role label used in structured [`crate::Reason`] payloads.
    pub fn label(&self) -> &str {
        match self {
            CreditRole::Producer => "producer",
            CreditRole::Engineer => "engineer",
            CreditRole::Composer => "composer",
            CreditRole::BandMember => "band member",
            CreditRole::Founder => "founder",
            CreditRole::Collaborator => "collaborator",
            CreditRole::Other { role } => role.as_str(),
        }
    }

    /// Relative scoring strength of this role.
    pub fn weight(&self) -> f32 {
        match self {
            CreditRole::BandMember | CreditRole::Founder => 1.0,
            CreditRole::Producer => 0.90,
            CreditRole::Composer => 0.85,
            CreditRole::Collaborator => 0.80,
            CreditRole::Engineer | CreditRole::Other { .. } => 0.60,
        }
    }

    /// True for band-membership / side-project roles that produce `BandConnection`.
    pub fn is_band_relation(&self) -> bool {
        matches!(self, CreditRole::BandMember | CreditRole::Founder)
    }
}

/// A producer, engineer, composer, band-member, or collaborator credit attached
/// to a track, album, or artist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CreditLink {
    pub target: EntityTarget,
    pub person_name: String,
    pub role: CreditRole,
    /// Optional artist name through which this person connects to the listener's taste.
    #[serde(default)]
    pub via_artist_name: Option<String>,
}

/// Kind of similarity edge between a seed entity and a candidate entity.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SimilarityKind {
    CoListen,
    SimilarArtist,
    RelatedGraph,
    Custom { name: String },
}

/// A directed similarity endorsement from a listener seed to a candidate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SimilarityEdge {
    pub seed: EntityTarget,
    pub candidate: EntityTarget,
    /// Endorsement strength in `(0, 1]` (clamped internally to `[0, 1]`).
    pub weight: f32,
    pub kind: SimilarityKind,
}

/// Provenance metadata recording which provider and channel surfaced a candidate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CandidateProvenance {
    pub target: EntityTarget,
    /// Opaque channel identifier (e.g. `"label_roster"`, `"similar_artist"`,
    /// `"album_suggest"`, `"radio"`, `"editorial"`, `"co_listen"`).
    pub channel: String,
    /// Optional editorial shelf title (e.g. `"Press Awards"`).
    #[serde(default)]
    pub editorial_shelf: Option<String>,
}

/// One provider's complete, self-contained signal contribution.
///
/// Keyed by an opaque `provider` string (e.g. `"qobuz"`, `"musicbrainz"`,
/// `"listenbrainz"`, or a custom consumer source). Replacing or removing a
/// provider's contribution cleanly updates or retracts all of its signals.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SignalContribution {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub labels: Vec<LabelMetadata>,
    #[serde(default)]
    pub entity_tags: Vec<EntityTags>,
    #[serde(default)]
    pub credits: Vec<CreditLink>,
    #[serde(default)]
    pub similarity_edges: Vec<SimilarityEdge>,
    #[serde(default)]
    pub provenance: Vec<CandidateProvenance>,
}

/// Library-level taste signals beyond loaded tracks: saved albums (including
/// unexpanded albums with 0 loaded tracks), followed artists (including those
/// with 0 loaded tracks), and playlist membership counts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LibrarySignals {
    /// Catalogue album indices of saved/favourited albums.
    #[serde(default)]
    pub saved_album_ids: Vec<usize>,
    /// Catalogue artist indices of followed/favourited artists.
    #[serde(default)]
    pub followed_artist_ids: Vec<usize>,
    /// `(track_id, count)` pairs giving how many user playlists contain each track.
    #[serde(default)]
    pub playlist_track_counts: Vec<(usize, u32)>,
}

/// Recently shown impressions (ages in seconds, pre-computed by the caller so
/// the crate remains clock-free). Used for impression fatigue and rotation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Impressions {
    /// `track_id -> age_s` since last shown.
    #[serde(default)]
    pub track_last_shown_age_s: HashMap<usize, u64>,
    /// `album_id -> age_s` since last shown.
    #[serde(default)]
    pub album_last_shown_age_s: HashMap<usize, u64>,
    /// `artist_id -> age_s` since last shown.
    #[serde(default)]
    pub artist_last_shown_age_s: HashMap<usize, u64>,
}

fn prune_age_map(map: &HashMap<usize, u64>) -> HashMap<usize, u64> {
    let mut entries: Vec<(usize, u64)> = map
        .iter()
        .filter(|(_, &age)| age <= IMPRESSIONS_MAX_AGE_S)
        .map(|(&id, &age)| (id, age))
        .collect();
    if entries.len() > IMPRESSIONS_CAP {
        // Keep the youngest entries; tie-break by id for determinism.
        entries.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        entries.truncate(IMPRESSIONS_CAP);
    }
    entries.into_iter().collect()
}

fn impression_decay(age_s: u64) -> f32 {
    if age_s > IMPRESSIONS_MAX_AGE_S {
        return 0.0;
    }
    let decay = (IMPRESSION_DECAY_DAYS * 86_400) as f64;
    (-(age_s as f64) / decay).exp() as f32
}

impl Impressions {
    pub fn is_empty(&self) -> bool {
        self.track_last_shown_age_s.is_empty()
            && self.album_last_shown_age_s.is_empty()
            && self.artist_last_shown_age_s.is_empty()
    }

    /// Return a copy bounded to [`IMPRESSIONS_MAX_AGE_S`] (14 days) and
    /// [`IMPRESSIONS_CAP`] (2,000 entries per map, keeping the newest).
    pub fn pruned(&self) -> Impressions {
        Impressions {
            track_last_shown_age_s: prune_age_map(&self.track_last_shown_age_s),
            album_last_shown_age_s: prune_age_map(&self.album_last_shown_age_s),
            artist_last_shown_age_s: prune_age_map(&self.artist_last_shown_age_s),
        }
    }

    /// Impression fatigue penalty for a track candidate.
    pub fn track_penalty(&self, track_id: usize, album_id: usize, artist_id: usize) -> f32 {
        let track_f = self
            .track_last_shown_age_s
            .get(&track_id)
            .copied()
            .map(impression_decay)
            .unwrap_or(0.0);
        let album_f = self
            .album_last_shown_age_s
            .get(&album_id)
            .copied()
            .map(|age| impression_decay(age) * 0.6)
            .unwrap_or(0.0);
        let artist_f = self
            .artist_last_shown_age_s
            .get(&artist_id)
            .copied()
            .map(|age| impression_decay(age) * SHOWN_ARTIST_PENALTY_SHARE)
            .unwrap_or(0.0);
        SHOWN_RECENTLY_PENALTY * track_f.max(album_f).max(artist_f)
    }

    /// Impression fatigue penalty for an album candidate.
    pub fn album_penalty(&self, album_id: usize, artist_id: usize) -> f32 {
        let album_f = self
            .album_last_shown_age_s
            .get(&album_id)
            .copied()
            .map(impression_decay)
            .unwrap_or(0.0);
        let artist_f = self
            .artist_last_shown_age_s
            .get(&artist_id)
            .copied()
            .map(|age| impression_decay(age) * SHOWN_ARTIST_PENALTY_SHARE)
            .unwrap_or(0.0);
        SHOWN_RECENTLY_PENALTY * album_f.max(artist_f)
    }

    /// Least-recently-shown sort key (larger age = shown longer ago = preferred
    /// first if a tiny pool forces graceful degradation).
    pub(crate) fn track_age_or_max(&self, track_id: usize) -> u64 {
        self.track_last_shown_age_s
            .get(&track_id)
            .copied()
            .unwrap_or(u64::MAX)
    }

    pub(crate) fn album_age_or_max(&self, album_id: usize) -> u64 {
        self.album_last_shown_age_s
            .get(&album_id)
            .copied()
            .unwrap_or(u64::MAX)
    }
}

// ── Multi-provider signal store ──────────────────────────────────────────────

/// Container holding per-provider [`SignalContribution`]s.
///
/// Uses a `BTreeMap` keyed by provider id so iteration and compilation are
/// strictly deterministic across runs and platforms.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SignalStore {
    providers: BTreeMap<String, SignalContribution>,
}

impl SignalStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace all signals from `provider`.
    pub fn set_provider(&mut self, provider: impl Into<String>, mut contribution: SignalContribution) {
        let key = provider.into();
        if !key.is_empty() {
            contribution.provider = key.clone();
        }
        self.providers.insert(key, contribution);
    }

    /// Remove all signals previously supplied by `provider`.
    pub fn remove_provider(&mut self, provider: &str) -> Option<SignalContribution> {
        self.providers.remove(provider)
    }

    /// Remove all providers' signals.
    pub fn clear(&mut self) {
        self.providers.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }

    pub fn provider_names(&self) -> Vec<&str> {
        self.providers.keys().map(|s| s.as_str()).collect()
    }

    pub fn contributions(&self) -> impl Iterator<Item = (&str, &SignalContribution)> {
        self.providers.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Compile all provider contributions into fast lookup tables for scoring.
    pub(crate) fn compile(&self) -> CompiledSignals {
        CompiledSignals::from_store(self)
    }
}

// ── Label normalization & conglomerate dampening ─────────────────────────────

pub(crate) fn norm_key(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

/// True when `haystack` (already lowercased) contains `needle` on Unicode
/// word/separator boundaries — so `"emi"` matches `"emi"`, `"emi records"`,
/// `"virgin/emi"` but never `"chemikal underground"`, `"premiere"`, or `"caféemi"`.
fn contains_word_phrase(haystack: &str, phrase: &str) -> bool {
    if haystack == phrase {
        return true;
    }
    let bytes = haystack.as_bytes();
    let plen = phrase.len();
    if plen > bytes.len() {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(phrase) {
        let abs = start + pos;
        let left_ok = haystack[..abs]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let right_idx = abs + plen;
        let right_ok = haystack[right_idx..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
        if start >= bytes.len() {
            break;
        }
    }
    false
}

/// Major conglomerates, regional major imprints, and bulk aggregators whose
/// label matches should be dampened rather than mistaken for niche indie labels.
const CONGLOMERATE_PHRASES: &[&str] = &[
    "universal music",
    "universal records",
    "sony music",
    "sony classical",
    "sony bmg",
    "warner music",
    "warner bros",
    "warner records",
    "warner classics",
    "emi",
    "bmg",
    "decca",
    "polydor",
    "parlophone",
    "capitol",
    "columbia",
    "atlantic",
    "virgin",
    "rca",
    "rhino",
    "legacy",
    "interscope",
    "distrokid",
    "tunecore",
    "cd baby",
    "cdbaby",
    "awal",
];

/// True when a label name or parent corporate group matches a known major
/// conglomerate, regional imprint, or bulk distributor.
pub fn is_conglomerate_name(name: &str) -> bool {
    let norm = norm_key(name);
    if norm.is_empty() {
        return false;
    }
    CONGLOMERATE_PHRASES
        .iter()
        .any(|phrase| contains_word_phrase(&norm, phrase))
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MergedLabelMeta {
    pub total_releases: Option<u32>,
    pub parent_group: Option<String>,
    pub explicit_conglomerate: Option<bool>,
}

impl MergedLabelMeta {
    pub fn is_conglomerate(&self, label_name: &str) -> bool {
        if self.explicit_conglomerate == Some(true) {
            return true;
        }
        if let Some(parent) = &self.parent_group {
            if is_conglomerate_name(parent) {
                return true;
            }
        }
        if self.explicit_conglomerate == Some(false) {
            return false;
        }
        is_conglomerate_name(label_name)
    }
}

/// Global specificity of a label:
/// `conglomerate_factor(L) / (1 + ln(1 + albums_count(L) / 30))`.
///
/// Small independent labels score high (e.g. `albums_count = 25` → `0.623`);
/// major conglomerates and regional major imprints (even with small local
/// `albums_count`) are dampened by `CONGLOMERATE_DAMPING` (`0.25`).
pub fn label_specificity_from(is_conglomerate: bool, total_releases: Option<u32>) -> f32 {
    let factor = if is_conglomerate {
        CONGLOMERATE_DAMPING
    } else {
        1.0
    };
    let count = total_releases.unwrap_or(if is_conglomerate {
        DEFAULT_CONGLOMERATE_RELEASES
    } else {
        DEFAULT_LABEL_RELEASES
    });
    let denom = 1.0 + (1.0 + (count as f32) / LABEL_SPECIFICITY_PIVOT).ln();
    (factor / denom).clamp(0.0, 1.0)
}

/// Compute label specificity using any merged provider [`LabelMetadata`] plus
/// the built-in conglomerate name detector.
pub fn label_specificity(label_name: &str, signals: &SignalStore) -> f32 {
    let compiled = signals.compile();
    compiled.label_specificity(label_name)
}

// ── Compiled signal tables ───────────────────────────────────────────────────

#[derive(Clone, Debug)]
pub(crate) struct CompiledCredit {
    pub person_key: String,
    pub person_name: String,
    pub role: CreditRole,
    pub via_artist_name: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledEdge {
    pub seed: EntityTarget,
    pub provider: String,
    pub weight: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledProvenance {
    pub provider: String,
    pub channel: String,
    pub editorial_shelf: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CompiledSignals {
    pub labels: HashMap<String, MergedLabelMeta>,
    /// entity -> normalized_tag -> (display_name, weight)
    pub entity_tags: HashMap<EntityTarget, HashMap<String, (String, f32)>>,
    /// normalized_tag -> IDF weight across all tagged entities
    pub tag_idf: HashMap<String, f32>,
    pub default_tag_idf: f32,
    pub credits: HashMap<EntityTarget, Vec<CompiledCredit>>,
    pub incoming_edges: HashMap<EntityTarget, Vec<CompiledEdge>>,
    pub provenance: HashMap<EntityTarget, Vec<CompiledProvenance>>,
}

impl CompiledSignals {
    pub fn from_store(store: &SignalStore) -> Self {
        let mut out = CompiledSignals::default();

        for (provider_key, contrib) in store.contributions() {
            let provider = if contrib.provider.is_empty() {
                provider_key.to_string()
            } else {
                contrib.provider.clone()
            };

            for lm in &contrib.labels {
                let key = norm_key(&lm.label_key);
                if key.is_empty() {
                    continue;
                }
                let entry = out.labels.entry(key).or_default();
                if let Some(c) = lm.total_releases {
                    entry.total_releases = Some(entry.total_releases.map_or(c, |prev| prev.max(c)));
                }
                if let Some(pg) = &lm.parent_group {
                    let trimmed = pg.trim();
                    if !trimmed.is_empty() {
                        // A conglomerate parent group always takes precedence over a generic one.
                        let replace = entry.parent_group.is_none()
                            || (!entry
                                .parent_group
                                .as_deref()
                                .map(is_conglomerate_name)
                                .unwrap_or(false)
                                && is_conglomerate_name(trimmed));
                        if replace {
                            entry.parent_group = Some(trimmed.to_string());
                        }
                    }
                }
                if let Some(flag) = lm.is_conglomerate {
                    entry.explicit_conglomerate = Some(match entry.explicit_conglomerate {
                        Some(prev) => prev || flag,
                        None => flag,
                    });
                }
            }

            for et in &contrib.entity_tags {
                let map = out.entity_tags.entry(et.target).or_default();
                // Normalize weights within one provider's tag list for this entity so a provider
                // using 0..100 vote counts does not swamp one using 0..1 floats.
                let max_w = et
                    .tags
                    .iter()
                    .map(|t| t.weight.max(0.0))
                    .fold(0.0f32, f32::max);
                if max_w <= 0.0 {
                    continue;
                }
                for wt in &et.tags {
                    let trimmed = wt.name.trim();
                    let tkey = norm_key(trimmed);
                    if tkey.is_empty() || wt.weight <= 0.0 {
                        continue;
                    }
                    let w = (wt.weight / max_w).clamp(0.0, 1.0);
                    let slot = map
                        .entry(tkey)
                        .or_insert_with(|| (trimmed.to_string(), 0.0));
                    slot.1 = (slot.1 + w).min(2.0);
                }
            }

            for cr in &contrib.credits {
                let trimmed = cr.person_name.trim();
                let pkey = norm_key(trimmed);
                if pkey.is_empty() {
                    continue;
                }
                out.credits.entry(cr.target).or_default().push(CompiledCredit {
                    person_key: pkey,
                    person_name: trimmed.to_string(),
                    role: cr.role.clone(),
                    via_artist_name: cr
                        .via_artist_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                });
            }

            for edge in &contrib.similarity_edges {
                let w = edge.weight.clamp(0.0, 1.0);
                if w <= 0.0 {
                    continue;
                }
                out.incoming_edges
                    .entry(edge.candidate)
                    .or_default()
                    .push(CompiledEdge {
                        seed: edge.seed,
                        provider: provider.clone(),
                        weight: w,
                    });
            }

            for prov in &contrib.provenance {
                let ch = prov.channel.trim();
                if ch.is_empty() {
                    continue;
                }
                out.provenance
                    .entry(prov.target)
                    .or_default()
                    .push(CompiledProvenance {
                        provider: provider.clone(),
                        channel: ch.to_string(),
                        editorial_shelf: prov
                            .editorial_shelf
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                    });
            }
        }

        // Compute IDF over all tagged entities.
        let n_docs = (out.entity_tags.len() as f64).max(1.0);
        let mut df: HashMap<String, f64> = HashMap::new();
        for tags in out.entity_tags.values() {
            for k in tags.keys() {
                *df.entry(k.clone()).or_insert(0.0) += 1.0;
            }
        }
        out.default_tag_idf = (n_docs + 1.0).ln().max(0.5) as f32;
        for (k, count) in df {
            let idf = ((n_docs + 1.0) / (1.0 + count)).ln().max(0.2) as f32;
            out.tag_idf.insert(k, idf);
        }

        out
    }

    pub fn label_meta(&self, label_name: &str) -> Option<&MergedLabelMeta> {
        let key = norm_key(label_name);
        if key.is_empty() {
            return None;
        }
        self.labels.get(&key)
    }

    pub fn label_is_conglomerate(&self, label_name: &str) -> bool {
        match self.label_meta(label_name) {
            Some(m) => m.is_conglomerate(label_name),
            None => is_conglomerate_name(label_name),
        }
    }

    pub fn label_releases_count(&self, label_name: &str) -> Option<u32> {
        self.label_meta(label_name).and_then(|m| m.total_releases)
    }

    pub fn label_specificity(&self, label_name: &str) -> f32 {
        if label_name.trim().is_empty() {
            return 0.0;
        }
        let cong = self.label_is_conglomerate(label_name);
        let count = self.label_releases_count(label_name);
        label_specificity_from(cong, count)
    }

    pub fn tag_idf(&self, tag_key: &str) -> f32 {
        self.tag_idf
            .get(tag_key)
            .copied()
            .unwrap_or(self.default_tag_idf)
    }

    /// Merge tags across a track, its album, and its artist.
    pub fn merged_tags_for_track(
        &self,
        track_id: usize,
        album_id: usize,
        artist_id: usize,
    ) -> HashMap<String, (String, f32)> {
        let mut merged: HashMap<String, (String, f32)> = HashMap::new();
        for (target, scale) in [
            (EntityTarget::Track { id: track_id }, 1.0f32),
            (EntityTarget::Album { id: album_id }, 0.85),
            (EntityTarget::Artist { id: artist_id }, 0.70),
        ] {
            if let Some(tags) = self.entity_tags.get(&target) {
                for (k, (display, w)) in tags {
                    let e = merged
                        .entry(k.clone())
                        .or_insert_with(|| (display.clone(), 0.0));
                    e.1 = e.1.max(*w * scale);
                }
            }
        }
        merged
    }

    /// Merge tags across an album and its artist.
    pub fn merged_tags_for_album(
        &self,
        album_id: usize,
        artist_id: usize,
    ) -> HashMap<String, (String, f32)> {
        let mut merged: HashMap<String, (String, f32)> = HashMap::new();
        for (target, scale) in [
            (EntityTarget::Album { id: album_id }, 1.0f32),
            (EntityTarget::Artist { id: artist_id }, 0.75),
        ] {
            if let Some(tags) = self.entity_tags.get(&target) {
                for (k, (display, w)) in tags {
                    let e = merged
                        .entry(k.clone())
                        .or_insert_with(|| (display.clone(), 0.0));
                    e.1 = e.1.max(*w * scale);
                }
            }
        }
        merged
    }

    /// Collect all credits attached to a track, its album, or its artist.
    pub fn credits_for_track(
        &self,
        track_id: usize,
        album_id: usize,
        artist_id: usize,
    ) -> Vec<&CompiledCredit> {
        let mut out = Vec::new();
        for target in [
            EntityTarget::Track { id: track_id },
            EntityTarget::Album { id: album_id },
            EntityTarget::Artist { id: artist_id },
        ] {
            if let Some(list) = self.credits.get(&target) {
                out.extend(list.iter());
            }
        }
        out
    }

    pub fn credits_for_album(&self, album_id: usize, artist_id: usize) -> Vec<&CompiledCredit> {
        let mut out = Vec::new();
        for target in [
            EntityTarget::Album { id: album_id },
            EntityTarget::Artist { id: artist_id },
        ] {
            if let Some(list) = self.credits.get(&target) {
                out.extend(list.iter());
            }
        }
        out
    }

    /// Collect all incoming similarity edges for a track (on the track, its album, or its artist).
    pub fn edges_for_track(
        &self,
        track_id: usize,
        album_id: usize,
        artist_id: usize,
    ) -> Vec<&CompiledEdge> {
        let mut out = Vec::new();
        for target in [
            EntityTarget::Track { id: track_id },
            EntityTarget::Album { id: album_id },
            EntityTarget::Artist { id: artist_id },
        ] {
            if let Some(list) = self.incoming_edges.get(&target) {
                out.extend(list.iter());
            }
        }
        out
    }

    pub fn edges_for_album(&self, album_id: usize, artist_id: usize) -> Vec<&CompiledEdge> {
        let mut out = Vec::new();
        for target in [
            EntityTarget::Album { id: album_id },
            EntityTarget::Artist { id: artist_id },
        ] {
            if let Some(list) = self.incoming_edges.get(&target) {
                out.extend(list.iter());
            }
        }
        out
    }

    /// Return the distinct provenance channels for an entity (track/album/artist).
    pub fn channels_for_track(
        &self,
        track_id: usize,
        album_id: usize,
        artist_id: usize,
    ) -> HashSet<(&str, &str)> {
        let mut out = HashSet::new();
        for target in [
            EntityTarget::Track { id: track_id },
            EntityTarget::Album { id: album_id },
            EntityTarget::Artist { id: artist_id },
        ] {
            if let Some(list) = self.provenance.get(&target) {
                for p in list {
                    out.insert((p.provider.as_str(), p.channel.as_str()));
                }
            }
        }
        out
    }

    pub fn channels_for_album(&self, album_id: usize, artist_id: usize) -> HashSet<(&str, &str)> {
        let mut out = HashSet::new();
        for target in [
            EntityTarget::Album { id: album_id },
            EntityTarget::Artist { id: artist_id },
        ] {
            if let Some(list) = self.provenance.get(&target) {
                for p in list {
                    out.insert((p.provider.as_str(), p.channel.as_str()));
                }
            }
        }
        out
    }

    /// First editorial shelf provenance attached to this track/album/artist, if any.
    pub fn editorial_for_track(
        &self,
        track_id: usize,
        album_id: usize,
        artist_id: usize,
    ) -> Option<(&str, &str)> {
        for target in [
            EntityTarget::Track { id: track_id },
            EntityTarget::Album { id: album_id },
            EntityTarget::Artist { id: artist_id },
        ] {
            if let Some(list) = self.provenance.get(&target) {
                for p in list {
                    if let Some(shelf) = &p.editorial_shelf {
                        return Some((shelf.as_str(), p.provider.as_str()));
                    }
                }
            }
        }
        None
    }

    pub fn editorial_for_album(&self, album_id: usize, artist_id: usize) -> Option<(&str, &str)> {
        for target in [
            EntityTarget::Album { id: album_id },
            EntityTarget::Artist { id: artist_id },
        ] {
            if let Some(list) = self.provenance.get(&target) {
                for p in list {
                    if let Some(shelf) = &p.editorial_shelf {
                        return Some((shelf.as_str(), p.provider.as_str()));
                    }
                }
            }
        }
        None
    }

    /// Resolve a seed [`EntityTarget`] into its artist name for reason rendering.
    pub fn seed_artist_name(cat: &impl Catalogue, seed: EntityTarget) -> Option<String> {
        match seed {
            EntityTarget::Artist { id } => cat.artists().get(id).map(|a| a.name.clone()),
            EntityTarget::Album { id } => cat
                .albums()
                .get(id)
                .and_then(|al| cat.artists().get(al.artist_id))
                .map(|a| a.name.clone()),
            EntityTarget::Track { id } => cat
                .tracks()
                .get(id)
                .and_then(|t| cat.artists().get(t.artist_id))
                .map(|a| a.name.clone()),
        }
    }
}

/// Tag Jaccard similarity over two compiled tag maps, in `[0, 1]`.
pub(crate) fn tag_jaccard(
    a: &HashMap<String, (String, f32)>,
    b: &HashMap<String, (String, f32)>,
) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut inter = 0.0f32;
    let mut union = 0.0f32;
    for (k, (_, wa)) in a {
        if let Some((_, wb)) = b.get(k) {
            inter += wa.min(*wb);
            union += wa.max(*wb);
        } else {
            union += *wa;
        }
    }
    for (k, (_, wb)) in b {
        if !a.contains_key(k) {
            union += *wb;
        }
    }
    if union <= 0.0 {
        0.0
    } else {
        (inter / union).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conglomerate_detector_catches_majors_and_avoids_false_positives() {
        for major in [
            "Universal Music Latvia",
            "Universal Music Canada",
            "Sony Music Entertainment",
            "Sony Classical",
            "Warner Music UK",
            "EMI",
            "EMI Classics",
            "BMG Rights Management",
            "Interscope",
            "Virgin Records",
            "DistroKid",
            "TuneCore",
            "CD Baby",
            "AWAL",
        ] {
            assert!(is_conglomerate_name(major), "expected conglomerate: {major}");
        }
        for indie in [
            "Upset The Rhythm",
            "Warp Records",
            "!K7 Records",
            "AD 93",
            "DFA Records",
            "Drag City Records",
            "Colemine Records",
            "Chemikal Underground",
            "Arcade Sound",
            "Premiere Discs",
        ] {
            assert!(!is_conglomerate_name(indie), "false positive conglomerate: {indie}");
        }
    }

    #[test]
    fn label_specificity_rewards_tiny_indie_and_dampens_regional_major() {
        let mut store = SignalStore::new();
        store.set_provider(
            "catalog-a",
            SignalContribution {
                provider: "catalog-a".into(),
                labels: vec![
                    LabelMetadata {
                        label_key: "Upset The Rhythm".into(),
                        total_releases: Some(25),
                        parent_group: None,
                        is_conglomerate: None,
                    },
                    LabelMetadata {
                        label_key: "Universal Music Latvia".into(),
                        total_releases: Some(25),
                        parent_group: None,
                        is_conglomerate: None,
                    },
                    LabelMetadata {
                        label_key: "Huge Indie".into(),
                        total_releases: Some(3000),
                        parent_group: None,
                        is_conglomerate: None,
                    },
                    LabelMetadata {
                        label_key: "Sub Imprint".into(),
                        total_releases: Some(20),
                        parent_group: Some("Sony Music Entertainment".into()),
                        is_conglomerate: None,
                    },
                ],
                ..Default::default()
            },
        );
        let tiny = label_specificity("Upset The Rhythm", &store);
        let regional_major = label_specificity("Universal Music Latvia", &store);
        let huge_indie = label_specificity("Huge Indie", &store);
        let parent_major = label_specificity("Sub Imprint", &store);

        assert!(tiny > 0.55, "tiny indie should have high specificity: {tiny}");
        assert!(
            tiny > regional_major * 3.5,
            "tiny indie ({tiny}) should crush regional major ({regional_major}) at same albums_count"
        );
        assert!(tiny > huge_indie * 2.5, "tiny indie ({tiny}) > huge indie ({huge_indie})");
        assert!(
            tiny > parent_major * 3.0,
            "parent_group conglomerate ({parent_major}) is dampened"
        );
    }

    #[test]
    fn impressions_pruning_enforces_age_and_entry_caps() {
        let mut imp = Impressions::default();
        for i in 0..2_500usize {
            imp.track_last_shown_age_s.insert(i, (i as u64) * 60);
        }
        imp.track_last_shown_age_s
            .insert(99_999, IMPRESSIONS_MAX_AGE_S + 1);
        let pruned = imp.pruned();
        assert_eq!(pruned.track_last_shown_age_s.len(), IMPRESSIONS_CAP);
        assert!(!pruned.track_last_shown_age_s.contains_key(&99_999));
        assert!(pruned.track_last_shown_age_s.contains_key(&0));
        assert!(!pruned.track_last_shown_age_s.contains_key(&2_499));
    }

    #[test]
    fn unicode_non_ascii_letters_are_not_word_separators_for_conglomerate_match() {
        assert!(
            !is_conglomerate_name("Caféemi Records"),
            "non-ASCII letter before 'emi' must not trigger conglomerate match"
        );
        assert!(
            !is_conglomerate_name("EMIé Sound"),
            "non-ASCII letter after 'emi' must not trigger conglomerate match"
        );
    }

    #[test]
    fn conglomerate_parent_group_from_second_provider_overrides_false_flag_from_first() {
        let mut store = SignalStore::new();
        store.set_provider(
            "catalog-a",
            SignalContribution {
                provider: "catalog-a".into(),
                labels: vec![LabelMetadata {
                    label_key: "Boutique Sub".into(),
                    total_releases: Some(25),
                    parent_group: None,
                    is_conglomerate: Some(false),
                }],
                ..Default::default()
            },
        );
        store.set_provider(
            "graph-b",
            SignalContribution {
                provider: "graph-b".into(),
                labels: vec![LabelMetadata {
                    label_key: "Boutique Sub".into(),
                    total_releases: None,
                    parent_group: Some("Universal Music Group".into()),
                    is_conglomerate: None,
                }],
                ..Default::default()
            },
        );
        let compiled = store.compile();
        assert!(
            compiled.label_is_conglomerate("Boutique Sub"),
            "conglomerate parent_group from another provider must not be silenced by is_conglomerate=Some(false)"
        );
    }

    #[test]
    fn set_provider_key_always_governs_compiled_provider_name() {
        let mut store = SignalStore::new();
        store.set_provider(
            "canonical-id",
            SignalContribution {
                provider: "mismatched-inner-id".into(),
                similarity_edges: vec![SimilarityEdge {
                    seed: EntityTarget::Artist { id: 0 },
                    candidate: EntityTarget::Artist { id: 1 },
                    weight: 0.8,
                    kind: SimilarityKind::CoListen,
                }],
                ..Default::default()
            },
        );
        let compiled = store.compile();
        let edges = compiled.edges_for_album(0, 1);
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].provider, "canonical-id");
    }
}
