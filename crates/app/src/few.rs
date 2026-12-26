//! Sorted lists as maps and sets. The standard library's trees are written
//! out anew for every pair of types, and everyone waits for the app to arrive.

use std::borrow::Borrow;

#[derive(Clone, Debug, PartialEq)]
pub struct Map<K, V>(Vec<(K, V)>);

impl<K, V> Default for Map<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: Ord, V> Map<K, V> {
    fn at<Q: Ord + ?Sized>(&self, key: &Q) -> Result<usize, usize>
    where
        K: Borrow<Q>,
    {
        self.0.binary_search_by(|(k, _)| k.borrow().cmp(key))
    }

    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.at(key).ok().map(|i| &self.0[i].1)
    }

    pub fn get_mut<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        self.at(key).ok().map(|i| &mut self.0[i].1)
    }

    /// Says whether it is new.
    pub fn insert(&mut self, key: K, value: V) -> bool {
        match self.at(&key) {
            Ok(i) => self.0[i].1 = value,
            Err(i) => {
                self.0.insert(i, (key, value));
                return true;
            }
        }
        false
    }

    /// Says whether it was there.
    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.at(key).map(|i| self.0.remove(i)).is_ok()
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) {
        self.0.retain(|(k, _)| keep(k));
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl<K: Ord, V: Default> Map<K, V> {
    pub fn or_default(&mut self, key: K) -> &mut V {
        let i = self.at(&key).unwrap_or_else(|i| {
            self.0.insert(i, (key, V::default()));
            i
        });
        &mut self.0[i].1
    }
}

impl<K: Ord, V> FromIterator<(K, V)> for Map<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(all: I) -> Self {
        let mut map = Self::default();
        for (key, value) in all {
            map.insert(key, value);
        }
        map
    }
}

impl<K: serde::Serialize, V: serde::Serialize> serde::Serialize for Map<K, V> {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_map(self.0.iter().map(|(k, v)| (k, v)))
    }
}

/// Puts a short list in order. The library's sorts are made for long ones, and
/// each kind of list gets all of their code.
pub fn arrange<T, K: PartialOrd>(all: &mut [T], key: impl Fn(&T) -> K) {
    for end in 1..all.len() {
        let mut at = end;
        while at > 0 && key(&all[at]) < key(&all[at - 1]) {
            all.swap(at, at - 1);
            at -= 1;
        }
    }
}

pub type Bag<K> = Map<K, ()>;

impl<K: Ord> Map<K, ()> {
    pub fn add(&mut self, key: K) -> bool {
        self.insert(key, ())
    }

    pub fn contains<Q: Ord + ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.at(key).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::{Bag, Map, arrange};

    #[test]
    fn a_list_is_in_order_and_equals_stay_as_they_were() {
        let mut all = [(3, 'a'), (1, 'b'), (3, 'c'), (2, 'd'), (1, 'e')];
        arrange(&mut all, |(n, _)| *n);
        assert_eq!(all.map(|(_, c)| c), ['b', 'e', 'd', 'a', 'c']);
    }

    #[test]
    fn it_keeps_one_value_for_each_key() {
        let mut map: Map<u32, char> = [(3, 'c'), (1, 'a'), (3, 'd')].into_iter().collect();
        assert_eq!((map.len(), map.get(&3), map.get(&2)), (2, Some(&'d'), None));
        *map.or_default(2) = 'b';
        assert!(!map.insert(2, 'x') && map.remove(&1) && !map.remove(&1));
        map.retain(|k| *k != 3);
        assert_eq!(
            serde_json::to_string(&map).ok().as_deref(),
            Some(r#"{"2":"x"}"#)
        );
        let mut set = Bag::default();
        assert!(set.add("a") && !set.add("a") && set.contains("a"));
    }
}
