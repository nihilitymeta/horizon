//! A bounded cache of per-section navigation artifacts, keyed by section and profile and checked against a [`Stamp`].
//!
//! The cache never decides what is current: the caller passes the stamp it reads from `SectionRevisions`, and an
//! entry built under any other stamp is a miss and is dropped. Eviction is least-recently-used and deterministic
//! (use order is a counter, not a clock).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::registry::NavigationProfileId;
use crate::revision::{SectionPos, Stamp};

type Key = (SectionPos, NavigationProfileId);

struct Entry<V> {
    stamp: Stamp,
    value: Arc<V>,
    used: u64,
}

/// A least-recently-used cache holding at most `capacity` artifacts.
pub struct ProfileCache<V> {
    capacity: usize,
    tick: u64,
    entries: HashMap<Key, Entry<V>>,
    order: BTreeMap<u64, Key>,
}

impl<V> ProfileCache<V> {
    /// A cache holding at most `capacity` entries. A capacity of zero stores nothing.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            tick: 0,
            entries: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    fn next_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// The artifact for a section and profile if it was built under `current`. A stale entry is removed.
    pub fn get(
        &mut self,
        section: SectionPos,
        profile: NavigationProfileId,
        current: Stamp,
    ) -> Option<Arc<V>> {
        let key = (section, profile);
        let stale = self.entries.get(&key)?.stamp != current;
        if stale {
            self.remove(&key);
            return None;
        }
        let tick = self.next_tick();
        let entry = self.entries.get_mut(&key)?;
        self.order.remove(&entry.used);
        entry.used = tick;
        self.order.insert(tick, key);
        Some(Arc::clone(&entry.value))
    }

    /// Stores an artifact built under `stamp`, replacing any earlier one for the same section and profile, and
    /// evicts the least recently used entries beyond capacity.
    pub fn insert(
        &mut self,
        section: SectionPos,
        profile: NavigationProfileId,
        stamp: Stamp,
        value: Arc<V>,
    ) {
        if self.capacity == 0 {
            return;
        }
        let key = (section, profile);
        self.remove(&key);
        let used = self.next_tick();
        self.entries.insert(key, Entry { stamp, value, used });
        self.order.insert(used, key);
        while self.entries.len() > self.capacity {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }

    fn remove(&mut self, key: &Key) {
        if let Some(entry) = self.entries.remove(key) {
            self.order.remove(&entry.used);
        }
    }

    /// Drops every entry of a section (it was unloaded).
    pub fn drop_section(&mut self, section: SectionPos) {
        let keys: Vec<Key> = self
            .entries
            .keys()
            .filter(|(pos, _)| *pos == section)
            .copied()
            .collect();
        for key in keys {
            self.remove(&key);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{EvaluatorKind, NavigationProfile};
    use crate::registry::ProfileRegistry;
    use crate::revision::SectionRevisions;

    fn handles() -> (NavigationProfileId, NavigationProfileId) {
        let mut builder = ProfileRegistry::builder();
        for id in ["ns:a", "ns:b"] {
            builder
                .register(
                    NavigationProfile::builder(id, EvaluatorKind::Ground)
                        .build()
                        .unwrap(),
                )
                .unwrap();
        }
        let registry = builder.build();
        (
            registry.handle("ns:a").unwrap(),
            registry.handle("ns:b").unwrap(),
        )
    }

    fn level() -> SectionRevisions {
        let mut level = SectionRevisions::new(1);
        for x in 0..4 {
            level.load(SectionPos::new(x, 0, 0));
        }
        level
    }

    #[test]
    fn a_hit_needs_the_same_stamp_and_a_stale_entry_is_dropped() {
        let (a, _) = handles();
        let mut level = level();
        let mut cache = ProfileCache::new(8);
        let pos = SectionPos::new(0, 0, 0);
        cache.insert(pos, a, level.stamp(pos).unwrap(), Arc::new(7u32));
        assert_eq!(
            cache.get(pos, a, level.stamp(pos).unwrap()).as_deref(),
            Some(&7)
        );
        level.block_changed(8, 8, 8, 1);
        assert!(cache.get(pos, a, level.stamp(pos).unwrap()).is_none());
        assert!(cache.is_empty());
    }

    #[test]
    fn profiles_are_cached_separately_per_section() {
        let (a, b) = handles();
        let level = level();
        let mut cache = ProfileCache::new(8);
        let pos = SectionPos::new(1, 0, 0);
        let stamp = level.stamp(pos).unwrap();
        cache.insert(pos, a, stamp, Arc::new(1u32));
        assert!(cache.get(pos, b, stamp).is_none());
        cache.insert(pos, b, stamp, Arc::new(2u32));
        assert_eq!(cache.get(pos, a, stamp).as_deref(), Some(&1));
        assert_eq!(cache.get(pos, b, stamp).as_deref(), Some(&2));
    }

    #[test]
    fn eviction_drops_the_least_recently_used_entry() {
        let (a, _) = handles();
        let level = level();
        let mut cache = ProfileCache::new(2);
        let p = |x| SectionPos::new(x, 0, 0);
        cache.insert(p(0), a, level.stamp(p(0)).unwrap(), Arc::new(0u32));
        cache.insert(p(1), a, level.stamp(p(1)).unwrap(), Arc::new(1u32));
        // Touch 0 so 1 becomes the oldest.
        assert!(cache.get(p(0), a, level.stamp(p(0)).unwrap()).is_some());
        cache.insert(p(2), a, level.stamp(p(2)).unwrap(), Arc::new(2u32));
        assert_eq!(cache.len(), 2);
        assert!(cache.get(p(1), a, level.stamp(p(1)).unwrap()).is_none());
        assert!(cache.get(p(0), a, level.stamp(p(0)).unwrap()).is_some());
        assert!(cache.get(p(2), a, level.stamp(p(2)).unwrap()).is_some());
    }

    #[test]
    fn reinserting_replaces_without_growing_and_zero_capacity_stores_nothing() {
        let (a, _) = handles();
        let level = level();
        let pos = SectionPos::new(0, 0, 0);
        let stamp = level.stamp(pos).unwrap();
        let mut cache = ProfileCache::new(1);
        cache.insert(pos, a, stamp, Arc::new(1u32));
        cache.insert(pos, a, stamp, Arc::new(2u32));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get(pos, a, stamp).as_deref(), Some(&2));
        let mut none = ProfileCache::new(0);
        none.insert(pos, a, stamp, Arc::new(1u32));
        assert!(none.is_empty());
    }

    #[test]
    fn drop_section_removes_every_profile_of_it() {
        let (a, b) = handles();
        let level = level();
        let pos = SectionPos::new(0, 0, 0);
        let other = SectionPos::new(1, 0, 0);
        let mut cache = ProfileCache::new(8);
        cache.insert(pos, a, level.stamp(pos).unwrap(), Arc::new(1u32));
        cache.insert(pos, b, level.stamp(pos).unwrap(), Arc::new(2u32));
        cache.insert(other, a, level.stamp(other).unwrap(), Arc::new(3u32));
        cache.drop_section(pos);
        assert_eq!(cache.len(), 1);
    }
}
