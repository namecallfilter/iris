//! The sheet with the rules of a chat, which the user accepts before they first write there.

use gpui::android::{AccessibleElement, Role};
use gpui::components::{Button, ModalBottomSheet, SheetState, Theme, TypeStyleExt};
use gpui::prelude::*;
use gpui::{App, Entity, FontWeight, ReadGlobal, Window, div, px};

use crate::ui::{color_scheme, radius, spacing};

/// How much of the window's height the rules take at most. More of them scroll.
const MAX_HEIGHT: f32 = 0.5;

/// A sheet that lists `rules` by number, and calls `on_accept` once the user accepts them.
pub(super) fn rules_sheet(
	state: &Entity<SheetState>, rules: &[String],
	on_accept: impl Fn(&mut Window, &mut App) + 'static,
	on_dismiss: impl Fn(&mut Window, &mut App) + 'static, window: &Window, cx: &App,
) -> ModalBottomSheet {
	let scheme = color_scheme(window, cx);
	let typography = &Theme::global(cx).typography;
	let rules = rules.iter().enumerate().map(|(index, rule)| {
		div()
			.flex()
			.gap(spacing::SM)
			.type_style(typography.body_large)
			.child(
				div()
					.flex_none()
					.min_w(px(24.))
					.font_weight(FontWeight::BOLD)
					.text_color(scheme.primary)
					.child(format!("{}.", index + 1)),
			)
			.child(
				div()
					.flex_1()
					.min_w_0()
					.text_color(scheme.on_surface)
					.child(rule.clone()),
			)
	});
	let accept = Button::filled("accept-rules", "Okay, Got It!")
		.w_full()
		.on_click(move |_, window, cx| on_accept(window, cx));
	ModalBottomSheet::new(state, move |_, window, cx| on_dismiss(window, cx))
		.pane_title("Chat Rules")
		.child(
			div()
				.test_tag("chat-rules")
				.flex()
				.flex_col()
				.min_h_0()
				.gap(spacing::LG)
				.px(spacing::XXL)
				.pb(spacing::XXL)
				.child(
					div()
						.type_style(typography.title_large)
						.text_color(scheme.on_surface)
						.accessibility(|title| title.role(Role::Heading))
						.child("Chat Rules"),
				)
				.child(
					div()
						.id("rules")
						.flex()
						.flex_col()
						.gap(spacing::MD)
						.max_h(window.viewport_size().height * MAX_HEIGHT)
						.overflow_y_scroll()
						.p(spacing::LG)
						.rounded(radius::LG)
						.bg(scheme.surface_container_high)
						.children(rules),
				)
				.child(accept),
		)
}
