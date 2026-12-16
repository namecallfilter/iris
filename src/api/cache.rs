use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::Cacheable;

const TTL: Duration = Duration::from_mins(1);

/// Outputs of operations that are still fresh. Holds at most `capacity`, and drops the least
/// recently used one to make room.
pub struct ResponseCache {
	entries: HashMap<CacheKey, Entry>,
	capacity: usize,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
	operation: TypeId,
	variables: String,
}

impl CacheKey {
	pub fn new<O: Cacheable>(operation: &O) -> Self {
		Self {
			operation: TypeId::of::<O>(),
			variables: operation.variables().to_string(),
		}
	}
}

struct Entry {
	output: Arc<dyn Any + Send + Sync>,
	// An `Instant` stands still on Android while the device sleeps.
	cached_at: SystemTime,
	last_used: SystemTime,
}

impl Entry {
	fn is_fresh(&self, now: SystemTime) -> bool {
		now.duration_since(self.cached_at)
			.is_ok_and(|age| age < TTL)
	}
}

impl ResponseCache {
	pub fn new(capacity: usize) -> Self {
		Self {
			entries: HashMap::new(),
			capacity,
		}
	}

	pub fn get<O: Cacheable>(&mut self, key: &CacheKey, now: SystemTime) -> Option<Arc<O::Output>> {
		let entry = self.entries.get_mut(key)?;
		if !entry.is_fresh(now) {
			self.entries.remove(key);
			return None;
		}
		entry.last_used = now;
		let output = Arc::clone(&entry.output)
			.downcast()
			.expect("the key holds the type of the operation that the output is from");
		Some(output)
	}

	pub fn insert<O: Cacheable>(&mut self, key: CacheKey, output: Arc<O::Output>, now: SystemTime) {
		self.entries.retain(|_, entry| entry.is_fresh(now));
		if self.entries.len() >= self.capacity && !self.entries.contains_key(&key) {
			let oldest = self.entries.iter().min_by_key(|(_, entry)| entry.last_used);
			if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
				self.entries.remove(&oldest);
			}
		}
		self.entries.insert(key, Entry {
			output,
			cached_at: now,
			last_used: now,
		});
	}

	pub fn clear(&mut self) {
		self.entries.clear();
	}
}

#[cfg(test)]
mod tests {
	use super::super::{Page, SearchCategories};
	use super::*;

	fn key(query: &str) -> CacheKey {
		CacheKey::new(&SearchCategories {
			query: query.to_owned(),
			cursor: None,
		})
	}

	fn at(seconds: u64) -> SystemTime {
		SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
	}

	fn insert(cache: &mut ResponseCache, query: &str, now: SystemTime) {
		let page = Arc::new(Page {
			items: Vec::new(),
			next_cursor: None,
			has_next_page: false,
		});
		cache.insert::<SearchCategories>(key(query), page, now);
	}

	fn contains(cache: &mut ResponseCache, query: &str, now: SystemTime) -> bool {
		cache.get::<SearchCategories>(&key(query), now).is_some()
	}

	#[test]
	fn entries_expire_after_a_minute() {
		let mut cache = ResponseCache::new(2);
		insert(&mut cache, "a", at(0));
		assert!(contains(&mut cache, "a", at(59)));
		assert!(!contains(&mut cache, "a", at(60)));
	}

	#[test]
	fn entries_expire_if_the_clock_is_set_back() {
		let mut cache = ResponseCache::new(2);
		insert(&mut cache, "a", at(100));
		assert!(!contains(&mut cache, "a", at(99)));
	}

	#[test]
	fn the_least_recently_used_entry_makes_room() {
		let mut cache = ResponseCache::new(2);
		insert(&mut cache, "a", at(0));
		insert(&mut cache, "b", at(1));
		assert!(contains(&mut cache, "a", at(2)));
		insert(&mut cache, "c", at(3));
		assert_eq!(cache.entries.len(), 2);
		assert!(!contains(&mut cache, "b", at(4)));
		assert!(contains(&mut cache, "a", at(4)));
		assert!(contains(&mut cache, "c", at(4)));
	}

	#[test]
	fn replacing_an_entry_evicts_nothing() {
		let mut cache = ResponseCache::new(2);
		insert(&mut cache, "a", at(0));
		insert(&mut cache, "b", at(1));
		insert(&mut cache, "b", at(2));
		assert!(contains(&mut cache, "a", at(3)));
	}

	#[test]
	fn expired_entries_make_room_before_fresh_ones() {
		let mut cache = ResponseCache::new(2);
		insert(&mut cache, "expired", at(0));
		insert(&mut cache, "fresh", at(30));
		assert!(contains(&mut cache, "expired", at(59)));
		insert(&mut cache, "new", at(60));
		assert!(contains(&mut cache, "fresh", at(60)));
	}
}
