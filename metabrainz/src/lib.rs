//! Standalone optional pure-Rust MusicBrainz & ListenBrainz enrichment module.
//!
//! Strict provider modularity invariant:
//! - This crate depends **only** on `serde`, `serde_json`, and `resonance-taste`.
//! - `resonance-taste` and `resonance-taste-ffi` NEVER depend on this crate.
//! - Zero IO, zero HTTP clients, zero wall clocks live here. Thin transport
//!   adapters (`src/providers/metabrainz.rs` on Desktop, `MetaBrainzProvider.kt`
//!   on Android) execute the planned requests through `ApiCache` +
//!   `HostRateLimiter` + `PullBudget` and feed the parsed outputs into
//!   `resonance_taste::SignalContribution` under `"musicbrainz"` and
//!   `"listenbrainz"`.
//!
//! All numeric choices in this crate are this rebuild's own (`estimated` in
//! `mechanics.json`, documented in `MECHANICS.md` §77).

use std::collections::{BTreeMap, HashMap, HashSet};

use resonance_taste::{
    is_conglomerate_name, CreditLink, CreditRole, EntityTags, EntityTarget, LabelMetadata,
    SignalContribution, SimilarityEdge, SimilarityKind, WeightedTag,
};
use serde::{Deserialize, Serialize};

// ── Provider IDs & API endpoints ─────────────────────────────────────────────

pub const PROVIDER_MUSICBRAINZ: &str = "musicbrainz";
pub const PROVIDER_LISTENBRAINZ: &str = "listenbrainz";

pub const MUSICBRAINZ_BASE_URL: &str = "https://musicbrainz.org";
pub const LISTENBRAINZ_BASE_URL: &str = "https://api.listenbrainz.org";
pub const LISTENBRAINZ_LABS_BASE_URL: &str = "https://labs.api.listenbrainz.org";

pub const PROJECT_CONTACT_URL: &str = "https://github.com/trijpstra-fourlights/resonance";

// ── Politeness, batching, and trickle constants (estimated; mechanics.json) ──

/// Default batch size for ListenBrainz v1 bulk metadata POST endpoints
/// (`/1/metadata/recording/`, `/1/metadata/artist/`). Chosen inside the
/// documented 25–100 batch sweet spot.
pub const LB_META_BATCH_SIZE: usize = 50;
pub const LB_META_MIN_BATCH_SIZE: usize = 25;
pub const LB_META_MAX_BATCH_SIZE: usize = 100;

/// Default batch size for ListenBrainz Labs co-listen similarity queries.
pub const LB_SIMILAR_BATCH_SIZE: usize = 25;

/// Number of top unenriched artists queried on MusicBrainz
/// `/ws/2/artist/{mbid}?inc=tags+artist-rels+label-rels` per trickle session
/// (2–5 range).
pub const MB_ARTIST_RELATIONS_PER_SESSION: usize = 4;

/// Number of unenriched library items trickled per background session (5–10
/// range) so startup never bursts.
pub const TRICKLE_ITEMS_PER_SESSION: usize = 8;

/// Periodic trickle interval on Desktop while the window stays open (30 min).
pub const TRICKLE_INTERVAL_S: u64 = 30 * 60;

/// Maximum unowned artist leads handed to the active catalog provider per
/// refresh (default 4, within the 3–5 range).
pub const MAX_ARTIST_LEADS_PER_REFRESH: usize = 4;

/// Hard upper ceiling on artist leads resolved per refresh (3–5 range).
pub const MAX_ARTIST_LEADS_HARD_CAP: usize = 5;

/// Maximum community tags retained per entity after sorting by vote count.
pub const MAX_TAGS_PER_ENTITY: usize = 12;

/// Triangulation bonus multiplier per additional independent user seed beyond 1.
pub const TRIANGULATION_MULTI_SEED_BOOST: f32 = 0.55;

/// Triangulation bonus added when an artist lead is corroborated across
/// multiple independent providers (e.g. ListenBrainz + MusicBrainz or Qobuz).
pub const TRIANGULATION_CORROBORATION_BOOST: f32 = 0.45;

/// Default ListenBrainz Labs similar-artists algorithms (tried in order before
/// dynamic discovery on HTTP 400).
pub const DEFAULT_SIMILAR_ARTISTS_ALGORITHMS: &[&str] = &[
    "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30",
    "session_based_days_9000_session_300_contribution_5_threshold_15_limit_50_skip_30",
    "session_based_days_1825_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30",
];

/// Default ListenBrainz Labs similar-recordings algorithms (tried in order
/// before dynamic discovery on HTTP 400).
pub const DEFAULT_SIMILAR_RECORDINGS_ALGORITHMS: &[&str] = &[
    "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30",
    "session_based_days_9000_session_300_contribution_5_threshold_15_limit_50_skip_30",
    "session_based_days_1825_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30",
];

/// Compliant MusicBrainz / ListenBrainz `User-Agent` header naming the app,
/// version, and project contact URL.
pub fn user_agent(app_version: &str) -> String {
    let v = app_version.trim();
    let ver = if v.is_empty() { "0.0.0" } else { v };
    format!("Resonance/{ver} (+{PROJECT_CONTACT_URL})")
}

// ── Generic input descriptors (zero catalog-vendor coupling) ─────────────────

/// Provider-agnostic description of a track to enrich.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityDescriptor {
    /// Caller's external track identifier (e.g. catalog track ID).
    pub local_track_id: String,
    /// Caller's external artist identifier (optional).
    pub local_artist_id: String,
    /// Caller's external album identifier (optional).
    pub local_album_id: String,
    pub artist_name: String,
    pub title: String,
    pub album_title: String,
    pub isrc: String,
    pub upc: String,
}

/// Provider-agnostic description of an artist to enrich with relations.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistDescriptor {
    pub local_artist_id: String,
    pub name: String,
}

// ── Pure request planner types ───────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MetaBrainzHost {
    MusicBrainz,
    ListenBrainz,
    ListenBrainzLabs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedRequest {
    pub method: HttpMethod,
    pub host: MetaBrainzHost,
    pub url: String,
    pub cache_namespace: &'static str,
    pub cache_key: String,
    pub body: Option<String>,
}

/// RFC-3986 percent encoding for query parameter values and path segments.
pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for b in input.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(b as char);
        } else {
            out.push('%');
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

/// Normalize an ISRC by trimming whitespace/hyphens and uppercasing.
/// Returns `None` if the normalized string does not look like a 12-char ISRC.
pub fn normalize_isrc(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.len() == 12 {
        Some(cleaned)
    } else {
        None
    }
}

/// Normalize an entity/artist name for case- and whitespace-insensitive matching.
pub fn normalize_name(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Stable cache key for a ListenBrainz metadata lookup by `(artist, title, release)`.
pub fn lb_lookup_cache_key(artist_name: &str, recording_name: &str, release_name: &str) -> String {
    format!(
        "{}|{}|{}",
        normalize_name(artist_name),
        normalize_name(recording_name),
        normalize_name(release_name),
    )
}

/// Split `items` into deduplicated batches of size `batch_size` (clamped to
/// `1..=LB_META_MAX_BATCH_SIZE`).
pub fn split_batches(items: &[String], batch_size: usize) -> Vec<Vec<String>> {
    let size = batch_size.clamp(1, LB_META_MAX_BATCH_SIZE);
    let mut seen = HashSet::new();
    let deduped: Vec<String> = items
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && seen.insert(s.clone()))
        .collect();
    deduped.chunks(size).map(|c| c.to_vec()).collect()
}

// ── 1. MBID Resolution Planners & Parsers ────────────────────────────────────

/// Plan `GET {base}/ws/2/isrc/{ISRC}?inc=artist-credits&fmt=json`.
pub fn plan_mb_isrc_lookup(base_url: &str, isrc: &str) -> Option<PlannedRequest> {
    let norm = normalize_isrc(isrc)?;
    let base = base_url.trim_end_matches('/');
    Some(PlannedRequest {
        method: HttpMethod::Get,
        host: MetaBrainzHost::MusicBrainz,
        url: format!(
            "{base}/ws/2/isrc/{}?inc=artist-credits&fmt=json",
            percent_encode(&norm)
        ),
        cache_namespace: "mb/isrc",
        cache_key: norm,
        body: None,
    })
}

/// Plan `GET {base}/1/metadata/lookup/?artist_name=...&recording_name=...[&release_name=...]`.
pub fn plan_lb_metadata_lookup(
    base_url: &str,
    artist_name: &str,
    recording_name: &str,
    release_name: &str,
) -> Option<PlannedRequest> {
    let artist = artist_name.trim();
    let rec = recording_name.trim();
    if artist.is_empty() || rec.is_empty() {
        return None;
    }
    let release = release_name.trim();
    let base = base_url.trim_end_matches('/');
    let mut url = format!(
        "{base}/1/metadata/lookup/?artist_name={}&recording_name={}",
        percent_encode(artist),
        percent_encode(rec),
    );
    if !release.is_empty() {
        url.push_str("&release_name=");
        url.push_str(&percent_encode(release));
    }
    Some(PlannedRequest {
        method: HttpMethod::Get,
        host: MetaBrainzHost::ListenBrainz,
        url,
        cache_namespace: "lb/lookup",
        cache_key: lb_lookup_cache_key(artist, rec, release),
        body: None,
    })
}

/// Resolved MusicBrainz identifiers for a recording and its credited artists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedRecording {
    pub recording_mbid: String,
    pub title: String,
    pub artist_mbids: Vec<String>,
    pub artist_names: Vec<String>,
    pub release_mbid: Option<String>,
}

