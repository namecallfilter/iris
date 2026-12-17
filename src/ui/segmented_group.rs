//! Material 3 Expressive's grouped list: rows on their own surfaces, a little apart, whose corners
//! are round at the ends of the group and tight where they meet.

use gpui::prelude::*;
use gpui::{AnyElement, App, Corners, Pixels, Window, div, px};

use super::color_scheme;

/// The corners at the top and bottom of a group.
const OUTER: Pixels = px(24.);
/// The corners where two items of a group meet.
const INNER: Pixels = px(6.);
/// The space between two items of a group.
const GAP: Pixels = px(2.);

/// Rows of a grouped list, each on a [`SegmentedItem`] of the group.
///
/// For a list that renders its rows one at a time, put each row in a [`SegmentedItem`] instead.
#[derive(Debug, Default, IntoElement)]
#[must_use]
pub struct SegmentedGroup {
	children: Vec<AnyElement>,
}

impl SegmentedGroup {
	/// A group of the children that it is given, in a column, from the top.
	pub fn new() -> Self {
		Self::default()
	}
}

impl ParentElement for SegmentedGroup {
	fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
		self.children.extend(elements);
	}
}

impl RenderOnce for SegmentedGroup {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		let count = self.children.len();
		let items = self
			.children
			.into_iter()
			.enumerate()
			.map(|(index, child)| SegmentedItem::new(index, count).child(child));
		div().flex().flex_col().w_full().children(items)
	}
}

/// One of the rows of a grouped list, on a surface that is round at the ends of the group and
/// tight where it meets the rows beside it, and a little below the row above it.
///
/// Its children are in a column, and cut to its corners, so a ripple in one stays inside them.
#[derive(Debug, IntoElement)]
#[must_use]
pub struct SegmentedItem {
	index: usize,
	count: usize,
	children: Vec<AnyElement>,
}

impl SegmentedItem {
	/// The item `index` places from the top of a group of `count`.
	///
	/// # Panics
	///
	/// Panics if `index` is not less than `count`.
	pub fn new(index: usize, count: usize) -> Self {
		assert!(
			index < count,
			"item {index} is outside a group of {count}, so it has no place in it"
		);
		Self {
			index,
			count,
			children: Vec::new(),
		}
	}
}

impl ParentElement for SegmentedItem {
	fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
		self.children.extend(elements);
	}
}

impl RenderOnce for SegmentedItem {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let corners = segment_corners(self.index, self.count);
		let surface = div()
			.flex()
			.flex_col()
			.w_full()
			.overflow_hidden()
			.rounded_tl(corners.top_left)
			.rounded_tr(corners.top_right)
			.rounded_bl(corners.bottom_left)
			.rounded_br(corners.bottom_right)
			.bg(color_scheme(window, cx).surface_container_low)
			.children(self.children);
		div()
			.w_full()
			.when(self.index > 0, |item| item.pt(GAP))
			.child(surface)
	}
}

/// The corners of the item `index` places from the top of a group of `count`.
fn segment_corners(index: usize, count: usize) -> Corners<Pixels> {
	let top = if index == 0 { OUTER } else { INNER };
	let bottom = if index + 1 == count { OUTER } else { INNER };
	Corners {
		top_left: top,
		top_right: top,
		bottom_right: bottom,
		bottom_left: bottom,
	}
}

#[cfg(test)]
mod tests {
	use super::{INNER, OUTER, segment_corners};

	#[test]
	fn a_group_is_round_at_its_ends_and_tight_where_its_items_meet() {
		for (index, count, top, bottom) in [
			(0, 1, OUTER, OUTER),
			(0, 3, OUTER, INNER),
			(1, 3, INNER, INNER),
			(2, 3, INNER, OUTER),
		] {
			let corners = segment_corners(index, count);
			assert_eq!(
				(corners.top_left, corners.top_right),
				(top, top),
				"top of {index} of {count}"
			);
			assert_eq!(
				(corners.bottom_left, corners.bottom_right),
				(bottom, bottom),
				"bottom of {index} of {count}"
			);
		}
	}
}
