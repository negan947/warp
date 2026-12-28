//! A path-keyed map whose copy is cheap.
//!
//! Every open tab keeps its own handle on a repository's file tree, so a change to the tree has
//! to copy whatever those handles still point at. With one `HashMap` that is the whole tree, on
//! the UI thread, for every batch of file events. Here the entries are spread over a fixed number
//! of shards behind an `Arc` each: a copy takes the pointers, and a write copies one shard.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use warp_util::standardized_path::StandardizedPath;

const SHARDS: usize = 512;

type Shard<V> = HashMap<Arc<StandardizedPath>, V>;

#[derive(Debug, Clone)]
pub(super) struct SharedMap<V> {
    shards: Vec<Arc<Shard<V>>>,
}

impl<V> Default for SharedMap<V> {
    fn default() -> Self {
        // All the empty shards are one allocation until something is written to them.
        Self {
            shards: vec![Arc::new(Shard::new()); SHARDS],
        }
    }
}

/// `DefaultHasher::new()` always starts from the same keys, so a path has the same shard in every map.
fn shard_of(path: &StandardizedPath) -> usize {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    (hasher.finish() % SHARDS as u64) as usize
}

impl<V> SharedMap<V> {
    pub fn get(&self, path: &StandardizedPath) -> Option<&V> {
        self.shards[shard_of(path)].get(path)
    }

    pub fn get_key(&self, path: &StandardizedPath) -> Option<&Arc<StandardizedPath>> {
        self.shards[shard_of(path)]
            .get_key_value(path)
            .map(|(key, _)| key)
    }

    pub fn contains_key(&self, path: &StandardizedPath) -> bool {
        self.shards[shard_of(path)].contains_key(path)
    }

    /// How many shards the two maps do not share.
    #[cfg(test)]
    pub fn shards_apart(&self, other: &Self) -> usize {
        self.shards
            .iter()
            .zip(&other.shards)
            .filter(|(a, b)| !Arc::ptr_eq(a, b))
            .count()
    }
}

impl<V: Clone> SharedMap<V> {
    pub fn get_mut(&mut self, path: &StandardizedPath) -> Option<&mut V> {
        let shard = &mut self.shards[shard_of(path)];
        // A miss must not copy the shard.
        if !shard.contains_key(path) {
            return None;
        }
        Arc::make_mut(shard).get_mut(path)
    }

    pub fn get_or_default(&mut self, path: Arc<StandardizedPath>) -> &mut V
    where
        V: Default,
    {
        Arc::make_mut(&mut self.shards[shard_of(&path)])
            .entry(path)
            .or_default()
    }

    pub fn insert(&mut self, path: Arc<StandardizedPath>, value: V) -> Option<V> {
        Arc::make_mut(&mut self.shards[shard_of(&path)]).insert(path, value)
    }

    pub fn remove(&mut self, path: &StandardizedPath) -> Option<V> {
        let shard = &mut self.shards[shard_of(path)];
        if !shard.contains_key(path) {
            return None;
        }
        Arc::make_mut(shard).remove(path)
    }

    /// Adds every entry of `other`; an entry with the same path replaces the one here.
    pub fn extend(&mut self, other: Self) {
        for (shard, incoming) in self.shards.iter_mut().zip(other.shards) {
            if incoming.is_empty() {
                continue;
            }
            if shard.is_empty() {
                *shard = incoming;
                continue;
            }
            let incoming = Arc::try_unwrap(incoming).unwrap_or_else(|shared| (*shared).clone());
            Arc::make_mut(shard).extend(incoming);
        }
    }
}