/// Parse MusicBrainz `/ws/2/isrc/{ISRC}?inc=artist-credits&fmt=json`.
pub fn parse_mb_isrc_response(json_str: &str) -> Result<Vec<ResolvedRecording>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("mb isrc json: {e}"))?;
    let Some(recordings) = v.get("recordings").and_then(|r| r.as_array()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for rec in recordings {
        let Some(rec_id) = rec
            .get("id")
            .and_then(|s| s.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let title = rec
            .get("title")
            .and_then(|s| s.as_str())
            .unwrap_or_default()
            .trim()
            .to_string();
        let mut artist_mbids = Vec::new();
        let mut artist_names = Vec::new();
        if let Some(credits) = rec.get("artist-credit").and_then(|c| c.as_array()) {
            for credit in credits {
                if let Some(artist) = credit.get("artist") {
                    if let Some(aid) = artist
                        .get("id")
                        .and_then(|s| s.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        if !artist_mbids.iter().any(|x| x == aid) {
                            artist_mbids.push(aid.to_string());
                        }
                    }
                    let aname = artist
                        .get("name")
                        .and_then(|s| s.as_str())
                        .or_else(|| credit.get("name").and_then(|s| s.as_str()))
                        .unwrap_or_default()
                        .trim();
                    if !aname.is_empty() && !artist_names.iter().any(|x| x == aname) {
                        artist_names.push(aname.to_string());
                    }
                }
            }
        }
        out.push(ResolvedRecording {
            recording_mbid: rec_id.to_string(),
            title,
            artist_mbids,
            artist_names,
            release_mbid: None,
        });
    }
    Ok(out)
}

/// Parse ListenBrainz `/1/metadata/lookup/` response. Returns `Ok(None)` when
/// ListenBrainz returned an empty object `{}` (no match).
pub fn parse_lb_lookup_response(json_str: &str) -> Result<Option<ResolvedRecording>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("lb lookup json: {e}"))?;
    let Some(rec_id) = v
        .get("recording_mbid")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(None);
    };
    let title = v
        .get("recording_name")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    let artist_mbids: Vec<String> = v
        .get("artist_mbids")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::trim).filter(|s| !s.is_empty()))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut artist_names = Vec::new();
    if let Some(ac) = v
        .get("artist_credit_name")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        artist_names.push(ac.to_string());
    }
    let release_mbid = v
        .get("release_mbid")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok(Some(ResolvedRecording {
        recording_mbid: rec_id.to_string(),
        title,
        artist_mbids,
        artist_names,
        release_mbid,
    }))
}

// ── 2. ListenBrainz v1 Bulk Metadata Planners, Splitters & Parsers ───────────

/// Plan `POST {base}/1/metadata/recording/` with
/// `{"recording_mbids": [...], "inc": "artist tag release"}`.
pub fn plan_lb_recording_metadata_batch(
    base_url: &str,
    recording_mbids: &[String],
) -> Option<PlannedRequest> {
    if recording_mbids.is_empty() {
        return None;
    }
    let base = base_url.trim_end_matches('/');
    let payload = serde_json::json!({
        "recording_mbids": recording_mbids,
        "inc": "artist tag release",
    });
    Some(PlannedRequest {
        method: HttpMethod::Post,
        host: MetaBrainzHost::ListenBrainz,
        url: format!("{base}/1/metadata/recording/"),
        cache_namespace: "lb/meta_rec",
        cache_key: recording_mbids.join(","),
        body: Some(payload.to_string()),
    })
}

/// Plan `POST {base}/1/metadata/artist/` with
/// `{"artist_mbids": [...], "inc": "tag"}`.
pub fn plan_lb_artist_metadata_batch(
    base_url: &str,
    artist_mbids: &[String],
) -> Option<PlannedRequest> {
    if artist_mbids.is_empty() {
        return None;
    }
    let base = base_url.trim_end_matches('/');
    let payload = serde_json::json!({
        "artist_mbids": artist_mbids,
        "inc": "tag",
    });
    Some(PlannedRequest {
        method: HttpMethod::Post,
        host: MetaBrainzHost::ListenBrainz,
        url: format!("{base}/1/metadata/artist/"),
        cache_namespace: "lb/meta_artist",
        cache_key: artist_mbids.join(","),
        body: Some(payload.to_string()),
    })
}

/// Split a bulk ListenBrainz `/1/metadata/recording/` response (`{"<mbid>": {...}}`)
/// into per-MBID JSON strings so each recording caches independently in `lb/meta_rec`.
pub fn split_lb_recording_metadata_response(
    json_str: &str,
) -> Result<BTreeMap<String, String>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("lb meta recording json: {e}"))?;
    let mut out = BTreeMap::new();
    if let Some(obj) = v.as_object() {
        for (mbid, entry) in obj {
            let key = mbid.trim();
            if key.is_empty() || entry.is_null() {
                continue;
            }
            out.insert(key.to_string(), entry.to_string());
        }
    }
    Ok(out)
}

/// Split a bulk ListenBrainz `/1/metadata/artist/` response (JSON array of
/// `{"artist_mbid": "...", ...}`, or object keyed by MBID) into per-MBID JSON
/// strings so each artist caches independently in `lb/meta_artist`.
pub fn split_lb_artist_metadata_response(
    json_str: &str,
) -> Result<BTreeMap<String, String>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("lb meta artist json: {e}"))?;
    let mut out = BTreeMap::new();
    if let Some(arr) = v.as_array() {
        for entry in arr {
            if let Some(mbid) = entry
                .get("artist_mbid")
                .and_then(|s| s.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                out.insert(mbid.to_string(), entry.to_string());
            }
        }
    } else if let Some(obj) = v.as_object() {
        for (mbid, entry) in obj {
            let key = mbid.trim();
            if key.is_empty() || entry.is_null() {
                continue;
            }
            out.insert(key.to_string(), entry.to_string());
        }
    }
    Ok(out)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LbRecordingMeta {
    pub recording_mbid: String,
    pub artist_mbids: Vec<String>,
    pub recording_tags: Vec<WeightedTag>,
    pub artist_tags: Vec<WeightedTag>,
    pub release_group_tags: Vec<WeightedTag>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LbArtistMeta {
    pub artist_mbid: String,
    pub name: String,
    pub tags: Vec<WeightedTag>,
}

fn parse_tag_array(arr: Option<&Vec<serde_json::Value>>, scale: f32) -> Vec<WeightedTag> {
    let Some(items) = arr else {
        return Vec::new();
    };
    let mut by_key: HashMap<String, (String, f32)> = HashMap::new();
    for item in items {
        let name = item
            .get("tag")
            .or_else(|| item.get("name"))
            .and_then(|s| s.as_str())
            .unwrap_or_default()
            .trim();
        if name.is_empty() {
            continue;
        }
        let raw_count = item
            .get("count")
            .and_then(|c| c.as_f64())
            .unwrap_or(1.0);
        if raw_count <= 0.0 || !raw_count.is_finite() {
            continue;
        }
        // Log-compress vote counts so a 500-vote generic tag does not crush a
        // 10-vote subgenre tag.
        let w = (1.0 + raw_count.ln_1p() as f32) * scale;
        let key = name.to_ascii_lowercase();
        let slot = by_key.entry(key).or_insert_with(|| (name.to_string(), 0.0));
        slot.1 = slot.1.max(w);
    }
    let mut tags: Vec<WeightedTag> = by_key
        .into_values()
        .map(|(name, weight)| WeightedTag { name, weight })
        .collect();
    tags.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.name.cmp(&b.name))
    });
    tags.truncate(MAX_TAGS_PER_ENTITY);
    tags
}

