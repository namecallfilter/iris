//! Who a channel is, at the top of its page.

use std::rc::Rc;

use gpui::android::{Accessibility, AccessibleElement, RippleElement, Role, TouchTargetElement};
use gpui::components::{RichTooltip, Theme, TooltipBox, TooltipState, TypeStyleExt};
use gpui::material_symbols::STAR;
use gpui::prelude::*;
use gpui::{App, Div, FontWeight, Hsla, Pixels, ReadGlobal, SharedString, Window, div, px};

use crate::api::{Channel, Stream, User};
use crate::ui::{
	AvatarRing, Skeleton, StreamChannel, color_scheme, compact_count, radius, spacing, typography,
	verified_icon,
};

const AVATAR: Pixels = px(72.);

/// What opens the category of a channel's stream.
pub type CategoryHandler = Rc<dyn Fn(&StreamChannel, &mut Window, &mut App)>;

/// `channel` without its stream and videos, over `follow_button` if there is one. Says whether the
/// user `is_subscribed` if that is known. A tap on the category of its stream gives the stream to
/// `on_open_category`, if there is one.
pub fn channel_header(
	channel: &Channel, is_subscribed: Option<bool>, follow_button: Option<impl IntoElement>,
	on_open_category: Option<CategoryHandler>, window: &Window, cx: &App,
) -> Div {
	let scheme = color_scheme(window, cx);
	let type_scale = &Theme::global(cx).typography;
	let description = nonblank(channel.description.as_ref()).map(|description| {
		div()
			.type_style(type_scale.body_large)
			.text_color(scheme.on_surface_variant)
			.child(description)
	});
	let followers = channel.followers_count.map(|followers| {
		div()
			.type_style(type_scale.title_small)
			.font_weight(FontWeight::EXTRA_BOLD)
			.text_color(scheme.on_surface)
			.child(format!("{} followers", compact_count(followers)))
	});
	let subscription = is_subscribed.map(|is_subscribed| subscription(is_subscribed, window, cx));
	panel(window, cx)
		.child(identity(channel, on_open_category, window, cx))
		.children(description)
		.child(
			div()
				.flex()
				.flex_wrap()
				.items_center()
				.gap_x(spacing::MD)
				.gap_y(spacing::SM)
				.children(followers)
				.children(subscription),
		)
		.children(follow_button.map(|button| div().flex().child(button)))
}

/// The channel's picture, with a badge over it while it is live, its name, and what it streams.
fn identity(
	channel: &Channel, on_open_category: Option<CategoryHandler>, window: &Window, cx: &App,
) -> Div {
	let scheme = color_scheme(window, cx);
	let name = name(&channel.user);
	let badge = channel.user.is_partner.then(|| {
		div()
			.flex_none()
			.accessibility(|badge| badge.label("Verified"))
			.child(verified_icon().size(px(20.)).text_color(scheme.primary))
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
				.text_color(scheme.on_surface)
				.truncate()
				.child(name.clone()),
		)
		.children(badge);
	let avatar = AvatarRing::new(name, AVATAR)
		.image_url(channel.user.profile_image_url.clone().map(Into::into))
		.live_badge(channel.stream.is_some());
	let status = match &channel.stream {
		Some(stream) => live_status(stream, on_open_category, window, cx),
		None => offline_status(channel, window, cx),
	};
	div()
		.flex()
		.items_center()
		.gap(spacing::LG)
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
				.child(status),
		)
}

