//! When polls and predictions close, and for how long their results are news.

use std::ops::Range;

use gpui::SharedString;
use jiff::{SignedDuration, Timestamp};

/// For how long the result of a poll or of a prediction is shown.
pub(super) const RESULT_TIME: SignedDuration = SignedDuration::from_mins(2);

/// The time in which viewers can take part in something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TimeFrame {
	opens_at: Timestamp,
	pub closes_at: Timestamp,
}

impl TimeFrame {
	pub fn new(opens_at: Timestamp, seconds: u64) -> Self {
		let length = SignedDuration::from_secs(i64::try_from(seconds).unwrap_or(i64::MAX));
		Self {
			opens_at,
			closes_at: after(opens_at, length),
		}
	}

	pub fn is_open(self, now: Timestamp) -> bool {
		now < self.closes_at
	}

	pub fn range(self) -> Range<Timestamp> {
		self.opens_at..self.closes_at
	}

	/// Says how long is left, as in `Closes in 1:05`.
	pub fn countdown(self, now: Timestamp) -> SharedString {
		let seconds = self.closes_at.duration_since(now).as_secs().max(0);
		format!("Closes in {}:{:02}", seconds / 60, seconds % 60).into()
	}
}

/// The end of [`RESULT_TIME`] for what ended at `ended_at`.
pub(super) fn result_leaves_at(ended_at: Timestamp) -> Timestamp {
	after(ended_at, RESULT_TIME)
}

fn after(start: Timestamp, length: SignedDuration) -> Timestamp {
	start
		.saturating_add(length)
		.expect("only a calendar span can fail to be added")
}

#[cfg(test)]
mod tests {
	use super::*;

	fn at(second: i64) -> Timestamp {
		Timestamp::from_second(second).unwrap()
	}

	#[test]
	fn a_time_frame_counts_down_until_it_closes() {
		let frame = TimeFrame::new(at(0), 100);
		for (second, countdown, is_open) in [
			(-5, "Closes in 1:45", true),
			(25, "Closes in 1:15", true),
			(91, "Closes in 0:09", true),
			(100, "Closes in 0:00", false),
			(300, "Closes in 0:00", false),
		] {
			assert_eq!(frame.countdown(at(second)), countdown);
			assert_eq!(frame.is_open(at(second)), is_open);
		}
	}

	#[test]
	fn a_time_frame_of_any_length_has_an_end() {
		assert_eq!(TimeFrame::new(at(0), u64::MAX).closes_at, Timestamp::MAX);
		assert!(!TimeFrame::new(at(0), 0).is_open(at(0)));
	}
}
