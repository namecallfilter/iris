use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use super::Cacheable;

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
	expires_at: Instant,
	last_used: Instant,
}

impl ResponseCache {
	pub fn new(capacity: usize) -> Self {
		Self {
			entries: HashMap::new(),
			capacity,
		}
	}

	pub fn get<O: Cacheable>(&mut self, key: &CacheKey, now: Instant) -> Option<Arc<O::Output>> {
		let entry = self.entries.get_mut(key)?;
		if entry.expires_at <= now {
			self.entries.remove(key);
			return None;
		}
		entry.last_used = now;
		let output = Arc::clone(&entry.output)
			.downcast()
			.expect("the key holds the type of the operation that the output is from");
		Some(output)
	}

	pub fn insert<O: Cacheable>(&mut self, key: CacheKey, output: Arc<O::Output>, now: Instant) {
		self.entries.retain(|_, entry| entry.expires_at > now);
		if self.entries.len() >= self.capacity && !self.entries.contains_key(&key) {
			let oldest = self.entries.iter().min_by_key(|(_, entry)| entry.last_used);
			if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
				self.entries.remove(&oldest);
			}
		}
		self.entries.insert(key, Entry {
			output,
			expires_at: now + O::TTL,
			last_used: now,
		});
	}

	pub fn clear(&mut self) {
		self.entries.clear();
	}
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use super::super::{SearchCategories, VodSeekMetadata};
	use super::*;
	use crate::api::{Page, SeekMetadata};

	fn key(query: &str) -> CacheKey {
		CacheKey::new(&SearchCategories {
			query: query.to_owned(),
			cursor: None,
		})
	}

	fn insert(cache: &mut ResponseCache, query: &str, now: Instant) {
		let page = Arc::new(Page {
			items: Vec::new(),
			next_cursor: None,
			has_next_page: false,
		});
		cache.insert::<SearchCategories>(key(query), page, now);
	}

	fn contains(cache: &mut ResponseCache, query: &str, now: Instant) -> bool {
		cache.get::<SearchCategories>(&key(query), now).is_some()
	}

	#[test]
	fn entries_expire_after_their_ttl() {
		let start = Instant::now();
		let mut cache = ResponseCache::new(2);
		insert(&mut cache, "a", start);
		let end = start + SearchCategories::TTL;
		let almost = end.checked_sub(Duration::from_millis(1)).unwrap();
		assert!(contains(&mut cache, "a", almost));
		assert!(!contains(&mut cache, "a", end));
	}

	#[test]
	fn the_least_recently_used_entry_makes_room() {
		let start = Instant::now();
		let at = |seconds| start + Duration::from_secs(seconds);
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
		let now = Instant::now();
		let mut cache = ResponseCache::new(2);
		insert(&mut cache, "a", now);
		insert(&mut cache, "b", now);
		insert(&mut cache, "b", now);
		assert!(contains(&mut cache, "a", now));
	}

	#[test]
	fn expired_entries_make_room_before_fresh_ones() {
		let start = Instant::now();
		let mut cache = ResponseCache::new(2);
		insert(&mut cache, "short", start);
		let video = VodSeekMetadata {
			video_id: "1".to_owned(),
		};
		let metadata = Arc::new(SeekMetadata {
			previews_url: None,
			muted_segments: Vec::new(),
		});
		let video = CacheKey::new(&video);
		cache.insert::<VodSeekMetadata>(video.clone(), metadata, start);
		let later = start + SearchCategories::TTL;
		insert(&mut cache, "new", later);
		assert!(cache.get::<VodSeekMetadata>(&video, later).is_some());
	}
}
