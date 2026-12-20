use std::fmt;
use std::rc::Rc;

use gpui::android::{AccessibleElement, Role, SafeAreaElement};
use gpui::components::{Button, ButtonSize, IconButton, Theme, TypeStyleExt};
use gpui::material_symbols::{CLOSE, FAVORITE, LOGIN};
use gpui::prelude::*;
use gpui::{App, FontWeight, ReadGlobal, Window, div, px};

use crate::ui::{TintedIcon, color_scheme, spacing};

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The screen that offers a user who is signed out to log in: what signing in is for, a button that
/// starts it, and ways to go on without an account.
#[must_use]
pub struct LoginOfferScreen {
	on_log_in: Handler,
	on_close: Handler,
}

impl fmt::Debug for LoginOfferScreen {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("LoginOfferScreen").finish_non_exhaustive()
	}
}

impl LoginOfferScreen {
	/// The screen, whose button to log in calls `on_log_in`, and whose ways to go on without an
	/// account call `on_close`.
	pub fn new(
		on_log_in: impl Fn(&mut Window, &mut App) + 'static,
		on_close: impl Fn(&mut Window, &mut App) + 'static,
	) -> Self {
		Self {
			on_log_in: Rc::new(on_log_in),
			on_close: Rc::new(on_close),
		}
	}
}

impl Render for LoginOfferScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let (on_log_in, on_close) = (Rc::clone(&self.on_log_in), Rc::clone(&self.on_close));
		let on_continue = Rc::clone(&on_close);
		let welcome = div()
			.flex()
			.flex_col()
			.flex_1()
			.items_center()
			.justify_center()
			.gap(spacing::MD)
			.py(spacing::XXL)
			.text_center()
			.child(TintedIcon::primary(FAVORITE.svg_filled()))
			.child(
				div()
					.test_tag("login-offer-title")
					.type_style(typography.headline_medium)
					.font_weight(FontWeight::BLACK)
					.text_color(scheme.on_surface)
					.accessibility(|title| title.role(Role::Heading))
					.child("Welcome to Iris"),
			)
			.child(
				div()
					.type_style(typography.body_large)
					.text_color(scheme.on_surface_variant)
					.child("Log in with Twitch to see the channels you follow."),
			);
		let actions = div()
			.flex()
			.flex_col()
			.gap(spacing::SM)
			.child(
				Button::filled("log-in", "Log in with Twitch")
					.icon(LOGIN.svg())
					.button_size(ButtonSize::Medium)
					.w_full()
					.on_click(move |_, window, cx| on_log_in(window, cx)),
			)
			.child(
				Button::text("continue", "Continue without an account")
					.w_full()
					.on_click(move |_, window, cx| on_continue(window, cx)),
			);
		div()
			.id("login-offer")
			.size_full()
			.overflow_y_scroll()
			.bg(scheme.background)
			.safe_area_padding()
			.child(
				div()
					.flex()
					.flex_col()
					.w_full()
					.max_w(px(520.))
					.min_h_full()
					.mx_auto()
					.px(spacing::XL)
					.pb(spacing::XL)
					.child(
						div().flex().pt(spacing::SM).ml(px(-12.)).child(
							IconButton::standard("close", "Close", CLOSE.svg())
								.on_click(move |_, window, cx| on_close(window, cx)),
						),
					)
					.child(welcome)
					.child(actions),
			)
	}
}
