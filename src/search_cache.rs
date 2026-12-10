//! The search and entity cache on disk.
//!
//! The policy is the shared one (`resonance_search::CachePolicy`): 24 hours,
//! 500 search queries and 1000 `album/get`/`artist/get` entries, least recently
//! used dropped first. This module is only the storage: one `index.json` with
//! the metadata, and one file per entry named by a hash of the key, under
//! `~/.cache/resonance/search/` (and `…/album`, `…/artist`).
//!
//! The body is the raw reply JSON, so a cached search is parsed by exactly the
//! same code a live reply is, and "clear every cache" (which empties the whole
//! cache folder) removes it along with the songs and covers.

use std::path::{Path, PathBuf};

use resonance_search::{cache_key, CachePolicy};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct EntryMeta {
    key: String,
    file: String,
    stored_at_s: u64,
    used_at_s: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Index {
    entries: Vec<EntryMeta>,
}

pub struct DiskCache {
    dir: PathBuf,
    policy: CachePolicy,
}

#[allow(dead_code)]
impl DiskCache {
    pub fn new(dir: PathBuf, policy: CachePolicy) -> DiskCache {
        DiskCache { dir, policy }
    }

    /// The search cache under the app's own cache folder.
    pub fn search() -> DiskCache {
        DiskCache::new(
            crate::paths::cache_dir().join("search"),
            CachePolicy::search(),
        )
    }

    /// One entity cache (`album` or `artist`), with the larger cap.
    pub fn entity(kind: &str) -> DiskCache {
        DiskCache::new(
            crate::paths::cache_dir().join("search").join(kind),
            CachePolicy::entity(),
        )
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn policy(&self) -> CachePolicy {
        self.policy
    }

    pub fn len(&self) -> usize {
        self.load_index().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The raw reply for `key`, if it is present and inside the TTL. A hit
    /// touches the entry, so the LRU order follows use.
    pub fn get(&mut self, key: &str, now_s: u64) -> Option<String> {
        let key = cache_key(key);
        let mut index = self.load_index();
        let pos = index.entries.iter().position(|e| e.key == key)?;
        let fresh = self.policy.is_fresh(index.entries[pos].stored_at_s, now_s);
        if !fresh {
            let gone = index.entries.remove(pos);
            let _ = std::fs::remove_file(self.dir.join(&gone.file));
            self.save_index(&index);
            return None;
        }
        let file = index.entries[pos].file.clone();
        let body = std::fs::read_to_string(self.dir.join(&file)).ok();
        if body.is_none() {
            index.entries.remove(pos);
            self.save_index(&index);
            return None;
        }
        index.entries[pos].used_at_s = now_s;
        self.save_index(&index);
        body
    }

    /// A cache probe that does not touch the entry (used to decide whether a
    /// query is a hit before asking the API).
    pub fn contains(&self, key: &str, now_s: u64) -> bool {
        let key = cache_key(key);
        self.load_index()
            .entries
            .iter()
            .find(|e| e.key == key)
            .map(|e| self.policy.is_fresh(e.stored_at_s, now_s))
            .unwrap_or(false)
    }

    /// Keep one reply. A body that cannot be written is simply not cached.
    pub fn put(&mut self, key: &str, body: &str, now_s: u64) {
        let key = cache_key(key);
        if key.is_empty() || body.is_empty() {
            return;
        }
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let file = format!("{:016x}.json", hash_key(&key));
        if std::fs::write(self.dir.join(&file), body).is_err() {
            return;
        }
        let mut index = self.load_index();
        index.entries.retain(|e| e.key != key);
        index.entries.push(EntryMeta {
            key,
            file,
            stored_at_s: now_s,
            used_at_s: now_s,
        });
        self.evict(&mut index, now_s);
        self.save_index(&index);
    }

    /// Remove everything this cache holds.
    pub fn clear(&mut self) {
        let index = self.load_index();
        for e in &index.entries {
            let _ = std::fs::remove_file(self.dir.join(&e.file));
        }
        let _ = std::fs::remove_file(self.index_path());
        let _ = std::fs::remove_dir(&self.dir);
    }

    fn evict(&self, index: &mut Index, now_s: u64) {
        index
            .entries
            .retain(|e| self.policy.is_fresh(e.stored_at_s, now_s));
        while index.entries.len() > self.policy.max_entries {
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
                    let _ = std::fs::remove_file(self.dir.join(&gone.file));
                }
                None => break,
            }
        }
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    fn load_index(&self) -> Index {
        std::fs::read_to_string(self.index_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save_index(&self, index: &Index) {
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        if let Ok(body) = serde_json::to_string(index) {
            let _ = std::fs::write(self.index_path(), body);
        }
    }
}

/// FNV-1a, the same seed `app.rs` uses for placeholder art. The file name is not
/// trusted from the key; only this hash reaches the path.
fn hash_key(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
