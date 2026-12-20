use std::collections::{HashMap, HashSet};

use super::channel::BadgeImage;
use super::providers::{Cosmetics, Paint};

/// For how many users 7TV is asked at once.
const BATCH: usize = 30;

/// What 7TV has the users whose messages are shown wear.
#[derive(Debug, Default)]
pub struct WornCosmetics {
	/// By the ID of the Twitch user.
	worn: HashMap<String, Cosmetics>,
	/// Those whose cosmetics are yet to load, some of whom may still wear the ones in `worn`.
	missing: HashSet<String>,
}

impl WornCosmetics {
	pub fn badge(&self, user_id: &str) -> Option<&BadgeImage> {
		self.worn.get(user_id)?.badge.as_ref()
	}

	pub fn paint(&self, user_id: &str) -> Option<&Paint> {
		self.worn.get(user_id)?.paint.as_ref()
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

	/// Those whose cosmetics are asked for next.
	pub fn batch(&self) -> Vec<String> {
		self.missing.iter().take(BATCH).cloned().collect()
	}

	/// Takes in the cosmetics of `user_ids`, in their order, and returns whether any that is worn
	/// changed.
	pub fn loaded(&mut self, user_ids: Vec<String>, cosmetics: Vec<Cosmetics>) -> bool {
		let mut changed = false;
		for (user_id, cosmetics) in user_ids.into_iter().zip(cosmetics) {
			if self.missing.remove(&user_id) {
				let worn = self.worn.get(&user_id);
				changed |=
					worn.map_or(cosmetics != Cosmetics::default(), |worn| *worn != cosmetics);
				self.worn.insert(user_id, cosmetics);
			}
		}
		changed
	}

	/// Has everything load again, while the old ones are still worn.
	pub fn forget(&mut self) {
		self.missing.extend(self.worn.keys().cloned());
	}
}

#[cfg(test)]
mod tests {
	use super::super::emote::Provider;
	use super::*;

	fn badge(title: &str) -> BadgeImage {
		BadgeImage {
			title: title.to_owned(),
			url: format!("https://cdn.7tv.app/badge/{title}/2x"),
			provider: Provider::SevenTv,
			background: None,
		}
	}

	fn wearing(title: &str) -> Cosmetics {
		Cosmetics {
			badge: Some(badge(title)),
			paint: None,
		}
	}

	fn sorted(mut user_ids: Vec<String>) -> Vec<String> {
		user_ids.sort_unstable();
		user_ids
	}

	#[test]
	fn cosmetics_load_for_the_users_who_are_shown() {
		let mut worn = WornCosmetics::default();
		worn.observe(["2", "3"]);
		assert_eq!(sorted(worn.batch()), ["2", "3"]);

		let both = vec!["2".to_owned(), "3".to_owned()];
		assert!(worn.loaded(both, vec![wearing("new"), Cosmetics::default()]));
		assert_eq!(worn.badge("2"), Some(&badge("new")));
		assert_eq!(worn.badge("3"), None);
		assert_eq!(worn.batch(), [] as [String; 0]);

		worn.observe(["3", "4"]);
		assert_eq!(worn.badge("2"), None, "who is not shown is forgotten");
		assert_eq!(worn.batch(), ["4"]);
		worn.observe(["3"]);
		worn.loaded(vec!["4".to_owned()], vec![wearing("gone")]);
		assert_eq!(worn.badge("4"), None);
	}

	#[test]
	fn few_users_are_asked_for_at_once() {
		let mut worn = WornCosmetics::default();
		let user_ids: Vec<String> = (0..BATCH * 2).map(|id| id.to_string()).collect();
		worn.observe(user_ids.iter().map(String::as_str));
		let batch = worn.batch();
		assert_eq!(batch.len(), BATCH);
		let nothing = vec![Cosmetics::default(); BATCH];
		assert!(!worn.loaded(batch, nothing), "nobody wears anything");
		assert_eq!(worn.batch().len(), BATCH);
	}

	#[test]
	fn cosmetics_are_worn_while_they_load_again() {
		let mut worn = WornCosmetics::default();
		worn.observe(["1"]);
		worn.loaded(vec!["1".to_owned()], vec![wearing("old")]);
		worn.forget();
		assert_eq!(worn.badge("1"), Some(&badge("old")));
		assert_eq!(worn.batch(), ["1"]);
		worn.loaded(vec!["1".to_owned()], vec![wearing("new")]);
		assert_eq!(worn.badge("1"), Some(&badge("new")));
	}
}
