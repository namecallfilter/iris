use gpui::android::{AccessibleElement, Role};
use gpui::components::{Button, Theme, TypeStyleExt};
use gpui::material_symbols::{FAVORITE, LOGIN};
use gpui::prelude::*;
use gpui::{App, ClickEvent, FontWeight, ReadGlobal, Window, div};

use crate::ui::{TintedIcon, color_scheme, radius, spacing};

type LoginHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What signing in is for, and a button that starts it, over the live channels that a user who is
/// signed out sees.
#[derive(IntoElement)]
pub(super) struct WelcomeCard {
	pub on_log_in: LoginHandler,
}

impl RenderOnce for WelcomeCard {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let text = div()
			.flex()
			.flex_col()
			.flex_1()
			.min_w_0()
			.gap(spacing::XS)
			.child(
				div()
					.test_tag("welcome-title")
					.type_style(typography.title_large)
					.font_weight(FontWeight::EXTRA_BOLD)
					.text_color(scheme.on_surface)
					.accessibility(|title| title.role(Role::Heading))
					.child("Welcome to Iris"),
			)
			.child(
				div()
					.type_style(typography.body_medium)
					.text_color(scheme.on_surface_variant)
					.child("Log in with Twitch to see the channels you follow."),
			);
		div()
			.flex()
			.flex_col()
			.gap(spacing::LG)
			.w_full()
			.p(spacing::XL)
			.rounded(radius::XL)
			.bg(scheme.surface_container_high)
			.child(
				div()
					.flex()
					.items_start()
					.gap(spacing::LG)
					.child(TintedIcon::primary(FAVORITE.svg_filled()))
					.child(text),
			)
			.child(
				Button::filled("log-in", "Log in with Twitch")
					.icon(LOGIN.svg())
					.w_full()
					.on_click(self.on_log_in),
			)
	}
}
