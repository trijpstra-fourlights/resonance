//! The cache policy: a 24-hour TTL, an LRU cap, and one key normalisation.
//!
//! The person asked for results to be cached so the API is not asked the same
//! question twice. The policy is pure — the apps own the disk or the shared
//! preferences — and every copy applies the same numbers:
//!
//! * search replies: 500 queries, [`SEARCH_CACHE_ENTRIES`];
//! * `album/get` and `artist/get`: 1000 entries each, [`ENTITY_CACHE_ENTRIES`];
//! * 24 hours, [`TTL_S`], after which a reply is fetched again;
//! * the least recently used entry is dropped first;
//! * the key is the query trimmed, lower-cased and with whitespace collapsed;
//!   punctuation is kept, because "o/i" and "i/o" are different questions.
//!
//! All four numbers are this rebuild's own design, marked `estimated` in
//! `mechanics.json`: the original is a client of its own service and carries no
//! such policy to read.

use std::collections::HashMap;

/// One day.
pub const TTL_S: u64 = 24 * 60 * 60;
/// Search replies kept.
pub const SEARCH_CACHE_ENTRIES: usize = 500;
/// `album/get` or `artist/get` replies kept, each.
pub const ENTITY_CACHE_ENTRIES: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CachePolicy {
    pub ttl_s: u64,
    pub max_entries: usize,
}

impl CachePolicy {
    pub const fn search() -> CachePolicy {
        CachePolicy {
            ttl_s: TTL_S,
            max_entries: SEARCH_CACHE_ENTRIES,
        }
    }

    pub const fn entity() -> CachePolicy {
        CachePolicy {
            ttl_s: TTL_S,
            max_entries: ENTITY_CACHE_ENTRIES,
        }
    }

    pub fn is_fresh(&self, stored_at_s: u64, now_s: u64) -> bool {
        now_s.saturating_sub(stored_at_s) <= self.ttl_s
    }
}

impl Default for CachePolicy {
    fn default() -> Self {
        CachePolicy::search()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CacheEntry<V> {
    pub value: V,
    pub stored_at_s: u64,
    pub used_at_s: u64,
}

/// The key a query is cached under: trimmed, lower-cased, whitespace collapsed,
/// punctuation kept.
pub fn cache_key(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    let mut last_space = false;
    for c in query.trim().chars() {
        if c.is_whitespace() {
            if !last_space && !out.is_empty() {
                out.push(' ');
            }
            last_space = true;
        } else {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
            last_space = false;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// A small TTL + LRU cache over any value. Generic so the desktop can keep the
/// raw reply bytes and the phone can keep a parsed page; the policy is the same.
#[derive(Clone, Debug)]
pub struct QueryCache<V> {
    policy: CachePolicy,
    entries: HashMap<String, CacheEntry<V>>,
}

impl<V> Default for QueryCache<V> {
    fn default() -> Self {
        QueryCache::new(CachePolicy::default())
    }
}

impl<V> QueryCache<V> {
    pub fn new(policy: CachePolicy) -> QueryCache<V> {
        QueryCache {
            policy,
            entries: HashMap::new(),
        }
    }

    pub fn policy(&self) -> CachePolicy {
        self.policy
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, query: &str, now_s: u64) -> bool {
        let key = cache_key(query);
        self.entries
            .get(&key)
            .map(|e| self.policy.is_fresh(e.stored_at_s, now_s))
            .unwrap_or(false)
    }

    /// Read and touch an entry. An expired entry is removed and answers `None`.
    pub fn get(&mut self, query: &str, now_s: u64) -> Option<&V> {
        let key = cache_key(query);
        if !self
            .policy
            .is_fresh(self.entries.get(&key)?.stored_at_s, now_s)
        {
            self.entries.remove(&key);
            return None;
        }
        let e = self.entries.get_mut(&key)?;
        e.used_at_s = now_s;
        Some(&e.value)
    }

    /// Read without touching (for a UI that wants to say "cached").
    pub fn peek(&self, query: &str, now_s: u64) -> Option<&V> {
        let key = cache_key(query);
        let e = self.entries.get(&key)?;
        if self.policy.is_fresh(e.stored_at_s, now_s) {
            Some(&e.value)
        } else {
            None
        }
    }

    pub fn insert(&mut self, query: &str, value: V, now_s: u64) {
        let key = cache_key(query);
        self.entries.insert(
            key,
            CacheEntry {
                value,
                stored_at_s: now_s,
                used_at_s: now_s,
            },
        );
        self.evict(now_s);
    }

    pub fn remove(&mut self, query: &str) -> Option<V> {
        self.entries.remove(&cache_key(query)).map(|e| e.value)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Drop every expired entry.
    pub fn prune(&mut self, now_s: u64) {
        self.entries
            .retain(|_, e| self.policy.is_fresh(e.stored_at_s, now_s));
    }

    fn evict(&mut self, now_s: u64) {
        self.prune(now_s);
        while self.entries.len() > self.policy.max_entries {
            let victim = self
                .entries
                .iter()
                .min_by(|a, b| a.1.used_at_s.cmp(&b.1.used_at_s).then_with(|| a.0.cmp(b.0)))
                .map(|(k, _)| k.clone());
            match victim {
                Some(k) => {
                    self.entries.remove(&k);
                }
                None => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key normalisation: trim, lower-case, collapse whitespace, keep
    /// punctuation.
    #[test]
    fn the_key_is_trimmed_lowercased_and_collapsed() {
        assert_eq!(cache_key("  Peter   Gabriel "), "peter gabriel");
        assert_eq!(cache_key("O/I"), "o/i");
        assert_eq!(cache_key("i/o"), "i/o");
        assert_ne!(cache_key("o/i"), cache_key("o\\i"));
        assert_eq!(cache_key("o\\i"), "o\\i");
    }

    /// A hit inside 24 hours is a hit; one after it is not.
    #[test]
    fn entries_expire_after_a_day() {
        let mut c: QueryCache<&str> = QueryCache::new(CachePolicy::search());
        c.insert("o/i", "reply", 0);
        assert_eq!(c.get("o/i", TTL_S), Some(&"reply"));
        assert_eq!(c.get("o/i", TTL_S + 1), None);
        assert!(c.is_empty(), "the expired entry was removed");
    }

    /// The least recently used entry is dropped first when the cap is reached.
    #[test]
    fn the_least_recently_used_entry_is_dropped_first() {
        let mut c: QueryCache<u32> = QueryCache::new(CachePolicy {
            ttl_s: TTL_S,
            max_entries: 2,
        });
        c.insert("a", 1, 0);
        c.insert("b", 2, 10);
        // Touch "a", so "b" is now the least recently used.
        assert_eq!(c.get("a", 20), Some(&1));
        c.insert("c", 3, 30);
        assert_eq!(c.len(), 2);
        assert!(c.peek("a", 31).is_some());
        assert!(c.peek("b", 31).is_none(), "b was least recently used");
        assert!(c.peek("c", 31).is_some());
    }

    /// The policy numbers are the ones MECHANICS states.
    #[test]
    fn the_policy_is_the_numbers_the_sheet_states() {
        assert_eq!(TTL_S, 86_400);
        assert_eq!(SEARCH_CACHE_ENTRIES, 500);
        assert_eq!(ENTITY_CACHE_ENTRIES, 1000);
        assert_eq!(CachePolicy::search().max_entries, 500);
        assert_eq!(CachePolicy::entity().max_entries, 1000);
    }
}
