//! The state of what the user can share in the chat.

use std::collections::HashSet;

use gpui::SharedString;

use super::format::failure;
use crate::api::{ApiError, ResubNotification, WatchStreakMilestone};

/// The most characters that Twitch takes with a shared milestone.
pub(super) const MAX_MESSAGE_CHARACTERS: usize = 500;

/// Something that the user can share in the chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Milestone<'a> {
	WatchStreak { id: &'a str, streams: u64 },
	SubscriptionAnniversary { id: &'a str, months: u64 },
}

impl<'a> Milestone<'a> {
	pub fn id(self) -> &'a str {
		match self {
			Self::WatchStreak { id, .. } | Self::SubscriptionAnniversary { id, .. } => id,
		}
	}
}

/// The user's milestones. One that the user shares is gone at once and comes back if that fails.
#[derive(Debug, Default)]
pub(super) struct Milestones {
	/// Whether the user wants to be asked to share watch streaks.
	pub offers_streaks: bool,
	streak: Option<WatchStreakMilestone>,
	anniversary: Option<ResubNotification>,
	/// The IDs of the milestones that the user shared or does not want to.
	done: HashSet<String>,
	is_sharing: bool,
	/// The ID of the milestone that could not be shared, and why.
	failed: Option<(String, SharedString)>,
}

impl Milestones {
	pub fn streak_loaded(&mut self, streak: Option<WatchStreakMilestone>) {
		self.streak = streak;
	}

	pub fn anniversary_loaded(&mut self, anniversary: Option<ResubNotification>) {
		self.anniversary = anniversary;
	}

	/// The milestone to offer, of which there is none while one is shared.
	pub fn offered(&self) -> Option<Milestone<'_>> {
		if self.is_sharing {
			return None;
		}
		let anniversary = self.anniversary.as_ref();
		let anniversary = anniversary.map(|anniversary| Milestone::SubscriptionAnniversary {
			id: &anniversary.id,
			months: anniversary.months,
		});
		let streak =
			(self.streak.as_ref()).filter(|streak| self.offers_streaks && streak.can_share);
		let streak = streak.map(|streak| Milestone::WatchStreak {
			id: &streak.id,
			streams: streak.streams,
		});
		let mut milestones = anniversary.into_iter().chain(streak);
		milestones.find(|milestone| !self.done.contains(milestone.id()))
	}

	/// Why the milestone that is offered could not be shared.
	pub fn error(&self) -> Option<&SharedString> {
		let offered = self.offered()?;
		let (_, error) = (self.failed.as_ref()).filter(|(id, _)| id == offered.id())?;
		Some(error)
	}

	pub fn dismiss(&mut self, id: &str) {
		self.done.insert(id.to_owned());
	}

	pub fn share(&mut self) {
		self.is_sharing = true;
		self.failed = None;
	}

	pub fn settled(&mut self, id: String, result: Result<(), ApiError>) {
		self.is_sharing = false;
		match result {
			Ok(()) => {
				self.done.insert(id);
			}
			Err(error) => self.failed = Some((id, failure("Could not share it.", &error))),
		}
	}
}
