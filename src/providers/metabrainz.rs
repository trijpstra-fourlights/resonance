//! Desktop HTTP transport adapter for the standalone `resonance-metabrainz`
//! provider module.
//!
//! All protocol planning, batch splitting, response parsing, and multi-seed
//! triangulation live in the pure optional `metabrainz/` crate. This module
//! holds only the thin `ureq` transport adapter (surfacing `Retry-After`,
//! `X-RateLimit-Remaining`, and `X-RateLimit-Reset-In` headers into
//! `HostRateLimiter`), cache orchestration over `ApiCache`, and glue to hand
//! triangulated unowned `ArtistLead`s to `QobuzTasteProvider::resolve_artist_leads`.
//!
//! Never contacts live MusicBrainz or ListenBrainz in `--fixture` runs.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use resonance_metabrainz::{
    extract_labs_algorithms, lb_labs_active_algorithm_cache_key, merge_weighted_tags,
    normalize_isrc, normalize_name, parse_lb_artist_metadata_entry, parse_lb_lookup_response,
    parse_lb_recording_metadata_entry, parse_lb_similar_artists_response,
    parse_lb_similar_recordings_response, parse_mb_artist_relations, parse_mb_isrc_response,
    plan_lb_artist_metadata_batch, plan_lb_labs_algorithm_discovery, plan_lb_metadata_lookup,
    plan_lb_recording_metadata_batch, plan_lb_similar_artists_batch,
    plan_lb_similar_recordings_batch, plan_mb_artist_relations, plan_mb_isrc_lookup,
    select_artist_relation_targets, select_trickle_items, split_batches,
    split_lb_artist_metadata_response, split_lb_recording_metadata_response,
    triangulate_artist_leads, user_agent, ArtistDescriptor, ArtistLead, EntityDescriptor,
    HttpMethod, PlannedRequest, RawArtistLeadEdge, ResolvedRecording, SimilarArtistHit,
    SimilarRecordingHit, DEFAULT_SIMILAR_ARTISTS_ALGORITHMS, DEFAULT_SIMILAR_RECORDINGS_ALGORITHMS,
    LB_META_BATCH_SIZE, LB_SIMILAR_BATCH_SIZE, LISTENBRAINZ_BASE_URL, LISTENBRAINZ_LABS_BASE_URL,
    MAX_ARTIST_LEADS_PER_REFRESH, MB_ARTIST_RELATIONS_PER_SESSION, MUSICBRAINZ_BASE_URL,
    PROVIDER_LISTENBRAINZ, PROVIDER_MUSICBRAINZ, TRICKLE_ITEMS_PER_SESSION,
};
use resonance_search::{AcquireOutcome, CacheTiers, CircuitState, HostRateLimiter, PullBudget};

use crate::providers::{
    ProviderOutput, SavedCredit, SavedEntityRef, SavedEntityTags, SavedProviderSignals,
    SavedSimilarity, SeedSnapshot, TasteProvider,
};
use crate::qobuz::QobuzLibrary;
use crate::search_cache::{ApiCache, CacheLookup};

/// HTTP reply with rate-limit headers surfaced for `HostRateLimiter`.
#[derive(Clone, Debug)]
pub struct HttpReply {
    pub status: u16,
    pub body: String,
    pub retry_after: Option<String>,
    pub ratelimit_remaining: Option<String>,
    pub ratelimit_reset_in: Option<String>,
}

/// Transport seam for MetaBrainz requests (`UreqMetaBrainzTransport` in prod,
/// `StubMetaBrainz` in offline unit tests).
pub trait MetaBrainzTransport: Send + Sync {
    fn execute(&self, req: &PlannedRequest, user_agent: &str) -> Result<HttpReply, String>;
}

/// Production `ureq` transport for MusicBrainz & ListenBrainz.
///
/// Always respects `--fixture` isolation (refusing all external network calls
/// when a fixture is active) and surfaces `Retry-After`,
/// `X-RateLimit-Remaining`, and `X-RateLimit-Reset-In` headers.
#[derive(Clone, Debug, Default)]
pub struct UreqMetaBrainzTransport;

impl MetaBrainzTransport for UreqMetaBrainzTransport {
    fn execute(&self, req: &PlannedRequest, ua: &str) -> Result<HttpReply, String> {
        if crate::fixture::active().is_some() {
            return Err("fixture mode: external metadata network disabled".to_string());
        }
        let agent = crate::qobuz::agent();
        let builder = match req.method {
            HttpMethod::Get => agent.get(&req.url),
            HttpMethod::Post => agent.post(&req.url),
        }
        .set("User-Agent", ua)
        .set("Accept", "application/json");

        let resp_res = match (&req.method, &req.body) {
            (HttpMethod::Post, Some(body)) => builder
                .set("Content-Type", "application/json")
                .send_string(body),
            _ => builder.call(),
        };

        match resp_res {
            Ok(resp) => Ok(reply_from_ureq(resp)),
            Err(ureq::Error::Status(_code, resp)) => Ok(reply_from_ureq(resp)),
            Err(ureq::Error::Transport(t)) => Err(format!("{}: {t}", req.url)),
        }
    }
}

fn reply_from_ureq(resp: ureq::Response) -> HttpReply {
    let status = resp.status();
    let retry_after = resp.header("Retry-After").map(str::to_string);
    let ratelimit_remaining = resp.header("X-RateLimit-Remaining").map(str::to_string);
    let ratelimit_reset_in = resp.header("X-RateLimit-Reset-In").map(str::to_string);
    let body = resp.into_string().unwrap_or_default();
    HttpReply {
        status,
        body,
        retry_after,
        ratelimit_remaining,
        ratelimit_reset_in,
    }
}

/// Configuration for [`MetaBrainzProvider`].
#[derive(Clone, Debug)]
pub struct MetaBrainzConfig {
    pub musicbrainz_base_url: String,
    pub listenbrainz_base_url: String,
    pub listenbrainz_labs_base_url: String,
    pub app_version: String,
    pub trickle_limit: usize,
    pub artist_relations_limit: usize,
    pub max_artist_leads: usize,
    pub sleep_on_wait: bool,
}

impl Default for MetaBrainzConfig {
    fn default() -> Self {
        Self {
            musicbrainz_base_url: MUSICBRAINZ_BASE_URL.to_string(),
            listenbrainz_base_url: LISTENBRAINZ_BASE_URL.to_string(),
            listenbrainz_labs_base_url: LISTENBRAINZ_LABS_BASE_URL.to_string(),
            app_version: crate::version::VERSION_TEXT.to_string(),
            trickle_limit: TRICKLE_ITEMS_PER_SESSION,
            artist_relations_limit: MB_ARTIST_RELATIONS_PER_SESSION,
            max_artist_leads: MAX_ARTIST_LEADS_PER_REFRESH,
            sleep_on_wait: true,
        }
    }
}

/// Result of one MetaBrainz trickle / enrichment pass.
#[derive(Clone, Debug, Default)]
pub struct MetaBrainzEnrichmentResult {
    pub musicbrainz_signals: SavedProviderSignals,
    pub listenbrainz_signals: SavedProviderSignals,
    pub artist_leads: Vec<ArtistLead>,
    pub enriched_track_ids: Vec<String>,
    pub enriched_artist_mbids: Vec<String>,
    pub mb_live_calls: u32,
    pub lb_live_calls: u32,
    pub cache_hits: u32,
    pub notes: Vec<String>,
}

impl MetaBrainzEnrichmentResult {
    /// Convert this enrichment result into a [`ProviderOutput`] ready to merge
    /// into [`crate::providers::CandidatePool`].
    pub fn into_provider_output(self) -> ProviderOutput {
        let mut extra = BTreeMap::new();
        if !self.musicbrainz_signals.is_empty() {
            extra.insert(PROVIDER_MUSICBRAINZ.to_string(), self.musicbrainz_signals);
        }
        ProviderOutput {
            provider_id: PROVIDER_LISTENBRAINZ.to_string(),
            tracks: Vec::new(),
            albums: Vec::new(),
            genre_parents: HashMap::new(),
            signals: self.listenbrainz_signals,
            extra_provider_signals: extra,
            notes: self.notes,
            cache_hits: self.cache_hits,
            live_calls: self.mb_live_calls + self.lb_live_calls,
        }
    }
}

struct LimiterGuard<'a> {
    limiter: &'a Mutex<HostRateLimiter>,
    released: bool,
}

impl<'a> LimiterGuard<'a> {
    fn release_reply(mut self, now_ms: u64, reply: &HttpReply) {
        self.released = true;
        self.limiter.lock().expect("limiter lock").release_status(
            now_ms,
            reply.status,
            reply.retry_after.as_deref(),
            reply.ratelimit_remaining.as_deref(),
            reply.ratelimit_reset_in.as_deref(),
        );
    }

    fn release_network_error(mut self, now_ms: u64) {
        self.released = true;
        self.limiter
            .lock()
            .expect("limiter lock")
            .release_network_error(now_ms);
    }
}

impl Drop for LimiterGuard<'_> {
    fn drop(&mut self) {
        if !self.released {
            if let Ok(mut g) = self.limiter.lock() {
                g.release_aborted();
            }
        }
    }
}

/// Standalone Desktop MetaBrainz provider (MusicBrainz + ListenBrainz).
pub struct MetaBrainzProvider<T: MetaBrainzTransport = UreqMetaBrainzTransport> {
    transport: T,
    config: MetaBrainzConfig,
    /// Optional catalog snapshot descriptors used when invoked through the
    /// generic [`TasteProvider`] trait.
    descriptors: Vec<EntityDescriptor>,
    artist_descriptors: Vec<ArtistDescriptor>,
    owned_artist_names: HashSet<String>,
    corroborated_artist_names: HashSet<String>,
}

impl MetaBrainzProvider<UreqMetaBrainzTransport> {
    pub fn new(config: MetaBrainzConfig) -> Self {
        Self::with_transport(UreqMetaBrainzTransport, config)
    }
}

impl<T: MetaBrainzTransport> MetaBrainzProvider<T> {
    pub fn with_transport(transport: T, config: MetaBrainzConfig) -> Self {
        Self {
            transport,
            config,
            descriptors: Vec::new(),
            artist_descriptors: Vec::new(),
            owned_artist_names: HashSet::new(),
            corroborated_artist_names: HashSet::new(),
        }
    }