/// Merge multiple weighted tag slices keeping the strongest weight per
/// lowercased tag, capped at [`MAX_TAGS_PER_ENTITY`].
pub fn merge_weighted_tags(groups: &[&[WeightedTag]]) -> Vec<WeightedTag> {
    let mut by_key: HashMap<String, (String, f32)> = HashMap::new();
    for group in groups {
        for wt in *group {
            let trimmed = wt.name.trim();
            if trimmed.is_empty() || wt.weight <= 0.0 || !wt.weight.is_finite() {
                continue;
            }
            let key = trimmed.to_ascii_lowercase();
            let slot = by_key
                .entry(key)
                .or_insert_with(|| (trimmed.to_string(), 0.0));
            slot.1 = slot.1.max(wt.weight);
        }
    }
    let mut out: Vec<WeightedTag> = by_key
        .into_values()
        .map(|(name, weight)| WeightedTag { name, weight })
        .collect();
    out.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.name.cmp(&b.name))
    });
    out.truncate(MAX_TAGS_PER_ENTITY);
    out
}

/// Parse one cached entry from `lb/meta_rec`.
pub fn parse_lb_recording_metadata_entry(
    mbid: &str,
    json_str: &str,
) -> Result<LbRecordingMeta, String> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("lb meta_rec entry json: {e}"))?;
    let mut artist_mbids = Vec::new();
    if let Some(artists) = v
        .get("artist")
        .and_then(|a| a.get("artists"))
        .and_then(|arr| arr.as_array())
    {
        for a in artists {
            if let Some(id) = a
                .get("artist_mbid")
                .and_then(|s| s.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if !artist_mbids.iter().any(|x| x == id) {
                    artist_mbids.push(id.to_string());
                }
            }
        }
    }
    let tag_obj = v.get("tag");
    let recording_tags =
        parse_tag_array(tag_obj.and_then(|t| t.get("recording")).and_then(|a| a.as_array()), 1.0);
    let artist_tags =
        parse_tag_array(tag_obj.and_then(|t| t.get("artist")).and_then(|a| a.as_array()), 0.85);
    let release_group_tags = parse_tag_array(
        tag_obj
            .and_then(|t| t.get("release_group"))
            .and_then(|a| a.as_array()),
        0.90,
    );
    Ok(LbRecordingMeta {
        recording_mbid: mbid.to_string(),
        artist_mbids,
        recording_tags,
        artist_tags,
        release_group_tags,
    })
}

/// Parse one cached entry from `lb/meta_artist`.
pub fn parse_lb_artist_metadata_entry(mbid: &str, json_str: &str) -> Result<LbArtistMeta, String> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("lb meta_artist entry json: {e}"))?;
    let name = v
        .get("name")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    let arr = v
        .get("tag")
        .and_then(|t| t.get("artist"))
        .and_then(|a| a.as_array())
        .or_else(|| v.get("tags").and_then(|a| a.as_array()));
    let tags = parse_tag_array(arr, 1.0);
    Ok(LbArtistMeta {
        artist_mbid: mbid.to_string(),
        name,
        tags,
    })
}

// ── 3. Selective MusicBrainz Artist/Label Relations ──────────────────────────

/// Plan `GET {base}/ws/2/artist/{mbid}?inc=tags+artist-rels+label-rels&fmt=json`.
pub fn plan_mb_artist_relations(base_url: &str, artist_mbid: &str) -> Option<PlannedRequest> {
    let mbid = artist_mbid.trim();
    if mbid.is_empty() {
        return None;
    }
    let base = base_url.trim_end_matches('/');
    Some(PlannedRequest {
        method: HttpMethod::Get,
        host: MetaBrainzHost::MusicBrainz,
        url: format!(
            "{base}/ws/2/artist/{}?inc=tags+artist-rels+label-rels&fmt=json",
            percent_encode(mbid)
        ),
        cache_namespace: "mb/artist",
        cache_key: mbid.to_string(),
        body: None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MbArtistRelation {
    pub related_mbid: String,
    pub related_name: String,
    pub role: CreditRole,
    /// True when the related artist is a band/side-project/solo-member/collaborator
    /// worth surfacing as an artist discovery lead.
    pub is_artist_lead: bool,
    /// The shared person bridging the queried artist and `related_name` so both
    /// entities carry the same `CreditLink::person_name` for `resonance-taste`
    /// `score_credits` matching:
    /// - `forward` `member of band`/`founder` (`Laetitia Sadier` -> `Stereolab`): `"Laetitia Sadier"`
    /// - `backward` `member of band`/`founder` (`Neu!` <- `Michael Rother`): `"Michael Rother"`
    pub bridging_person: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MbArtistRelations {
    pub artist_mbid: String,
    pub artist_name: String,
    pub tags: Vec<WeightedTag>,
    pub artist_relations: Vec<MbArtistRelation>,
    pub label_metadata: Vec<LabelMetadata>,
}

fn map_mb_artist_rel_type(rel_type: &str) -> Option<CreditRole> {
    match rel_type.trim().to_ascii_lowercase().as_str() {
        "member of band" => Some(CreditRole::BandMember),
        "founder" => Some(CreditRole::Founder),
        "collaboration" | "supporting musician" | "subgroup" | "vocal" | "instrumental"
        | "is person" => Some(CreditRole::Collaborator),
        "producer" => Some(CreditRole::Producer),
        "composer" => Some(CreditRole::Composer),
        _ => None,
    }
}

/// Parse MusicBrainz `/ws/2/artist/{mbid}?inc=tags+artist-rels+label-rels&fmt=json`.
pub fn parse_mb_artist_relations(json_str: &str) -> Result<MbArtistRelations, String> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("mb artist json: {e}"))?;
    let artist_mbid = v
        .get("id")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    let artist_name = v
        .get("name")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    let tags = parse_tag_array(v.get("tags").and_then(|a| a.as_array()), 1.0);

    let mut artist_relations = Vec::new();
    let mut seen_rel = HashSet::new();
    let mut label_metadata = Vec::new();
    let mut seen_labels = HashSet::new();

    if let Some(rels) = v.get("relations").and_then(|r| r.as_array()) {
        for rel in rels {
            let target_type = rel
                .get("target-type")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let rel_type = rel
                .get("type")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let direction = rel
                .get("direction")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();

            if target_type == "artist" || (target_type.is_empty() && rel.get("artist").is_some()) {
                let Some(role) = map_mb_artist_rel_type(&rel_type) else {
                    continue;
                };
                let Some(target) = rel.get("artist") else {
                    continue;
                };
                let related_name = target
                    .get("name")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let related_mbid = target
                    .get("id")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if related_name.is_empty() || related_mbid == artist_mbid {
                    continue;
                }
                // Forward "member of band"/"founder" means this person is in `related` band
                // (bridging person = `artist_name`). Backward means `related` is a member of
                // this band (bridging person = `related_name`, surfacing solo catalogs).
                // "collaboration" / "subgroup" also point to discoverable artist entities.
                let is_artist_lead = matches!(
                    (rel_type.as_str(), direction.as_str()),
                    ("member of band", "forward")
                        | ("member of band", "backward")
                        | ("founder", "forward")
                        | ("founder", "backward")
                        | ("collaboration", _)
                        | ("subgroup", _)
                );
                let bridging_person = match (rel_type.as_str(), direction.as_str()) {
                    ("member of band" | "founder", "backward") => Some(related_name.clone()),
                    ("member of band" | "founder" | "collaboration" | "subgroup", _) => {
                        if artist_name.is_empty() {
                            None
                        } else {
                            Some(artist_name.clone())
                        }
                    }
                    _ => None,
                };
                let dedup = (related_name.to_ascii_lowercase(), role.clone());
                if seen_rel.insert(dedup) {
                    artist_relations.push(MbArtistRelation {
                        related_mbid,
                        related_name,
                        role,
                        is_artist_lead,
                        bridging_person,
                    });
                }
            } else if target_type == "label"
                || (target_type.is_empty() && rel.get("label").is_some())
            {
                let Some(lbl) = rel.get("label") else {
                    continue;
                };
                let label_name = lbl
                    .get("name")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if label_name.is_empty() {
                    continue;
                }
                let disambig = lbl
                    .get("disambiguation")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .trim();
                let parent_group = lbl
                    .get("parent_group")
                    .and_then(|s| s.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        if !disambig.is_empty() && is_conglomerate_name(disambig) {
                            Some(disambig.to_string())
                        } else if matches!(
                            rel_type.as_str(),
                            "imprint" | "label ownership" | "holding" | "parent"
                        ) && is_conglomerate_name(&label_name)
                        {
                            Some(label_name.clone())
                        } else {
                            None
                        }
                    });
                let is_cong = if is_conglomerate_name(&label_name)
                    || parent_group.as_deref().map(is_conglomerate_name).unwrap_or(false)
                {
                    Some(true)
                } else {
                    None
                };
                let key = label_name.to_ascii_lowercase();
                if seen_labels.insert(key) {
                    label_metadata.push(LabelMetadata {
                        label_key: label_name,
                        total_releases: None,
                        parent_group,
                        is_conglomerate: is_cong,
                    });
                }
            }
        }
    }

    Ok(MbArtistRelations {
        artist_mbid,
        artist_name,
        tags,
        artist_relations,
        label_metadata,
    })
}

// ── 4. Batch Co-Listen Similarity via ListenBrainz Labs ──────────────────────

/// Plan `POST {labs_base}/similar-artists/json` using the **datasethoster array
/// body**: `[{"artist_mbids": [...batch...], "algorithm": "<algorithm>"}]`.
pub fn plan_lb_similar_artists_batch(
    labs_base_url: &str,
    artist_mbids: &[String],
    algorithm: &str,
) -> Option<PlannedRequest> {
    if artist_mbids.is_empty() || algorithm.trim().is_empty() {
        return None;
    }
    let base = labs_base_url.trim_end_matches('/');
    let body = serde_json::json!([{
        "artist_mbids": artist_mbids,
        "algorithm": algorithm.trim(),
    }]);
    Some(PlannedRequest {
        method: HttpMethod::Post,
        host: MetaBrainzHost::ListenBrainzLabs,
        url: format!("{base}/similar-artists/json"),
        cache_namespace: "lb/sim_artists",
        cache_key: artist_mbids.join(","),
        body: Some(body.to_string()),
    })
}

/// Plan `POST {labs_base}/similar-recordings/json` using the **datasethoster
/// array body**: `[{"recording_mbids": [...batch...], "algorithm": "<algorithm>"}]`.
pub fn plan_lb_similar_recordings_batch(
    labs_base_url: &str,
    recording_mbids: &[String],
    algorithm: &str,
) -> Option<PlannedRequest> {
    if recording_mbids.is_empty() || algorithm.trim().is_empty() {
        return None;
    }
    let base = labs_base_url.trim_end_matches('/');
    let body = serde_json::json!([{
        "recording_mbids": recording_mbids,
        "algorithm": algorithm.trim(),
    }]);
    Some(PlannedRequest {
        method: HttpMethod::Post,
        host: MetaBrainzHost::ListenBrainzLabs,
        url: format!("{base}/similar-recordings/json"),
        cache_namespace: "lb/sim_recordings",
        cache_key: recording_mbids.join(","),
        body: Some(body.to_string()),
    })
}

/// Stable cache key for persisting the last accepted ListenBrainz Labs
/// algorithm for `endpoint` inside `ApiCache`.
pub fn lb_labs_active_algorithm_cache_key(endpoint: &str) -> String {
    format!("_active_algorithm:{}", endpoint.trim_start_matches('/'))
}

/// Plan a metadata discovery `GET` against a ListenBrainz Labs endpoint so an
/// HTTP 400 after a MetaBrainz snapshot rotation can dynamically discover the
/// currently active algorithm IDs.
pub fn plan_lb_labs_algorithm_discovery(labs_base_url: &str, endpoint: &str) -> PlannedRequest {
    let base = labs_base_url.trim_end_matches('/');
    let ep = endpoint.trim_start_matches('/');
    PlannedRequest {
        method: HttpMethod::Get,
        host: MetaBrainzHost::ListenBrainzLabs,
        url: format!("{base}/{ep}"),
        cache_namespace: "lb/sim_artists",
        cache_key: format!("algorithms:{ep}"),
        body: None,
    }
}

/// Extract valid ListenBrainz Labs algorithm identifiers (e.g.
/// `session_based_days_...`) from an HTTP 400 error body or a datasethoster
/// JSON/text metadata listing.
pub fn extract_labs_algorithms(body: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();

    // First try structured JSON arrays/objects if valid JSON.
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        collect_algo_strings(&v, &mut seen, &mut found);
    }

    // Also scan plain text / HTML / error strings for `session_based_days_*` tokens.
    let bytes = body.as_bytes();
    let needle = b"session_based_days_";
    let mut i = 0;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            let mut end = i + needle.len();
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'-')
            {
                end += 1;
            }
            let token = &body[i..end];
            if token.len() > needle.len() && seen.insert(token.to_string()) {
                found.push(token.to_string());
            }
            i = end;
        } else {
            i += 1;
        }
    }
    found
}

