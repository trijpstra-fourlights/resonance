//! Thread-safe, atomic tiered disk cache for API replies (`ApiCache` & `DiskCache`).
//!
//! Stored under `<cache>/api-cache/<namespace>/` (wiped automatically by
//! "Clear all cached data", which empties `<cache>/`).
//!
//! Guarantees:
//! * **Per-namespace mutex** — concurrent callers on different namespaces never
//!   block each other, and concurrent mutations on the same namespace serialize
//!   safely.
//! * **Single-flight deduplication** — concurrent cache misses for the exact
//!   same `(namespace, key)` run the upstream fetcher once; waiting threads
//!   receive the leader's result without holding the namespace lock during IO.
//! * **128-bit SHA-256 hex filenames** (`resonance_search::cache_filename_hex`)
//!   matching Android byte-for-byte.
//! * **Atomic `.tmp` -> rename writes** for both entry bodies and `index.json`,
//!   so no reader ever observes a half-written file.
//! * **Lazy / debounced index flushes** — read hits update `used_at_s` in
//!   memory only and **never** rewrite `index.json`. Writes batch index flushes
//!   and flush cleanly on [`ApiCache::flush`] and `Drop`.
//! * **First-class negative caching** — missing/404 lookups record a
//!   [`CacheLookup::Miss`] bounded by the namespace's `negative_ttl_s`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use resonance_search::{cache_filename_hex, cache_key, CachePolicy, CacheTierPolicy, CacheTiers};
use serde::{Deserialize, Serialize};

/// Debounce interval (seconds) between automatic `index.json` flushes during
/// rapid write bursts. Explicit `flush()` and `Drop` always flush immediately.
pub const INDEX_FLUSH_DEBOUNCE_S: u64 = 5;