    /// Attach generic library descriptors so [`TasteProvider::discover`] can
    /// run this provider directly in a provider list.
    #[allow(dead_code)]
    pub fn with_library_snapshot(
        mut self,
        descriptors: Vec<EntityDescriptor>,
        artist_descriptors: Vec<ArtistDescriptor>,
        owned_artist_names: HashSet<String>,
        corroborated_artist_names: HashSet<String>,
    ) -> Self {
        self.descriptors = descriptors;
        self.artist_descriptors = artist_descriptors;
        self.owned_artist_names = owned_artist_names;
        self.corroborated_artist_names = corroborated_artist_names;
        self
    }

    fn now_ms(&self, vclock: &mut u64) -> u64 {
        if self.config.sleep_on_wait {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0)
        } else {
            *vclock
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_polite(
        &self,
        req: &PlannedRequest,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        vclock: &mut u64,
        live_counter: &mut u32,
    ) -> Result<HttpReply, String> {
        let t0 = self.now_ms(vclock);
        if limiter.lock().expect("limiter lock").circuit_state(t0) == CircuitState::Open {
            return Err("circuit breaker open".to_string());
        }
        if !budget.try_consume() {
            return Err("enrichment budget exhausted".to_string());
        }
        let guard = loop {
            let t = self.now_ms(vclock);
            match limiter.lock().expect("limiter lock").try_acquire(t) {
                AcquireOutcome::Granted => {
                    break LimiterGuard {
                        limiter,
                        released: false,
                    };
                }
                AcquireOutcome::Wait { wait_ms } => {
                    if self.config.sleep_on_wait {
                        std::thread::sleep(Duration::from_millis(wait_ms.min(2_500)));
                    } else {
                        *vclock = vclock.saturating_add(wait_ms.max(1));
                    }
                }
                AcquireOutcome::CircuitOpen { .. } => {
                    return Err("circuit breaker open".to_string());
                }
            }
        };

        let ua = user_agent(&self.config.app_version);
        let res = self.transport.execute(req, &ua);
        let done_ms = self.now_ms(vclock);
        *live_counter += 1;
        match res {
            Ok(reply) => {
                guard.release_reply(done_ms, &reply);
                Ok(reply)
            }
            Err(e) => {
                guard.release_network_error(done_ms);
                Err(e)
            }
        }
    }

    /// Run one trickle/enrichment pass over `items` and `artists`, routing every
    /// request through `ApiCache`, separate MusicBrainz (`1 req / 1.15 s`) and
    /// ListenBrainz (`1 req / 1 s`) `HostRateLimiter`s, and per-host `PullBudget`s.
    #[allow(clippy::too_many_arguments)]
    pub fn enrich(
        &self,
        items: &[EntityDescriptor],
        artists: &[ArtistDescriptor],
        owned_artist_names: &HashSet<String>,
        corroborated_artist_names: &HashSet<String>,
        already_enriched_tracks: &HashSet<String>,
        already_enriched_artist_mbids: &HashSet<String>,
        cache: &ApiCache,
        mb_limiter: &Mutex<HostRateLimiter>,
        lb_limiter: &Mutex<HostRateLimiter>,
        mb_budget: &mut PullBudget,
        lb_budget: &mut PullBudget,
        now_s: u64,
    ) -> MetaBrainzEnrichmentResult {
        let mut out = MetaBrainzEnrichmentResult::default();
        let mut vclock = now_s.saturating_mul(1_000);

        let selected = select_trickle_items(items, already_enriched_tracks, self.config.trickle_limit);
        if selected.is_empty() {
            return out;
        }

        // Maps linking MBIDs back to caller local IDs for SignalContribution emission.
        let mut rec_mbid_to_tracks: HashMap<String, Vec<EntityDescriptor>> = HashMap::new();
        let mut artist_mbid_to_local: HashMap<String, (String, String)> = HashMap::new();
        let mut local_artist_to_mbid: HashMap<String, String> = HashMap::new();
        let mut known_artist_name_to_local: HashMap<String, String> = HashMap::new();

        for item in items {
            if !item.local_artist_id.is_empty() && !item.artist_name.trim().is_empty() {
                known_artist_name_to_local
                    .entry(normalize_name(&item.artist_name))
                    .or_insert_with(|| item.local_artist_id.clone());
            }
        }
        for ar in artists {
            if !ar.local_artist_id.is_empty() && !ar.name.trim().is_empty() {
                known_artist_name_to_local
                    .entry(normalize_name(&ar.name))
                    .or_insert_with(|| ar.local_artist_id.clone());
            }
        }

        // ── Stage 1: MBID Resolution (ISRC -> MB ws/2; else -> LB v1 lookup) ──
        for item in &selected {
            let resolved_res = if normalize_isrc(&item.isrc).is_some() {
                self.resolve_via_mb_isrc(
                    &item.isrc,
                    cache,
                    mb_limiter,
                    mb_budget,
                    now_s,
                    &mut vclock,
                    &mut out,
                )
            } else {
                self.resolve_via_lb_lookup(
                    &item.artist_name,
                    &item.title,
                    &item.album_title,
                    cache,
                    lb_limiter,
                    lb_budget,
                    now_s,
                    &mut vclock,
                    &mut out,
                )
            };

            // Only mark tracks as enriched on a definitive Hit or Miss (200/404);
            // transient failures (circuit open, budget exhausted, 5xx, network)
            // remain eligible for retry on the next trickle pass.
            let Ok(resolved) = resolved_res else {
                continue;
            };
            out.enriched_track_ids.push(item.local_track_id.clone());

            if let Some(rec) = resolved {
                rec_mbid_to_tracks
                    .entry(rec.recording_mbid.clone())
                    .or_default()
                    .push(item.clone());
                if let Some(first_art_mbid) = rec.artist_mbids.first() {
                    if !item.local_artist_id.is_empty() {
                        artist_mbid_to_local
                            .entry(first_art_mbid.clone())
                            .or_insert_with(|| {
                                (item.local_artist_id.clone(), item.artist_name.clone())
                            });
                        local_artist_to_mbid
                            .entry(item.local_artist_id.clone())
                            .or_insert_with(|| first_art_mbid.clone());
                    }
                }
            }
        }

        // ── Stage 2: Bulk Tags & Metadata via ListenBrainz v1 Metadata API ────
        let rec_mbids: Vec<String> = rec_mbid_to_tracks.keys().cloned().collect();
        let rec_meta_map = self.fetch_lb_recording_metadata_bulk(
            &rec_mbids,
            cache,
            lb_limiter,
            lb_budget,
            now_s,
            &mut vclock,
            &mut out,
        );
        for (rec_mbid, meta) in &rec_meta_map {
            let Some(linked_tracks) = rec_mbid_to_tracks.get(rec_mbid) else {
                continue;
            };
            let track_tags = merge_weighted_tags(&[&meta.recording_tags, &meta.release_group_tags]);
            for trk in linked_tracks {
                if !track_tags.is_empty() && !trk.local_track_id.is_empty() {
                    out.listenbrainz_signals.entity_tags.push(SavedEntityTags {
                        target: SavedEntityRef::Track {
                            qid: trk.local_track_id.clone(),
                        },
                        tags: track_tags.clone(),
                    });
                }
                if !meta.artist_tags.is_empty() && !trk.local_artist_id.is_empty() {
                    out.listenbrainz_signals.entity_tags.push(SavedEntityTags {
                        target: SavedEntityRef::Artist {
                            qid: trk.local_artist_id.clone(),
                        },
                        tags: meta.artist_tags.clone(),
                    });
                }
                if let Some(first_aid) = meta.artist_mbids.first() {
                    if !trk.local_artist_id.is_empty() {
                        artist_mbid_to_local
                            .entry(first_aid.clone())
                            .or_insert_with(|| {
                                (trk.local_artist_id.clone(), trk.artist_name.clone())
                            });
                        local_artist_to_mbid
                            .entry(trk.local_artist_id.clone())
                            .or_insert_with(|| first_aid.clone());
                    }
                }
            }
        }

        let artist_mbids: Vec<String> = artist_mbid_to_local.keys().cloned().collect();
        let art_meta_map = self.fetch_lb_artist_metadata_bulk(
            &artist_mbids,
            cache,
            lb_limiter,
            lb_budget,
            now_s,
            &mut vclock,
            &mut out,
        );
        for (art_mbid, meta) in &art_meta_map {
            if let Some((local_aid, _)) = artist_mbid_to_local.get(art_mbid) {
                if !meta.tags.is_empty() && !local_aid.is_empty() {
                    out.listenbrainz_signals.entity_tags.push(SavedEntityTags {
                        target: SavedEntityRef::Artist {
                            qid: local_aid.clone(),
                        },
                        tags: meta.tags.clone(),
                    });
                }
            }
        }

        let mut lead_edges: Vec<RawArtistLeadEdge> = Vec::new();

        // ── Stage 3: Selective MusicBrainz Artist & Label Relations (2-5/session) ─
        let rel_targets = select_artist_relation_targets(
            artists,
            &local_artist_to_mbid,
            already_enriched_artist_mbids,
            self.config.artist_relations_limit,
        );
        for (ar_desc, art_mbid) in rel_targets {
            if let Some(rels) = self.fetch_mb_artist_relations(
                &art_mbid,
                cache,
                mb_limiter,
                mb_budget,
                now_s,
                &mut vclock,
                &mut out,
            ) {
                out.enriched_artist_mbids.push(art_mbid.clone());
                if !rels.tags.is_empty() && !ar_desc.local_artist_id.is_empty() {
                    out.musicbrainz_signals.entity_tags.push(SavedEntityTags {
                        target: SavedEntityRef::Artist {
                            qid: ar_desc.local_artist_id.clone(),
                        },
                        tags: rels.tags.clone(),
                    });
                }
                for lm in &rels.label_metadata {
                    out.musicbrainz_signals.labels.push(lm.clone());
                }
                for rel in &rels.artist_relations {
                    let via = if ar_desc.name.is_empty() {
                        None
                    } else {
                        Some(ar_desc.name.clone())
                    };
                    if !ar_desc.local_artist_id.is_empty() {
                        out.musicbrainz_signals.credits.push(SavedCredit {
                            target: SavedEntityRef::Artist {
                                qid: ar_desc.local_artist_id.clone(),
                            },
                            person_name: rel.related_name.clone(),
                            role: rel.role.clone(),
                            via_artist_name: via.clone(),
                        });
                        // On forward relations (e.g. solo artist -> band), also
                        // attach the bridging person onto the seed artist so
                        // `resonance-taste` matches it against the resolved band.
                        if let Some(ref bridge) = rel.bridging_person {
                            if !bridge.eq_ignore_ascii_case(&rel.related_name) {
                                out.musicbrainz_signals.credits.push(SavedCredit {
                                    target: SavedEntityRef::Artist {
                                        qid: ar_desc.local_artist_id.clone(),
                                    },
                                    person_name: bridge.clone(),
                                    role: rel.role.clone(),
                                    via_artist_name: via.clone(),
                                });
                            }
                        }
                    }
                    if rel.is_artist_lead {
                        lead_edges.push(RawArtistLeadEdge {
                            candidate_mbid: rel.related_mbid.clone(),
                            candidate_name: rel.related_name.clone(),
                            seed_local_artist_id: ar_desc.local_artist_id.clone(),
                            seed_artist_name: ar_desc.name.clone(),
                            score: 0.78,
                            provider: PROVIDER_MUSICBRAINZ.to_string(),
                            via_band_member: rel.bridging_person.clone().or(via),
                        });
                    }
                }
            }
        }

        // ── Stage 4: Batch Co-Listen Similarity via ListenBrainz Labs ─────────
        let sim_artists = self.fetch_lb_similar_artists_batch(
            &artist_mbids,
            cache,
            lb_limiter,
            lb_budget,
            now_s,
            &mut vclock,
            &mut out,
        );
        for (seed_mbid, hits) in &sim_artists {
            let Some((seed_local_aid, seed_name)) = artist_mbid_to_local.get(seed_mbid) else {
                continue;
            };
            for hit in hits {
                // If the similar artist already exists in our catalog, emit a
                // direct generic SimilarityEdge right away.
                if let Some(cand_local_aid) =
                    known_artist_name_to_local.get(&normalize_name(&hit.name))
                {
                    if cand_local_aid != seed_local_aid {
                        out.listenbrainz_signals
                            .similarity_edges
                            .push(SavedSimilarity {
                                seed: SavedEntityRef::Artist {
                                    qid: seed_local_aid.clone(),
                                },
                                candidate: SavedEntityRef::Artist {
                                    qid: cand_local_aid.clone(),
                                },
                                weight: hit.score,
                                kind: resonance_taste::SimilarityKind::CoListen,
                            });
                    }
                }
                lead_edges.push(RawArtistLeadEdge {
                    candidate_mbid: hit.artist_mbid.clone(),
                    candidate_name: hit.name.clone(),
                    seed_local_artist_id: seed_local_aid.clone(),
                    seed_artist_name: seed_name.clone(),
                    score: hit.score,
                    provider: PROVIDER_LISTENBRAINZ.to_string(),
                    via_band_member: None,
                });
            }
        }

        let sim_recordings = self.fetch_lb_similar_recordings_batch(
            &rec_mbids,
            cache,
            lb_limiter,
            lb_budget,
            now_s,
            &mut vclock,
            &mut out,
        );
        for (seed_rec_mbid, hits) in &sim_recordings {
            let Some(linked) = rec_mbid_to_tracks.get(seed_rec_mbid) else {
                continue;
            };
            let Some(first_seed) = linked.first() else {
                continue;
            };
            for hit in hits {
                if !hit.artist_name.is_empty() {
                    lead_edges.push(RawArtistLeadEdge {
                        candidate_mbid: hit.artist_mbid.clone(),
                        candidate_name: hit.artist_name.clone(),
                        seed_local_artist_id: first_seed.local_artist_id.clone(),
                        seed_artist_name: first_seed.artist_name.clone(),
                        score: hit.score * 0.90,
                        provider: PROVIDER_LISTENBRAINZ.to_string(),
                        via_band_member: None,
                    });
                }
            }
        }

        // ── Stage 5: Multi-Seed Triangulation (top 3–5 unowned leads) ─────────
        out.artist_leads = triangulate_artist_leads(
            &lead_edges,
            owned_artist_names,
            corroborated_artist_names,
            self.config.max_artist_leads,
        );

        cache.flush();
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_via_mb_isrc(
        &self,
        isrc: &str,
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
        vclock: &mut u64,
        out: &mut MetaBrainzEnrichmentResult,
    ) -> Result<Option<ResolvedRecording>, ()> {
        let Some(req) = plan_mb_isrc_lookup(&self.config.musicbrainz_base_url, isrc) else {
            return Ok(None);
        };
        let res = cache.get_or_fetch(CacheTiers::MB_ISRC, &req.cache_key, now_s, || {
            let reply = self.execute_polite(&req, limiter, budget, vclock, &mut out.mb_live_calls)?;
            match reply.status {
                200..=299 => {
                    let parsed = parse_mb_isrc_response(&reply.body)?;
                    if parsed.is_empty() {
                        Ok(None)
                    } else {
                        Ok(Some(reply.body))
                    }
                }
                404 => Ok(None),
                code => Err(format!("musicbrainz isrc HTTP {code}")),
            }
        });
        match res {
            Ok(fetch) => {
                if fetch.from_cache {
                    out.cache_hits += 1;
                }
                match fetch.lookup {
                    CacheLookup::Hit(body) => {
                        Ok(parse_mb_isrc_response(&body).ok().and_then(|v| v.into_iter().next()))
                    }
                    CacheLookup::Miss | CacheLookup::Absent => Ok(None),
                }
            }
            Err(e) => {
                out.notes.push(e);
                Err(())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_via_lb_lookup(
        &self,
        artist: &str,
        title: &str,
        album: &str,
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
        vclock: &mut u64,
        out: &mut MetaBrainzEnrichmentResult,
    ) -> Result<Option<ResolvedRecording>, ()> {
        let Some(req) = plan_lb_metadata_lookup(&self.config.listenbrainz_base_url, artist, title, album) else {
            return Ok(None);
        };
        let res = cache.get_or_fetch(CacheTiers::LB_LOOKUP, &req.cache_key, now_s, || {
            let reply = self.execute_polite(&req, limiter, budget, vclock, &mut out.lb_live_calls)?;
            match reply.status {
                200..=299 => {
                    if parse_lb_lookup_response(&reply.body)?.is_none() {
                        Ok(None)
                    } else {
                        Ok(Some(reply.body))
                    }
                }
                404 => Ok(None),
                code => Err(format!("listenbrainz lookup HTTP {code}")),
            }
        });
        match res {
            Ok(fetch) => {
                if fetch.from_cache {
                    out.cache_hits += 1;
                }
                match fetch.lookup {
                    CacheLookup::Hit(body) => Ok(parse_lb_lookup_response(&body).ok().flatten()),
                    CacheLookup::Miss | CacheLookup::Absent => Ok(None),
                }
            }
            Err(e) => {
                out.notes.push(e);
                Err(())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_lb_recording_metadata_bulk(
        &self,
        recording_mbids: &[String],
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
        vclock: &mut u64,
        out: &mut MetaBrainzEnrichmentResult,
    ) -> BTreeMap<String, resonance_metabrainz::LbRecordingMeta> {
        let mut results = BTreeMap::new();
        let mut uncached = Vec::new();
        for mbid in recording_mbids {
            match cache.get(CacheTiers::LB_META_REC, mbid, now_s) {
                CacheLookup::Hit(body) => {
                    out.cache_hits += 1;
                    if let Ok(meta) = parse_lb_recording_metadata_entry(mbid, &body) {
                        results.insert(mbid.clone(), meta);
                    }
                }
                CacheLookup::Miss => {
                    out.cache_hits += 1;
                }
                CacheLookup::Absent => {
                    uncached.push(mbid.clone());
                }
            }
        }

        for batch in split_batches(&uncached, LB_META_BATCH_SIZE) {
            let Some(req) =
                plan_lb_recording_metadata_batch(&self.config.listenbrainz_base_url, &batch)
            else {
                continue;
            };
            match self.execute_polite(&req, limiter, budget, vclock, &mut out.lb_live_calls) {
                Ok(reply) if (200..=299).contains(&reply.status) => {
                    match split_lb_recording_metadata_response(&reply.body) {
                        Ok(per_mbid) => {
                            for mbid in &batch {
                                if let Some(entry_json) = per_mbid.get(mbid) {
                                    cache.put(CacheTiers::LB_META_REC, mbid, entry_json, now_s);
                                    if let Ok(meta) =
                                        parse_lb_recording_metadata_entry(mbid, entry_json)
                                    {
                                        results.insert(mbid.clone(), meta);
                                    }
                                } else {
                                    cache.put_miss(CacheTiers::LB_META_REC, mbid, now_s);
                                }
                            }
                        }
                        Err(e) => out.notes.push(e),
                    }
                }
                Ok(reply) => {
                    out.notes
                        .push(format!("listenbrainz metadata/recording HTTP {}", reply.status));
                }
                Err(e) => {
                    out.notes.push(e);
                    break;
                }
            }
        }
        results
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_lb_artist_metadata_bulk(
        &self,
        artist_mbids: &[String],
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
        vclock: &mut u64,
        out: &mut MetaBrainzEnrichmentResult,
    ) -> BTreeMap<String, resonance_metabrainz::LbArtistMeta> {
        let mut results = BTreeMap::new();
        let mut uncached = Vec::new();
        for mbid in artist_mbids {
            match cache.get(CacheTiers::LB_META_ARTIST, mbid, now_s) {
                CacheLookup::Hit(body) => {
                    out.cache_hits += 1;
                    if let Ok(meta) = parse_lb_artist_metadata_entry(mbid, &body) {
                        results.insert(mbid.clone(), meta);
                    }
                }
                CacheLookup::Miss => {
                    out.cache_hits += 1;
                }
                CacheLookup::Absent => {
                    uncached.push(mbid.clone());
                }
            }
        }

        for batch in split_batches(&uncached, LB_META_BATCH_SIZE) {
            let Some(req) =
                plan_lb_artist_metadata_batch(&self.config.listenbrainz_base_url, &batch)
            else {
                continue;
            };
            match self.execute_polite(&req, limiter, budget, vclock, &mut out.lb_live_calls) {
                Ok(reply) if (200..=299).contains(&reply.status) => {
                    match split_lb_artist_metadata_response(&reply.body) {
                        Ok(per_mbid) => {
                            for mbid in &batch {
                                if let Some(entry_json) = per_mbid.get(mbid) {
                                    cache.put(CacheTiers::LB_META_ARTIST, mbid, entry_json, now_s);
                                    if let Ok(meta) =
                                        parse_lb_artist_metadata_entry(mbid, entry_json)
                                    {
                                        results.insert(mbid.clone(), meta);
                                    }
                                } else {
                                    cache.put_miss(CacheTiers::LB_META_ARTIST, mbid, now_s);
                                }
                            }
                        }
                        Err(e) => out.notes.push(e),
                    }
                }
                Ok(reply) => {
                    out.notes
                        .push(format!("listenbrainz metadata/artist HTTP {}", reply.status));
                }
                Err(e) => {
                    out.notes.push(e);
                    break;
                }
            }
        }
        results
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_mb_artist_relations(
        &self,
        artist_mbid: &str,
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
        vclock: &mut u64,
        out: &mut MetaBrainzEnrichmentResult,
    ) -> Option<resonance_metabrainz::MbArtistRelations> {
        let req = plan_mb_artist_relations(&self.config.musicbrainz_base_url, artist_mbid)?;
        let res = cache.get_or_fetch(CacheTiers::MB_ARTIST, &req.cache_key, now_s, || {
            let reply = self.execute_polite(&req, limiter, budget, vclock, &mut out.mb_live_calls)?;
            match reply.status {
                200..=299 => {
                    parse_mb_artist_relations(&reply.body)?;
                    Ok(Some(reply.body))
                }
                404 => Ok(None),
                code => Err(format!("musicbrainz artist HTTP {code}")),
            }
        });
        match res {
            Ok(fetch) => {
                if fetch.from_cache {
                    out.cache_hits += 1;
                }
                match fetch.lookup {
                    CacheLookup::Hit(body) => parse_mb_artist_relations(&body).ok(),
                    CacheLookup::Miss | CacheLookup::Absent => None,
                }
            }
            Err(e) => {
                out.notes.push(e);
                None
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_lb_similar_artists_batch(
        &self,
        artist_mbids: &[String],
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
        vclock: &mut u64,
        out: &mut MetaBrainzEnrichmentResult,
    ) -> BTreeMap<String, Vec<SimilarArtistHit>> {
        let mut results: BTreeMap<String, Vec<SimilarArtistHit>> = BTreeMap::new();
        let mut uncached = Vec::new();
        for mbid in artist_mbids {
            match cache.get(CacheTiers::LB_SIM_ARTISTS, mbid, now_s) {
                CacheLookup::Hit(body) => {
                    out.cache_hits += 1;
                    if let Ok(hits) = serde_json::from_str::<Vec<SimilarArtistHit>>(&body) {
                        results.insert(mbid.clone(), hits);
                    }
                }
                CacheLookup::Miss => {
                    out.cache_hits += 1;
                }
                CacheLookup::Absent => {
                    uncached.push(mbid.clone());
                }
            }
        }

        let algo_cache_key = lb_labs_active_algorithm_cache_key("similar-artists/json");
        let mut active_algos: Vec<String> = Vec::new();
        if let CacheLookup::Hit(cached_algo) =
            cache.get(CacheTiers::LB_SIM_ARTISTS, &algo_cache_key, now_s)
        {
            let trimmed = cached_algo.trim();
            if !trimmed.is_empty() {
                active_algos.push(trimmed.to_string());
            }
        }
        for &a in DEFAULT_SIMILAR_ARTISTS_ALGORITHMS {
            if !active_algos.iter().any(|x| x == a) {
                active_algos.push(a.to_string());
            }
        }

        for batch in split_batches(&uncached, LB_SIMILAR_BATCH_SIZE) {
            let reply_opt = self.post_labs_with_fallback(
                "similar-artists/json",
                &batch,
                &mut active_algos,
                |algo| {
                    plan_lb_similar_artists_batch(
                        &self.config.listenbrainz_labs_base_url,
                        &batch,
                        algo,
                    )
                },
                limiter,
                budget,
                vclock,
                out,
            );
            if let Some((accepted_algo, body)) = reply_opt {
                cache.put(
                    CacheTiers::LB_SIM_ARTISTS,
                    &algo_cache_key,
                    &accepted_algo,
                    now_s,
                );
                let reply_is_empty_arr = serde_json::from_str::<serde_json::Value>(&body)
                    .ok()
                    .and_then(|v| v.as_array().map(|a| a.is_empty()))
                    .unwrap_or(false);
                match parse_lb_similar_artists_response(&body, &batch) {
                    Ok(per_seed) => {
                        let safe_to_neg_cache = !per_seed.is_empty() || reply_is_empty_arr;
                        for mbid in &batch {
                            if let Some(hits) = per_seed.get(mbid) {
                                if let Ok(encoded) = serde_json::to_string(hits) {
                                    cache.put(CacheTiers::LB_SIM_ARTISTS, mbid, &encoded, now_s);
                                }
                                results.insert(mbid.clone(), hits.clone());
                            } else if safe_to_neg_cache {
                                cache.put_miss(CacheTiers::LB_SIM_ARTISTS, mbid, now_s);
                            }
                        }
                    }
                    Err(e) => out.notes.push(e),
                }
            }
        }
        results
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_lb_similar_recordings_batch(
        &self,
        recording_mbids: &[String],
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
        vclock: &mut u64,
        out: &mut MetaBrainzEnrichmentResult,
    ) -> BTreeMap<String, Vec<SimilarRecordingHit>> {
        let mut results: BTreeMap<String, Vec<SimilarRecordingHit>> = BTreeMap::new();
        let mut uncached = Vec::new();
        for mbid in recording_mbids {
            match cache.get(CacheTiers::LB_SIM_RECORDINGS, mbid, now_s) {
                CacheLookup::Hit(body) => {
                    out.cache_hits += 1;
                    if let Ok(hits) = serde_json::from_str::<Vec<SimilarRecordingHit>>(&body) {
                        results.insert(mbid.clone(), hits);
                    }
                }
                CacheLookup::Miss => {
                    out.cache_hits += 1;
                }
                CacheLookup::Absent => {
                    uncached.push(mbid.clone());
                }
            }
        }

        let algo_cache_key = lb_labs_active_algorithm_cache_key("similar-recordings/json");
        let mut active_algos: Vec<String> = Vec::new();
        if let CacheLookup::Hit(cached_algo) =
            cache.get(CacheTiers::LB_SIM_RECORDINGS, &algo_cache_key, now_s)
        {
            let trimmed = cached_algo.trim();
            if !trimmed.is_empty() {
                active_algos.push(trimmed.to_string());
            }
        }
        for &a in DEFAULT_SIMILAR_RECORDINGS_ALGORITHMS {
            if !active_algos.iter().any(|x| x == a) {
                active_algos.push(a.to_string());
            }
        }

        for batch in split_batches(&uncached, LB_SIMILAR_BATCH_SIZE) {
            let reply_opt = self.post_labs_with_fallback(
                "similar-recordings/json",
                &batch,
                &mut active_algos,
                |algo| {
                    plan_lb_similar_recordings_batch(
                        &self.config.listenbrainz_labs_base_url,
                        &batch,
                        algo,
                    )
                },
                limiter,
                budget,
                vclock,
                out,
            );
            if let Some((accepted_algo, body)) = reply_opt {
                cache.put(
                    CacheTiers::LB_SIM_RECORDINGS,
                    &algo_cache_key,
                    &accepted_algo,
                    now_s,
                );
                let reply_is_empty_arr = serde_json::from_str::<serde_json::Value>(&body)
                    .ok()
                    .and_then(|v| v.as_array().map(|a| a.is_empty()))
                    .unwrap_or(false);
                match parse_lb_similar_recordings_response(&body, &batch) {
                    Ok(per_seed) => {
                        let safe_to_neg_cache = !per_seed.is_empty() || reply_is_empty_arr;
                        for mbid in &batch {
                            if let Some(hits) = per_seed.get(mbid) {
                                if let Ok(encoded) = serde_json::to_string(hits) {
                                    cache.put(CacheTiers::LB_SIM_RECORDINGS, mbid, &encoded, now_s);
                                }
                                results.insert(mbid.clone(), hits.clone());
                            } else if safe_to_neg_cache {
                                cache.put_miss(CacheTiers::LB_SIM_RECORDINGS, mbid, now_s);
                            }
                        }
                    }
                    Err(e) => out.notes.push(e),
                }
            }
        }
        results
    }

    /// Execute a ListenBrainz Labs POST with soft-fail + dynamic algorithm
    /// discovery/fallback on HTTP 400 so MetaBrainz snapshot rotations never
    /// break discovery.
    #[allow(clippy::too_many_arguments)]
    fn post_labs_with_fallback<F>(
        &self,
        endpoint: &str,
        _batch: &[String],
        active_algos: &mut Vec<String>,
        build_req: F,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        vclock: &mut u64,
        out: &mut MetaBrainzEnrichmentResult,
    ) -> Option<(String, String)>
    where
        F: Fn(&str) -> Option<PlannedRequest>,
    {
        let mut tried: HashSet<String> = HashSet::new();
        let mut discovered_once = false;
        let mut idx = 0usize;

        while idx < active_algos.len() {
            let algo = active_algos[idx].clone();
            idx += 1;
            if !tried.insert(algo.clone()) {
                continue;
            }
            let Some(req) = build_req(&algo) else {
                continue;
            };
            match self.execute_polite(&req, limiter, budget, vclock, &mut out.lb_live_calls) {
                Ok(reply) if (200..=299).contains(&reply.status) => {
                    // Promote working algorithm to the front for subsequent batches.
                    if active_algos.first().map(String::as_str) != Some(algo.as_str()) {
                        active_algos.retain(|a| a != &algo);
                        active_algos.insert(0, algo.clone());
                    }
                    return Some((algo, reply.body));
                }
                Ok(reply) if reply.status == 400 => {
                    // Dynamic discovery from the 400 body first...
                    let mut newly_found = extract_labs_algorithms(&reply.body);
                    // ...and if none were listed in the 400 body, probe GET once.
                    if newly_found.is_empty() && !discovered_once {
                        discovered_once = true;
                        let probe = plan_lb_labs_algorithm_discovery(
                            &self.config.listenbrainz_labs_base_url,
                            endpoint,
                        );
                        if let Ok(meta_reply) = self.execute_polite(
                            &probe,
                            limiter,
                            budget,
                            vclock,
                            &mut out.lb_live_calls,
                        ) {
                            newly_found = extract_labs_algorithms(&meta_reply.body);
                        }
                    }
                    for cand in newly_found {
                        if !tried.contains(&cand) && !active_algos.contains(&cand) {
                            active_algos.insert(idx, cand);
                        }
                    }
                    // Continue trying next fallback/discovered algorithm.
                }
                Ok(reply) => {
                    out.notes
                        .push(format!("listenbrainz labs {endpoint} HTTP {}", reply.status));
                    return None;
                }
                Err(e) => {
                    out.notes.push(e);
                    return None;
                }
            }
        }
        out.notes.push(format!(
            "listenbrainz labs {endpoint}: no active algorithm accepted (soft-failed)"
        ));
        None
    }
}

impl<T: MetaBrainzTransport> TasteProvider for MetaBrainzProvider<T> {
    fn id(&self) -> &str {
        PROVIDER_LISTENBRAINZ
    }

    fn discover(
        &self,
        _seeds: &SeedSnapshot,
        cache: &ApiCache,
        limiter: &Mutex<HostRateLimiter>,
        budget: &mut PullBudget,
        now_s: u64,
    ) -> ProviderOutput {
        let mb_limiter = Mutex::new(HostRateLimiter::for_host(
            resonance_search::HostKind::MusicBrainz,
        ));
        let mut mb_budget = PullBudget::new(budget.remaining().min(10));
        let res = self.enrich(
            &self.descriptors,
            &self.artist_descriptors,
            &self.owned_artist_names,
            &self.corroborated_artist_names,
            &HashSet::new(),
            &HashSet::new(),
            cache,
            &mb_limiter,
            limiter,
            &mut mb_budget,
            budget,
            now_s,
        );
        res.into_provider_output()
    }
}

/// Build provider-agnostic [`EntityDescriptor`]s and [`ArtistDescriptor`]s
/// from a desktop `QobuzLibrary` (never exposing Qobuz tokens or user IDs).
pub fn descriptors_from_library(
    lib: &QobuzLibrary,
) -> (Vec<EntityDescriptor>, Vec<ArtistDescriptor>, HashSet<String>) {
    let mut items = Vec::new();
    let mut seen_tracks = HashSet::new();
    let mut artists = Vec::new();
    let mut seen_artists = HashSet::new();
    let mut owned_names = HashSet::new();

    for t in lib
        .tracks
        .iter()
        .chain(lib.playlist_tracks.iter().flat_map(|(_, pts)| pts.iter()))
    {
        if !t.artist.trim().is_empty() {
            owned_names.insert(t.artist.clone());
        }
        if !t.artist_id.is_empty() && seen_artists.insert(t.artist_id.clone()) {
            artists.push(ArtistDescriptor {
                local_artist_id: t.artist_id.clone(),
                name: t.artist.clone(),
            });
        }
        if !t.id.is_empty() && seen_tracks.insert(t.id.clone()) {
            items.push(EntityDescriptor {
                local_track_id: t.id.clone(),
                local_artist_id: t.artist_id.clone(),
                local_album_id: t.album_id.clone(),
                artist_name: t.artist.clone(),
                title: t.title.clone(),
                album_title: t.album.clone(),
                isrc: t.isrc.clone(),
                upc: String::new(),
            });
        }
    }
    for al in &lib.albums {
        if !al.artist.trim().is_empty() {
            owned_names.insert(al.artist.clone());
        }
        if !al.artist_id.is_empty() && seen_artists.insert(al.artist_id.clone()) {
            artists.push(ArtistDescriptor {
                local_artist_id: al.artist_id.clone(),
                name: al.artist.clone(),
            });
        }
    }
    for ar in &lib.artists {
        if !ar.name.trim().is_empty() {
            owned_names.insert(ar.name.clone());
        }
        if !ar.id.is_empty() && seen_artists.insert(ar.id.clone()) {
            artists.push(ArtistDescriptor {
                local_artist_id: ar.id.clone(),
                name: ar.name.clone(),
            });
        }
    }

    (items, artists, owned_names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::qobuz::QobuzTasteProvider;
    use crate::providers::CandidatePool;
    use crate::qobuz::{Api, RemoteAlbum, RemoteArtist, RemoteTrack};
    use crate::stub::StubUpstream;
    use resonance_search::HostKind;
    use resonance_taste::{Recommender, SignalStore, Tuning};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    type StubHandler = Box<dyn Fn(&PlannedRequest, &str) -> Result<HttpReply, String> + Send + Sync>;
    type RecordedCall = (HttpMethod, String, Option<String>, String);

    struct StubMetaBrainz {
        calls: Mutex<Vec<RecordedCall>>,
        handler: StubHandler,
    }

    impl StubMetaBrainz {
        fn new(
            f: impl Fn(&PlannedRequest, &str) -> Result<HttpReply, String> + Send + Sync + 'static,
        ) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                handler: Box::new(f),
            }
        }

        fn recorded(&self) -> Vec<RecordedCall> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl MetaBrainzTransport for StubMetaBrainz {
        fn execute(&self, req: &PlannedRequest, ua: &str) -> Result<HttpReply, String> {
            self.calls
                .lock()
                .unwrap()
                .push((req.method, req.url.clone(), req.body.clone(), ua.to_string()));
            (self.handler)(req, ua)
        }
    }

    fn tmp_cache(name: &str) -> ApiCache {
        let dir = std::env::temp_dir().join(format!(
            "resonance-mb-test-{}-{name}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        ApiCache::new(dir)
    }

    fn test_config() -> MetaBrainzConfig {
        MetaBrainzConfig {
            sleep_on_wait: false,
            ..Default::default()
        }
    }

    fn ok_json(body: &str) -> HttpReply {
        HttpReply {
            status: 200,
            body: body.to_string(),
            retry_after: None,
            ratelimit_remaining: Some("10".to_string()),
            ratelimit_reset_in: Some("1".to_string()),
        }
    }

    #[test]
    fn full_metabrainz_pipeline_caches_per_mbid_handles_400_fallback_and_triangulates() {
        let labs_attempts = Arc::new(AtomicUsize::new(0));
        let labs_attempts_c = labs_attempts.clone();

        let transport = StubMetaBrainz::new(move |req, ua| {
            assert!(
                ua.starts_with("Resonance/") && ua.contains("github.com/trijpstra-fourlights/resonance"),
                "User-Agent must follow MetaBrainz policy, got {ua}"
            );
            if req.url.contains("/ws/2/isrc/GBIND2400001") {
                assert!(req.url.contains("inc=artist-credits&fmt=json"));
                Ok(ok_json(
                    r#"{
                        "recordings": [{
                            "id": "rec-mbid-1",
                            "title": "Hallogallo",
                            "artist-credit": [{"artist": {"id": "art-mbid-neu", "name": "Neu!"}}]
                        }]
                    }"#,
                ))
            } else if req.url.contains("/1/metadata/lookup/") {
                Ok(ok_json(
                    r#"{
                        "recording_mbid": "rec-mbid-2",
                        "artist_mbids": ["art-mbid-can"],
                        "artist_credit_name": "Can",
                        "recording_name": "Vitamin C"
                    }"#,
                ))
            } else if req.url.ends_with("/1/metadata/recording/") {
                assert_eq!(req.method, HttpMethod::Post);
                Ok(ok_json(
                    r#"{
                        "rec-mbid-1": {
                            "artist": {"artists": [{"artist_mbid": "art-mbid-neu", "name": "Neu!"}]},
                            "tag": {
                                "recording": [{"tag": "motorik", "count": 14}],
                                "artist": [{"tag": "krautrock", "count": 40}]
                            }
                        },
                        "rec-mbid-2": {
                            "artist": {"artists": [{"artist_mbid": "art-mbid-can", "name": "Can"}]},
                            "tag": {
                                "recording": [{"tag": "krautrock", "count": 25}]
                            }
                        }
                    }"#,
                ))
            } else if req.url.ends_with("/1/metadata/artist/") {
                assert_eq!(req.method, HttpMethod::Post);
                Ok(ok_json(
                    r#"[
                        {"artist_mbid": "art-mbid-neu", "name": "Neu!", "tag": {"artist": [{"tag": "kosmische", "count": 18}]}},
                        {"artist_mbid": "art-mbid-can", "name": "Can", "tag": {"artist": [{"tag": "experimental rock", "count": 22}]}}
                    ]"#,
                ))
            } else if req.url.contains("/ws/2/artist/art-mbid-neu") {
                assert!(req.url.contains("inc=tags+artist-rels+label-rels&fmt=json"));
                Ok(ok_json(
                    r#"{
                        "id": "art-mbid-neu",
                        "name": "Neu!",
                        "tags": [{"name": "krautrock", "count": 30}],
                        "relations": [
                            {
                                "type": "member of band",
                                "direction": "forward",
                                "target-type": "artist",
                                "artist": {"id": "art-mbid-harmonia", "name": "Harmonia"}
                            },
                            {
                                "type": "recording contract",
                                "target-type": "label",
                                "label": {"id": "lbl-major", "name": "Grönland", "disambiguation": "EMI imprint"}
                            }
                        ]
                    }"#,
                ))
            } else if req.url.contains("/ws/2/artist/art-mbid-can") {
                Ok(ok_json(
                    r#"{
                        "id": "art-mbid-can",
                        "name": "Can",
                        "tags": [{"name": "avant-garde", "count": 15}],
                        "relations": []
                    }"#,
                ))
            } else if req.url.ends_with("/similar-artists/json") {
                let body = req.body.as_deref().unwrap_or("");
                let parsed: serde_json::Value = serde_json::from_str(body).unwrap();
                assert!(parsed.is_array(), "datasethoster payload must be an array");
                let attempt = labs_attempts_c.fetch_add(1, Ordering::SeqCst);
                if attempt == 0 {
                    // Simulate snapshot rotation HTTP 400 advertising a fresh algorithm.
                    Ok(HttpReply {
                        status: 400,
                        body: r#"{"error":"unknown algorithm; use session_based_days_9999_active"}"#
                            .to_string(),
                        retry_after: None,
                        ratelimit_remaining: None,
                        ratelimit_reset_in: None,
                    })
                } else {
                    assert_eq!(parsed[0]["algorithm"], "session_based_days_9999_active");
                    Ok(ok_json(
                        r#"[
                            {"reference_mbid": "art-mbid-neu", "artist_mbid": "art-mbid-harmonia", "name": "Harmonia", "score": 600},
                            {"reference_mbid": "art-mbid-can", "artist_mbid": "art-mbid-harmonia", "name": "Harmonia", "score": 550},
                            {"reference_mbid": "art-mbid-can", "artist_mbid": "art-mbid-solo", "name": "Solo Peak", "score": 900}
                        ]"#,
                    ))
                }
            } else if req.url.ends_with("/similar-recordings/json") {
                // Soft-fail all 400s on similar-recordings without breaking discovery.
                Ok(HttpReply {
                    status: 400,
                    body: r#"{"error":"snapshot unavailable"}"#.to_string(),
                    retry_after: None,
                    ratelimit_remaining: None,
                    ratelimit_reset_in: None,
                })
            } else {
                Ok(HttpReply {
                    status: 404,
                    body: "{}".to_string(),
                    retry_after: None,
                    ratelimit_remaining: None,
                    ratelimit_reset_in: None,
                })
            }
        });

        let provider = MetaBrainzProvider::with_transport(transport, test_config());
        let cache = tmp_cache("pipeline");
        let mb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::MusicBrainz));
        let lb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::ListenBrainz));
        let mut mb_budget = PullBudget::new(10);
        let mut lb_budget = PullBudget::new(20);

        let items = vec![
            EntityDescriptor {
                local_track_id: "q-t1".into(),
                local_artist_id: "q-a1".into(),
                artist_name: "Neu!".into(),
                title: "Hallogallo".into(),
                album_title: "Neu!".into(),
                isrc: "GBIND2400001".into(),
                ..Default::default()
            },
            EntityDescriptor {
                local_track_id: "q-t2".into(),
                local_artist_id: "q-a2".into(),
                artist_name: "Can".into(),
                title: "Vitamin C".into(),
                album_title: "Ege Bamyasi".into(),
                isrc: String::new(),
                ..Default::default()
            },
        ];
        let artists = vec![
            ArtistDescriptor {
                local_artist_id: "q-a1".into(),
                name: "Neu!".into(),
            },
            ArtistDescriptor {
                local_artist_id: "q-a2".into(),
                name: "Can".into(),
            },
        ];
        let owned: HashSet<String> = ["Neu!".into(), "Can".into()].into_iter().collect();

        let res = provider.enrich(
            &items,
            &artists,
            &owned,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &cache,
            &mb_lim,
            &lb_lim,
            &mut mb_budget,
            &mut lb_budget,
            10_000,
        );

        // Verify bulk metadata tags emitted for both tracks & artists.
        assert!(!res.listenbrainz_signals.entity_tags.is_empty());
        // Verify MB artist-rels emitted BandMember credit & label conglomerate metadata.
        assert!(!res.musicbrainz_signals.credits.is_empty());
        assert_eq!(res.musicbrainz_signals.labels.len(), 1);
        assert_eq!(res.musicbrainz_signals.labels[0].is_conglomerate, Some(true));
        // Verify LB Labs HTTP 400 recovered dynamically via advertised algorithm
        // AND left circuit breaker Closed!
        assert_eq!(labs_attempts.load(Ordering::SeqCst), 2);
        assert_eq!(lb_lim.lock().unwrap().circuit_state(20_000), CircuitState::Closed);
        // Verify multi-seed + multi-provider triangulated "Harmonia" outranks "Solo Peak".
        assert_eq!(res.artist_leads.len(), 2);
        assert_eq!(res.artist_leads[0].artist_name, "Harmonia");
        assert_eq!(res.artist_leads[0].seed_count, 2);

        // Second run hits ApiCache for MB ISRC, LB lookup, LB bulk metadata,
        // MB artist relations, and LB similar-artists -> ZERO live calls for those!
        let mut mb_budget2 = PullBudget::new(10);
        let mut lb_budget2 = PullBudget::new(20);
        let res2 = provider.enrich(
            &items,
            &artists,
            &owned,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &cache,
            &mb_lim,
            &lb_lim,
            &mut mb_budget2,
            &mut lb_budget2,
            10_100,
        );
        assert_eq!(res2.mb_live_calls, 0, "MB calls must hit ApiCache on second run");
        assert!(res2.cache_hits >= 8, "expected cached replies, got {}", res2.cache_hits);

        // Now resolve the triangulated leads through QobuzTasteProvider with StubUpstream,
        // verifying positive resolution + 14-day negative caching on misses.
        let stub = StubUpstream::new()
            .route(
                "query=Harmonia",
                serde_json::json!({
                    "artists": {"items": [{"id": 5001, "name": "Harmonia", "albums_count": 4}]}
                })
                .to_string(),
            )
            .route(
                "catalog/search",
                serde_json::json!({"artists": {"items": []}}).to_string(),
            )
            .route(
                "artist/get",
                serde_json::json!({
                    "id": 5001,
                    "name": "Harmonia",
                    "albums_count": 4,
                    "albums": {"items": [{
                        "id": "alb-harmonia-1",
                        "title": "Musik von Harmonia",
                        "artist": {"id": 5001, "name": "Harmonia"},
                        "genre": {"name": "Rock"},
                        "label": {"name": "Brain", "albums_count": 45},
                        "release_date_original": "1974-01-01",
                        "tracks_count": 8,
                        "release_type": "album",
                        "product_type": "album"
                    }]}
                })
                .to_string(),
            )
            .route(
                "album/get",
                serde_json::json!({
                    "id": "alb-harmonia-1",
                    "title": "Musik von Harmonia",
                    "artist": {"id": 5001, "name": "Harmonia"},
                    "genre": {"name": "Rock"},
                    "label": {"name": "Brain", "albums_count": 45},
                    "release_date_original": "1974-01-01",
                    "tracks_count": 1,
                    "release_type": "album",
                    "product_type": "album",
                    "tracks": {"items": [{
                        "id": 90001,
                        "title": "Watussi",
                        "duration": 360,
                        "streamable": true
                    }]}
                })
                .to_string(),
            );

        let api = Api::with_upstream("app", Some("tok"), Box::new(stub));
        let qobuz = QobuzTasteProvider::without_sleep(&api);
        let q_lim = Mutex::new(HostRateLimiter::for_host(HostKind::QobuzDiscovery));
        let mut q_budget = PullBudget::qobuz_discovery();
        let seeds = SeedSnapshot::default();

        let resolved = qobuz.resolve_artist_leads(
            &res.artist_leads,
            &seeds,
            &cache,
            &q_lim,
            &mut q_budget,
            10_200,
            4,
        );
        assert_eq!(resolved.albums.len(), 1);
        assert_eq!(resolved.albums[0].title, "Musik von Harmonia");
        assert_eq!(resolved.tracks.len(), 1);
        assert!(resolved
            .extra_provider_signals
            .contains_key(PROVIDER_LISTENBRAINZ));
        assert!(resolved
            .extra_provider_signals
            .contains_key(PROVIDER_MUSICBRAINZ));
        // "Solo Peak" was not found on Qobuz -> negative cached for 14 days in qobuz/resolve!
        assert_eq!(
            cache.get(CacheTiers::QOBUZ_RESOLVE, "solo peak", 10_200 + 13 * 86_400),
            CacheLookup::Miss
        );
        assert_eq!(
            cache.get(CacheTiers::QOBUZ_RESOLVE, "solo peak", 10_200 + 15 * 86_400),
            CacheLookup::Absent
        );

        // Verify toggling external metadata off cleanly retracts musicbrainz + listenbrainz
        // signals from CandidatePool and Recommender!
        let mut pool = CandidatePool::new("u1");
        let mb_out = res.into_provider_output();
        pool.merge_output(&mb_out, &HashSet::new(), &HashSet::new(), 10_200);
        pool.merge_output(&resolved, &HashSet::new(), &HashSet::new(), 10_200);
        assert!(pool.provider_signals.contains_key(PROVIDER_MUSICBRAINZ));
        assert!(pool.provider_signals.contains_key(PROVIDER_LISTENBRAINZ));

        let lib = QobuzLibrary {
            tracks: vec![RemoteTrack {
                id: "q-t1".into(),
                title: "Hallogallo".into(),
                artist: "Neu!".into(),
                artist_id: "q-a1".into(),
                album: "Neu!".into(),
                album_id: "q-alb1".into(),
                genre: "Rock".into(),
                label: "Brain".into(),
                year: 1972,
                duration_s: 600,
                streamable: true,
                ..Default::default()
            }],
            albums: vec![RemoteAlbum {
                id: "q-alb1".into(),
                title: "Neu!".into(),
                artist: "Neu!".into(),
                artist_id: "q-a1".into(),
                genre: "Rock".into(),
                label: "Brain".into(),
                year: 1972,
                tracks_count: 6,
                ..Default::default()
            }],
            artists: vec![RemoteArtist {
                id: "q-a1".into(),
                name: "Neu!".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut cat = crate::catalog::Catalog::from_qobuz(&lib);
        cat.add_upstream_tracks_with_genres(&resolved.tracks, &HashMap::new());
        cat.add_upstream_albums_with_genres(&resolved.albums, &HashMap::new());

        let with_ext = pool.signal_contributions_filtered(&lib, &cat, true);
        assert!(with_ext.iter().any(|(p, _)| p == PROVIDER_LISTENBRAINZ));
        assert!(with_ext.iter().any(|(p, _)| p == PROVIDER_MUSICBRAINZ));

        let mut store = SignalStore::new();
        for (p, c) in with_ext {
            store.set_provider(p, c);
        }
        let rec = Recommender::with_tuning(&cat, Tuning::default()).with_signals(store);
        assert!(rec.signals.provider_names().contains(&PROVIDER_LISTENBRAINZ));

        let without_ext = pool.signal_contributions_filtered(&lib, &cat, false);
        assert!(!without_ext.iter().any(|(p, _)| p == PROVIDER_LISTENBRAINZ));
        assert!(!without_ext.iter().any(|(p, _)| p == PROVIDER_MUSICBRAINZ));
        assert!(pool.remove_provider_signals(&[PROVIDER_MUSICBRAINZ, PROVIDER_LISTENBRAINZ]));
        assert!(!pool.provider_signals.contains_key(PROVIDER_MUSICBRAINZ));
        assert!(!pool.provider_signals.contains_key(PROVIDER_LISTENBRAINZ));
        assert!(!cat.tracks.is_empty());
    }

    #[test]
    fn retry_after_and_ratelimit_headers_feed_into_host_rate_limiter() {
        let transport = StubMetaBrainz::new(|req, _ua| {
            if req.url.contains("/ws/2/isrc/") {
                Ok(HttpReply {
                    status: 503,
                    body: "service busy".to_string(),
                    retry_after: Some("120".to_string()),
                    ratelimit_remaining: None,
                    ratelimit_reset_in: None,
                })
            } else {
                Ok(HttpReply {
                    status: 200,
                    body: "{}".to_string(),
                    retry_after: None,
                    ratelimit_remaining: Some("0".to_string()),
                    ratelimit_reset_in: Some("7".to_string()),
                })
            }
        });
        let provider = MetaBrainzProvider::with_transport(transport, test_config());
        let cache = tmp_cache("headers");
        let mb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::MusicBrainz));
        let lb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::ListenBrainz));
        let mut mb_budget = PullBudget::new(5);
        let mut lb_budget = PullBudget::new(5);

        let items = vec![
            EntityDescriptor {
                local_track_id: "t1".into(),
                artist_name: "A".into(),
                title: "S1".into(),
                isrc: "USRC24000001".into(),
                ..Default::default()
            },
            EntityDescriptor {
                local_track_id: "t2".into(),
                artist_name: "B".into(),
                title: "S2".into(),
                ..Default::default()
            },
        ];

        let _ = provider.enrich(
            &items,
            &[],
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &cache,
            &mb_lim,
            &lb_lim,
            &mut mb_budget,
            &mut lb_budget,
            1_000,
        );

        // MusicBrainz 503 with Retry-After: 120 must open the circuit breaker.
        assert_eq!(mb_lim.lock().unwrap().circuit_state(1_000_000), CircuitState::Open);
        // ListenBrainz X-RateLimit-Remaining: 0 + Reset-In: 7 must impose a 7s wait.
        match lb_lim.lock().unwrap().try_acquire(1_001_000) {
            AcquireOutcome::Wait { wait_ms } => assert!(wait_ms >= 5_500, "got {wait_ms}"),
            other => panic!("expected Wait after X-RateLimit-Remaining=0, got {other:?}"),
        }
        assert_eq!(provider.transport.recorded().len(), 2);
    }

    #[test]
    fn metabrainz_provider_runs_through_generic_taste_provider_trait() {
        let transport = StubMetaBrainz::new(|req, _ua| {
            if req.url.contains("/ws/2/isrc/") {
                Ok(ok_json(
                    r#"{"recordings":[{"id":"r-1","title":"Song","artist-credit":[{"artist":{"id":"a-1","name":"Band"}}]}]}"#,
                ))
            } else if req.url.ends_with("/1/metadata/recording/") {
                Ok(ok_json(
                    r#"{"r-1":{"artist":{"artists":[{"artist_mbid":"a-1","name":"Band"}]},"tag":{"recording":[{"tag":"dub techno","count":12}]}}}"#,
                ))
            } else if req.url.ends_with("/1/metadata/artist/") {
                Ok(ok_json(r#"[{"artist_mbid":"a-1","name":"Band","tag":{"artist":[{"tag":"dub","count":9}]}}]"#))
            } else if req.url.contains("/ws/2/artist/a-1") {
                Ok(ok_json(r#"{"id":"a-1","name":"Band","tags":[],"relations":[]}"#))
            } else {
                Ok(ok_json("[]"))
            }
        });
        let provider = MetaBrainzProvider::with_transport(transport, test_config())
            .with_library_snapshot(
                vec![EntityDescriptor {
                    local_track_id: "q-1".into(),
                    local_artist_id: "qa-1".into(),
                    artist_name: "Band".into(),
                    title: "Song".into(),
                    isrc: "GBIND2400099".into(),
                    ..Default::default()
                }],
                vec![ArtistDescriptor {
                    local_artist_id: "qa-1".into(),
                    name: "Band".into(),
                }],
                ["Band".into()].into_iter().collect(),
                HashSet::new(),
            );
        assert_eq!(provider.id(), PROVIDER_LISTENBRAINZ);
        let cache = tmp_cache("trait");
        let lb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::ListenBrainz));
        let mut budget = PullBudget::new(15);
        let out = provider.discover(&SeedSnapshot::default(), &cache, &lb_lim, &mut budget, 5_000);
        assert_eq!(out.provider_id, PROVIDER_LISTENBRAINZ);
        assert!(!out.signals.entity_tags.is_empty());
    }

    #[test]
    fn transient_stage1_failure_does_not_mark_tracks_as_enriched() {
        let transport = StubMetaBrainz::new(|req, _ua| {
            if req.url.contains("/ws/2/isrc/") {
                Ok(HttpReply {
                    status: 503,
                    body: "busy".to_string(),
                    retry_after: Some("60".to_string()),
                    ratelimit_remaining: None,
                    ratelimit_reset_in: None,
                })
            } else if req.url.contains("/1/metadata/lookup/") {
                Ok(ok_json("{}"))
            } else {
                Ok(ok_json("[]"))
            }
        });
        let provider = MetaBrainzProvider::with_transport(transport, test_config());
        let cache = tmp_cache("transient-stage1");
        let mb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::MusicBrainz));
        let lb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::ListenBrainz));
        let mut mb_budget = PullBudget::new(10);
        let mut lb_budget = PullBudget::new(10);

        let items = vec![
            EntityDescriptor {
                local_track_id: "t-mb-1".into(),
                artist_name: "A".into(),
                title: "S1".into(),
                isrc: "GBIND2400001".into(),
                ..Default::default()
            },
            EntityDescriptor {
                local_track_id: "t-mb-2".into(),
                artist_name: "B".into(),
                title: "S2".into(),
                isrc: "GBIND2400002".into(),
                ..Default::default()
            },
            EntityDescriptor {
                local_track_id: "t-lb-miss".into(),
                artist_name: "C".into(),
                title: "S3".into(),
                ..Default::default()
            },
        ];

        let res = provider.enrich(
            &items,
            &[],
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &cache,
            &mb_lim,
            &lb_lim,
            &mut mb_budget,
            &mut lb_budget,
            20_000,
        );
        // Transient 503 + circuit-open items must NOT be marked enriched.
        assert!(!res.enriched_track_ids.contains(&"t-mb-1".to_string()));
        assert!(!res.enriched_track_ids.contains(&"t-mb-2".to_string()));
        // Definitive LB lookup 200 `{}` miss IS marked enriched.
        assert!(res.enriched_track_ids.contains(&"t-lb-miss".to_string()));
    }

    #[test]
    fn labs_discovered_algorithm_is_cached_and_reused_without_extra_400s() {
        let saw_400 = Arc::new(AtomicUsize::new(0));
        let saw_400_c = saw_400.clone();
        let transport = StubMetaBrainz::new(move |req, _ua| {
            if req.url.contains("/ws/2/isrc/GBIND2400001") {
                Ok(ok_json(
                    r#"{"recordings":[{"id":"r-1","title":"S1","artist-credit":[{"artist":{"id":"a-1","name":"Band One"}}]}]}"#,
                ))
            } else if req.url.contains("/ws/2/isrc/GBIND2400002") {
                Ok(ok_json(
                    r#"{"recordings":[{"id":"r-2","title":"S2","artist-credit":[{"artist":{"id":"a-2","name":"Band Two"}}]}]}"#,
                ))
            } else if req.url.ends_with("/similar-artists/json") {
                let body: serde_json::Value =
                    serde_json::from_str(req.body.as_deref().unwrap_or("[]")).unwrap();
                let algo = body[0]["algorithm"].as_str().unwrap_or("");
                if algo != "session_based_days_9999_active" {
                    saw_400_c.fetch_add(1, Ordering::SeqCst);
                    Ok(HttpReply {
                        status: 400,
                        body: r#"{"error":"use session_based_days_9999_active"}"#.to_string(),
                        retry_after: None,
                        ratelimit_remaining: None,
                        ratelimit_reset_in: None,
                    })
                } else {
                    Ok(ok_json(
                        r#"[{"reference_mbid":"a-1","artist_mbid":"cand-1","name":"Found","score":100},
                            {"reference_mbid":"a-2","artist_mbid":"cand-2","name":"Found Two","score":100}]"#,
                    ))
                }
            } else {
                Ok(ok_json("{}"))
            }
        });
        let provider = MetaBrainzProvider::with_transport(transport, test_config());
        let cache = tmp_cache("algo-cache");
        let mb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::MusicBrainz));
        let lb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::ListenBrainz));

        // Session 1 discovers `session_based_days_9999_active` after one 400.
        let mut mb_b1 = PullBudget::new(10);
        let mut lb_b1 = PullBudget::new(20);
        let _ = provider.enrich(
            &[EntityDescriptor {
                local_track_id: "q1".into(),
                local_artist_id: "qa1".into(),
                artist_name: "Band One".into(),
                title: "S1".into(),
                isrc: "GBIND2400001".into(),
                ..Default::default()
            }],
            &[],
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &cache,
            &mb_lim,
            &lb_lim,
            &mut mb_b1,
            &mut lb_b1,
            30_000,
        );
        assert_eq!(saw_400.load(Ordering::SeqCst), 1);

        // Session 2 with a brand-new artist uses the cached algorithm immediately: ZERO new 400s!
        let mut mb_b2 = PullBudget::new(10);
        let mut lb_b2 = PullBudget::new(20);
        let res2 = provider.enrich(
            &[EntityDescriptor {
                local_track_id: "q2".into(),
                local_artist_id: "qa2".into(),
                artist_name: "Band Two".into(),
                title: "S2".into(),
                isrc: "GBIND2400002".into(),
                ..Default::default()
            }],
            &[],
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &cache,
            &mb_lim,
            &lb_lim,
            &mut mb_b2,
            &mut lb_b2,
            30_500,
        );
        assert_eq!(
            saw_400.load(Ordering::SeqCst),
            1,
            "second session must reuse cached active algorithm without hitting 400 again"
        );
        assert_eq!(res2.artist_leads.len(), 1);
        assert_eq!(res2.artist_leads[0].artist_name, "Found Two");
    }

    #[test]
    fn band_member_leads_both_directions_score_band_connection_and_match_rejects_false_prefix() {
        let transport = StubMetaBrainz::new(|req, _ua| {
            if req.url.contains("/ws/2/isrc/GBIND2400010") {
                Ok(ok_json(
                    r#"{"recordings":[{"id":"rec-ls","title":"Solo","artist-credit":[{"artist":{"id":"art-ls","name":"Laetitia Sadier"}}]}]}"#,
                ))
            } else if req.url.contains("/ws/2/isrc/GBIND2400011") {
                Ok(ok_json(
                    r#"{"recordings":[{"id":"rec-neu","title":"Hallogallo","artist-credit":[{"artist":{"id":"art-neu","name":"Neu!"}}]}]}"#,
                ))
            } else if req.url.contains("/ws/2/artist/art-ls") {
                // Forward relation: solo artist -> band
                Ok(ok_json(
                    r#"{
                        "id": "art-ls",
                        "name": "Laetitia Sadier",
                        "tags": [],
                        "relations": [{
                            "type": "member of band",
                            "direction": "forward",
                            "target-type": "artist",
                            "artist": {"id": "art-stereolab", "name": "Stereolab"}
                        }]
                    }"#,
                ))
            } else if req.url.contains("/ws/2/artist/art-neu") {
                // Backward relation: band -> member solo artist
                Ok(ok_json(
                    r#"{
                        "id": "art-neu",
                        "name": "Neu!",
                        "tags": [],
                        "relations": [{
                            "type": "member of band",
                            "direction": "backward",
                            "target-type": "artist",
                            "artist": {"id": "art-rother", "name": "Michael Rother"}
                        }]
                    }"#,
                ))
            } else if req.url.ends_with("/similar-artists/json") {
                // Also test false prefix rejection: "Can" must not match "Candlemass".
                Ok(ok_json(
                    r#"[{"reference_mbid":"art-neu","artist_mbid":"art-can","name":"Can","score":100}]"#,
                ))
            } else {
                Ok(ok_json("{}"))
            }
        });
        let provider = MetaBrainzProvider::with_transport(transport, test_config());
        let cache = tmp_cache("band-conn");
        let mb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::MusicBrainz));
        let lb_lim = Mutex::new(HostRateLimiter::for_host(HostKind::ListenBrainz));
        let mut mb_budget = PullBudget::new(15);
        let mut lb_budget = PullBudget::new(15);

        let items = vec![
            EntityDescriptor {
                local_track_id: "q-ls-1".into(),
                local_artist_id: "qa-ls".into(),
                artist_name: "Laetitia Sadier".into(),
                title: "Solo".into(),
                isrc: "GBIND2400010".into(),
                ..Default::default()
            },
            EntityDescriptor {
                local_track_id: "q-neu-1".into(),
                local_artist_id: "qa-neu".into(),
                artist_name: "Neu!".into(),
                title: "Hallogallo".into(),
                isrc: "GBIND2400011".into(),
                ..Default::default()
            },
        ];
        let artists = vec![
            ArtistDescriptor {
                local_artist_id: "qa-ls".into(),
                name: "Laetitia Sadier".into(),
            },
            ArtistDescriptor {
                local_artist_id: "qa-neu".into(),
                name: "Neu!".into(),
            },
        ];
        let owned: HashSet<String> = ["Laetitia Sadier".into(), "Neu!".into()].into_iter().collect();

        let res = provider.enrich(
            &items,
            &artists,
            &owned,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &cache,
            &mb_lim,
            &lb_lim,
            &mut mb_budget,
            &mut lb_budget,
            40_000,
        );
        assert!(res.artist_leads.iter().any(|l| l.artist_name == "Stereolab"));
        assert!(res.artist_leads.iter().any(|l| l.artist_name == "Michael Rother"));
        assert!(res.artist_leads.iter().any(|l| l.artist_name == "Can"));

        let stub = StubUpstream::new()
            .route(
                "query=Stereolab",
                serde_json::json!({
                    "artists": {"items": [
                        {"id": 6000, "name": "Stereolab", "albums_count": 0},
                        {"id": 6001, "name": "Stereolab", "albums_count": 12}
                    ]}
                })
                .to_string(),
            )
            .route(
                "query=Michael",
                serde_json::json!({
                    "artists": {"items": [{"id": 6002, "name": "Michael Rother", "albums_count": 8}]}
                })
                .to_string(),
            )
            .route(
                "query=Can",
                // Must NOT match "Candlemass"!
                serde_json::json!({
                    "artists": {"items": [{"id": 6999, "name": "Candlemass", "albums_count": 15}]}
                })
                .to_string(),
            )
            .route(
                "artist_id=6001",
                serde_json::json!({
                    "id": 6001, "name": "Stereolab", "albums_count": 12,
                    "albums": {"items": [{"id": "alb-sl", "title": "Dots and Loops", "artist": {"id": 6001, "name": "Stereolab"}, "genre": {"name": "Rock"}, "label": {"name": "Duophonic", "albums_count": 20}, "release_date_original": "1997-01-01", "tracks_count": 10, "release_type": "album", "product_type": "album"}]}
                })
                .to_string(),
            )
            .route(
                "artist_id=6002",
                serde_json::json!({
                    "id": 6002, "name": "Michael Rother", "albums_count": 8,
                    "albums": {"items": [{"id": "alb-mr", "title": "Flammende Herzen", "artist": {"id": 6002, "name": "Michael Rother"}, "genre": {"name": "Rock"}, "label": {"name": "Sky", "albums_count": 30}, "release_date_original": "1977-01-01", "tracks_count": 5, "release_type": "album", "product_type": "album"}]}
                })
                .to_string(),
            )
            .route(
                "album_id=alb-sl",
                serde_json::json!({
                    "id": "alb-sl", "title": "Dots and Loops", "artist": {"id": 6001, "name": "Stereolab"}, "genre": {"name": "Rock"}, "label": {"name": "Duophonic", "albums_count": 20}, "release_date_original": "1997-01-01", "tracks_count": 1, "release_type": "album", "product_type": "album",
                    "tracks": {"items": [{"id": 91001, "title": "Brakhage", "duration": 330, "streamable": true}]}
                })
                .to_string(),
            )
            .route(
                "album_id=alb-mr",
                serde_json::json!({
                    "id": "alb-mr", "title": "Flammende Herzen", "artist": {"id": 6002, "name": "Michael Rother"}, "genre": {"name": "Rock"}, "label": {"name": "Sky", "albums_count": 30}, "release_date_original": "1977-01-01", "tracks_count": 1, "release_type": "album", "product_type": "album",
                    "tracks": {"items": [{"id": 91002, "title": "Feuerland", "duration": 420, "streamable": true}]}
                })
                .to_string(),
            );

        let api = Api::with_upstream("app", Some("tok"), Box::new(stub));
        let qobuz = QobuzTasteProvider::without_sleep(&api);
        let q_lim = Mutex::new(HostRateLimiter::for_host(HostKind::QobuzDiscovery));
        let mut q_budget = PullBudget::qobuz_discovery();
        let resolved = qobuz.resolve_artist_leads(
            &res.artist_leads,
            &SeedSnapshot::default(),
            &cache,
            &q_lim,
            &mut q_budget,
            40_100,
            5,
        );
        // "Candlemass" must NOT have been falsely matched to "Can"!
        assert!(resolved.albums.iter().all(|a| a.artist != "Candlemass"));
        assert_eq!(
            cache.get(CacheTiers::QOBUZ_RESOLVE, "can", 40_100 + 86_400),
            CacheLookup::Miss
        );
        // "Stereolab" must have picked the 12-album artist_id=6001 over 0-album 6000!
        assert!(resolved.albums.iter().any(|a| a.artist_id == "6001"));
        assert!(resolved.albums.iter().any(|a| a.artist_id == "6002"));

        // Feed everything into the real resonance_taste engine and verify BOTH
        // forward (Stereolab) and backward (Michael Rother) emit BandConnection!
        let mut pool = CandidatePool::new("u-band");
        pool.updated_at_s = 12_345;
        let mb_out = res.into_provider_output();
        pool.merge_output(&mb_out, &HashSet::new(), &HashSet::new(), 40_100);
        // Merging MetaBrainz output must NOT overwrite Qobuz's updated_at_s!
        assert_eq!(pool.updated_at_s, 12_345);
        pool.merge_output(&resolved, &HashSet::new(), &HashSet::new(), 40_100);

        let lib = QobuzLibrary {
            tracks: vec![
                RemoteTrack {
                    id: "q-ls-1".into(), title: "Solo".into(), artist: "Laetitia Sadier".into(),
                    artist_id: "qa-ls".into(), album: "Silencio".into(), album_id: "q-alb-ls".into(),
                    genre: "Pop".into(), label: "Drag City".into(), year: 2012, duration_s: 240, streamable: true,
                    ..Default::default()
                },
                RemoteTrack {
                    id: "q-neu-1".into(), title: "Hallogallo".into(), artist: "Neu!".into(),
                    artist_id: "qa-neu".into(), album: "Neu!".into(), album_id: "q-alb-neu".into(),
                    genre: "Rock".into(), label: "Brain".into(), year: 1972, duration_s: 600, streamable: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut cat = crate::catalog::Catalog::from_qobuz(&lib);
        cat.add_upstream_tracks_with_genres(&resolved.tracks, &HashMap::new());
        cat.add_upstream_albums_with_genres(&resolved.albums, &HashMap::new());

        let mut store = SignalStore::new();
        for (p, c) in pool.signal_contributions_filtered(&lib, &cat, true) {
            store.set_provider(p, c);
        }
        let history = vec![
            resonance_taste::PlayEvent {
                track_id: 0, age_s: 60, completed: true, skipped: false,
                source: resonance_taste::PlaySource::Library, local_hour: None,
            },
            resonance_taste::PlayEvent {
                track_id: 1, age_s: 60, completed: true, skipped: false,
                source: resonance_taste::PlaySource::Library, local_hour: None,
            },
        ];
        let profile = resonance_taste::TasteProfile::build_with_signals(
            &cat,
            &history,
            None,
            &resonance_taste::LibrarySignals::default(),
            &store,
        );
        let rec = Recommender::with_tuning(&cat, Tuning::default()).with_signals(store);
        let skip: HashSet<usize> = [0, 1].into_iter().collect();
        let picks = rec.suggest_skipping(&cat, &profile, &history, 5, &skip, &HashSet::new());
        let sl_pick = picks.iter().find(|s| cat.tracks[s.track_id].title == "Brakhage").unwrap();
        let mr_pick = picks.iter().find(|s| cat.tracks[s.track_id].title == "Feuerland").unwrap();
        assert!(
            sl_pick.reasons.iter().any(|r| matches!(r, resonance_taste::Reason::BandConnection { .. })),
            "forward band-member lead (Stereolab) must emit BandConnection, got {:?}",
            sl_pick.reasons
        );
        assert!(
            mr_pick.reasons.iter().any(|r| matches!(r, resonance_taste::Reason::BandConnection { .. })),
            "backward band-member lead (Michael Rother) must emit BandConnection, got {:?}",
            mr_pick.reasons
        );
    }
}
