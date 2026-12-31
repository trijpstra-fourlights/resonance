//! Pluggable taste-provider abstraction and persistent aging candidate pool.
//!
//! `resonance-taste` stays 100% provider-agnostic. Each upstream discovery
//! source (Qobuz in Phase 2; MetaBrainz in Phase 4; or any custom provider)
//! implements [`TasteProvider`], accepts a read-only [`SeedSnapshot`] plus the
//! shared [`ApiCache`], [`HostRateLimiter`], and [`PullBudget`], and emits
//! candidates plus provider-scoped signals ([`SavedProviderSignals`]) that bind
//! cleanly onto any rebuilt [`Catalog`] as a generic [`SignalContribution`].

pub mod metabrainz;
pub mod qobuz;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use resonance_search::{HostRateLimiter, PullBudget};
use resonance_taste::{
    CandidateProvenance, CreditLink, CreditRole, EntityTags, EntityTarget, LabelMetadata,
    SignalContribution, SimilarityEdge, SimilarityKind, WeightedTag,
};
use serde::{Deserialize, Serialize};

use crate::catalog::Catalog;
use crate::qobuz::{QobuzLibrary, RemoteAlbum, RemoteTrack};
use crate::search_cache::{atomic_write, ApiCache};

// ── Candidate pool constants (estimated; see mechanics.json) ─────────────────

pub const CANDIDATE_POOL_VERSION: u32 = 1;
/// Maximum cached upstream tracks retained across sessions (`2,500–4,000` range).
pub const CANDIDATE_TRACK_POOL_CAP: usize = 3_500;
/// Maximum unexpanded candidate albums retained across sessions.
pub const CANDIDATE_ALBUM_POOL_CAP: usize = 600;
/// Unplayed candidates older than 30 days are evicted automatically.
pub const CANDIDATE_MAX_AGE_S: u64 = 30 * 86_400;
/// Unplayed candidates shown this many times without a play are evicted.
pub const CANDIDATE_MAX_UNPLAYED_SHOWS: u32 = 5;

// ── Provider trait & seed snapshot ───────────────────────────────────────────

/// One niche label seed prioritized by `profile_affinity * label_specificity`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LabelSeed {
    pub label_id: String,
    pub label_name: String,
    pub albums_count: u32,
    pub priority: f32,
}

/// Read-only snapshot of the listener's library, taste profile, and rotating
/// seeds handed to any [`TasteProvider`].
#[derive(Clone, Debug, Default)]
pub struct SeedSnapshot {
    pub album_seeds: Vec<String>,
    pub artist_seeds: Vec<String>,
    pub track_seeds: Vec<String>,
    pub niche_label_seeds: Vec<LabelSeed>,
    /// Top root genre IDs (from `genre.path[0]`) for genre-targeted shelves.
    pub root_genre_ids: Vec<u32>,
    pub owned_track_ids: HashSet<String>,
    pub owned_album_ids: HashSet<String>,
    pub owned_artist_ids: HashSet<String>,
    /// Lowercased genre name -> profile affinity (used for score-before-expand).
    pub liked_genres: HashMap<String, f32>,
    /// Lowercased label name -> profile affinity (used for score-before-expand).
    pub liked_labels: HashMap<String, f32>,
    pub pull_seed: u64,
}

