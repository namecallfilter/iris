use std::borrow::Cow;
use std::collections::HashMap;

use super::super::message::{KnownChatter, Sender};

/// The chatters whose messages a chat shows, whom it knows by their logins and display names.
#[derive(Debug, Default)]
pub struct RoomChatters {
	/// By login, which Twitch has in lowercase.
	by_login: HashMap<String, Entry>,
	/// The logins of those whose display names are more than their logins in another case, by
	/// those names in lowercase.
	by_name: HashMap<String, String>,
	/// How often senders were taken in.
	round: u64,
}

#[derive(Debug)]
struct Entry {
	chatter: KnownChatter,
	/// The last round that had them.
	round: u64,
}

impl RoomChatters {
	/// Knows the chatters of `senders`, the latest last, as the latest of each has them, and
	/// forgets the others. Returns whether that changed whom or what it knows.
	pub fn remember<'a>(&mut self, senders: impl DoubleEndedIterator<Item = &'a Sender>) -> bool {
		self.round += 1;
		let round = self.round;
		let known = self.by_login.len();
		let mut changed = false;
		let known_as = |sender: &Sender| KnownChatter {
			chatter: sender.chatter.clone(),
			color: sender.color,
		};
		for sender in senders.rev() {
			let Some(entry) = self.by_login.get_mut(&sender.chatter.login) else {
				let login = sender.chatter.login.clone();
				let chatter = known_as(sender);
				self.by_login.insert(login, Entry { chatter, round });
				changed = true;
				continue;
			};
			if entry.round == round {
				continue;
			}
			entry.round = round;
			if entry.chatter.chatter != sender.chatter || entry.chatter.color != sender.color {
				entry.chatter = known_as(sender);
				changed = true;
			}
		}
		self.by_login.retain(|_, entry| entry.round == round);
		changed |= self.by_login.len() != known;
		if changed {
			self.index_names();
		}
		changed
	}

	/// The chatter whose login or display name is `name`, in any case.
	pub fn find(&self, name: &str) -> Option<&KnownChatter> {
		let name = lowercase(name);
		let by_name = || self.by_login.get(self.by_name.get(name.as_ref())?);
		let found = self.by_login.get(name.as_ref()).or_else(by_name);
		found.map(|entry| &entry.chatter)
	}

	pub fn iter(&self) -> impl Iterator<Item = &KnownChatter> {
		self.by_login.values().map(|entry| &entry.chatter)
	}

	fn index_names(&mut self) {
		self.by_name.clear();
		for (login, entry) in &self.by_login {
			let name = &entry.chatter.chatter.display_name;
			if !name.eq_ignore_ascii_case(login) {
				self.by_name.insert(name.to_lowercase(), login.clone());
			}
		}
	}
}

fn lowercase(name: &str) -> Cow<'_, str> {
	if name.chars().any(char::is_uppercase) {
		Cow::Owned(name.to_lowercase())
	} else {
		Cow::Borrowed(name)
	}
}

#[cfg(test)]
mod tests {
	use super::super::super::message::Chatter;
	use super::*;

	fn sender(id: &str, login: &str, display_name: &str, color: Option<u32>) -> Sender {
		let chatter = Chatter {
			id: id.to_owned(),
			login: login.to_owned(),
			display_name: display_name.to_owned(),
		};
		Sender {
			chatter,
			color,
			badges: Vec::new(),
		}
	}

	fn logins(chatters: &RoomChatters) -> Vec<&str> {
		let mut logins: Vec<_> = (chatters.iter())
			.map(|known| known.chatter.login.as_str())
			.collect();
		logins.sort_unstable();
		logins
	}

	#[test]
	fn chatters_are_found_by_login_or_display_name_in_any_case() {
		let mut chatters = RoomChatters::default();
		let senders = [
			sender("1", "bob", "Bob", Some(0x00_00ff)),
			sender("2", "yuki", "ゆき", None),
			sender("3", "zoe", "Zoë", None),
		];
		assert!(chatters.remember(senders.iter()));
		let id = |name| chatters.find(name).map(|known| known.chatter.id.as_str());
		for (name, found) in [
			("bob", Some("1")),
			("BOB", Some("1")),
			("ゆき", Some("2")),
			("yuki", Some("2")),
			("ZOË", Some("3")),
			("zoe", Some("3")),
			("alice", None),
		] {
			assert_eq!(id(name), found, "{name}");
		}
		assert_eq!(chatters.find("Bob").unwrap().color, Some(0x00_00ff));
	}

	#[test]
	fn the_latest_message_of_a_chatter_says_what_is_known_and_the_others_are_forgotten() {
		let mut chatters = RoomChatters::default();
		let first = [
			sender("1", "bob", "Bob", Some(0x00_00ff)),
			sender("2", "cat", "Cat", None),
		];
		chatters.remember(first.iter());
		let later = [
			sender("1", "bob", "Bob", Some(0x00_00ff)),
			sender("1", "bob", "Bobby", Some(0xff_0000)),
		];
		assert!(chatters.remember(later.iter()));
		assert_eq!(logins(&chatters), ["bob"]);
		let bob = chatters.find("bobby").unwrap();
		assert_eq!(bob.color, Some(0xff_0000));
		assert_eq!(chatters.find("Bob").unwrap().chatter.display_name, "Bobby");
		assert!(
			!chatters.remember(later.iter()),
			"nothing changes when the same chatters are taken in"
		);
	}
}
