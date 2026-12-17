//! Who a channel is, at the top of its page.

use gpui::components::{Theme, TypeStyleExt};
use gpui::material_symbols::STAR;
use gpui::native::{Accessibility, AccessibleElement};
use gpui::prelude::*;
use gpui::{App, Div, FontWeight, Hsla, Pixels, ReadGlobal, SharedString, Window, div, px};

use crate::api::{Channel, User};
use crate::ui::{
	AvatarRing, Skeleton, color_scheme, compact_count, live_red, radius, spacing, typography,
	verified_icon,
};

const AVATAR: Pixels = px(70.);

/// `channel` without its stream and videos, over `follow_button`. Says whether the user
/// `is_subscribed` if that is known.
pub fn channel_header(
	channel: &Channel, is_subscribed: Option<bool>, follow_button: impl IntoElement,
	window: &Window, cx: &App,
) -> Div {
	let scheme = color_scheme(window, cx);
	let on_surface = Hsla::from(scheme.on_surface);
	let description = nonblank(channel.description.as_ref()).map(|description| {
		div()
			.type_style(Theme::global(cx).typography.body_large)
			.text_color(on_surface.alpha(0.78))
			.child(description)
	});
	let fact = |text: SharedString| {
		div()
			.type_style(typography::STATUS)
			.text_color(on_surface)
			.child(text)
	};
	let followers = channel
		.followers_count
		.map(|followers| fact(format!("{} followers", compact_count(followers)).into()));
	let subscription = is_subscribed.map(|is_subscribed| {
		if is_subscribed {
			div()
				.flex()
				.items_center()
				.gap(spacing::XS)
				.child(STAR.filled().size(px(18.)).text_color(scheme.primary))
				.child(fact("Subscribed".into()).text_color(scheme.primary))
		} else {
			fact("Not subscribed".into()).text_color(on_surface.alpha(0.58))
		}
	});
	panel(window, cx)
		.child(identity(channel, window, cx))
		.children(description)
		.child(
			div()
				.flex()
				.flex_wrap()
				.gap_x(spacing::LG)
				.gap_y(spacing::XS)
				.children(followers)
				.children(subscription),
		)
		.child(div().flex().child(follow_button))
}

/// The channel's picture, name and whether it is live.
fn identity(channel: &Channel, window: &Window, cx: &App) -> Div {
	let scheme = color_scheme(window, cx);
	let on_surface = Hsla::from(scheme.on_surface);
	let name = name(&channel.user);
	let is_live = channel.stream.is_some();
	let (status, status_color) = if is_live {
		("Live now", live_red().into())
	} else {
		("Offline", on_surface.alpha(0.58))
	};
	// The card of the stream has the title while the channel is live.
	let offline_title = nonblank(channel.title.as_ref()).filter(|_| !is_live);
	let badge = channel.user.is_partner.then(|| {
		div()
			.flex_none()
			.accessibility(|badge| badge.label("Verified"))
			.child(
				verified_icon()
					.size(px(18.))
					.text_color(scheme.primary.alpha(0.72)),
			)
	});
	let name_line = div()
		.flex()
		.items_center()
		.gap(px(6.))
		.child(
			div()
				.min_w_0()
				.type_style(Theme::global(cx).typography.title_large)
				.font_weight(FontWeight::BLACK)
				.text_color(on_surface)
				.truncate()
				.child(name.clone()),
		)
		.children(badge);
	let avatar = AvatarRing::new(name, AVATAR)
		.image_url(channel.user.profile_image_url.clone().map(Into::into))
		.live(is_live);
	div()
		.flex()
		.items_center()
		.gap(spacing::MD)
		.child(
			div()
				.flex_none()
				.accessibility(Accessibility::hidden)
				.child(avatar),
		)
		.child(
			div()
				.flex()
				.flex_col()
				.flex_1()
				.min_w_0()
				.gap(spacing::XS)
				.child(name_line)
				.child(
					div()
						.type_style(typography::STATUS)
						.text_color(status_color)
						.child(status),
				)
				.children(offline_title.map(|title| {
					div()
						.type_style(typography::CARD_TITLE)
						.text_color(on_surface.alpha(0.58))
						.line_clamp(2)
						.text_ellipsis()
						.child(title)
				})),
		)
}

/// The placeholder of a [`channel_header`] while the channel loads.
pub fn channel_header_skeleton(window: &Window, cx: &App) -> Div {
	panel(window, cx)
		.child(
			div()
				.flex()
				.items_center()
				.gap(spacing::MD)
				.child(Skeleton::new().flex_none().size(AVATAR).rounded_full())
				.child(
					div()
						.flex()
						.flex_col()
						.gap(spacing::SM)
						.child(Skeleton::new().w(px(132.)).h(px(20.)))
						.child(Skeleton::new().w(px(72.)).h(px(14.))),
				),
		)
		.child(Skeleton::new().w(px(220.)).h(px(16.)))
		.child(Skeleton::new().w(px(104.)).h(px(14.)))
		.child(follow_button_skeleton())
}

/// The placeholder of the button of a [`channel_header`], which takes as much room.
pub fn follow_button_skeleton() -> Skeleton {
	Skeleton::new()
		.w(px(132.))
		.h(px(40.))
		.my(spacing::XS)
		.rounded_full()
}

fn panel(window: &Window, cx: &App) -> Div {
	let scheme = color_scheme(window, cx);
	div()
		.flex()
		.flex_col()
		.gap(spacing::MD)
		.p(spacing::LG)
		.rounded(radius::LG)
		.border_1()
		.border_color(scheme.outline_variant.alpha(0.42))
		.bg(scheme.surface)
}

/// The name to show for `user`: their display name, or else their login.
pub fn name(user: &User) -> SharedString {
	let name = if user.display_name.is_empty() {
		&user.login
	} else {
		&user.display_name
	};
	name.clone().into()
}

fn nonblank(text: Option<&String>) -> Option<String> {
	text.filter(|text| !text.trim().is_empty()).cloned()
}
