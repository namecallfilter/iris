use serde::{Deserialize, Serialize};

/// What the user last searched for, the latest first. It has each query once, however its letters
/// are cased, and no more than [`CAPACITY`](Self::CAPACITY) of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<String>")]
pub struct SearchHistory(Vec<String>);

impl SearchHistory {
	/// How many queries the history keeps.
	pub const CAPACITY: usize = 8;

	/// The queries, the latest first.
	#[must_use]
	pub fn queries(&self) -> &[String] {
		&self.0
	}

	/// Whether the history has `query`, however its letters are cased.
	#[must_use]
	pub fn contains(&self, query: &str) -> bool {
		let folded = query.to_lowercase();
		self.0.iter().any(|kept| kept.to_lowercase() == folded)
	}

	/// Makes `query` the latest, unless it is blank.
	pub fn add(&mut self, query: &str) {
		let query = query.trim();
		if query.is_empty() {
			return;
		}
		self.remove(query);
		self.0.insert(0, query.to_owned());
		self.0.truncate(Self::CAPACITY);
	}

	/// Takes `query` out, however its letters are cased.
	pub fn remove(&mut self, query: &str) {
		let folded = query.to_lowercase();
		self.0.retain(|kept| kept.to_lowercase() != folded);
	}
}

/// The history of `queries`, the latest first.
impl From<Vec<String>> for SearchHistory {
	fn from(queries: Vec<String>) -> Self {
		let mut history = Self::default();
		for query in queries.iter().rev() {
			history.add(query);
		}
		history
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_query_is_kept_once_as_it_was_last_written() {
		let mut history = SearchHistory::default();
		for query in ["chess", "go", " ", "  Chess "] {
			history.add(query);
		}
		assert_eq!(history.queries(), ["Chess", "go"]);
	}

	#[test]
	fn a_query_is_found_and_removed_however_it_is_cased() {
		let mut history = SearchHistory::from(vec!["Chess".to_owned(), "go".to_owned()]);
		assert!(history.contains("chess"));
		history.remove("chess");
		assert!(!history.contains("Chess"));
		assert_eq!(history.queries(), ["go"]);
	}

	#[test]
	fn the_oldest_queries_make_room_for_new_ones() {
		let queries: Vec<_> = (0..20).map(|query| query.to_string()).collect();
		let mut history = SearchHistory::default();
		for query in &queries {
			history.add(query);
		}
		let latest: Vec<_> = queries.iter().rev().take(SearchHistory::CAPACITY).collect();
		assert_eq!(history.queries().iter().collect::<Vec<_>>(), latest);
	}

	#[test]
	fn what_is_read_is_put_in_the_same_shape() {
		let stored = r#"["go", "", "Chess", "chess", "GO", "a", "b", "c", "d", "e", "f", "g"]"#;
		let history: SearchHistory = serde_json::from_str(stored).unwrap();
		assert_eq!(history.queries(), [
			"go", "Chess", "a", "b", "c", "d", "e", "f"
		]);
	}
}
