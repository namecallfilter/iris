//! The chips that say what holds a live chat back: its room modes, and how far behind the
//! broadcast it waits for the video.

use std::time::Duration;

use gpui::android::{Accessibility, AccessibleElement};
use gpui::components::{Theme, TypeStyleExt};
use gpui::material_symbols::{FAVORITE, FINGERPRINT, MOOD, STAR, SYNC, Symbol, TIMER};
use gpui::prelude::*;
use gpui::{App, Div, ReadGlobal, SharedString, Window, div, px};

use super::super::live::RoomModes;
use super::delay::Delay;
use crate::ui::{color_scheme, radius, spacing};

/// What a chip says, and what a screen reader says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusChip {
	icon: Symbol,
	pub label: SharedString,
	description: SharedString,
}

/// A chip for each of the room modes that `modes` has on.
#[must_use]
pub fn room_mode_chips(modes: &RoomModes) -> Vec<StatusChip> {
	let RoomModes {
		is_emote_only,
		is_subscribers_only,
		followers_only,
		slow,
		is_unique,
	} = *modes;
	let mut chips = Vec::new();
	if let Some(follow_age) = followers_only {
		chips.push(match follow_age {
			Duration::ZERO => StatusChip::new(FAVORITE, "Followers only".into(), None),
			age => StatusChip::new(
				FAVORITE,
				format!("Followers · {}", short_duration(age)),
				Some(format!("Followers of {} or more only", short_duration(age))),
			),
		});
	}
	if let Some(pause) = slow {
		chips.push(StatusChip::new(
			TIMER,
			format!("Slow mode · {}", short_duration(pause)),
			Some(format!(
				"Slow mode, one message every {}",
				short_duration(pause)
			)),
		));
	}
	let flags = [
		(is_subscribers_only, STAR, "Subscribers only"),
		(is_emote_only, MOOD, "Emotes only"),
		(is_unique, FINGERPRINT, "Unique chat"),
	];
	for (is_on, icon, label) in flags {
		if is_on {
			chips.push(StatusChip::new(icon, label.to_owned(), None));
		}
	}
	chips
}

/// The chip that says how long `delay` holds the messages back.
#[must_use]
pub fn delay_chip(delay: Delay) -> StatusChip {
	let seconds = delay.length.as_secs_f32();
	if delay.is_auto {
		StatusChip::new(
			SYNC,
			format!("Auto · {seconds:.1}s"),
			Some(format!(
				"Chat synced with the video, {seconds:.1} seconds behind"
			)),
		)
	} else {
		StatusChip::new(
			SYNC,
			format!("Delay · {seconds:.1}s"),
			Some(format!("Chat delayed by {seconds:.1} seconds")),
		)
	}
}

impl StatusChip {
	fn new(icon: Symbol, label: String, description: Option<String>) -> Self {
		let description = description.map_or_else(|| label.clone().into(), SharedString::from);
		Self {
			icon,
			label: label.into(),
			description,
		}
	}

	/// The chip on a tonal container, which only tells and takes no tap.
	pub fn render(&self, window: &Window, cx: &App) -> Div {
		let scheme = color_scheme(window, cx);
		let color = scheme.on_secondary_container;
		div()
			.flex()
			.flex_none()
			.items_center()
			.gap(spacing::SM)
			.h(px(32.))
			.pl(spacing::SM)
			.pr(spacing::MD)
			.rounded(radius::XS)
			.bg(scheme.secondary_container)
			.type_style(Theme::global(cx).typography.label_large)
			.text_color(color)
			.accessibility(|chip| chip.label(self.description.clone()))
			.child(
				div()
					.flex_none()
					.accessibility(Accessibility::hidden)
					.child(self.icon.svg().size(px(18.)).text_color(color)),
			)
			.child(
				div()
					.accessibility(Accessibility::hidden)
					.child(self.label.clone()),
			)
	}
}

/// Tells `duration` in the largest unit that it is a multiple of, as in `10m`.
fn short_duration(duration: Duration) -> String {
	let seconds = duration.as_secs();
	let units = [(86_400, 'd'), (3_600, 'h'), (60, 'm')];
	let unit = units
		.into_iter()
		.find(|(length, _)| seconds > 0 && seconds.is_multiple_of(*length));
	let (length, name) = unit.unwrap_or((1, 's'));
	format!("{}{name}", seconds / length)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn labels(modes: &RoomModes) -> Vec<SharedString> {
		room_mode_chips(modes)
			.into_iter()
			.map(|chip| chip.label)
			.collect()
	}

	#[test]
	fn each_room_mode_that_is_on_has_a_chip() {
		assert_eq!(labels(&RoomModes::default()), [""; 0]);
		let modes = RoomModes {
			is_emote_only: true,
			is_subscribers_only: true,
			followers_only: Some(Duration::from_mins(10)),
			slow: Some(Duration::from_secs(30)),
			is_unique: true,
		};
		assert_eq!(labels(&modes), [
			"Followers · 10m",
			"Slow mode · 30s",
			"Subscribers only",
			"Emotes only",
			"Unique chat"
		]);
		let modes = RoomModes {
			followers_only: Some(Duration::ZERO),
			slow: Some(Duration::from_mins(2)),
			..RoomModes::default()
		};
		assert_eq!(labels(&modes), ["Followers only", "Slow mode · 2m"]);
		let day = RoomModes {
			followers_only: Some(Duration::from_hours(24)),
			..RoomModes::default()
		};
		assert_eq!(labels(&day), ["Followers · 1d"]);
	}

	#[test]
	fn the_delay_says_whether_it_keeps_up_with_the_video() {
		let delay = |millis, is_auto| Delay {
			length: Duration::from_millis(millis),
			is_auto,
		};
		assert_eq!(delay_chip(delay(3_240, true)).label, "Auto · 3.2s");
		assert_eq!(delay_chip(delay(5_000, false)).label, "Delay · 5.0s");
	}
}