fn collect_algo_strings(
    v: &serde_json::Value,
    seen: &mut HashSet<String>,
    out: &mut Vec<String>,
) {
    match v {
        serde_json::Value::String(s) => {
            let t = s.trim();
            if t.starts_with("session_based_days_") && seen.insert(t.to_string()) {
                out.push(t.to_string());
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                collect_algo_strings(item, seen, out);
            }
        }
        serde_json::Value::Object(map) => {
            for val in map.values() {
                collect_algo_strings(val, seen, out);
            }
        }
        _ => {}
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SimilarArtistHit {
    pub artist_mbid: String,
    pub name: String,
    /// Normalized co-listen weight in `(0.0, 1.0]`.
    pub score: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SimilarRecordingHit {
    pub recording_mbid: String,
    pub recording_name: String,
    pub artist_mbid: String,
    pub artist_name: String,
    /// Normalized co-listen weight in `(0.0, 1.0]`.
    pub score: f32,
}

/// Normalize raw Labs integer/float scores within one seed bucket into `(0.15, 0.95]`.
fn normalize_labs_scores<T>(
    items: &mut [T],
    get_score: impl Fn(&T) -> f32,
    set_score: impl Fn(&mut T, f32),
) {
    let max_s = items
        .iter()
        .map(&get_score)
        .filter(|s| s.is_finite() && *s > 0.0)
        .fold(0.0f32, f32::max);
    if max_s <= 0.0 {
        return;
    }
    for item in items.iter_mut() {
        let raw = get_score(item).max(0.0);
        let norm = if max_s <= 1.0 {
            raw.clamp(0.15, 0.95)
        } else {
            (0.15 + 0.80 * (raw / max_s)).clamp(0.15, 0.95)
        };
        set_score(item, norm);
    }
}

/// Parse ListenBrainz Labs `/similar-artists/json` response into a per-seed-MBID
/// map so each seed caches independently in `lb/sim_artists`.
///
/// Supports both datasethoster's flat array rows (`reference_mbid` / `seed_mbid`
/// or single-seed fallback) and grouped `{"artist_mbid": seed, "similar_artists": [...]}`
/// rows.
pub fn parse_lb_similar_artists_response(
    json_str: &str,
    requested_seeds: &[String],
) -> Result<BTreeMap<String, Vec<SimilarArtistHit>>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("lb similar artists json: {e}"))?;
    let Some(arr) = v.as_array() else {
        return Ok(BTreeMap::new());
    };
    let single_seed = if requested_seeds.len() == 1 {
        Some(requested_seeds[0].as_str())
    } else {
        None
    };

    let mut per_seed: BTreeMap<String, Vec<SimilarArtistHit>> = BTreeMap::new();

    for row in arr {
        // Grouped shape: { "artist_mbid": "<seed>", "similar_artists": [ ... ] }
        if let Some(children) = row.get("similar_artists").and_then(|c| c.as_array()) {
            let seed = row
                .get("artist_mbid")
                .or_else(|| row.get("reference_mbid"))
                .and_then(|s| s.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(single_seed);
            let Some(seed_id) = seed else { continue };
            let bucket = per_seed.entry(seed_id.to_string()).or_default();
            for ch in children {
                if let Some(hit) = parse_similar_artist_item(ch, seed_id) {
                    bucket.push(hit);
                }
            }
            continue;
        }

        // Flat datasethoster row: { "artist_mbid": "<cand>", "name": "...", "score": 123, "reference_mbid": "<seed>" }
        let seed = row
            .get("reference_mbid")
            .or_else(|| row.get("seed_artist_mbid"))
            .or_else(|| row.get("seed_mbid"))
            .and_then(|s| s.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(single_seed);
        let Some(seed_id) = seed else {
            // When multiple seeds were batched without a reference_mbid field,
            // attribute to all requested seeds only if explicitly single-seed;
            // otherwise skip ambiguous rows rather than misattributing.
            continue;
        };
        if let Some(hit) = parse_similar_artist_item(row, seed_id) {
            per_seed.entry(seed_id.to_string()).or_default().push(hit);
        }
    }

    for hits in per_seed.values_mut() {
        normalize_labs_scores(hits, |h| h.score, |h, v| h.score = v);
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.artist_mbid.cmp(&b.artist_mbid))
        });
    }
    Ok(per_seed)
}

