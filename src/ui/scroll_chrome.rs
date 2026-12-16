//! What floats over a screen's list and follows how it is scrolled.

use std::fmt;

use gpui::components::{Theme, TypeStyleExt};
use gpui::material_symbols::ARROW_UPWARD;
use gpui::native::{
	AccessibleElement, Animated, Bound, DrivenElement, MeasuredElement, RippleElement, Role,
	SafeAreaElement, Sides, StyledExt, TransitionElement,
};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Div, Entity, FontWeight, Hsla, ReadGlobal, Window, div, linear_color_stop,
	linear_gradient, px, rgb,
};

use super::list_scroll::HEADER_TRAVEL;
use super::theme::is_dark;
use super::{ListScroll, color_scheme, spacing};

/// A screen's list with the screen's header over it.
///
/// The header slides out of sight as the list scrolls away from its top and is back once the list is,
/// and leaves a veil under the status bar. Far down the list, a button under the veil goes back to
/// the top. The list's first item leaves room for the header, as
/// [`PageHeaderLayout`](super::PageHeaderLayout) has it.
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
		let height = window.use_keyed_state("header-height", cx, |_, _| px(0.));
		let hidden = Bound::translate_y([(0., px(0.)), (HEADER_TRAVEL, -*height.read(cx))]);
		let scroll = self.scroll.read(cx);
		let button = scroll
			.is_deep()
			.then(|| top_button(self.scroll.clone(), window, cx));

		let under_header = div()
			.relative()
			.w_full()
			.min_h(px(22.))
			.child(
				div()
					.absolute()
					.top_0()
					.left_0()
					.right_0()
					.h(px(22.))
					.bg(linear_gradient(
						180.,
						linear_color_stop(veil, 0.),
						linear_color_stop(veil.alpha(0.), 1.),
					)),
			)
			.children(button);
		div()
			.relative()
			.size_full()
			.child(div().size_full().children(self.children))
			.child(
				over_top().safe_area_padding_at(Sides::TOP).child(
					div()
						.bind(scroll.offset(), hidden)
						.child(
							div()
								.bg(veil)
								.on_layout(move |bounds, _, cx| {
									height.write(cx, bounds.size.height);
								})
								.child(self.header),
						)
						.child(under_header),
				),
			)
			.child(over_top().safe_area_padding_at(Sides::TOP).bg(veil))
	}
}

fn over_top() -> Div {
	div().absolute().top_0().left_0().right_0()
}

fn top_button(scroll: Entity<ListScroll>, window: &Window, cx: &App) -> Div {
	let theme = Theme::global(cx);
	let scheme = color_scheme(window, cx);
	div().flex().justify_center().py(spacing::MD).child(
		div()
			.id("scroll-to-top")
			.flex()
			.items_center()
			.gap(spacing::XS)
			.min_h(px(48.))
			.px(spacing::MD)
			.rounded_full()
			.border_1()
			.border_color(scheme.outline_variant.alpha(0.5))
			.bg(scheme.surface)
			.elevation(px(3.))
			.ripple(scheme.on_surface.alpha(0.1))
			.transition(Animated::Opacity, theme.motion.fast_effects)
			.entrance(|style| style.opacity(0.))
			.exit(|style| style.opacity(0.))
			.type_style(theme.typography.body_medium)
			.font_weight(FontWeight::EXTRA_BOLD)
			.text_color(scheme.on_surface)
			.accessibility(|button| button.role(Role::Button).label("Scroll to top"))
			.on_click(move |_, _, cx| scroll.update(cx, ListScroll::scroll_to_top))
			.child(
				ARROW_UPWARD
					.svg()
					.size(px(20.))
					.text_color(scheme.on_surface),
			)
			.child("Top"),
	)
}
