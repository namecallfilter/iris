use std::collections::{HashMap, HashSet};

use super::channel::BadgeImage;

/// For how many users 7TV is asked at once.
const BATCH: usize = 30;

/// The 7TV badges of the users whose messages are shown.
#[derive(Debug, Default)]
pub struct WornBadges {
	/// By the ID of the Twitch user, with `None` for one who wears none.
	worn: HashMap<String, Option<BadgeImage>>,
	/// Those whose badges are yet to load, some of whom may still wear the ones in `worn`.
	missing: HashSet<String>,
}

impl WornBadges {
	pub fn of(&self, user_id: &str) -> Option<&BadgeImage> {
		self.worn.get(user_id)?.as_ref()
	}

	/// Takes in that the messages of `user_ids` are shown, and forgets the others.
	pub fn observe<'a>(&mut self, user_ids: impl IntoIterator<Item = &'a str>) {
		let user_ids: HashSet<&str> = user_ids.into_iter().collect();
		self.worn
			.retain(|user_id, _| user_ids.contains(user_id.as_str()));
		self.missing
			.retain(|user_id| user_ids.contains(user_id.as_str()));
		for user_id in user_ids {
			if !self.worn.contains_key(user_id) {
				self.missing.insert(user_id.to_owned());
			}
		}
	}

	pub fn has_missing(&self) -> bool {
		!self.missing.is_empty()
	}

	/// Those whose badges are asked for next.
	pub fn batch(&self) -> Vec<String> {
		self.missing.iter().take(BATCH).cloned().collect()
	}

	/// Takes in the badges of `user_ids`, in their order, and returns whether any that is worn
	/// changed.
	pub fn loaded(&mut self, user_ids: Vec<String>, badges: Vec<Option<BadgeImage>>) -> bool {
		let mut changed = false;
		for (user_id, badge) in user_ids.into_iter().zip(badges) {
			if self.missing.remove(&user_id) {
				let worn = self.worn.get(&user_id).and_then(Option::as_ref);
				changed |= worn != badge.as_ref();
				self.worn.insert(user_id, badge);
			}
		}
		changed
	}

	/// Has every badge load again, while the old ones are still worn.
	pub fn forget(&mut self) {
		self.missing.extend(self.worn.keys().cloned());
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn badge(title: &str) -> BadgeImage {
		BadgeImage {
			title: title.to_owned(),
			url: format!("https://cdn.7tv.app/badge/{title}/2x"),
		}
	}

	fn sorted(mut user_ids: Vec<String>) -> Vec<String> {
		user_ids.sort_unstable();
		user_ids
	}

	#[test]
	fn badges_load_for_the_users_who_are_shown() {
		let mut badges = WornBadges::default();
		badges.observe(["2", "3"]);
		assert_eq!(sorted(badges.batch()), ["2", "3"]);

		let both = vec!["2".to_owned(), "3".to_owned()];
		assert!(badges.loaded(both, vec![Some(badge("new")), None]));
		assert_eq!(badges.of("2"), Some(&badge("new")));
		assert_eq!(badges.of("3"), None);
		assert_eq!(badges.batch(), [] as [String; 0]);

		badges.observe(["3", "4"]);
		assert_eq!(badges.of("2"), None, "who is not shown is forgotten");
		assert_eq!(badges.batch(), ["4"]);
		badges.observe(["3"]);
		badges.loaded(vec!["4".to_owned()], vec![Some(badge("gone"))]);
		assert_eq!(badges.of("4"), None);
	}

	#[test]
	fn few_users_are_asked_for_at_once() {
		let mut badges = WornBadges::default();
		let user_ids: Vec<String> = (0..BATCH * 2).map(|id| id.to_string()).collect();
		badges.observe(user_ids.iter().map(String::as_str));
		let batch = badges.batch();
		assert_eq!(batch.len(), BATCH);
		assert!(!badges.loaded(batch, vec![None; BATCH]), "nobody wears one");
		assert_eq!(badges.batch().len(), BATCH);
	}

	#[test]
	fn badges_are_worn_while_they_load_again() {
		let mut badges = WornBadges::default();
		badges.observe(["1"]);
		badges.loaded(vec!["1".to_owned()], vec![Some(badge("old"))]);
		badges.forget();
		assert_eq!(badges.of("1"), Some(&badge("old")));
		assert_eq!(badges.batch(), ["1"]);
		badges.loaded(vec!["1".to_owned()], vec![Some(badge("new"))]);
		assert_eq!(badges.of("1"), Some(&badge("new")));
	}
}