fn parse_similar_artist_item(v: &serde_json::Value, seed_mbid: &str) -> Option<SimilarArtistHit> {
    let mbid = v
        .get("similar_artist_mbid")
        .or_else(|| v.get("artist_mbid"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if mbid == seed_mbid {
        return None;
    }
    let name = v
        .get("name")
        .or_else(|| v.get("artist_name"))
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    if name.is_empty() {
        return None;
    }
    let score = v
        .get("score")
        .and_then(|n| n.as_f64())
        .unwrap_or(0.5) as f32;
    if !score.is_finite() || score <= 0.0 {
        return None;
    }
    Some(SimilarArtistHit {
        artist_mbid: mbid.to_string(),
        name,
        score,
    })
}

/// Parse ListenBrainz Labs `/similar-recordings/json` response into a
/// per-seed-recording-MBID map for independent `lb/sim_recordings` caching.
pub fn parse_lb_similar_recordings_response(
    json_str: &str,
    requested_seeds: &[String],
) -> Result<BTreeMap<String, Vec<SimilarRecordingHit>>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("lb similar recordings json: {e}"))?;
    let Some(arr) = v.as_array() else {
        return Ok(BTreeMap::new());
    };
    let single_seed = if requested_seeds.len() == 1 {
        Some(requested_seeds[0].as_str())
    } else {
        None
    };

    let mut per_seed: BTreeMap<String, Vec<SimilarRecordingHit>> = BTreeMap::new();

    for row in arr {
        if let Some(children) = row.get("similar_recordings").and_then(|c| c.as_array()) {
            let seed = row
                .get("recording_mbid")
                .or_else(|| row.get("reference_mbid"))
                .and_then(|s| s.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(single_seed);
            let Some(seed_id) = seed else { continue };
            let bucket = per_seed.entry(seed_id.to_string()).or_default();
            for ch in children {
                if let Some(hit) = parse_similar_recording_item(ch, seed_id) {
                    bucket.push(hit);
                }
            }
            continue;
        }

        let seed = row
            .get("reference_mbid")
            .or_else(|| row.get("seed_recording_mbid"))
            .or_else(|| row.get("seed_mbid"))
            .and_then(|s| s.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(single_seed);
        let Some(seed_id) = seed else { continue };
        if let Some(hit) = parse_similar_recording_item(row, seed_id) {
            per_seed.entry(seed_id.to_string()).or_default().push(hit);
        }
    }

    for hits in per_seed.values_mut() {
        normalize_labs_scores(hits, |h| h.score, |h, v| h.score = v);
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.recording_mbid.cmp(&b.recording_mbid))
        });
    }
    Ok(per_seed)
}

fn parse_similar_recording_item(
    v: &serde_json::Value,
    seed_mbid: &str,
) -> Option<SimilarRecordingHit> {
    let rec_mbid = v
        .get("similar_recording_mbid")
        .or_else(|| v.get("recording_mbid"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if rec_mbid == seed_mbid {
        return None;
    }
    let recording_name = v
        .get("recording_name")
        .or_else(|| v.get("name"))
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    let artist_mbid = v
        .get("artist_mbid")
        .or_else(|| {
            v.get("artist_mbids")
                .and_then(|a| a.as_array())
                .and_then(|a| a.first())
        })
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    let artist_name = v
        .get("artist_credit_name")
        .or_else(|| v.get("artist_name"))
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    if artist_name.is_empty() && recording_name.is_empty() {
        return None;
    }
    let score = v
        .get("score")
        .and_then(|n| n.as_f64())
        .unwrap_or(0.5) as f32;
    if !score.is_finite() || score <= 0.0 {
        return None;
    }
    Some(SimilarRecordingHit {
        recording_mbid: rec_mbid.to_string(),
        recording_name,
        artist_mbid,
        artist_name,
        score,
    })
}

// ── 5. Multi-Seed Triangulation & Artist Lead Ranking ────────────────────────

/// One raw endorsement of a candidate artist before triangulation.
#[derive(Clone, Debug, PartialEq)]
pub struct RawArtistLeadEdge {
    pub candidate_mbid: String,
    pub candidate_name: String,
    pub seed_local_artist_id: String,
    pub seed_artist_name: String,
    pub score: f32,
    pub provider: String,
    pub via_band_member: Option<String>,
}

/// Triangulated, deduplicated unowned artist lead ready to hand to the active
/// catalog provider for budgeted resolution (`catalog/search` + `artist/get`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArtistLead {
    pub artist_mbid: String,
    pub artist_name: String,
    pub seed_local_artist_ids: Vec<String>,
    pub seed_artist_names: Vec<String>,
    pub providers: Vec<String>,
    pub max_score: f32,
    pub combined_score: f32,
    pub seed_count: usize,
    pub via_band_member: Option<String>,
}

/// Aggregate raw artist leads locally, filter out already-owned artists, and
/// rank candidates endorsed by ≥2 independent user seeds or corroborated across
/// independent providers first, returning at most `max_leads` (default 3–5).
pub fn triangulate_artist_leads(
    edges: &[RawArtistLeadEdge],
    owned_artist_names: &HashSet<String>,
    corroborated_artist_names: &HashSet<String>,
    max_leads: usize,
) -> Vec<ArtistLead> {
    if max_leads == 0 || edges.is_empty() {
        return Vec::new();
    }

    struct Acc {
        artist_mbid: String,
        artist_name: String,
        seed_ids: Vec<String>,
        seed_names: Vec<String>,
        providers: Vec<String>,
        score_sum: f32,
        max_score: f32,
        via_band_member: Option<String>,
    }

    let owned_norm: HashSet<String> = owned_artist_names.iter().map(|s| normalize_name(s)).collect();
    let corrob_norm: HashSet<String> = corroborated_artist_names
        .iter()
        .map(|s| normalize_name(s))
        .collect();

    let mut buckets: HashMap<String, Acc> = HashMap::new();

    for edge in edges {
        let name = edge.candidate_name.trim();
        let norm = normalize_name(name);
        if norm.is_empty() || owned_norm.contains(&norm) {
            continue;
        }
        let w = edge.score.clamp(0.0, 1.0);
        if w <= 0.0 || !w.is_finite() {
            continue;
        }
        let acc = buckets.entry(norm.clone()).or_insert_with(|| Acc {
            artist_mbid: edge.candidate_mbid.trim().to_string(),
            artist_name: name.to_string(),
            seed_ids: Vec::new(),
            seed_names: Vec::new(),
            providers: Vec::new(),
            score_sum: 0.0,
            max_score: 0.0,
            via_band_member: None,
        });
        if acc.artist_mbid.is_empty() && !edge.candidate_mbid.trim().is_empty() {
            acc.artist_mbid = edge.candidate_mbid.trim().to_string();
        }
        let sid = edge.seed_local_artist_id.trim();
        if !sid.is_empty() && !acc.seed_ids.iter().any(|x| x == sid) {
            acc.seed_ids.push(sid.to_string());
        }
        let sname = edge.seed_artist_name.trim();
        if !sname.is_empty() && !acc.seed_names.iter().any(|x| x.eq_ignore_ascii_case(sname)) {
            acc.seed_names.push(sname.to_string());
        }
        let prov = edge.provider.trim();
        if !prov.is_empty() && !acc.providers.iter().any(|x| x == prov) {
            acc.providers.push(prov.to_string());
        }
        if acc.via_band_member.is_none() {
            acc.via_band_member = edge
                .via_band_member
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
        acc.score_sum += w;
        acc.max_score = acc.max_score.max(w);
    }

    let mut ranked: Vec<(bool, ArtistLead)> = buckets
        .into_iter()
        .map(|(norm, acc)| {
            let seed_count = acc.seed_ids.len().max(acc.seed_names.len()).max(1);
            let extra_seeds = seed_count.saturating_sub(1).min(4) as f32;
            let external_corroborated = corrob_norm.contains(&norm);
            let provider_count = acc.providers.len() + usize::from(external_corroborated);
            let multi_provider = provider_count >= 2;
            let triangulated = seed_count >= 2 || multi_provider;

            let combined = acc.max_score
                + 0.25 * (acc.score_sum - acc.max_score).min(2.0)
                + extra_seeds * TRIANGULATION_MULTI_SEED_BOOST
                + if multi_provider {
                    TRIANGULATION_CORROBORATION_BOOST
                } else {
                    0.0
                };

            (
                triangulated,
                ArtistLead {
                    artist_mbid: acc.artist_mbid,
                    artist_name: acc.artist_name,
                    seed_local_artist_ids: acc.seed_ids,
                    seed_artist_names: acc.seed_names,
                    providers: acc.providers,
                    max_score: acc.max_score,
                    combined_score: combined,
                    seed_count,
                    via_band_member: acc.via_band_member,
                },
            )
        })
        .collect();

    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.combined_score.total_cmp(&a.1.combined_score))
            .then_with(|| b.1.seed_count.cmp(&a.1.seed_count))
            .then_with(|| a.1.artist_name.cmp(&b.1.artist_name))
    });
    ranked.truncate(max_leads);
    ranked.into_iter().map(|(_, lead)| lead).collect()
}

