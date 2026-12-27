//! What the mesh keeps between requests beside its engine, within a share of `DATUMESH_CACHE_MB`.
//!
//! The engine keeps answers and lists up to the setting. The mesh's own caches (the receipts it served with their
//! envelopes, the latest and the last good answers, parsed targets, descriptors) together take at most half of it, and the
//! encoded slice bodies at most a quarter, by an estimate of each entry's bytes. Losing an entry costs a store read or a parse,
//! never an answer, but for the last good ones: one that is gone cannot be served as `stale`.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

/// The most bytes of each of the mesh's caches, from the setting's bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shares {
    /// The latest answers of stored cells: the warm path, about 10,000 cells at the default setting.
    pub(crate) latest: usize,
    /// The last good answers, for `stale`.
    pub(crate) last_good: usize,
    /// The receipts served with their envelopes, by their bytes, and by their hash.
    pub(crate) infos: usize,
    pub(crate) by_hash: usize,
    pub(crate) targets: usize,
    pub(crate) descriptors: usize,
    /// Encoded slices ([`crate::slice::BodyCache`]).
    pub(crate) bodies: usize,
}

impl Shares {
    pub(crate) fn of(cache_bytes: usize) -> Shares {
        Shares {
            latest: cache_bytes / 4,
            last_good: cache_bytes / 8,
            infos: cache_bytes / 16,
            by_hash: cache_bytes / 64,
            targets: cache_bytes / 32,
            descriptors: cache_bytes / 64,
            bodies: cache_bytes / 4,
        }
    }
}

/// A map whose values weigh at most `most` bytes in all, by the caller's estimate; one more than that, and it starts afresh.
/// A value heavier than the whole is not kept.
pub(crate) struct Weighed<K, V> {
    map: HashMap<K, (V, usize)>,
    bytes: usize,
    most: usize,
}

impl<K: Eq + Hash, V> Weighed<K, V> {
    pub(crate) fn new(most: usize) -> Weighed<K, V> {
        Weighed { map: HashMap::new(), bytes: 0, most }
    }

    pub(crate) fn get<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.map.get(key).map(|(v, _)| v)
    }

    pub(crate) fn insert(&mut self, key: K, value: V, weight: usize) {
        self.remove(&key);
        if weight > self.most {
            return;
        }
        if self.bytes + weight > self.most {
            self.clear();
        }
        self.bytes += weight;
        self.map.insert(key, (value, weight));
    }

    pub(crate) fn remove<Q: Eq + Hash + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let (v, w) = self.map.remove(key)?;
        self.bytes -= w;
        Some(v)
    }

    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_weighs_what_it_holds_and_starts_afresh_when_full() {
        let mut m = Weighed::new(10);
        m.insert("a", 1, 4);
        m.insert("b", 2, 4);
        assert_eq!((m.get("a"), m.get("b"), m.bytes), (Some(&1), Some(&2), 8));
        m.insert("a", 3, 6);
        assert_eq!((m.get("a"), m.get("b"), m.bytes), (Some(&3), Some(&2), 10), "replaced, weighed anew");
        m.insert("c", 4, 1);
        assert_eq!((m.get("a"), m.get("c"), m.bytes), (None, Some(&4), 1), "full: afresh");
        m.insert("d", 5, 11);
        assert_eq!((m.get("d"), m.bytes), (None, 1), "heavier than the whole: not kept");
        assert_eq!(m.remove("c"), Some(4));
        assert_eq!(m.bytes, 0);
        let mut none = Weighed::new(0);
        none.insert("a", 1, 1);
        assert_eq!(none.get("a"), None);
    }
}
