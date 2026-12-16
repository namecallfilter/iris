use std::rc::Rc;

use gpui::components::TypeStyleExt;
use gpui::native::{Accessibility, AccessibleElement, RippleElement, Role};
use gpui::prelude::*;
use gpui::{App, Hsla, SharedString, Window, div, px};

use crate::api::FollowedChannel;
use crate::ui::{AvatarRing, color_scheme, radius, spacing, typography};

pub(super) type ChannelHandler = Rc<dyn Fn(&FollowedChannel, &mut Window, &mut App)>;

/// A followed channel that is not live. A tap on it opens the channel.
#[derive(IntoElement)]
pub(super) struct ChannelRow {
	pub channel: FollowedChannel,
	pub on_open: ChannelHandler,
}

impl RenderOnce for ChannelRow {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let Self { channel, on_open } = self;
		let on_surface = Hsla::from(scheme.on_surface);
		let user = &channel.user;
		let login = SharedString::from(&user.login);
		let name = if user.display_name.is_empty() {
			login.clone()
		} else {
			SharedString::from(&user.display_name)
		};
		let picture = user.profile_image_url.as_ref().map(SharedString::from);

		div()
			.id(SharedString::from(&user.id))
			.flex()
			.items_center()
			.gap(px(14.))
			.w_full()
			.p(spacing::SM)
			.rounded(radius::MD)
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
							.type_style(typography::CARD_NAME)
							.text_color(on_surface)
							.truncate()
							.child(name),
					)
					.child(
						div()
							.type_style(typography::CARD_DETAIL)
							.text_color(on_surface.alpha(0.58))
							.truncate()
							.child(login),
					),
			)
			.ripple(on_surface.alpha(0.1))
			.accessibility(|row| row.role(Role::Button).click_label("Open channel"))
			.on_click(move |_, window, cx| on_open(&channel, window, cx))
	}
}