// ── 6. Generic SignalContribution Mappers ────────────────────────────────────

/// Map a parsed ListenBrainz recording metadata entry onto generic
/// `resonance_taste::EntityTags` for the matching catalogue track (and
/// optionally its artist).
pub fn map_lb_recording_to_signals(
    meta: &LbRecordingMeta,
    track_cat_id: usize,
    artist_cat_id: Option<usize>,
    out: &mut SignalContribution,
) {
    out.provider = PROVIDER_LISTENBRAINZ.to_string();
    let track_tags = merge_weighted_tags(&[&meta.recording_tags, &meta.release_group_tags]);
    if !track_tags.is_empty() {
        out.entity_tags.push(EntityTags {
            target: EntityTarget::Track { id: track_cat_id },
            tags: track_tags,
        });
    }
    if let Some(aid) = artist_cat_id {
        if !meta.artist_tags.is_empty() {
            out.entity_tags.push(EntityTags {
                target: EntityTarget::Artist { id: aid },
                tags: meta.artist_tags.clone(),
            });
        }
    }
}

/// Map a parsed ListenBrainz artist metadata entry onto generic
/// `resonance_taste::EntityTags`.
pub fn map_lb_artist_to_signals(
    meta: &LbArtistMeta,
    artist_cat_id: usize,
    out: &mut SignalContribution,
) {
    out.provider = PROVIDER_LISTENBRAINZ.to_string();
    if !meta.tags.is_empty() {
        out.entity_tags.push(EntityTags {
            target: EntityTarget::Artist { id: artist_cat_id },
            tags: meta.tags.clone(),
        });
    }
}

/// Map parsed MusicBrainz artist relations (`tags`, `artist-rels`, `label-rels`)
/// onto a generic `SignalContribution("musicbrainz")`.
pub fn map_mb_artist_relations_to_signals(
    rels: &MbArtistRelations,
    artist_cat_id: usize,
    out: &mut SignalContribution,
) {
    out.provider = PROVIDER_MUSICBRAINZ.to_string();
    if !rels.tags.is_empty() {
        out.entity_tags.push(EntityTags {
            target: EntityTarget::Artist { id: artist_cat_id },
            tags: rels.tags.clone(),
        });
    }
    let mut seen_credit: HashSet<(String, CreditRole)> = HashSet::new();
    for ar in &rels.artist_relations {
        let via = if rels.artist_name.is_empty() {
            None
        } else {
            Some(rels.artist_name.clone())
        };
        if seen_credit.insert((ar.related_name.to_ascii_lowercase(), ar.role.clone())) {
            out.credits.push(CreditLink {
                target: EntityTarget::Artist { id: artist_cat_id },
                person_name: ar.related_name.clone(),
                role: ar.role.clone(),
                via_artist_name: via.clone(),
            });
        }
        // For forward relations (e.g. person "Laetitia Sadier" -> band "Stereolab"),
        // also attach the bridging person ("Laetitia Sadier") onto the seed artist
        // so `score_credits` matches when the resolved band carries that member.
        if let Some(ref bridge) = ar.bridging_person {
            if !bridge.eq_ignore_ascii_case(&ar.related_name)
                && seen_credit.insert((bridge.to_ascii_lowercase(), ar.role.clone()))
            {
                out.credits.push(CreditLink {
                    target: EntityTarget::Artist { id: artist_cat_id },
                    person_name: bridge.clone(),
                    role: ar.role.clone(),
                    via_artist_name: via,
                });
            }
        }
    }
    for lm in &rels.label_metadata {
        out.labels.push(lm.clone());
    }
}

/// Map a resolved ListenBrainz Labs co-listen edge between a catalogue seed
/// artist and a catalogue candidate artist onto `SignalContribution("listenbrainz")`.
pub fn push_colisten_edge(
    seed_artist_cat_id: usize,
    candidate_artist_cat_id: usize,
    weight: f32,
    out: &mut SignalContribution,
) {
    out.provider = PROVIDER_LISTENBRAINZ.to_string();
    if seed_artist_cat_id == candidate_artist_cat_id || weight <= 0.0 {
        return;
    }
    out.similarity_edges.push(SimilarityEdge {
        seed: EntityTarget::Artist {
            id: seed_artist_cat_id,
        },
        candidate: EntityTarget::Artist {
            id: candidate_artist_cat_id,
        },
        weight: weight.clamp(0.0, 1.0),
        kind: SimilarityKind::CoListen,
    });
}

// ── 7. Background Trickle Selectors ──────────────────────────────────────────

/// Select up to `limit` (5–10) unenriched library tracks for one background
/// trickle pass, preferring items with valid ISRCs first while still covering
/// non-ISRC items.
pub fn select_trickle_items(
    items: &[EntityDescriptor],
    already_enriched_track_ids: &HashSet<String>,
    limit: usize,
) -> Vec<EntityDescriptor> {
    if limit == 0 || items.is_empty() {
        return Vec::new();
    }
    let mut with_isrc = Vec::new();
    let mut without_isrc = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let id = item.local_track_id.trim();
        if id.is_empty() || already_enriched_track_ids.contains(id) || !seen.insert(id.to_string())
        {
            continue;
        }
        if normalize_isrc(&item.isrc).is_some() {
            with_isrc.push(item.clone());
        } else if !item.artist_name.trim().is_empty() && !item.title.trim().is_empty() {
            without_isrc.push(item.clone());
        }
    }
    let mut out = Vec::with_capacity(limit.min(with_isrc.len() + without_isrc.len()));
    for item in with_isrc.into_iter().chain(without_isrc) {
        if out.len() >= limit {
            break;
        }
        out.push(item);
    }
    out
}

/// Select up to `limit` (2–5) unenriched top artists that have a resolved MBID
/// for selective MusicBrainz `artist-rels+label-rels` lookup.
pub fn select_artist_relation_targets(
    artists: &[ArtistDescriptor],
    mbid_by_local_artist: &HashMap<String, String>,
    already_enriched_mbids: &HashSet<String>,
    limit: usize,
) -> Vec<(ArtistDescriptor, String)> {
    if limit == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for ar in artists {
        if out.len() >= limit {
            break;
        }
        let Some(mbid) = mbid_by_local_artist.get(ar.local_artist_id.as_str()) else {
            continue;
        };
        let mbid = mbid.trim();
        if mbid.is_empty()
            || already_enriched_mbids.contains(mbid)
            || !seen.insert(mbid.to_string())
        {
            continue;
        }
        out.push((ar.clone(), mbid.to_string()));
    }
    out
}

