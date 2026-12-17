//! The orders that a list of streams can be in.

use serde::{Deserialize, Serialize};

use super::StreamChannel;

/// An order of live streams, or of categories, which have the first two.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamSort {
	/// The order that Twitch recommends.
	#[default]
	RecommendedForYou,
	/// The most watched first.
	ViewersHighToLow,
	/// The least watched first.
	ViewersLowToHigh,
	/// The last to go live first.
	RecentlyStarted,
}

impl StreamSort {
	/// What the order is called.
	#[must_use]
	pub const fn label(self) -> &'static str {
		match self {
			Self::RecommendedForYou => "Recommended For You",
			Self::ViewersHighToLow => "Viewers: High to Low",
			Self::ViewersLowToHigh => "Viewers: Low to High",
			Self::RecentlyStarted => "Recently Started",
		}
	}

	/// Puts `channels` in this order, and those that tie in the order of their logins.
	///
	/// [`RecommendedForYou`](Self::RecommendedForYou) leaves them in the order Twitch gave.
	pub fn sort(self, channels: &mut [StreamChannel]) {
		match self {
			Self::RecommendedForYou => {}
			Self::ViewersHighToLow => channels.sort_by(|a, b| {
				let viewers = b.viewer_count.cmp(&a.viewer_count);
				viewers.then_with(|| a.login.cmp(&b.login))
			}),
			Self::ViewersLowToHigh => channels.sort_by(|a, b| {
				let viewers = a.viewer_count.cmp(&b.viewer_count);
				viewers.then_with(|| a.login.cmp(&b.login))
			}),
			Self::RecentlyStarted => channels.sort_by(|a, b| {
				let started = b.started_at.cmp(&a.started_at);
				started.then_with(|| a.login.cmp(&b.login))
			}),
		}
	}
}

#[cfg(test)]
mod tests {
	use std::time::{Duration, SystemTime};

	use super::StreamSort;
	use crate::ui::StreamChannel;

	#[test]
	fn each_order_puts_ties_in_the_order_of_their_logins() {
		let channel = |login: &'static str, viewer_count, started| StreamChannel {
			login: login.into(),
			viewer_count,
			started_at: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(started)),
			..StreamChannel::default()
		};
		let given = [
			channel("cy", 5, 30),
			channel("bo", 9, 20),
			channel("al", 5, 20),
		];
		for (sort, order) in [
			(StreamSort::RecommendedForYou, ["cy", "bo", "al"]),
			(StreamSort::ViewersHighToLow, ["bo", "al", "cy"]),
			(StreamSort::ViewersLowToHigh, ["al", "cy", "bo"]),
			(StreamSort::RecentlyStarted, ["cy", "al", "bo"]),
		] {
			let mut channels = given.clone();
			sort.sort(&mut channels);
			assert_eq!(channels.map(|channel| channel.login), order);
		}
	}
}
