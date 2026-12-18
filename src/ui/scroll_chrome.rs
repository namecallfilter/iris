//! What floats over a screen's list and follows how it is scrolled.

use std::fmt;

use gpui::android::{Bound, DrivenElement, FrameElement, SafeAreaElement, Sides};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Div, Entity, Hsla, Pixels, Window, div, linear_color_stop, linear_gradient,
	px, relative, rgb,
};

use super::list_scroll::HEADER_TRAVEL;
use super::theme::is_dark;
use super::{ListScroll, color_scheme};

/// A screen's list with the screen's header over it.
///
/// The header slides out of sight as the list scrolls down and back as it scrolls up, and leaves a
/// veil under the status bar. The list's first item leaves room for the header with a [`header_room`].
#[derive(IntoElement)]
#[must_use]
pub struct ScrollChrome {
	scroll: Entity<ListScroll>,
	header: AnyElement,
	children: Vec<AnyElement>,
}

impl fmt::Debug for ScrollChrome {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("ScrollChrome")
			.field("scroll", &self.scroll)
			.finish_non_exhaustive()
	}
}

impl ScrollChrome {
	/// `header` over the list that `scroll` follows, which is the chrome's child.
	pub fn new(scroll: &Entity<ListScroll>, header: impl IntoElement) -> Self {
		Self {
			scroll: scroll.clone(),
			header: header.into_any_element(),
			children: Vec::new(),
		}
	}
}

impl ParentElement for ScrollChrome {
	fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
		self.children.extend(elements);
	}
}

impl RenderOnce for ScrollChrome {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let veil = Hsla::from(if is_dark(window, cx) {
			rgb(0x08_080a)
		} else {
			scheme.background
		});
		let scroll = self.scroll.read(cx);
		let frame = scroll.header_frame();
		let hidden = Bound::translate_y([(0., relative(0.)), (HEADER_TRAVEL, relative(-1.))]);

		let under_header = div().w_full().h(px(22.)).bg(linear_gradient(
			180.,
			linear_color_stop(veil, 0.),
			linear_color_stop(veil.alpha(0.), 1.),
		));
		div()
			.relative()
			.size_full()
			.child(div().size_full().children(self.children))
			.child(
				over_top().safe_area_padding_at(Sides::TOP).child(
					div()
						.translate_y_relative_to(frame.height())
						.bind(scroll.header(), hidden)
						.child(div().bg(veil).track_frame(&frame).child(self.header))
						.child(under_header),
				),
			)
			.child(over_top().safe_area_padding_at(Sides::TOP).bg(veil))
	}
}

/// The room under the safe area at the top of the first item of the list under a [`ScrollChrome`]
/// that the header takes, as tall as the host lays the header out, with `gap` under it.
#[must_use]
pub fn header_room(scroll: &ListScroll, gap: Pixels) -> Div {
	div().h_frame(scroll.header_frame().height() + gap)
}

fn over_top() -> Div {
	div().absolute().top_0().left_0().right_0()
}
