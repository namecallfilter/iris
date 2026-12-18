//! The rows of what a search finds, and their placeholders.

use std::rc::Rc;

use gpui::android::{
	Accessibility, AccessibleElement, ImageCachePolicy, RippleElement, Role, TouchTargetElement,
};
use gpui::components::TypeStyleExt;
use gpui::prelude::*;
use gpui::{App, Div, Pixels, Window, div, px, relative};

use super::BrowseCallbacks;
use super::mappers::FoundChannel;
use crate::ui::{
	AvatarRing, BrowseCategory, Skeleton, StreamChannel, color_scheme, compact_count, live_dot,
	radius, remote_image, sized_url, spacing, typography, verified_icon,
};

const AVATAR: Pixels = px(48.);
const BOX_ART_WIDTH: Pixels = px(88.);

/// A channel that a search found, as a row of a [`SegmentedGroup`](crate::ui::SegmentedGroup). A
/// tap on it opens its stream if it is live, one on its picture the channel, and one on what it
/// streams the category.
#[derive(IntoElement)]
pub(super) struct ChannelRow {
	found: FoundChannel,
	callbacks: BrowseCallbacks,
}

impl ChannelRow {
	pub fn new(found: FoundChannel, callbacks: BrowseCallbacks) -> Self {
		Self { found, callbacks }
	}
}

impl RenderOnce for ChannelRow {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let on_surface = color_scheme(window, cx).on_surface;
		let row = Rc::new(self);
		let FoundChannel { channel, is_live } = &row.found;
		let label = if *is_live {
			"Open stream"
		} else {
			"Open channel"
		};
		channel_shell()
			.id(channel.id.clone())
			.ripple(on_surface.alpha(0.1))
			.accessibility(|row| row.role(Role::Button).click_label(label))
			.child(avatar(&row))
			.child(
				details()
					.child(name(channel, window, cx))
					.child(status(&row, window, cx)),
			)
			.on_click(move |_, window, cx| {
				let FoundChannel { channel, is_live } = &row.found;
				if *is_live {
					(row.callbacks.on_open_live_stream)(channel, window, cx);
				} else {
					(row.callbacks.on_open_channel)(&channel.login, window, cx);
				}
			})
	}
}

/// The channel's picture, with the ring of a channel that is live, which opens the channel.
fn avatar(row: &Rc<ChannelRow>) -> impl IntoElement + use<> {
	let FoundChannel { channel, is_live } = &row.found;
	let name = channel.name();
	let picture = AvatarRing::new(name.clone(), AVATAR)
		.image_url(channel.avatar_url.clone())
		.live(*is_live);
	let row = Rc::clone(row);
	div()
		.id("channel")
		.flex_none()
		.touch_target(px(48.))
		.accessibility(|avatar| avatar.role(Role::Button).label(format!("{name}'s channel")))
		.on_click(move |_, window, cx| {
			cx.stop_propagation();
			(row.callbacks.on_open_channel)(&row.found.channel.login, window, cx);
		})
		.child(div().accessibility(Accessibility::hidden).child(picture))
}

fn name(channel: &StreamChannel, window: &Window, cx: &App) -> Div {
	let scheme = color_scheme(window, cx);
	let verified = channel
		.is_partner
		.then(|| verified_icon().size(px(16.)).text_color(scheme.primary));
	line()
		.child(
			div()
				.min_w_0()
				.type_style(typography::CARD_NAME)
				.text_color(scheme.on_surface)
				.truncate()
				.child(channel.name().clone()),
		)
		.children(verified)
}