/// Flush `index.json` automatically once this many dirty mutations accumulate,
/// even inside `INDEX_FLUSH_DEBOUNCE_S`.
pub const INDEX_FLUSH_DIRTY_OPS: usize = 16;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Result of a lookup in [`ApiCache`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CacheLookup {
    /// Fresh cached response body.
    Hit(String),
    /// Fresh negative-cache entry (upstream confirmed absent / 404).
    Miss,
    /// Not cached or expired.
    Absent,
}

/// Outcome of [`ApiCache::get_or_fetch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchResult {
    pub lookup: CacheLookup,
    pub from_cache: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct EntryMeta {
    key: String,
    file: String,
    stored_at_s: u64,
    used_at_s: u64,
    #[serde(default)]
    negative: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Index {
    entries: Vec<EntryMeta>,
}

struct NamespaceState {
    dir: PathBuf,
    policy: CacheTierPolicy,
    index: Option<Index>,
    dirty: bool,
    dirty_ops: usize,
    last_flush_s: Option<u64>,
    index_writes: u64,
}

impl NamespaceState {
    fn new(dir: PathBuf, policy: CacheTierPolicy) -> Self {
        Self {
            dir,
            policy,
            index: None,
            dirty: false,
            dirty_ops: 0,
            last_flush_s: None,
            index_writes: 0,
        }
    }

    fn ensure_loaded(&mut self) -> &mut Index {
        if self.index.is_none() {
            let loaded = std::fs::read_to_string(self.index_path())
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            self.index = Some(loaded);
        }
        self.index.as_mut().expect("index loaded")
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    fn mark_dirty(&mut self, now_s: u64) {
        self.dirty = true;
        self.dirty_ops += 1;
        let due_by_time = match self.last_flush_s {
            None => true,
            Some(prev) => now_s.saturating_sub(prev) >= INDEX_FLUSH_DEBOUNCE_S,
        };
        if due_by_time || self.dirty_ops >= INDEX_FLUSH_DIRTY_OPS {
            self.flush_now(Some(now_s));
        }
    }

    fn flush_now(&mut self, now_s: Option<u64>) {
        if !self.dirty {
            return;
        }
        let Some(index) = &self.index else {
            self.dirty = false;
            self.dirty_ops = 0;
            return;
        };
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        if let Ok(body) = serde_json::to_string(index) {
            if atomic_write(&self.index_path(), body.as_bytes()).is_ok() {
                self.dirty = false;
                self.dirty_ops = 0;
                if let Some(t) = now_s {
                    self.last_flush_s = Some(t);
                }
                self.index_writes += 1;
            }
        }
    }

    fn evict(&mut self, now_s: u64) {
        let policy = self.policy;
        let dir = self.dir.clone();
        let index = self.ensure_loaded();
        let mut removed_files = Vec::new();
        index.entries.retain(|e| {
            let fresh = policy.is_fresh(e.stored_at_s, now_s, e.negative);
            if !fresh && !e.file.is_empty() {
                removed_files.push(e.file.clone());
            }
            fresh
        });
        while index.entries.len() > policy.max_entries {
            let victim = index
                .entries
                .iter()
                .enumerate()
                .min_by(|a, b| {
                    a.1.used_at_s
                        .cmp(&b.1.used_at_s)
                        .then_with(|| a.1.key.cmp(&b.1.key))
                })
                .map(|(i, _)| i);
            match victim {
                Some(i) => {
                    let gone = index.entries.remove(i);
                    if !gone.file.is_empty() {
                        removed_files.push(gone.file);
                    }
                }
                None => break,
            }
        }
        for file in removed_files {
            let _ = std::fs::remove_file(dir.join(file));
        }
    }
}

impl Drop for NamespaceState {
    fn drop(&mut self) {
        self.flush_now(None);
    }
}

struct InFlightSlot {
    done: Mutex<Option<Result<CacheLookup, String>>>,
    cv: Condvar,
}

impl InFlightSlot {
    fn new() -> Self {
        Self {
            done: Mutex::new(None),
            cv: Condvar::new(),
        }
    }

    fn complete(&self, res: Result<CacheLookup, String>) {
        let mut guard = self.done.lock().expect("in-flight lock");
        *guard = Some(res);
        self.cv.notify_all();
    }

    fn wait(&self) -> Result<CacheLookup, String> {
        let mut guard = self.done.lock().expect("in-flight lock");
        while guard.is_none() {
            guard = self.cv.wait(guard).expect("in-flight wait");
        }
        guard.clone().expect("completed result")
    }
}

struct InFlightGuard {
    map: Arc<Mutex<HashMap<String, Arc<InFlightSlot>>>>,
    key: String,
    slot: Arc<InFlightSlot>,
    completed: bool,
}

impl InFlightGuard {
    fn finish(mut self, res: Result<CacheLookup, String>) {
        self.completed = true;
        {
            let mut map = self.map.lock().expect("in-flight map");
            map.remove(&self.key);
        }
        self.slot.complete(res);
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if !self.completed {
            {
                let mut map = self.map.lock().expect("in-flight map");
                map.remove(&self.key);
            }
            self.slot
                .complete(Err("in-flight cache fetch cancelled".to_string()));
        }
    }
}

struct ApiCacheInner {
    root: PathBuf,
    namespaces: Mutex<HashMap<String, Arc<Mutex<NamespaceState>>>>,
    in_flight: Arc<Mutex<HashMap<String, Arc<InFlightSlot>>>>,
}

/// Thread-safe, atomic, multi-namespace API disk cache.
///
/// Cheap to clone (`Arc`-backed) so worker threads, UI browse handlers, and
/// discovery providers share one set of locks and in-flight coalescing tables.
#[derive(Clone)]
pub struct ApiCache {
    inner: Arc<ApiCacheInner>,
}

#[allow(dead_code)]
impl ApiCache {
    /// Open an [`ApiCache`] rooted at `root`.
    pub fn new(root: PathBuf) -> Self {
        Self {
            inner: Arc::new(ApiCacheInner {
                root,
                namespaces: Mutex::new(HashMap::new()),
                in_flight: Arc::new(Mutex::new(HashMap::new())),
            }),
        }
    }

    /// Default application API cache under `<cache>/api-cache/`.
    pub fn default_app() -> Self {
        Self::new(crate::paths::cache_dir().join("api-cache"))
    }

    pub fn root(&self) -> &Path {
        &self.inner.root
    }

    fn namespace_dir(&self, namespace: &str) -> PathBuf {
        let mut dir = self.inner.root.clone();
        for seg in namespace.split('/') {
            let safe: String = seg
                .trim()
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            if !safe.is_empty() {
                dir.push(safe);
            }
        }
        dir
    }

    fn namespace_handle(&self, namespace: &str) -> Arc<Mutex<NamespaceState>> {
        let ns_key = namespace.trim().to_ascii_lowercase();
        let mut map = self.inner.namespaces.lock().expect("namespaces lock");
        if let Some(existing) = map.get(&ns_key) {
            return existing.clone();
        }
        let dir = self.namespace_dir(&ns_key);
        let policy = CacheTiers::for_namespace(&ns_key);
        let handle = Arc::new(Mutex::new(NamespaceState::new(dir, policy)));
        map.insert(ns_key, handle.clone());
        handle
    }

    /// Look up `key` in `namespace`.
    ///
    /// A positive hit updates `used_at_s` in memory **without** rewriting
    /// `index.json`. An expired or missing body removes the stale metadata entry.
    pub fn get(&self, namespace: &str, key: &str, now_s: u64) -> CacheLookup {
        let norm = cache_key(key);
        if norm.is_empty() {
            return CacheLookup::Absent;
        }
        let handle = self.namespace_handle(namespace);
        let (file_opt, dir) = {
            let mut st = handle.lock().expect("ns lock");
            let policy = st.policy;
            let dir = st.dir.clone();
            let index = st.ensure_loaded();
            let Some(pos) = index.entries.iter().position(|e| e.key == norm) else {
                return CacheLookup::Absent;
            };
            let fresh = policy.is_fresh(index.entries[pos].stored_at_s, now_s, index.entries[pos].negative);
            if !fresh {
                let gone = index.entries.remove(pos);
                if !gone.file.is_empty() {
                    let _ = std::fs::remove_file(dir.join(&gone.file));
                }
                st.mark_dirty(now_s);
                return CacheLookup::Absent;
            }
            // Touch in memory only — never rewrite index.json on read hits!
            index.entries[pos].used_at_s = now_s;
            if index.entries[pos].negative {
                return CacheLookup::Miss;
            }
            (Some(index.entries[pos].file.clone()), dir)
        };

        let Some(file) = file_opt else {
            return CacheLookup::Absent;
        };
        match std::fs::read_to_string(dir.join(&file)) {
            Ok(body) => CacheLookup::Hit(body),
            Err(_) => {
                // Backing file disappeared; prune metadata cleanly.
                let mut st = handle.lock().expect("ns lock");
                let index = st.ensure_loaded();
                index.entries.retain(|e| e.key != norm);
                st.mark_dirty(now_s);
                CacheLookup::Absent
            }
        }
    }

    /// Probe without modifying `used_at_s` or disk state.
    pub fn contains(&self, namespace: &str, key: &str, now_s: u64) -> bool {
        let norm = cache_key(key);
        if norm.is_empty() {
            return false;
        }
        let handle = self.namespace_handle(namespace);
        let mut st = handle.lock().expect("ns lock");
        let policy = st.policy;
        let index = st.ensure_loaded();
        index
            .entries
            .iter()
            .find(|e| e.key == norm)
            .map(|e| !e.negative && policy.is_fresh(e.stored_at_s, now_s, false))
            .unwrap_or(false)
    }

    /// Store a positive reply atomically.
    pub fn put(&self, namespace: &str, key: &str, body: &str, now_s: u64) {
        let norm = cache_key(key);
        if norm.is_empty() || body.is_empty() {
            return;
        }
        let handle = self.namespace_handle(namespace);
        let dir = {
            let st = handle.lock().expect("ns lock");
            st.dir.clone()
        };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let file = format!("{}.json", cache_filename_hex(&norm));
        if atomic_write(&dir.join(&file), body.as_bytes()).is_err() {
            return;
        }
        let mut st = handle.lock().expect("ns lock");
        let index = st.ensure_loaded();
        index.entries.retain(|e| e.key != norm);
        index.entries.push(EntryMeta {
            key: norm,
            file,
            stored_at_s: now_s,
            used_at_s: now_s,
            negative: false,
        });
        st.evict(now_s);
        st.mark_dirty(now_s);
    }

    /// Store a first-class negative cache entry (upstream confirmed absent / 404).
    /// No body file is created on disk.
    pub fn put_miss(&self, namespace: &str, key: &str, now_s: u64) {
        let norm = cache_key(key);
        if norm.is_empty() {
            return;
        }
        let handle = self.namespace_handle(namespace);
        let mut st = handle.lock().expect("ns lock");
        let dir = st.dir.clone();
        let index = st.ensure_loaded();
        for old in index.entries.iter().filter(|e| e.key == norm) {
            if !old.file.is_empty() {
                let _ = std::fs::remove_file(dir.join(&old.file));
            }
        }
        index.entries.retain(|e| e.key != norm);
        index.entries.push(EntryMeta {
            key: norm,
            file: String::new(),
            stored_at_s: now_s,
            used_at_s: now_s,
            negative: true,
        });
        st.evict(now_s);
        st.mark_dirty(now_s);
    }

    /// Single-flight read-through helper.
    ///
    /// * Returns cached `Hit` or `Miss` immediately with `from_cache = true`.
    /// * If absent, coalesces concurrent callers for the exact same
    ///   `(namespace, key)` so `fetcher` runs once.
    /// * `fetcher` returns `Ok(Some(body))` to cache positively, `Ok(None)` to
    ///   negative-cache a `Miss`, or `Err(msg)` to skip caching and propagate.
    pub fn get_or_fetch<F>(
        &self,
        namespace: &str,
        key: &str,
        now_s: u64,
        fetcher: F,
    ) -> Result<FetchResult, String>
    where
        F: FnOnce() -> Result<Option<String>, String>,
    {
        match self.get(namespace, key, now_s) {
            CacheLookup::Hit(body) => {
                return Ok(FetchResult {
                    lookup: CacheLookup::Hit(body),
                    from_cache: true,
                });
            }
            CacheLookup::Miss => {
                return Ok(FetchResult {
                    lookup: CacheLookup::Miss,
                    from_cache: true,
                });
            }
            CacheLookup::Absent => {}
        }

        let norm = cache_key(key);
        if norm.is_empty() {
            return Err("empty cache key".to_string());
        }
        let sf_key = format!("{}::{}", namespace.trim().to_ascii_lowercase(), norm);

        let guard = {
            let mut map = self.inner.in_flight.lock().expect("in-flight map");
            if let Some(existing) = map.get(&sf_key).cloned() {
                drop(map);
                let res = existing.wait()?;
                return Ok(FetchResult {
                    lookup: res,
                    from_cache: true,
                });
            }
            let slot = Arc::new(InFlightSlot::new());
            map.insert(sf_key.clone(), slot.clone());
            InFlightGuard {
                map: self.inner.in_flight.clone(),
                key: sf_key,
                slot,
                completed: false,
            }
        };

        // Re-check cache after claiming leadership in case a previous leader
        // just populated it before we entered the map.
        match self.get(namespace, key, now_s) {
            CacheLookup::Hit(body) => {
                guard.finish(Ok(CacheLookup::Hit(body.clone())));
                return Ok(FetchResult {
                    lookup: CacheLookup::Hit(body),
                    from_cache: true,
                });
            }
            CacheLookup::Miss => {
                guard.finish(Ok(CacheLookup::Miss));
                return Ok(FetchResult {
                    lookup: CacheLookup::Miss,
                    from_cache: true,
                });
            }
            CacheLookup::Absent => {}
        }

        match fetcher() {
            Ok(Some(body)) => {
                self.put(namespace, key, &body, now_s);
                let lookup = CacheLookup::Hit(body);
                guard.finish(Ok(lookup.clone()));
                Ok(FetchResult {
                    lookup,
                    from_cache: false,
                })
            }
            Ok(None) => {
                self.put_miss(namespace, key, now_s);
                guard.finish(Ok(CacheLookup::Miss));
                Ok(FetchResult {
                    lookup: CacheLookup::Miss,
                    from_cache: false,
                })
            }
            Err(e) => {
                guard.finish(Err(e.clone()));
                Err(e)
            }
        }
    }

    /// Flush all dirty namespace indices atomically to disk.
    pub fn flush(&self) {
        let handles: Vec<Arc<Mutex<NamespaceState>>> = {
            let map = self.inner.namespaces.lock().expect("namespaces lock");
            map.values().cloned().collect()
        };
        for h in handles {
            let mut st = h.lock().expect("ns lock");
            st.flush_now(None);
        }
    }

    /// Clear one namespace from memory and disk.
    pub fn clear_namespace(&self, namespace: &str) {
        let handle = self.namespace_handle(namespace);
        let mut st = handle.lock().expect("ns lock");
        let dir = st.dir.clone();
        let index = st.ensure_loaded();
        for e in &index.entries {
            if !e.file.is_empty() {
                let _ = std::fs::remove_file(dir.join(&e.file));
            }
        }
        index.entries.clear();
        st.dirty = false;
        st.dirty_ops = 0;
        let _ = std::fs::remove_file(st.index_path());
        let _ = std::fs::remove_dir(&dir);
    }

    /// Clear every namespace and remove everything under [`Self::root`].
    /// Keeps existing namespace handles attached so shared [`DiskCache`]
    /// wrappers remain unified with this [`ApiCache`] after a clear.
    pub fn clear_all(&self) {
        let handles: Vec<Arc<Mutex<NamespaceState>>> = {
            let map = self.inner.namespaces.lock().expect("namespaces lock");
            map.values().cloned().collect()
        };
        for h in handles {
            let mut st = h.lock().expect("ns lock");
            st.dirty = false;
            st.dirty_ops = 0;
            st.last_flush_s = None;
            st.index = Some(Index::default());
        }
        let _ = crate::cache::clear_dir_in(&self.inner.root);
    }

    /// Number of entries currently indexed in `namespace`.
    pub fn len(&self, namespace: &str) -> usize {
        let handle = self.namespace_handle(namespace);
        let mut st = handle.lock().expect("ns lock");
        st.ensure_loaded().entries.len()
    }

    /// Number of `index.json` writes performed for `namespace` (for tests).
    #[cfg(test)]
    pub fn index_writes(&self, namespace: &str) -> u64 {
        let handle = self.namespace_handle(namespace);
        let st = handle.lock().expect("ns lock");
        st.index_writes
    }
}

/// Write `bytes` atomically to `target` via a unique sibling `.tmp` file and
/// `std::fs::rename`.
pub fn atomic_write(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let tmp = target.with_file_name(format!(".{name}.{pid}.{seq}.tmp"));
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

// ── Backwards-compatible single-namespace wrapper (`DiskCache`) ──────────────

/// Single-namespace handle backed by the atomic, SHA-256, non-rewriting-on-hit
/// implementation above. Existing desktop search/album/artist call sites keep
/// their ergonomic API while inheriting thread safety, atomic writes, and the
/// shared `<cache>/api-cache/qobuz/...` layout.
pub struct DiskCache {
    state: Arc<Mutex<NamespaceState>>,
    legacy_policy: CachePolicy,
}

#[allow(dead_code)]
impl DiskCache {
    pub fn new(dir: PathBuf, policy: CachePolicy) -> DiskCache {
        let tier = CacheTierPolicy {
            positive_ttl_s: policy.ttl_s,
            negative_ttl_s: policy.ttl_s,
            max_entries: policy.max_entries,
        };
        DiskCache {
            state: Arc::new(Mutex::new(NamespaceState::new(dir, tier))),
            legacy_policy: policy,
        }
    }

    /// Bind a [`DiskCache`] handle directly to `cache`'s shared namespace lock
    /// and in-memory index so browsing (`album_disk`, `artist_disk`,
    /// `search_disk`) and discovery (`api_cache`) share one coherent view with
    /// zero split-brain `index.json` clobbering.
    pub fn from_api_cache(cache: &ApiCache, namespace: &str) -> DiskCache {
        let state = cache.namespace_handle(namespace);
        let tier = CacheTiers::for_namespace(namespace);
        DiskCache {
            state,
            legacy_policy: CachePolicy {
                ttl_s: tier.positive_ttl_s,
                max_entries: tier.max_entries,
            },
        }
    }

    /// The search cache under `<cache>/api-cache/qobuz/search`.
    pub fn search() -> DiskCache {
        let tier = CacheTiers::for_namespace(CacheTiers::QOBUZ_SEARCH);
        DiskCache {
            state: Arc::new(Mutex::new(NamespaceState::new(
                crate::paths::cache_dir()
                    .join("api-cache")
                    .join("qobuz")
                    .join("search"),
                tier,
            ))),
            legacy_policy: CachePolicy {
                ttl_s: tier.positive_ttl_s,
                max_entries: tier.max_entries,
            },
        }
    }

    /// One entity cache (`album` or `artist`), sharing `<cache>/api-cache/qobuz/<kind>`
    /// with discovery so browsing and discovery never fetch the same record twice.
    pub fn entity(kind: &str) -> DiskCache {
        let ns = format!("qobuz/{kind}");
        let tier = CacheTiers::for_namespace(&ns);
        DiskCache {
            state: Arc::new(Mutex::new(NamespaceState::new(
                crate::paths::cache_dir()
                    .join("api-cache")
                    .join("qobuz")
                    .join(kind),
                tier,
            ))),
            legacy_policy: CachePolicy {
                ttl_s: tier.positive_ttl_s,
                max_entries: tier.max_entries,
            },
        }
    }

    pub fn dir(&self) -> PathBuf {
        self.state.lock().expect("disk cache lock").dir.clone()
    }

    pub fn policy(&self) -> CachePolicy {
        self.legacy_policy
    }

    pub fn len(&self) -> usize {
        let mut st = self.state.lock().expect("disk cache lock");
        st.ensure_loaded().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The raw reply for `key`, if fresh. Touches `used_at_s` in memory only
    /// (never rewrites `index.json` on a read hit).
    pub fn get(&mut self, key: &str, now_s: u64) -> Option<String> {
        let key = cache_key(key);
        let (file, dir) = {
            let mut st = self.state.lock().expect("disk cache lock");
            let policy = st.policy;
            let dir = st.dir.clone();
            let index = st.ensure_loaded();
            let pos = index.entries.iter().position(|e| e.key == key)?;
            let fresh = policy.is_fresh(
                index.entries[pos].stored_at_s,
                now_s,
                index.entries[pos].negative,
            );
            if !fresh {
                let gone = index.entries.remove(pos);
                if !gone.file.is_empty() {
                    let _ = std::fs::remove_file(dir.join(&gone.file));
                }
                st.mark_dirty(now_s);
                return None;
            }
            if index.entries[pos].negative {
                return None;
            }
            index.entries[pos].used_at_s = now_s;
            (index.entries[pos].file.clone(), dir)
        };
        match std::fs::read_to_string(dir.join(&file)) {
            Ok(body) => Some(body),
            Err(_) => {
                let mut st = self.state.lock().expect("disk cache lock");
                st.ensure_loaded().entries.retain(|e| e.key != key);
                st.mark_dirty(now_s);
                None
            }
        }
    }

    pub fn contains(&self, key: &str, now_s: u64) -> bool {
        let key = cache_key(key);
        let mut st = self.state.lock().expect("disk cache lock");
        let policy = st.policy;
        st.ensure_loaded()
            .entries
            .iter()
            .find(|e| e.key == key)
            .map(|e| !e.negative && policy.is_fresh(e.stored_at_s, now_s, false))
            .unwrap_or(false)
    }

    pub fn put(&mut self, key: &str, body: &str, now_s: u64) {
        let key = cache_key(key);
        if key.is_empty() || body.is_empty() {
            return;
        }
        let dir = {
            let st = self.state.lock().expect("disk cache lock");
            st.dir.clone()
        };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let file = format!("{}.json", cache_filename_hex(&key));
        if atomic_write(&dir.join(&file), body.as_bytes()).is_err() {
            return;
        }
        let mut st = self.state.lock().expect("disk cache lock");
        let index = st.ensure_loaded();
        index.entries.retain(|e| e.key != key);
        index.entries.push(EntryMeta {
            key,
            file,
            stored_at_s: now_s,
            used_at_s: now_s,
            negative: false,
        });
        st.evict(now_s);
        st.mark_dirty(now_s);
    }

    pub fn flush(&mut self) {
        let mut st = self.state.lock().expect("disk cache lock");
        st.flush_now(None);
    }

    pub fn clear(&mut self) {
        let mut st = self.state.lock().expect("disk cache lock");
        let dir = st.dir.clone();
        let index = st.ensure_loaded();
        for e in &index.entries {
            if !e.file.is_empty() {
                let _ = std::fs::remove_file(dir.join(&e.file));
            }
        }
        index.entries.clear();
        st.dirty = false;
        st.dirty_ops = 0;
        let _ = std::fs::remove_file(st.index_path());
        let _ = std::fs::remove_dir(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "resonance-search-cache-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temp folder for the test");
        dir
    }

    #[test]
    fn a_reply_round_trips_and_is_keyed_by_the_normalised_query() {
        let dir = temp_dir("round-trip");
        let mut c = DiskCache::new(dir.clone(), CachePolicy::search());
        assert!(c.get("O/I", 0).is_none());
        c.put("O/I", "{\"kept\":true}", 0);
        assert_eq!(c.get("o/i", 10).as_deref(), Some("{\"kept\":true}"));
        assert!(c.contains("o/i", 10));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn entries_expire_after_a_day_and_are_removed() {
        let dir = temp_dir("ttl");
        let mut c = DiskCache::new(dir.clone(), CachePolicy::search());
        c.put("neon", "reply", 0);
        assert_eq!(
            c.get("neon", resonance_search::TTL_S),
            Some("reply".to_string())
        );
        assert!(c.get("neon", resonance_search::TTL_S + 1).is_none());
        assert_eq!(c.len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_least_recently_used_entry_goes_when_the_cap_is_reached() {
        let dir = temp_dir("lru");
        let policy = CachePolicy {
            ttl_s: resonance_search::TTL_S,
            max_entries: 2,
        };
        let mut c = DiskCache::new(dir.clone(), policy);
        c.put("a", "A", 0);
        c.put("b", "B", 10);
        assert_eq!(c.get("a", 20), Some("A".to_string()));
        c.put("c", "C", 30);
        assert_eq!(c.len(), 2);
        assert!(c.contains("a", 31));
        assert!(!c.contains("b", 31), "b was least recently used");
        assert!(c.contains("c", 31));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_removes_the_index_and_every_entry_file() {
        let dir = temp_dir("clear");
        let mut c = DiskCache::new(dir.clone(), CachePolicy::search());
        c.put("a", "A", 0);
        c.put("b", "B", 0);
        c.clear();
        assert_eq!(c.len(), 0);
        assert!(!dir.join("index.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_hits_never_rewrite_index_json() {
        let dir = temp_dir("no-read-rewrite");
        let cache = ApiCache::new(dir.clone());
        cache.put(CacheTiers::QOBUZ_ALBUM, "alb-1", "{\"id\":\"alb-1\"}", 100);
        cache.flush();
        let writes_before = cache.index_writes(CacheTiers::QOBUZ_ALBUM);
        for t in 101..150 {
            assert_eq!(
                cache.get(CacheTiers::QOBUZ_ALBUM, "alb-1", t),
                CacheLookup::Hit("{\"id\":\"alb-1\"}".to_string())
            );
        }
        assert_eq!(
            cache.index_writes(CacheTiers::QOBUZ_ALBUM),
            writes_before,
            "read hits must never rewrite index.json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn negative_cache_returns_miss_until_negative_ttl_expires() {
        let dir = temp_dir("negative-cache");
        let cache = ApiCache::new(dir.clone());
        let ns = CacheTiers::QOBUZ_ALBUM;
        let tier = CacheTiers::for_namespace(ns);
        assert_eq!(cache.get(ns, "missing-404", 1_000), CacheLookup::Absent);
        cache.put_miss(ns, "missing-404", 1_000);
        assert_eq!(cache.get(ns, "missing-404", 1_000 + 100), CacheLookup::Miss);
        assert_eq!(
            cache.get(ns, "missing-404", 1_000 + tier.negative_ttl_s),
            CacheLookup::Miss
        );
        assert_eq!(
            cache.get(ns, "missing-404", 1_000 + tier.negative_ttl_s + 1),
            CacheLookup::Absent
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn single_flight_coalesces_concurrent_misses_into_one_fetch() {
        let dir = temp_dir("single-flight");
        let cache = ApiCache::new(dir.clone());
        let fetch_count = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(std::sync::Barrier::new(12));

        let results: Vec<FetchResult> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..12)
                .map(|_| {
                    let c = cache.clone();
                    let fc = fetch_count.clone();
                    let b = barrier.clone();
                    s.spawn(move || {
                        b.wait();
                        c.get_or_fetch(CacheTiers::QOBUZ_LABEL, "label-42", 1_000, || {
                            fc.fetch_add(1, Ordering::SeqCst);
                            std::thread::sleep(std::time::Duration::from_millis(30));
                            Ok(Some("{\"name\":\"Houndstooth\"}".to_string()))
                        })
                        .expect("fetch succeeds")
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

        assert_eq!(
            fetch_count.load(Ordering::SeqCst),
            1,
            "12 concurrent misses must trigger exactly 1 upstream fetch"
        );
        for r in &results {
            assert_eq!(
                r.lookup,
                CacheLookup::Hit("{\"name\":\"Houndstooth\"}".to_string())
            );
        }
        assert_eq!(
            results.iter().filter(|r| !r.from_cache).count(),
            1,
            "only the leader reports from_cache = false"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multithreaded_reads_and_writes_stay_atomic_and_uncorrupted() {
        let dir = temp_dir("stress");
        {
            let cache = ApiCache::new(dir.clone());
            std::thread::scope(|s| {
                for tid in 0..8usize {
                    let c = cache.clone();
                    s.spawn(move || {
                        for i in 0..25usize {
                            let key = format!("k-{tid}-{i}");
                            if i % 5 == 0 {
                                c.put_miss(CacheTiers::QOBUZ_ALBUM, &key, 1_000 + i as u64);
                                assert_eq!(
                                    c.get(CacheTiers::QOBUZ_ALBUM, &key, 1_001 + i as u64),
                                    CacheLookup::Miss
                                );
                            } else {
                                let payload = format!("{{\"t\":{tid},\"i\":{i}}}");
                                c.put(CacheTiers::QOBUZ_ALBUM, &key, &payload, 1_000 + i as u64);
                                assert_eq!(
                                    c.get(CacheTiers::QOBUZ_ALBUM, &key, 1_001 + i as u64),
                                    CacheLookup::Hit(payload)
                                );
                            }
                        }
                    });
                }
            });
            cache.flush();
        }
        // Re-open fresh instance from disk and verify every single entry survived intact
        // and no `.tmp` files remain behind.
        let reopened = ApiCache::new(dir.clone());
        assert_eq!(reopened.len(CacheTiers::QOBUZ_ALBUM), 8 * 25);
        for tid in 0..8usize {
            for i in 0..25usize {
                let key = format!("k-{tid}-{i}");
                let expected = if i % 5 == 0 {
                    CacheLookup::Miss
                } else {
                    CacheLookup::Hit(format!("{{\"t\":{tid},\"i\":{i}}}"))
                };
                assert_eq!(reopened.get(CacheTiers::QOBUZ_ALBUM, &key, 2_000), expected);
            }
        }
        let album_dir = dir.join("qobuz").join("album");
        for entry in std::fs::read_dir(&album_dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            assert!(!name.ends_with(".tmp"), "stray tmp file {name}");
            if name != "index.json" {
                assert_eq!(name.len(), 32 + 5, "32 hex chars + .json: {name}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn debounced_writes_batch_index_flushes_and_drop_persists_all() {
        let dir = temp_dir("debounce");
        {
            let cache = ApiCache::new(dir.clone());
            // 10 writes at the same timestamp -> first flushes (initial), next 9 are debounced.
            for i in 0..10 {
                cache.put(CacheTiers::QOBUZ_LABEL, &format!("l-{i}"), "{\"ok\":1}", 500);
            }
            assert_eq!(
                cache.index_writes(CacheTiers::QOBUZ_LABEL),
                1,
                "burst writes within debounce window should batch index.json writes"
            );
            // Drop flushes the remaining 9 entries automatically.
        }
        let reopened = ApiCache::new(dir.clone());
        assert_eq!(reopened.len(CacheTiers::QOBUZ_LABEL), 10);
        for i in 0..10 {
            assert_eq!(
                reopened.get(CacheTiers::QOBUZ_LABEL, &format!("l-{i}"), 501),
                CacheLookup::Hit("{\"ok\":1}".to_string())
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_cache_from_api_cache_shares_state_without_clobbering_even_after_clear() {
        let dir = temp_dir("shared-handle");
        let api = ApiCache::new(dir.clone());
        let mut album_disk = DiskCache::from_api_cache(&api, CacheTiers::QOBUZ_ALBUM);

        // Discovery puts alb-1; browse immediately sees it and puts alb-2 without clobbering alb-1.
        api.put(CacheTiers::QOBUZ_ALBUM, "alb-1", "{\"id\":\"alb-1\"}", 100);
        assert_eq!(
            album_disk.get("alb-1", 101).as_deref(),
            Some("{\"id\":\"alb-1\"}")
        );
        album_disk.put("alb-2", "{\"id\":\"alb-2\"}", 102);
        assert_eq!(
            api.get(CacheTiers::QOBUZ_ALBUM, "alb-2", 103),
            CacheLookup::Hit("{\"id\":\"alb-2\"}".to_string())
        );
        api.flush();

        // After clear_all, both views stay empty AND subsequent writes remain shared.
        api.clear_all();
        assert!(album_disk.get("alb-1", 104).is_none());
        assert!(album_disk.get("alb-2", 104).is_none());

        api.put(CacheTiers::QOBUZ_ALBUM, "alb-3", "{\"id\":\"alb-3\"}", 200);
        assert_eq!(
            album_disk.get("alb-3", 201).as_deref(),
            Some("{\"id\":\"alb-3\"}")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_index_json_recovers_cleanly_without_panicking() {
        let dir = temp_dir("corrupt-index");
        let album_dir = dir.join("qobuz").join("album");
        std::fs::create_dir_all(&album_dir).unwrap();
        std::fs::write(album_dir.join("index.json"), "{truncated json").unwrap();

        let api = ApiCache::new(dir.clone());
        assert_eq!(api.get(CacheTiers::QOBUZ_ALBUM, "k1", 100), CacheLookup::Absent);
        api.put(CacheTiers::QOBUZ_ALBUM, "k1", "{\"ok\":true}", 100);
        api.flush();
        assert_eq!(
            api.get(CacheTiers::QOBUZ_ALBUM, "k1", 101),
            CacheLookup::Hit("{\"ok\":true}".to_string())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
