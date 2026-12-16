use std::fmt;

use gpui::components::{Button, Theme, TypeStyleExt};
use gpui::material_symbols::LOGIN;
use gpui::native::{AccessibleElement, Role, SafeAreaElement, Sides};
use gpui::prelude::*;
use gpui::{App, ClickEvent, FontWeight, Hsla, ReadGlobal, Window, div, px};

use crate::ui::{color_scheme, spacing};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What the Following tab shows a user who is signed out: what signing in is for, and a button
/// that starts it.
#[derive(IntoElement)]
#[must_use]
pub struct LoginOfferView {
	on_open_login: ClickHandler,
}

impl fmt::Debug for LoginOfferView {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("LoginOfferView").finish_non_exhaustive()
	}
}

impl LoginOfferView {
	/// The offer, whose button calls `on_open_login`.
	pub fn new(on_open_login: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
		Self {
			on_open_login: Box::new(on_open_login),
		}
	}
}

impl RenderOnce for LoginOfferView {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let welcome = div()
			.flex()
			.flex_col()
			.flex_1()
			.justify_center()
			.gap(spacing::SM)
			.text_center()
			.child(
				div()
					.test_tag("welcome-title")
					.type_style(typography.headline_medium)
					.font_weight(FontWeight::BLACK)
					.text_color(scheme.on_surface)
					.accessibility(|title| title.role(Role::Heading))
					.child("Welcome to Iris"),
			)
			.child(
				div()
					.type_style(typography.body_large)
					.text_color(Hsla::from(scheme.on_surface).alpha(0.62))
					.child("Log in with Twitch to see the channels you follow."),
			);
		div()
			.id("login-offer")
			.size_full()
			.overflow_y_scroll()
			.bg(scheme.background)
			.safe_area_padding_at(Sides::TOP | Sides::LEFT | Sides::RIGHT)
			.child(
				div()
					.flex()
					.flex_col()
					.gap(spacing::XL)
					.w_full()
					.max_w(px(520.))
					.min_h_full()
					.mx_auto()
					.p(spacing::XL)
					.child(welcome)
					.child(
						Button::filled("log-in", "Log in with Twitch")
							.icon(LOGIN.svg())
							.on_click(self.on_open_login),
					),
			)
	}
}
