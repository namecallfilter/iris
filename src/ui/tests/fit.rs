//! How much room the host gives a text, and whether the text fits in it.

use std::fmt::Debug;

use gpui::android::NodeId;
use gpui_android_layout::{Constraint, Frame, Size};
use gpui_android_wire::{Prop, PropId};

/// How wide a character of a text is on average, as a share of the text's size, a little over what
/// it is in a sans-serif font so that a text that fits here fits on a phone.
const CHARACTER_WIDTH: f32 = 0.55;

/// How the text of a view is set, as far as the room that it takes goes.
#[derive(Debug)]
pub(crate) struct Font {
	size: f32,
	/// How tall a line is, as a share of the size.
	line_height: f32,
	wraps: bool,
	line_clamp: Option<u32>,
}

impl Default for Font {
	fn default() -> Self {
		let mut font = Self {
			size: 0.,
			line_height: 0.,
			wraps: false,
			line_clamp: None,
		};
		for prop in [
			PropId::TextSize,
			PropId::LineHeight,
			PropId::TextWrap,
			PropId::LineClamp,
		] {
			font.set(prop.default_value());
		}
		font
	}
}

impl Font {
	pub(crate) fn set(&mut self, prop: Prop<'_>) {
		match prop {
			Prop::TextSize(size) => self.size = size,
			Prop::LineHeight(line_height) => self.line_height = line_height,
			Prop::TextWrap(wraps) => self.wraps = wraps,
			Prop::LineClamp(line_clamp) => self.line_clamp = line_clamp,
			_ => {}
		}
	}

	/// How wide `text` is on one line, drawn `font_scale` times its size.
	fn width(&self, text: &str, font_scale: f32) -> f32 {
		count(text.chars().count()) * self.size * font_scale * CHARACTER_WIDTH
	}

	/// How tall `text` is in `width`, drawn `font_scale` times its size.
	fn height(&self, text: &str, width: f32, font_scale: f32) -> f32 {
		let lines = if self.wraps {
			(self.width(text, font_scale) / width.max(1.))
				.ceil()
				.max(1.)
		} else {
			1.
		};
		let lines = self
			.line_clamp
			.map_or(lines, |clamp| lines.min(count(clamp)));
		lines * self.size * font_scale * self.line_height
	}

	/// The size of `text` in the room that `constraints` leave it, as the host measures it.
	pub(crate) fn measure(
		&self, text: &str, font_scale: f32, constraints: Size<Constraint>,
	) -> Size<f32> {
		let natural = self.width(text, font_scale);
		let width = match constraints.width {
			Constraint::Exactly(width) => width,
			Constraint::AtMost(width) => natural.min(width),
			// The host breaks a text only to fit a width.
			Constraint::MinContent | Constraint::MaxContent => natural,
		};
		let height = self.height(text, width, font_scale);
		let height = match constraints.height {
			Constraint::Exactly(exactly) => exactly,
			Constraint::AtMost(most) => height.min(most),
			Constraint::MinContent | Constraint::MaxContent => height,
		};
		Size { width, height }
	}

	/// What does not fit of `text` in `frame`, drawn `font_scale` times its size: that it is cut
	/// short, and that it has a word too wide for the frame, which a host that wraps it breaks up.
	pub(crate) fn misfits(
		&self, text: &str, frame: Frame, font_scale: f32,
	) -> impl Iterator<Item = String> {
		// A frame is rounded to whole dp.
		let width = frame.width + 1.;
		let needed = self.height(text, width, font_scale);
		let cut = (frame.height + 1. < needed).then(|| {
			format!(
				"{text:?} is cut to {:.0} of its {needed:.0} dp",
				frame.height
			)
		});
		// A host breaks a line after a hyphen as well as at a space.
		let mut words = text
			.split_whitespace()
			.flat_map(|word| word.split_inclusive('-'));
		let breaks = self.wraps && words.any(|word| self.width(word, font_scale) > width);
		let broken = breaks.then(|| format!("{text:?} breaks up a word"));
		cut.into_iter().chain(broken)
	}
}

/// `n` as a number of characters or lines, of which a test's texts have few.
fn count<N: TryInto<u16>>(n: N) -> f32
where
	N::Error: Debug,
{
	f32::from(
		n.try_into()
			.expect("a test's text is shorter than 65,536 characters"),
	)
}

/// A text shown, and where.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Placement<'a> {
	pub text: &'a str,
	/// The overlay that it is in, or the root.
	pub layer: NodeId,
	pub area: Area,
	/// What of its area the views around it show.
	pub shows: Area,
}

/// Each text of `texts` that overlaps another where they show.
pub(crate) fn overlaps(texts: &[Placement<'_>]) -> Vec<String> {
	let mut overlaps = Vec::new();
	for (at, placement) in texts.iter().enumerate() {
		for other in &texts[at + 1..] {
			let both = placement.shows.and(other.shows);
			let overlap = both.right - both.left > 1. && both.bottom - both.top > 1.;
			if placement.layer == other.layer && overlap {
				overlaps.push(format!("{:?} overlaps {:?}", placement.text, other.text));
			}
		}
	}
	overlaps
}

/// The edges of a frame in the window, or in the space that it was laid out in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Area {
	pub left: f32,
	pub top: f32,
	pub right: f32,
	pub bottom: f32,
}

impl Area {
	pub(crate) fn of(frame: Frame, (x, y): (f32, f32)) -> Self {
		Self {
			left: x + frame.x,
			top: y + frame.y,
			right: x + frame.x + frame.width,
			bottom: y + frame.y + frame.height,
		}
	}

	/// Whether `other` is inside this area, give or take the rounding of a frame to whole dp.
	pub(crate) fn holds(self, other: Self) -> bool {
		other.left + 1. >= self.left
			&& other.top + 1. >= self.top
			&& other.right <= self.right + 1.
			&& other.bottom <= self.bottom + 1.
	}

	/// Where this area is once `around`, which it is in, is drawn `scale` times its size about its
	/// middle and then moved `by`.
	pub(crate) fn drawn_in(self, around: Self, scale: (f32, f32), by: (f32, f32)) -> Self {
		let middle = (
			f32::midpoint(around.left, around.right),
			f32::midpoint(around.top, around.bottom),
		);
		let x = |x: f32| middle.0 + (x - middle.0) * scale.0 + by.0;
		let y = |y: f32| middle.1 + (y - middle.1) * scale.1 + by.1;
		Self {
			left: x(self.left),
			top: y(self.top),
			right: x(self.right),
			bottom: y(self.bottom),
		}
	}

	pub(crate) fn and(self, other: Self) -> Self {
		Self {
			left: self.left.max(other.left),
			top: self.top.max(other.top),
			right: self.right.min(other.right),
			bottom: self.bottom.min(other.bottom),
		}
	}
}