/// Serializable entity reference keyed by external Qobuz ID so persisted
/// provider signals re-bind cleanly onto any rebuilt [`Catalog`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedEntityRef {
    Track { qid: String },
    Album { qid: String },
    Artist { qid: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedEntityTags {
    pub target: SavedEntityRef,
    pub tags: Vec<WeightedTag>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCredit {
    pub target: SavedEntityRef,
    pub person_name: String,
    pub role: CreditRole,
    #[serde(default)]
    pub via_artist_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedSimilarity {
    pub seed: SavedEntityRef,
    pub candidate: SavedEntityRef,
    pub weight: f32,
    pub kind: SimilarityKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedProvenance {
    pub target: SavedEntityRef,
    pub channel: String,
    #[serde(default)]
    pub editorial_shelf: Option<String>,
}

/// Serializable, Qobuz-ID-keyed provider signals that convert into a
/// catalogue-indexed [`SignalContribution`] via [`Self::to_signal_contribution`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedProviderSignals {
    #[serde(default)]
    pub labels: Vec<LabelMetadata>,
    #[serde(default)]
    pub entity_tags: Vec<SavedEntityTags>,
    #[serde(default)]
    pub credits: Vec<SavedCredit>,
    #[serde(default)]
    pub similarity_edges: Vec<SavedSimilarity>,
    #[serde(default)]
    pub provenance: Vec<SavedProvenance>,
}

impl SavedProviderSignals {
    pub fn is_empty(&self) -> bool {
        self.labels.is_empty()
            && self.entity_tags.is_empty()
            && self.credits.is_empty()
            && self.similarity_edges.is_empty()
            && self.provenance.is_empty()
    }

    /// Merge another set of signals into `self`, deduplicating labels, credits,
    /// similarity edges, and provenance entries.
    pub fn merge_from(&mut self, other: &SavedProviderSignals) {
        let mut label_idx: HashMap<String, usize> = self
            .labels
            .iter()
            .enumerate()
            .map(|(i, l)| (l.label_key.trim().to_ascii_lowercase(), i))
            .collect();
        for l in &other.labels {
            let key = l.label_key.trim().to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            if let Some(&idx) = label_idx.get(&key) {
                if let Some(c) = l.total_releases {
                    self.labels[idx].total_releases = Some(
                        self.labels[idx]
                            .total_releases
                            .map_or(c, |prev| prev.max(c)),
                    );
                }
                if self.labels[idx].parent_group.is_none() && l.parent_group.is_some() {
                    self.labels[idx].parent_group = l.parent_group.clone();
                }
                if let Some(flag) = l.is_conglomerate {
                    self.labels[idx].is_conglomerate = Some(
                        self.labels[idx]
                            .is_conglomerate
                            .map_or(flag, |prev| prev || flag),
                    );
                }
            } else {
                label_idx.insert(key, self.labels.len());
                self.labels.push(l.clone());
            }
        }

        let mut tag_idx: HashMap<SavedEntityRef, usize> = self
            .entity_tags
            .iter()
            .enumerate()
            .map(|(i, et)| (et.target.clone(), i))
            .collect();
        for et in &other.entity_tags {
            if et.tags.is_empty() {
                continue;
            }
            if let Some(&idx) = tag_idx.get(&et.target) {
                let existing = &mut self.entity_tags[idx].tags;
                let mut by_name: HashMap<String, usize> = existing
                    .iter()
                    .enumerate()
                    .map(|(i, wt)| (wt.name.trim().to_ascii_lowercase(), i))
                    .collect();
                for wt in &et.tags {
                    let k = wt.name.trim().to_ascii_lowercase();
                    if k.is_empty() || wt.weight <= 0.0 {
                        continue;
                    }
                    if let Some(&pos) = by_name.get(&k) {
                        existing[pos].weight = existing[pos].weight.max(wt.weight);
                    } else {
                        by_name.insert(k, existing.len());
                        existing.push(wt.clone());
                    }
                }
            } else {
                tag_idx.insert(et.target.clone(), self.entity_tags.len());
                self.entity_tags.push(et.clone());
            }
        }

        let mut seen_credits: HashSet<(SavedEntityRef, String, CreditRole)> = self
            .credits
            .iter()
            .map(|c| {
                (
                    c.target.clone(),
                    c.person_name.trim().to_ascii_lowercase(),
                    c.role.clone(),
                )
            })
            .collect();
        for c in &other.credits {
            let k = (
                c.target.clone(),
                c.person_name.trim().to_ascii_lowercase(),
                c.role.clone(),
            );
            if seen_credits.insert(k) {
                self.credits.push(c.clone());
            }
        }

        let mut seen_edges: HashSet<(SavedEntityRef, SavedEntityRef, SimilarityKind)> = self
            .similarity_edges
            .iter()
            .map(|e| (e.seed.clone(), e.candidate.clone(), e.kind.clone()))
            .collect();
        for e in &other.similarity_edges {
            let k = (e.seed.clone(), e.candidate.clone(), e.kind.clone());
            if seen_edges.insert(k) {
                self.similarity_edges.push(e.clone());
            }
        }

        let mut seen_prov: HashSet<(SavedEntityRef, String)> = self
            .provenance
            .iter()
            .map(|p| (p.target.clone(), p.channel.clone()))
            .collect();
        for p in &other.provenance {
            let k = (p.target.clone(), p.channel.clone());
            if seen_prov.insert(k) {
                self.provenance.push(p.clone());
            }
        }
    }

    /// Resolve Qobuz-ID references against `cat` to produce a generic
    /// [`SignalContribution`] ready for `resonance_taste::Recommender`.
    pub fn to_signal_contribution(&self, provider: &str, cat: &Catalog) -> SignalContribution {
        let track_by_qid: HashMap<&str, usize> = cat
            .tracks
            .iter()
            .filter(|t| !t.qobuz_id.is_empty())
            .map(|t| (t.qobuz_id.as_str(), t.id))
            .collect();
        let album_by_qid: HashMap<&str, usize> = cat
            .albums
            .iter()
            .filter(|a| !a.qobuz_id.is_empty())
            .map(|a| (a.qobuz_id.as_str(), a.id))
            .collect();
        let artist_by_qid: HashMap<&str, usize> = cat
            .artists
            .iter()
            .filter(|a| !a.qobuz_id.is_empty())
            .map(|a| (a.qobuz_id.as_str(), a.id))
            .collect();

        let resolve = |r: &SavedEntityRef| -> Option<EntityTarget> {
            match r {
                SavedEntityRef::Track { qid } => {
                    track_by_qid.get(qid.as_str()).map(|&id| EntityTarget::Track { id })
                }
                SavedEntityRef::Album { qid } => {
                    album_by_qid.get(qid.as_str()).map(|&id| EntityTarget::Album { id })
                }
                SavedEntityRef::Artist { qid } => {
                    artist_by_qid.get(qid.as_str()).map(|&id| EntityTarget::Artist { id })
                }
            }
        };

        SignalContribution {
            provider: provider.to_string(),
            labels: self.labels.clone(),
            entity_tags: self
                .entity_tags
                .iter()
                .filter_map(|et| {
                    if et.tags.is_empty() {
                        return None;
                    }
                    Some(EntityTags {
                        target: resolve(&et.target)?,
                        tags: et.tags.clone(),
                    })
                })
                .collect(),
            credits: self
                .credits
                .iter()
                .filter_map(|c| {
                    Some(CreditLink {
                        target: resolve(&c.target)?,
                        person_name: c.person_name.clone(),
                        role: c.role.clone(),
                        via_artist_name: c.via_artist_name.clone(),
                    })
                })
                .collect(),
            similarity_edges: self
                .similarity_edges
                .iter()
                .filter_map(|e| {
                    Some(SimilarityEdge {
                        seed: resolve(&e.seed)?,
                        candidate: resolve(&e.candidate)?,
                        weight: e.weight,
                        kind: e.kind.clone(),
                    })
                })
                .collect(),
            provenance: self
                .provenance
                .iter()
                .filter_map(|p| {
                    Some(CandidateProvenance {
                        target: resolve(&p.target)?,
                        channel: p.channel.clone(),
                        editorial_shelf: p.editorial_shelf.clone(),
                    })
                })
                .collect(),
        }
    }
}

/// Output of one [`TasteProvider::discover`] pass.
#[derive(Clone, Debug, Default)]
pub struct ProviderOutput {
    pub provider_id: String,
    pub tracks: Vec<RemoteTrack>,
    pub albums: Vec<RemoteAlbum>,
    pub genre_parents: HashMap<u32, String>,
    pub signals: SavedProviderSignals,
    /// Additional provider-scoped signals (e.g. `"musicbrainz"` and
    /// `"listenbrainz"` emitted alongside catalog-resolved artist leads).
    pub extra_provider_signals: BTreeMap<String, SavedProviderSignals>,
    pub notes: Vec<String>,
    pub cache_hits: u32,
    pub live_calls: u32,
}

#[allow(dead_code)]
impl ProviderOutput {
    /// Convert this output's signals into a generic [`SignalContribution`]
    /// bound to `cat`.
    pub fn build_signal_contribution(&self, cat: &Catalog) -> SignalContribution {
        self.signals.to_signal_contribution(&self.provider_id, cat)
    }
}

/// Pluggable upstream discovery provider contract.
///
/// Every provider receives the read-only [`SeedSnapshot`] plus the shared
/// [`ApiCache`], [`HostRateLimiter`], and [`PullBudget`], and returns
/// candidates plus generic signals tagged with its provider ID.
#[allow(dead_code)]
pub trait TasteProvider: Send + Sync {
    fn id(&self) -> &str;

    fn discover(
        &self,
        seeds: &SeedSnapshot,
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
    ) -> ProviderOutput;
}

// ── Persistent aging candidate pool ──────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgedTrack {
    pub track: RemoteTrack,
    pub added_at_s: u64,
    #[serde(default)]
    pub shown_without_play: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgedAlbum {
    pub album: RemoteAlbum,
    pub added_at_s: u64,
    #[serde(default)]
    pub shown_without_play: u32,
}

/// Persistent aging pool of upstream candidate tracks, unexpanded candidate
/// albums, localized genre-parent map, and per-provider signals.
///
/// Stored atomically at `~/.cache/resonance/candidates-<user>.json` (wiped by
/// "Clear all cached data" and logout).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CandidatePool {
    pub version: u32,
    pub user_id: String,
    pub updated_at_s: u64,
    #[serde(default)]
    pub tracks: Vec<AgedTrack>,
    #[serde(default)]
    pub albums: Vec<AgedAlbum>,
    #[serde(default)]
    pub genre_parents: HashMap<u32, String>,
    #[serde(default)]
    pub provider_signals: BTreeMap<String, SavedProviderSignals>,
    /// Track Qobuz IDs already definitively processed by MetaBrainz trickle
    /// (persisted across restarts so each session advances to new items).
    #[serde(default)]
    pub enriched_track_ids: HashSet<String>,
    /// Artist MBIDs already definitively processed for MusicBrainz relations.
    #[serde(default)]
    pub enriched_artist_mbids: HashSet<String>,
}

#[allow(dead_code)]
impl CandidatePool {
    pub fn new(user_id: impl Into<String>) -> Self {
        Self {
            version: CANDIDATE_POOL_VERSION,
            user_id: user_id.into(),
            updated_at_s: 0,
            tracks: Vec::new(),
            albums: Vec::new(),
            genre_parents: HashMap::new(),
            provider_signals: BTreeMap::new(),
            enriched_track_ids: HashSet::new(),
            enriched_artist_mbids: HashSet::new(),
        }
    }

    /// Disk path: `<cache>/candidates-<safe_user_id>.json`.
    pub fn path_for(user_id: &str) -> PathBuf {
        let safe: String = user_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        crate::paths::cache_dir().join(format!("candidates-{safe}.json"))
    }

    pub fn load(user_id: &str, now_s: u64) -> Option<Self> {
        let mut pool = Self::load_from(&Self::path_for(user_id))?;
        if pool.version != CANDIDATE_POOL_VERSION || pool.user_id != user_id {
            return None;
        }
        pool.prune(now_s);
        Some(pool)
    }

    pub fn load_from(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let pool: CandidatePool = serde_json::from_str(&text).ok()?;
        if pool.version != CANDIDATE_POOL_VERSION {
            return None;
        }
        Some(pool)
    }

    pub fn save(&self) -> std::io::Result<()> {
        if self.user_id.is_empty() {
            return Ok(());
        }
        self.save_to(&Self::path_for(&self.user_id))
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let json = serde_json::to_string(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        atomic_write(path, json.as_bytes())
    }

    pub fn remove_for(user_id: &str) {
        let _ = std::fs::remove_file(Self::path_for(user_id));
    }

    /// Merge a provider's discovery output into the pool, skipping owned
    /// tracks/albums, refreshing timestamps on re-discovered items, and pruning
    /// stale or over-cap entries.
    pub fn merge_output(
        &mut self,
        output: &ProviderOutput,
        owned_tracks: &HashSet<String>,
        owned_albums: &HashSet<String>,
        now_s: u64,
    ) {
        self.version = CANDIDATE_POOL_VERSION;
        // Only catalog discovery pulls refresh `updated_at_s` (which governs
        // the 6-hour Qobuz background top-up staleness check); background
        // MetaBrainz enrichment must not suppress Qobuz top-ups.
        let is_external_enrichment = output.provider_id == resonance_metabrainz::PROVIDER_LISTENBRAINZ
            || output.provider_id == resonance_metabrainz::PROVIDER_MUSICBRAINZ;
        if !is_external_enrichment {
            self.updated_at_s = now_s;
        }

        for (&gid, name) in &output.genre_parents {
            self.genre_parents.insert(gid, name.clone());
        }

        // Remove any previously pooled candidates that the listener now owns.
        if !owned_tracks.is_empty() {
            self.tracks.retain(|at| !owned_tracks.contains(&at.track.id));
        }
        if !owned_albums.is_empty() {
            self.albums.retain(|aa| !owned_albums.contains(&aa.album.id));
        }

        let mut track_pos: HashMap<String, usize> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(i, at)| (at.track.id.clone(), i))
            .collect();
        for t in &output.tracks {
            if t.id.is_empty() || owned_tracks.contains(&t.id) {
                continue;
            }
            if let Some(&idx) = track_pos.get(&t.id) {
                self.tracks[idx].track = t.clone();
                self.tracks[idx].added_at_s = now_s;
            } else {
                track_pos.insert(t.id.clone(), self.tracks.len());
                self.tracks.push(AgedTrack {
                    track: t.clone(),
                    added_at_s: now_s,
                    shown_without_play: 0,
                });
            }
        }

        let mut album_pos: HashMap<String, usize> = self
            .albums
            .iter()
            .enumerate()
            .map(|(i, aa)| (aa.album.id.clone(), i))
            .collect();
        for al in &output.albums {
            if al.id.is_empty() || owned_albums.contains(&al.id) {
                continue;
            }
            if let Some(&idx) = album_pos.get(&al.id) {
                self.albums[idx].album = al.clone();
                self.albums[idx].added_at_s = now_s;
            } else {
                album_pos.insert(al.id.clone(), self.albums.len());
                self.albums.push(AgedAlbum {
                    album: al.clone(),
                    added_at_s: now_s,
                    shown_without_play: 0,
                });
            }
        }

        if !output.provider_id.is_empty() && !output.signals.is_empty() {
            self.provider_signals
                .entry(output.provider_id.clone())
                .or_default()
                .merge_from(&output.signals);
        }
        for (prov, sigs) in &output.extra_provider_signals {
            if !prov.is_empty() && !sigs.is_empty() {
                self.provider_signals
                    .entry(prov.clone())
                    .or_default()
                    .merge_from(sigs);
            }
        }

        self.prune(now_s);
    }

    /// Evict candidates older than [`CANDIDATE_MAX_AGE_S`] (30 days) or shown
    /// repeatedly without a play, and trim to caps keeping the newest entries.
    pub fn prune(&mut self, now_s: u64) {
        self.tracks.retain(|t| {
            now_s.saturating_sub(t.added_at_s) <= CANDIDATE_MAX_AGE_S
                && t.shown_without_play < CANDIDATE_MAX_UNPLAYED_SHOWS
        });
        self.albums.retain(|a| {
            now_s.saturating_sub(a.added_at_s) <= CANDIDATE_MAX_AGE_S
                && a.shown_without_play < CANDIDATE_MAX_UNPLAYED_SHOWS
        });

        if self.tracks.len() > CANDIDATE_TRACK_POOL_CAP {
            // Keep newest first; tie-break deterministically by track id.
            self.tracks.sort_by(|a, b| {
                b.added_at_s
                    .cmp(&a.added_at_s)
                    .then_with(|| a.track.id.cmp(&b.track.id))
            });
            self.tracks.truncate(CANDIDATE_TRACK_POOL_CAP);
        }
        if self.albums.len() > CANDIDATE_ALBUM_POOL_CAP {
            self.albums.sort_by(|a, b| {
                b.added_at_s
                    .cmp(&a.added_at_s)
                    .then_with(|| a.album.id.cmp(&b.album.id))
            });
            self.albums.truncate(CANDIDATE_ALBUM_POOL_CAP);
        }
    }

    /// Increment `shown_without_play` for items surfaced on a shelf.
    pub fn record_shown(&mut self, track_qids: &[String], album_qids: &[String]) {
        let tset: HashSet<&str> = track_qids.iter().map(String::as_str).collect();
        let aset: HashSet<&str> = album_qids.iter().map(String::as_str).collect();
        for t in &mut self.tracks {
            if tset.contains(t.track.id.as_str()) {
                t.shown_without_play = t.shown_without_play.saturating_add(1);
            }
        }
        for a in &mut self.albums {
            if aset.contains(a.album.id.as_str()) {
                a.shown_without_play = a.shown_without_play.saturating_add(1);
            }
        }
    }

    /// Reset fatigue counter when the listener actually plays a candidate.
    pub fn record_played(&mut self, track_qid: &str) {
        for t in &mut self.tracks {
            if t.track.id == track_qid {
                t.shown_without_play = 0;
            }
        }
    }

    pub fn remote_tracks(&self) -> Vec<RemoteTrack> {
        self.tracks.iter().map(|t| t.track.clone()).collect()
    }

    pub fn remote_albums(&self) -> Vec<RemoteAlbum> {
        self.albums.iter().map(|a| a.album.clone()).collect()
    }

    /// Remove all persisted signals for the named providers (e.g.
    /// `["musicbrainz", "listenbrainz"]` when the user turns off external
    /// metadata in Settings). Returns true if any entry was removed.
    pub fn remove_provider_signals(&mut self, providers: &[&str]) -> bool {
        let mut removed = false;
        for &p in providers {
            if self.provider_signals.remove(p).is_some() {
                removed = true;
            }
        }
        removed
    }

    /// Bind all persisted provider signals (plus free library metadata from
    /// `lib`) to `cat` for `resonance_taste::Recommender`.
    pub fn signal_contributions(
        &self,
        lib: &QobuzLibrary,
        cat: &Catalog,
    ) -> Vec<(String, SignalContribution)> {
        self.signal_contributions_filtered(lib, cat, true)
    }

    /// Bind persisted provider signals to `cat`, excluding `"musicbrainz"` and
    /// `"listenbrainz"` whenever `include_external_metadata` is false.
    pub fn signal_contributions_filtered(
        &self,
        lib: &QobuzLibrary,
        cat: &Catalog,
        include_external_metadata: bool,
    ) -> Vec<(String, SignalContribution)> {
        let mut out = Vec::new();
        let mut qobuz_merged = qobuz::extract_library_signals(lib);
        if let Some(saved) = self.provider_signals.get(qobuz::PROVIDER_ID) {
            qobuz_merged.merge_from(saved);
        }
        if !qobuz_merged.is_empty() {
            out.push((
                qobuz::PROVIDER_ID.to_string(),
                qobuz_merged.to_signal_contribution(qobuz::PROVIDER_ID, cat),
            ));
        }
        for (provider, sigs) in &self.provider_signals {
            if provider == qobuz::PROVIDER_ID || sigs.is_empty() {
                continue;
            }
            if !include_external_metadata
                && (provider == resonance_metabrainz::PROVIDER_MUSICBRAINZ
                    || provider == resonance_metabrainz::PROVIDER_LISTENBRAINZ)
            {
                continue;
            }
            out.push((
                provider.clone(),
                sigs.to_signal_contribution(provider, cat),
            ));
        }
        out
    }
}
