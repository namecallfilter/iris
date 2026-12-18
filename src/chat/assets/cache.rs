use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

/// Values that together weigh at most `capacity`. The least recently used ones make room for a new
/// one.
#[derive(Debug)]
pub struct BoundedCache<K, V> {
	entries: HashMap<K, Entry<V>>,
	capacity: usize,
	weight: usize,
	/// How often a value was read or added so far.
	uses: u64,
}

#[derive(Debug)]
struct Entry<V> {
	value: V,
	weight: usize,
	last_use: u64,
}

impl<K: Clone + Eq + Hash, V> BoundedCache<K, V> {
	pub fn new(capacity: usize) -> Self {
		Self {
			entries: HashMap::new(),
			capacity,
			weight: 0,
			uses: 0,
		}
	}

	pub fn get<Q: Eq + Hash + ?Sized>(&mut self, key: &Q) -> Option<&V>
	where
		K: Borrow<Q>,
	{
		let entry = self.entries.get_mut(key)?;
		self.uses += 1;
		entry.last_use = self.uses;
		Some(&entry.value)
	}

	/// Adds `value` in the place of the one that `key` has. One that weighs more than the whole
	/// capacity isn't kept.
	pub fn insert(&mut self, key: K, value: V, weight: usize) {
		self.remove(&key);
		if weight > self.capacity {
			return;
		}
		while self.weight + weight > self.capacity {
			let oldest = self.entries.iter().min_by_key(|(_, entry)| entry.last_use);
			let Some(oldest) = oldest.map(|(key, _)| key.clone()) else {
				break;
			};
			self.remove(&oldest);
		}
		self.uses += 1;
		self.weight += weight;
		self.entries.insert(key, Entry {
			value,
			weight,
			last_use: self.uses,
		});
	}

	pub fn remove(&mut self, key: &K) {
		if let Some(removed) = self.entries.remove(key) {
			self.weight -= removed.weight;
		}
	}

	pub fn clear(&mut self) {
		self.entries.clear();
		self.weight = 0;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn held(cache: &BoundedCache<&'static str, ()>) -> Vec<&'static str> {
		let mut keys: Vec<_> = cache.entries.keys().copied().collect();
		keys.sort_unstable();
		keys
	}

	#[test]
	fn the_least_recently_used_values_make_room() {
		let mut cache = BoundedCache::new(10);
		for key in ["a", "b", "c"] {
			cache.insert(key, (), 3);
		}
		assert!(cache.get("a").is_some());
		cache.insert("d", (), 5);
		assert_eq!(held(&cache), ["a", "d"]);
		assert_eq!(cache.weight, 8);
	}

	#[test]
	fn the_capacity_is_never_exceeded() {
		let mut cache = BoundedCache::new(100);
		for number in 0_usize..1000 {
			cache.insert(number, (), number * 7 % 40);
			let weight: usize = cache.entries.values().map(|entry| entry.weight).sum();
			assert_eq!(cache.weight, weight);
			assert!(weight <= 100, "{weight} after {number}");
		}
	}

	#[test]
	fn a_new_value_replaces_the_one_of_its_key() {
		let mut cache = BoundedCache::new(10);
		cache.insert("a", (), 3);
		cache.insert("b", (), 3);
		cache.insert("b", (), 7);
		assert_eq!(held(&cache), ["a", "b"]);
		assert_eq!(cache.weight, 10);
	}

	#[test]
	fn a_value_that_is_heavier_than_the_capacity_is_not_kept() {
		let mut cache = BoundedCache::new(10);
		cache.insert("a", (), 3);
		cache.insert("b", (), 3);
		cache.insert("a", (), 11);
		assert_eq!(held(&cache), ["b"]);
		assert_eq!(cache.weight, 3);
	}
}
