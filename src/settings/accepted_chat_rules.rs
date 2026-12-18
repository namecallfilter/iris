use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// The chats whose rules the user accepted, each kept as `userId:channelId`: the IDs of the user
/// who accepted them and of the channel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AcceptedChatRules(BTreeSet<String>);

impl AcceptedChatRules {
	/// Whether the user `user_id` accepted the rules of the chat of `channel_id`.
	#[must_use]
	pub fn contains(&self, user_id: &str, channel_id: &str) -> bool {
		self.0.contains(&key(user_id, channel_id))
	}

	pub fn insert(&mut self, user_id: &str, channel_id: &str) {
		self.0.insert(key(user_id, channel_id));
	}
}

fn key(user_id: &str, channel_id: &str) -> String {
	format!("{user_id}:{channel_id}")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn rules_are_accepted_by_one_user_for_one_channel_and_kept_by_their_ids() {
		let mut accepted = AcceptedChatRules::default();
		accepted.insert("77", "1");
		assert!(accepted.contains("77", "1"));
		assert!(!accepted.contains("77", "2") && !accepted.contains("78", "1"));
		assert_eq!(serde_json::to_string(&accepted).unwrap(), r#"["77:1"]"#);
	}
}