/// What `stream` is in, which a tap gives to `on_open_category` if there is one, and how many
/// watch it, as in "Chess with 1.2K viewers".
fn live_status(
	stream: &Stream, on_open_category: Option<CategoryHandler>, window: &Window, cx: &App,
) -> Div {
	let scheme = color_scheme(window, cx);
	let viewers = stream.viewers_count.map(|count| {
		let noun = if count == 1 { "viewer" } else { "viewers" };
		let viewers = format!("{} {noun}", compact_count(count));
		if stream.game.is_some() {
			format!("with {viewers}")
		} else {
			viewers
		}
	});
	let category = stream.game.as_ref().map(|game| {
		let category = div()
			.id("live-category")
			.rounded(radius::XS)
			.child(status_text(game.name.clone(), window, cx).text_color(scheme.primary));
		match on_open_category {
			Some(open) => {
				let channel = StreamChannel::from(stream);
				category
					.touch_target(px(48.))
					.ripple(Hsla::from(scheme.on_surface).alpha(0.1))
					.accessibility(|category| {
						category.role(Role::Button).click_label("Open category")
					})
					.on_click(move |_, window, cx| open(&channel, window, cx))
			}
			None => category,
		}
	});
	div()
		.flex()
		.flex_wrap()
		.gap_x(spacing::XS)
		.children(category)
		.children(viewers.map(|viewers| status_text(viewers, window, cx)))
}

/// That the channel is offline, and the title of its last stream, which a long press shows whole.
fn offline_status(channel: &Channel, window: &Window, cx: &App) -> Div {
	let title = nonblank(channel.title.as_ref()).map(|title| OfflineTitle {
		title: title.into(),
		color: color_scheme(window, cx).on_surface_variant.into(),
	});
	div()
		.flex()
		.flex_col()
		.gap(spacing::XS)
		.child(status_text("Offline", window, cx))
		.children(title)
}

/// The title of the last stream of a channel that is offline, in `color` on up to two lines, which
/// a long press shows whole in a tooltip that hides itself.
#[derive(IntoElement)]
struct OfflineTitle {
	title: SharedString,
	color: Hsla,
}

impl RenderOnce for OfflineTitle {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let tooltip = window.use_keyed_state("offline-title", cx, |_, _| {
			TooltipState::new(/* persistent= */ false)
		});
		let shown = div()
			.type_style(typography::CARD_TITLE)
			.text_color(self.color)
			.line_clamp(2)
			.text_ellipsis()
			.child(self.title.clone());
		TooltipBox::new(&tooltip, RichTooltip::new().child(self.title))
			.max_w_full()
			.child(shown)
	}
}

fn status_text(text: impl Into<SharedString>, window: &Window, cx: &App) -> Div {
	div()
		.type_style(typography::STATUS)
		.font_weight(FontWeight::BOLD)
		.text_color(color_scheme(window, cx).on_surface_variant)
		.child(text.into())
}

/// A pill that says whether the user is subscribed to the channel.
fn subscription(is_subscribed: bool, window: &Window, cx: &App) -> Div {
	let scheme = color_scheme(window, cx);
	let (label, container, content) = if is_subscribed {
		(
			"Subscribed",
			scheme.secondary_container,
			scheme.on_secondary_container,
		)
	} else {
		(
			"Not subscribed",
			scheme.surface_container_high,
			scheme.on_surface_variant,
		)
	};
	div()
		.flex()
		.items_center()
		.gap(spacing::XS)
		.px(spacing::MD)
		.py(px(6.))
		.rounded(radius::PILL)
		.bg(container)
		.type_style(Theme::global(cx).typography.label_large)
		.text_color(content)
		.when(is_subscribed, |pill| {
			pill.child(STAR.svg_filled().size(px(18.)).text_color(content))
		})
		.child(label)
}

/// The placeholder of a [`channel_header`] while the channel loads.
pub fn channel_header_skeleton(window: &Window, cx: &App) -> Div {
	let line = |width: f32, height: f32| Skeleton::new().w(px(width)).h(px(height)).rounded_full();
	panel(window, cx)
		.child(
			div()
				.flex()
				.items_center()
				.gap(spacing::LG)
				.child(Skeleton::new().flex_none().size(AVATAR).rounded_full())
				.child(
					div()
						.flex()
						.flex_col()
						.gap(spacing::SM)
						.child(line(132., 22.))
						.child(line(168., 14.)),
				),
		)
		.child(line(220., 16.))
		.child(line(104., 16.))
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

/// The card that the header is on: a tone apart from the page behind it, with no border.
fn panel(window: &Window, cx: &App) -> Div {
	div()
		.flex()
		.flex_col()
		.gap(spacing::LG)
		.p(spacing::XL)
		.rounded(radius::XL)
		.bg(color_scheme(window, cx).surface_container_low)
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