/// Whether the channel is live, and the category it streams in, which opens the category.
fn status(row: &Rc<ChannelRow>, window: &Window, cx: &App) -> Div {
	let scheme = color_scheme(window, cx);
	let FoundChannel { channel, is_live } = &row.found;
	let text = match (channel.category.is_empty(), is_live) {
		(false, _) => channel.category.clone(),
		(true, true) => "Live now".into(),
		(true, false) => "Offline".into(),
	};
	let status = div()
		.id("category")
		.min_w_0()
		.type_style(typography::CARD_DETAIL)
		.truncate()
		.child(text);
	let status = if channel.category_id.is_empty() {
		status.text_color(scheme.on_surface_variant)
	} else {
		let row = Rc::clone(row);
		status
			.text_color(scheme.primary)
			.touch_target(px(48.))
			.accessibility(|status| status.role(Role::Button).click_label("Open category"))
			.on_click(move |_, window, cx| {
				cx.stop_propagation();
				row.callbacks
					.open_category_of(&row.found.channel, window, cx);
			})
	};
	line()
		.children(is_live.then(|| live_dot(px(8.))))
		.child(status)
}

fn line() -> Div {
	div().flex().items_center().gap(px(6.))
}

/// A category that a search found: its box art, its name and how many watch it.
#[derive(IntoElement)]
pub(super) struct CategoryRow {
	category: BrowseCategory,
	callbacks: BrowseCallbacks,
}

impl CategoryRow {
	pub fn new(category: BrowseCategory, callbacks: BrowseCallbacks) -> Self {
		Self {
			category,
			callbacks,
		}
	}
}

impl RenderOnce for CategoryRow {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let Self {
			category,
			callbacks,
		} = self;
		let box_art = category.box_art_url.as_deref();
		let box_art = remote_image(
			box_art.map(|url| sized_url(url, 300, 400).into()),
			ImageCachePolicy::MemoryAndDisk,
			|| div().into_any_element(),
		);
		let viewers = category.viewer_count;
		category_shell()
			.id(category.id.clone())
			.rounded(radius::MD)
			.ripple(scheme.on_surface.alpha(0.1))
			.accessibility(|row| row.role(Role::Button).click_label("Open category"))
			.child(
				art_frame()
					.bg(scheme.surface_container_highest)
					.accessibility(Accessibility::hidden)
					.child(box_art),
			)
			.child(
				details()
					.gap(spacing::XS)
					.child(
						div()
							.type_style(typography::CARD_NAME)
							.text_color(scheme.on_surface)
							.line_clamp(2)
							.text_ellipsis()
							.child(category.name.clone()),
					)
					.when(viewers > 0, |details| {
						details.child(
							line().child(live_dot(px(8.))).child(
								div()
									.type_style(typography::CARD_DETAIL)
									.text_color(scheme.on_surface_variant)
									.accessibility(|count| {
										count.label(format!("{viewers} viewers"))
									})
									.child(compact_count(viewers)),
							),
						)
					}),
			)
			.on_click(move |_, window, cx| {
				(callbacks.on_open_category)(&category, window, cx);
			})
	}
}

/// The placeholder of a [`ChannelRow`].
pub(super) fn channel_skeleton() -> Div {
	channel_shell()
		.child(Skeleton::new().flex_none().size(AVATAR).rounded_full())
		.child(
			details()
				.gap(spacing::SM)
				.child(Skeleton::new().w(relative(0.5)).h(px(16.)).rounded_full())
				.child(Skeleton::new().w(relative(0.35)).h(px(12.)).rounded_full()),
		)
}

/// The placeholder of a [`CategoryRow`].
pub(super) fn category_skeleton() -> Div {
	category_shell()
		.child(art_frame().child(Skeleton::new().size_full()))
		.child(
			details()
				.gap(spacing::SM)
				.child(Skeleton::new().w(relative(0.6)).h(px(16.)).rounded_full())
				.child(Skeleton::new().w(px(56.)).h(px(12.)).rounded_full()),
		)
}

fn channel_shell() -> Div {
	div()
		.flex()
		.items_center()
		.gap(spacing::LG)
		.px(spacing::LG)
		.py(spacing::MD)
}

fn category_shell() -> Div {
	div().flex().items_center().gap(spacing::LG).py(spacing::SM)
}

fn art_frame() -> Div {
	div()
		.flex_none()
		.w(BOX_ART_WIDTH)
		.aspect_ratio(3. / 4.)
		.rounded(radius::SM)
		.overflow_hidden()
}

fn details() -> Div {
	div().flex().flex_col().flex_1().min_w_0()
}
