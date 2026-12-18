use std::rc::Rc;

use gpui::android::{Accessibility, AccessibleElement, RippleElement, Role};
use gpui::components::TypeStyleExt;
use gpui::prelude::*;
use gpui::{App, Hsla, SharedString, Window, div, px};

use crate::api::User;
use crate::ui::{AvatarRing, color_scheme, spacing, typography, verified_icon};

/// Opens the channel with the login that it is given.
pub(super) type ChannelHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// A followed channel that is not live, as a row of a grouped list. A tap on it opens the channel.
#[derive(IntoElement)]
pub(super) struct ChannelRow {
	pub user: User,
	pub on_open: ChannelHandler,
}

impl RenderOnce for ChannelRow {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let Self { user, on_open } = self;
		let on_surface = Hsla::from(scheme.on_surface);
		let login = SharedString::from(user.login);
		let name = if user.display_name.is_empty() {
			login.clone()
		} else {
			SharedString::from(user.display_name)
		};
		let picture = user.profile_image_url.map(SharedString::from);

		div()
			.id(SharedString::from(user.id))
			.flex()
			.items_center()
			.gap(spacing::LG)
			.w_full()
			.px(spacing::XL)
			.py(spacing::MD)
			.child(
				div()
					.flex_none()
					.accessibility(Accessibility::hidden)
					.child(AvatarRing::new(name.clone(), px(48.)).image_url(picture)),
			)
			.child(
				div()
					.flex_1()
					.min_w_0()
					.child(
						div()
							.flex()
							.items_center()
							.gap(px(5.))
							.child(
								div()
									.min_w_0()
									.type_style(typography::CARD_NAME)
									.text_color(on_surface)
									.truncate()
									.child(name),
							)
							.when(user.is_partner, |identity| {
								identity
									.child(verified_icon().size(px(14.)).text_color(scheme.primary))
							}),
					)
					.child(
						div()
							.type_style(typography::CARD_DETAIL)
							.text_color(scheme.on_surface_variant)
							.truncate()
							.child(login.clone()),
					),
			)
			.ripple(on_surface.alpha(0.1))
			.accessibility(|row| row.role(Role::Button).click_label("Open channel"))
			.on_click(move |_, window, cx| on_open(&login, window, cx))
	}
}
