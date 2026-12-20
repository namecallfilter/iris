use serde::{Deserialize, Serialize};

/// The tokens of the emotes that the user used lately in any chat, the latest first. It has each
/// token once, as it is cased, and no more than [`CAPACITY`](Self::CAPACITY) of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<String>")]
pub struct RecentEmotes(Vec<String>);

impl RecentEmotes {
	/// How many emotes are kept.
	pub const CAPACITY: usize = 40;

	/// The tokens, the latest first.
	#[must_use]
	pub fn tokens(&self) -> &[String] {
		&self.0
	}

	/// Makes `token` the latest, unless it is blank.
	pub fn add(&mut self, token: &str) {
		if token.trim().is_empty() {
			return;
		}
		self.0.retain(|kept| kept != token);
		self.0.insert(0, token.to_owned());
		self.0.truncate(Self::CAPACITY);
	}
}

/// The emotes of `tokens`, the latest first.
impl From<Vec<String>> for RecentEmotes {
	fn from(tokens: Vec<String>) -> Self {
		let mut recent = Self::default();
		for token in tokens.iter().rev() {
			recent.add(token);
		}
		recent
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn an_emote_used_again_becomes_the_latest_and_is_kept_once() {
		let mut recent = RecentEmotes::default();
		for token in ["Kappa", "LUL", " ", "Kappa", "kappa"] {
			recent.add(token);
		}
		assert_eq!(recent.tokens(), ["kappa", "Kappa", "LUL"]);
	}

	#[test]
	fn the_oldest_emotes_make_room_for_new_ones() {
		let tokens: Vec<_> = (0..50).map(|token| format!("emote{token}")).collect();
		let mut recent = RecentEmotes::default();
		for token in &tokens {
			recent.add(token);
		}
		let latest: Vec<_> = tokens.iter().rev().take(RecentEmotes::CAPACITY).collect();
		assert_eq!(recent.tokens().iter().collect::<Vec<_>>(), latest);
	}

	#[test]
	fn what_is_read_is_put_in_the_same_shape() {
		let stored = r#"["LUL", "", "Kappa", "LUL"]"#;
		let recent: RecentEmotes = serde_json::from_str(stored).unwrap();
		assert_eq!(recent.tokens(), ["LUL", "Kappa"]);
	}
}