// ── Unit Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agent_follows_metabrainz_contact_policy() {
        let ua = user_agent("1.31.0");
        assert_eq!(
            ua,
            "Resonance/1.31.0 (+https://github.com/trijpstra-fourlights/resonance)"
        );
    }

    #[test]
    fn mb_isrc_planner_and_parser_extract_recording_and_artist_credits() {
        let req = plan_mb_isrc_lookup(MUSICBRAINZ_BASE_URL, "gb-ind-24-00001").unwrap();
        assert_eq!(req.method, HttpMethod::Get);
        assert_eq!(req.host, MetaBrainzHost::MusicBrainz);
        assert_eq!(req.cache_namespace, "mb/isrc");
        assert_eq!(req.cache_key, "GBIND2400001");
        assert_eq!(
            req.url,
            "https://musicbrainz.org/ws/2/isrc/GBIND2400001?inc=artist-credits&fmt=json"
        );
        assert!(plan_mb_isrc_lookup(MUSICBRAINZ_BASE_URL, "short").is_none());

        let body = r#"{
            "isrc": "GBIND2400001",
            "recordings": [
                {
                    "id": "rec-mbid-1",
                    "title": "Hallogallo",
                    "artist-credit": [
                        {
                            "name": "Neu!",
                            "artist": { "id": "art-mbid-neu", "name": "Neu!" }
                        }
                    ]
                }
            ]
        }"#;
        let recs = parse_mb_isrc_response(body).unwrap();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].recording_mbid, "rec-mbid-1");
        assert_eq!(recs[0].artist_mbids, vec!["art-mbid-neu"]);
        assert_eq!(recs[0].artist_names, vec!["Neu!"]);
    }

    #[test]
    fn lb_lookup_planner_and_parser_handle_hits_and_empty_misses() {
        let req = plan_lb_metadata_lookup(
            LISTENBRAINZ_BASE_URL,
            "Can",
            "Vitamin C",
            "Ege Bamyasi",
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Get);
        assert_eq!(req.host, MetaBrainzHost::ListenBrainz);
        assert_eq!(req.cache_namespace, "lb/lookup");
        assert!(req.url.contains("artist_name=Can"));
        assert!(req.url.contains("recording_name=Vitamin%20C"));
        assert!(req.url.contains("release_name=Ege%20Bamyasi"));

        let hit = r#"{
            "artist_credit_name": "Can",
            "artist_mbids": ["art-can"],
            "recording_mbid": "rec-vitc",
            "recording_name": "Vitamin C",
            "release_mbid": "rel-ege"
        }"#;
        let parsed = parse_lb_lookup_response(hit).unwrap().unwrap();
        assert_eq!(parsed.recording_mbid, "rec-vitc");
        assert_eq!(parsed.artist_mbids, vec!["art-can"]);
        assert_eq!(parsed.release_mbid.as_deref(), Some("rel-ege"));

        assert_eq!(parse_lb_lookup_response("{}").unwrap(), None);
    }

    #[test]
    fn lb_v1_bulk_metadata_batches_and_splits_per_mbid() {
        let ids: Vec<String> = (0..120).map(|i| format!("rec-{i}")).collect();
        let batches = split_batches(&ids, LB_META_BATCH_SIZE);
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].len(), 50);
        assert_eq!(batches[1].len(), 50);
        assert_eq!(batches[2].len(), 20);

        let req = plan_lb_recording_metadata_batch(LISTENBRAINZ_BASE_URL, &batches[0]).unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.url, "https://api.listenbrainz.org/1/metadata/recording/");
        let payload: serde_json::Value =
            serde_json::from_str(req.body.as_deref().unwrap()).unwrap();
        assert_eq!(payload["inc"], "artist tag release");
        assert_eq!(payload["recording_mbids"].as_array().unwrap().len(), 50);

        let bulk_rec_reply = r#"{
            "rec-0": {
                "artist": { "artists": [{"artist_mbid": "art-0", "name": "Stereolab"}] },
                "tag": {
                    "recording": [{"tag": "motorik", "count": 9}],
                    "artist": [{"tag": "krautrock", "count": 42}, {"tag": "post-rock", "count": 15}],
                    "release_group": [{"tag": "indie pop", "count": 6}]
                }
            },
            "rec-1": {
                "artist": { "artists": [{"artist_mbid": "art-1", "name": "Broadcast"}] },
                "tag": {
                    "artist": [{"tag": "hauntology", "count": 20}]
                }
            }
        }"#;
        let split = split_lb_recording_metadata_response(bulk_rec_reply).unwrap();
        assert_eq!(split.len(), 2);
        let m0 = parse_lb_recording_metadata_entry("rec-0", &split["rec-0"]).unwrap();
        assert_eq!(m0.artist_mbids, vec!["art-0"]);
        assert_eq!(m0.recording_tags[0].name, "motorik");
        assert_eq!(m0.artist_tags[0].name, "krautrock");

        let mut sig = SignalContribution::default();
        map_lb_recording_to_signals(&m0, 7, Some(3), &mut sig);
        assert_eq!(sig.provider, PROVIDER_LISTENBRAINZ);
        assert_eq!(sig.entity_tags.len(), 2);
        assert_eq!(sig.entity_tags[0].target, EntityTarget::Track { id: 7 });
        assert_eq!(sig.entity_tags[1].target, EntityTarget::Artist { id: 3 });

        // Artist bulk endpoint array response splitting.
        let bulk_art_reply = r#"[
            {
                "artist_mbid": "art-0",
                "name": "Stereolab",
                "tag": { "artist": [{"tag": "avant-pop", "count": 18}] }
            },
            {
                "artist_mbid": "art-1",
                "name": "Broadcast",
                "tag": { "artist": [{"tag": "psych-pop", "count": 11}] }
            }
        ]"#;
        let art_split = split_lb_artist_metadata_response(bulk_art_reply).unwrap();
        assert_eq!(art_split.len(), 2);
        let a0 = parse_lb_artist_metadata_entry("art-0", &art_split["art-0"]).unwrap();
        assert_eq!(a0.name, "Stereolab");
        assert_eq!(a0.tags[0].name, "avant-pop");
    }

    #[test]
    fn mb_artist_relations_emits_credits_labels_tags_and_side_project_leads() {
        let req = plan_mb_artist_relations(MUSICBRAINZ_BASE_URL, "art-mbid-1").unwrap();
        assert_eq!(
            req.url,
            "https://musicbrainz.org/ws/2/artist/art-mbid-1?inc=tags+artist-rels+label-rels&fmt=json"
        );
        let body = r#"{
            "id": "art-mbid-1",
            "name": "Laetitia Sadier",
            "tags": [{"name": "avant-pop", "count": 10}, {"name": "zeuhl", "count": 3}],
            "relations": [
                {
                    "type": "member of band",
                    "direction": "forward",
                    "target-type": "artist",
                    "artist": { "id": "art-stereolab", "name": "Stereolab" }
                },
                {
                    "type": "founder",
                    "direction": "forward",
                    "target-type": "artist",
                    "artist": { "id": "art-monade", "name": "Monade" }
                },
                {
                    "type": "collaboration",
                    "direction": "forward",
                    "target-type": "artist",
                    "artist": { "id": "art-mouse", "name": "Mouse on Mars" }
                },
                {
                    "type": "recording contract",
                    "target-type": "label",
                    "label": { "id": "lbl-1", "name": "Polydor Records", "disambiguation": "Universal Music Group imprint" }
                }
            ]
        }"#;
        let parsed = parse_mb_artist_relations(body).unwrap();
        assert_eq!(parsed.tags.len(), 2);
        assert_eq!(parsed.artist_relations.len(), 3);
        assert_eq!(parsed.artist_relations[0].role, CreditRole::BandMember);
        assert!(parsed.artist_relations[0].is_artist_lead);
        assert_eq!(parsed.artist_relations[1].role, CreditRole::Founder);
        assert_eq!(parsed.artist_relations[2].role, CreditRole::Collaborator);
        assert_eq!(parsed.label_metadata.len(), 1);
        assert_eq!(parsed.label_metadata[0].is_conglomerate, Some(true));

        let mut sig = SignalContribution::default();
        map_mb_artist_relations_to_signals(&parsed, 12, &mut sig);
        assert_eq!(sig.provider, PROVIDER_MUSICBRAINZ);
        // 3 related entities + bridging person "Laetitia Sadier" on forward roles
        assert!(sig.credits.len() >= 4);
        assert!(sig.credits.iter().any(|c| {
            c.person_name == "Laetitia Sadier" && c.role == CreditRole::BandMember
        }));
        assert_eq!(sig.labels.len(), 1);
        assert_eq!(sig.entity_tags.len(), 1);
    }

    #[test]
    fn mb_backward_band_member_surfaces_solo_artist_lead_with_member_as_bridge() {
        let body = r#"{
            "id": "art-mbid-neu",
            "name": "Neu!",
            "tags": [],
            "relations": [
                {
                    "type": "member of band",
                    "direction": "backward",
                    "target-type": "artist",
                    "artist": { "id": "art-rother", "name": "Michael Rother" }
                }
            ]
        }"#;
        let parsed = parse_mb_artist_relations(body).unwrap();
        assert_eq!(parsed.artist_relations.len(), 1);
        let rel = &parsed.artist_relations[0];
        assert_eq!(rel.role, CreditRole::BandMember);
        assert!(rel.is_artist_lead, "band member solo artist should be a lead");
        assert_eq!(rel.bridging_person.as_deref(), Some("Michael Rother"));

        // Labs parser also accepts `similar_artist_mbid` and `similar_recording_mbid` aliases.
        let alias_artists = r#"[{"reference_mbid":"s1","similar_artist_mbid":"c1","name":"Cluster","score":42}]"#;
        let parsed_a = parse_lb_similar_artists_response(alias_artists, &["s1".into()]).unwrap();
        assert_eq!(parsed_a["s1"][0].artist_mbid, "c1");
        let alias_recs = r#"[{"reference_mbid":"r1","similar_recording_mbid":"r2","recording_name":"Track 2","artist_name":"Cluster","score":30}]"#;
        let parsed_r = parse_lb_similar_recordings_response(alias_recs, &["r1".into()]).unwrap();
        assert_eq!(parsed_r["r1"][0].recording_mbid, "r2");
    }

    #[test]
    fn lb_labs_uses_datasethoster_array_payload_and_extracts_algorithms_on_400() {
        let seeds = vec!["art-a".to_string(), "art-b".to_string()];
        let algo = DEFAULT_SIMILAR_ARTISTS_ALGORITHMS[0];
        let req = plan_lb_similar_artists_batch(LISTENBRAINZ_LABS_BASE_URL, &seeds, algo).unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(
            req.url,
            "https://labs.api.listenbrainz.org/similar-artists/json"
        );
        let body: serde_json::Value =
            serde_json::from_str(req.body.as_deref().unwrap()).unwrap();
        assert!(body.is_array(), "datasethoster requires top-level JSON array");
        assert_eq!(body.as_array().unwrap().len(), 1);
        assert_eq!(body[0]["algorithm"], algo);
        assert_eq!(body[0]["artist_mbids"].as_array().unwrap().len(), 2);

        // Recordings batch also uses array payload.
        let rreq = plan_lb_similar_recordings_batch(
            LISTENBRAINZ_LABS_BASE_URL,
            &["rec-a".to_string()],
            algo,
        )
        .unwrap();
        let rbody: serde_json::Value =
            serde_json::from_str(rreq.body.as_deref().unwrap()).unwrap();
        assert!(rbody.is_array());
        assert_eq!(rbody[0]["recording_mbids"][0], "rec-a");

        // Dynamic algorithm extraction from HTTP 400 body.
        let err_400 = r#"{"error": "Invalid algorithm. Choose from: session_based_days_3650_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30, session_based_days_9000_session_300_contribution_5_threshold_15_limit_50_skip_30"}"#;
        let discovered = extract_labs_algorithms(err_400);
        assert_eq!(discovered.len(), 2);
        assert_eq!(
            discovered[0],
            "session_based_days_3650_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30"
        );

        // Parsing per-seed flat datasethoster response.
        let reply = r#"[
            {"reference_mbid": "art-a", "artist_mbid": "cand-1", "name": "Harmonia", "score": 500},
            {"reference_mbid": "art-a", "artist_mbid": "cand-2", "name": "Cluster", "score": 250},
            {"reference_mbid": "art-b", "artist_mbid": "cand-1", "name": "Harmonia", "score": 400}
        ]"#;
        let parsed = parse_lb_similar_artists_response(reply, &seeds).unwrap();
        assert_eq!(parsed["art-a"].len(), 2);
        assert_eq!(parsed["art-b"].len(), 1);
        assert_eq!(parsed["art-a"][0].name, "Harmonia");
        assert!(parsed["art-a"][0].score > parsed["art-a"][1].score);
    }

    #[test]
    fn multi_seed_triangulation_prioritizes_multi_seed_and_corroborated_leads_and_skips_owned() {
        let edges = vec![
            // Single-seed high-score candidate
            RawArtistLeadEdge {
                candidate_mbid: "mb-single".into(),
                candidate_name: "Solo Peak".into(),
                seed_local_artist_id: "seed-1".into(),
                seed_artist_name: "Seed One".into(),
                score: 0.95,
                provider: PROVIDER_LISTENBRAINZ.into(),
                via_band_member: None,
            },
            // Owned artist (must be excluded)
            RawArtistLeadEdge {
                candidate_mbid: "mb-owned".into(),
                candidate_name: "Already Owned".into(),
                seed_local_artist_id: "seed-1".into(),
                seed_artist_name: "Seed One".into(),
                score: 0.99,
                provider: PROVIDER_LISTENBRAINZ.into(),
                via_band_member: None,
            },
            // Endorsed by TWO independent user seeds
            RawArtistLeadEdge {
                candidate_mbid: "mb-tri".into(),
                candidate_name: "Harmonia".into(),
                seed_local_artist_id: "seed-1".into(),
                seed_artist_name: "Can".into(),
                score: 0.60,
                provider: PROVIDER_LISTENBRAINZ.into(),
                via_band_member: None,
            },
            RawArtistLeadEdge {
                candidate_mbid: "mb-tri".into(),
                candidate_name: "Harmonia".into(),
                seed_local_artist_id: "seed-2".into(),
                seed_artist_name: "Neu!".into(),
                score: 0.65,
                provider: PROVIDER_LISTENBRAINZ.into(),
                via_band_member: None,
            },
            // Corroborated by another provider (Qobuz)
            RawArtistLeadEdge {
                candidate_mbid: "mb-corr".into(),
                candidate_name: "Cluster".into(),
                seed_local_artist_id: "seed-1".into(),
                seed_artist_name: "Can".into(),
                score: 0.55,
                provider: PROVIDER_LISTENBRAINZ.into(),
                via_band_member: None,
            },
        ];
        let owned: HashSet<String> = ["already owned".into()].into_iter().collect();
        let qobuz_corrob: HashSet<String> = ["cluster".into()].into_iter().collect();

        let leads = triangulate_artist_leads(&edges, &owned, &qobuz_corrob, 4);
        assert_eq!(leads.len(), 3);
        assert!(leads.iter().all(|l| l.artist_name != "Already Owned"));
        // Multi-seed "Harmonia" must outrank single-seed "Solo Peak".
        assert_eq!(leads[0].artist_name, "Harmonia");
        assert_eq!(leads[0].seed_count, 2);
        // Provider-corroborated "Cluster" must also outrank uncorroborated single-seed "Solo Peak".
        assert_eq!(leads[1].artist_name, "Cluster");
        assert_eq!(leads[2].artist_name, "Solo Peak");
    }

    #[test]
    fn trickle_selector_respects_budget_and_prefers_isrc_items() {
        let items = vec![
            EntityDescriptor {
                local_track_id: "t1".into(),
                artist_name: "A".into(),
                title: "No ISRC".into(),
                ..Default::default()
            },
            EntityDescriptor {
                local_track_id: "t2".into(),
                artist_name: "B".into(),
                title: "Already Done".into(),
                isrc: "USRC11111111".into(),
                ..Default::default()
            },
            EntityDescriptor {
                local_track_id: "t3".into(),
                artist_name: "C".into(),
                title: "Has ISRC".into(),
                isrc: "GBIND2400001".into(),
                ..Default::default()
            },
        ];
        let done: HashSet<String> = ["t2".into()].into_iter().collect();
        let picked = select_trickle_items(&items, &done, 2);
        assert_eq!(picked.len(), 2);
        assert_eq!(picked[0].local_track_id, "t3");
        assert_eq!(picked[1].local_track_id, "t1");
    }

    #[test]
    fn taste_and_taste_ffi_have_zero_dependency_on_metabrainz() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");
        let taste_toml = std::fs::read_to_string(root.join("taste/Cargo.toml")).unwrap();
        let ffi_toml = std::fs::read_to_string(root.join("taste-ffi/Cargo.toml")).unwrap();
        assert!(
            !taste_toml.to_ascii_lowercase().contains("metabrainz"),
            "taste/ must NEVER depend on metabrainz"
        );
        assert!(
            !ffi_toml.to_ascii_lowercase().contains("metabrainz"),
            "taste-ffi/ must NEVER depend on metabrainz"
        );
        let mb_toml = std::fs::read_to_string(root.join("metabrainz/Cargo.toml")).unwrap();
        assert!(!mb_toml.contains("ureq"), "metabrainz/ must stay IO-free");
        assert!(!mb_toml.contains("eframe"), "metabrainz/ must stay UI-free");
    }
}
