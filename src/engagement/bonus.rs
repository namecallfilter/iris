//! The state of the channel points bonus.

use gpui::SharedString;

use super::format::failure;
use crate::api::{ApiError, ChannelPointsClaim, ClaimChannelPoints};

/// The bonus that the user can claim, which is gone as soon as they do and comes back if that
/// fails.
#[derive(Debug, Default)]
pub(super) struct Bonus {
	available: Option<ChannelPointsClaim>,
	/// The ID of the bonus that was claimed last, unless that failed.
	claimed: Option<String>,
	error: Option<SharedString>,
}

impl Bonus {
	pub fn loaded(&mut self, available: Option<ChannelPointsClaim>) {
		if available != self.available {
			self.error = None;
		}
		self.available = available;
	}

	pub fn available(&self) -> Option<&ChannelPointsClaim> {
		let available = self.available.as_ref();
		available.filter(|bonus| self.claimed.as_ref() != Some(&bonus.claim_id))
	}

	/// Why the bonus could not be claimed.
	pub fn error(&self) -> Option<&SharedString> {
		self.error.as_ref()
	}

	pub fn claim(&mut self) -> Option<ClaimChannelPoints> {
		let bonus = self.available()?.clone();
		self.claimed = Some(bonus.claim_id.clone());
		self.error = None;
		Some(ClaimChannelPoints(bonus))
	}

	pub fn settled(&mut self, result: Result<u64, ApiError>) {
		if let Err(error) = result {
			self.claimed = None;
			self.error = Some(failure("Could not claim the bonus.", &error));
		}
	}
}
