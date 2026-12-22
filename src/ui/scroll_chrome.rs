//! What floats over a screen's list and follows how it is scrolled.

use std::fmt;

use gpui::android::{Bound, DrivenElement, FrameElement, SafeAreaElement, Sides};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Div, Entity, Hsla, Pixels, Window, div, linear_color_stop, linear_gradient,
	px, rgb,
};

use super::theme::is_dark;
use super::{ListScroll, color_scheme};

/// More dp than a header is ever tall. The header is drawn up by as much as it is
/// [out of sight](ListScroll::header), which is never more than its height, so one for one up to
/// here.
const TALLEST_HEADER: f32 = 10_000.;
/// How far from an edge what scrolls there fades out.
pub const FADE_HEIGHT: Pixels = px(22.);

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
		let veil = veil(window, cx);
		let scroll = self.scroll.read(cx);
		let frame = scroll.header_frame();
		let hidden = Bound::translate_y([(0., px(0.)), (TALLEST_HEADER, px(-TALLEST_HEADER))]);

		// A padding follows a frame only in an element that is absolutely positioned or in one, so
		// what is under the header can start below it with `pt_frame`.
		div()
			.relative()
			.size_full()
			.child(
				div()
					.absolute()
					.top_0()
					.left_0()
					.size_full()
					.children(self.children),
			)
			.child(
				over_top().safe_area_padding_at(Sides::TOP).child(
					div()
						.bind(scroll.header(), hidden)
						.child(div().bg(veil).track_frame(&frame).child(self.header))
						.child(header_fade(window, cx)),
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

/// The color of a header over a list, and of what it leaves under the status bar.
#[must_use]
pub fn veil(window: &Window, cx: &App) -> Hsla {
	Hsla::from(if is_dark(window, cx) {
		rgb(0x08_080a)
	} else {
		color_scheme(window, cx).background
	})
}

/// What a list fades out behind as it scrolls under a header in the color of the [`veil`], as wide
/// as its parent.
#[must_use]
pub fn header_fade(window: &Window, cx: &App) -> Div {
	fade_from(veil(window, cx), 180.)
}

/// What fades out behind `color`, from where it is whole toward `angle`, in degrees clockwise from
/// the top, as wide as its parent.
pub(super) fn fade_from(color: impl Into<Hsla>, angle: f32) -> Div {
	let color = color.into();
	div().w_full().h(FADE_HEIGHT).bg(linear_gradient(
		angle,
		linear_color_stop(color, 0.),
		linear_color_stop(color.alpha(0.), 1.),
	))
}

fn over_top() -> Div {
	div().absolute().top_0().left_0().right_0()
}
