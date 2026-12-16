//! The rows of what a search finds, and their placeholders.

use std::rc::Rc;

use gpui::components::{Theme, TypeStyleExt};
use gpui::native::{
	Accessibility, AccessibleElement, ImageCachePolicy, ImageElement, RippleElement, Role,
	TouchTargetElement,
};
use gpui::prelude::*;
use gpui::{
	App, Div, ObjectFit, Pixels, ReadGlobal, SharedString, Window, div, img, px, relative, svg,
};

use super::BrowseCallbacks;
use super::mappers::FoundChannel;
use crate::ui::{
	AvatarRing, BrowseCategory, Skeleton, StreamChannel, color_scheme, live_red, radius, spacing,
};

const AVATAR: Pixels = px(42.);
const BOX_ART_WIDTH: Pixels = px(96.);

/// A channel that a search found. A tap on it opens its stream if it is live, one on its picture
/// the channel, and one on what it streams the category.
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
		div()
			.id(channel.id.clone())
			.flex()
			.items_center()
			.gap(spacing::LG)
			.py(spacing::SM)
			.rounded(radius::SM)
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

/// The channel's picture, which opens the channel.
fn avatar(row: &Rc<ChannelRow>) -> impl IntoElement + use<> {
	let FoundChannel { channel, is_live } = &row.found;
	let name = channel.name().clone();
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
	let verified = channel.is_partner.then(|| {
		svg()
			.data(include_bytes!("../ui/icons/verified.svg"))
			.flex_none()
			.size(px(14.))
			.text_color(scheme.primary.alpha(0.7))
	});
	line()
		.child(
			div()
				.min_w_0()
				.type_style(Theme::global(cx).typography.title_medium)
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
		.type_style(Theme::global(cx).typography.body_medium)
		.truncate()
		.child(text);
	let status = if channel.category_id.is_empty() {
		status.text_color(scheme.on_surface.alpha(0.58))
	} else {
		let row = Rc::clone(row);
		status
			.text_color(scheme.primary)
			.touch_target(px(32.))
			.accessibility(|status| status.role(Role::Button).click_label("Open category"))
			.on_click(move |_, window, cx| {
				cx.stop_propagation();
				row.callbacks
					.open_category_of(&row.found.channel, window, cx);
			})
	};
	let live = is_live.then(|| div().flex_none().size(px(8.)).rounded_full().bg(live_red()));
	line().children(live).child(status)
}

fn line() -> Div {
	div().flex().items_center().gap(px(5.))
}

/// A category that a search found.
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
		div()
			.id(category.id.clone())
			.flex()
			.items_center()
			.gap(spacing::MD)
			.py(spacing::SM)
			.rounded(radius::SM)
			.ripple(scheme.on_surface.alpha(0.1))
			.accessibility(|row| row.role(Role::Button).click_label("Open category"))
			.child(
				art_frame()
					.overflow_hidden()
					.bg(scheme.surface_container_highest)
					.accessibility(Accessibility::hidden)
					.children(category.box_art_url.as_deref().map(box_art)),
			)
			.child(
				div()
					.flex_1()
					.min_w_0()
					.type_style(Theme::global(cx).typography.title_medium)
					.text_color(scheme.on_surface)
					.line_clamp(2)
					.text_ellipsis()
					.child(category.name.clone()),
			)
			.on_click(move |_, window, cx| {
				(callbacks.on_open_category)(&category, window, cx);
			})
	}
}

/// The picture of a category at `url`, which has `{width}` and `{height}` in place of the size.
fn box_art(url: &str) -> impl IntoElement + use<> {
	let url = url.replace("{width}", "300").replace("{height}", "400");
	img(SharedString::from(url))
		.size_full()
		.cache_policy(ImageCachePolicy::MemoryAndDisk)
		.object_fit(ObjectFit::Cover)
		.with_loading(|| Skeleton::new().size_full().into_any_element())
}

/// The placeholder of a [`ChannelRow`].
pub(super) fn channel_skeleton() -> Div {
	div()
		.flex()
		.items_center()
		.gap(spacing::LG)
		.py(spacing::SM)
		.child(Skeleton::new().flex_none().size(AVATAR).rounded_full())
		.child(
			details()
				.gap(spacing::SM)
				.child(Skeleton::new().w(relative(0.5)).h(px(16.)))
				.child(Skeleton::new().w(relative(0.35)).h(px(12.))),
		)
}

/// The placeholder of a [`CategoryRow`].
pub(super) fn category_skeleton() -> Div {
	div()
		.flex()
		.items_center()
		.gap(spacing::MD)
		.py(spacing::SM)
		.child(art_frame().child(Skeleton::new().size_full()))
		.child(Skeleton::new().w(relative(0.5)).h(px(16.)))
}

fn art_frame() -> Div {
	div()
		.flex_none()
		.w(BOX_ART_WIDTH)
		.aspect_ratio(3. / 4.)
		.rounded(radius::SM)
}

fn details() -> Div {
	div().flex().flex_col().flex_1().min_w_0()
}
