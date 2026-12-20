use std::collections::HashMap;

use reqwest::Url;

use super::super::channel::BadgeImage;
use super::super::emote::Provider;
use super::client::Origins;
use super::{ProviderError, at, bttv, ffz};

/// A provider's list of the badges that its users wear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BadgeList {
	Bttv,
	Ffz,
}

impl BadgeList {
	pub const ALL: [Self; 2] = [Self::Bttv, Self::Ffz];

	pub const fn provider(self) -> Provider {
		match self {
			Self::Bttv => Provider::Bttv,
			Self::Ffz => Provider::Ffz,
		}
	}

	pub(super) fn url(self, origins: &Origins) -> Url {
		match self {
			Self::Bttv => at(&origins.bttv, &["3", "cached", "badges"]),
			Self::Ffz => at(&origins.ffz, &["v1", "badges"]),
		}
	}

	pub(super) fn read(self, body: &str) -> Result<UserBadges, ProviderError> {
		match self {
			Self::Bttv => bttv::read_badges(body),
			Self::Ffz => ffz::read_badges(body),
		}
	}
}

/// The badges that users wear, by their login.
#[derive(Debug, Default)]
pub struct UserBadges {
	badges: Vec<BadgeImage>,
	/// Where the badges of each are in `badges`.
	worn: HashMap<String, Vec<usize>>,
}

impl UserBadges {
	pub fn of(&self, login: &str) -> impl Iterator<Item = &BadgeImage> {
		let worn = self.worn.get(login).map_or(&[][..], Vec::as_slice);
		worn.iter().map(|&index| &self.badges[index])
	}

	/// Adds `badge`, which nobody wears yet, and returns its place.
	pub(super) fn add(&mut self, badge: BadgeImage) -> usize {
		self.badges.push(badge);
		self.badges.len() - 1
	}

	/// Has the user `login` wear the badge at `place`.
	pub(super) fn give(&mut self, login: &str, place: usize) {
		let login = login.to_lowercase();
		self.worn.entry(login).or_default().push(place);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn users_wear_badges_by_their_login() {
		let mut badges = UserBadges::default();
		let badge = |title: &str| BadgeImage {
			title: title.to_owned(),
			url: format!("https://cdn.test/{title}.png"),
			provider: Provider::Bttv,
			background: None,
		};
		let first = badges.add(badge("first"));
		let second = badges.add(badge("second"));
		badges.give("Ann", first);
		badges.give("ann", second);
		badges.give("bob", second);
		let titles = |login| {
			badges
				.of(login)
				.map(|badge| badge.title.as_str())
				.collect::<Vec<_>>()
		};
		assert_eq!(titles("ann"), ["first", "second"]);
		assert_eq!(titles("bob"), ["second"]);
		assert_eq!(titles("cat"), [] as [&str; 0]);
	}

	#[test]
	fn the_lists_are_under_each_origin() {
		let origins = Origins::local("http://127.0.0.1:1");
		assert_eq!(
			BadgeList::Bttv.url(&origins).path(),
			"/bttv/3/cached/badges"
		);
		assert_eq!(BadgeList::Ffz.url(&origins).path(), "/ffz/v1/badges");
	}
}
