//! The card of a live stream in a list, and its placeholder.

use std::fmt;
use std::rc::Rc;
use std::time::SystemTime;

use gpui::android::{
	Accessibility, AccessibleElement, ImageCachePolicy, RippleElement, Role, TouchTargetElement,
};
use gpui::components::{RichTooltip, TooltipBox, TooltipState, TypeStyleExt};
use gpui::prelude::*;
use gpui::{
	App, Div, ElementId, Hsla, Pixels, SharedString, Stateful, Window, black, div, px, relative,
	white,
};

use super::StreamChannel;
use crate::ui::remote_image::{placeholder_background, remote_image, sized_url};
use crate::ui::viewers::{compact_count, live_dot};
use crate::ui::{AvatarRing, Skeleton, color_scheme, radius, spacing, typography, verified_icon};

const AVATAR: Pixels = px(28.);
const VERIFIED: Pixels = px(14.);
/// The space between the card's edge and its picture.
const INSET: Pixels = px(10.);

type ChannelHandler = Rc<dyn Fn(&StreamChannel, &mut Window, &mut App)>;

/// A live stream in a list, on a card of its own: a picture of it with its viewers, its channel,
/// title and category.
///
/// A tap on the picture of the stream opens the stream, one on the channel's picture, name or badge
/// the channel, and one on the category the category, for as many of them as the app gives a
/// handler. A tap on the title opens nothing, and a long press on it shows the whole title in a
/// tooltip that hides itself, or that another card's shows in its place.
#[derive(IntoElement)]
#[must_use]
pub struct StreamCard {
	channel: StreamChannel,
	show_category: bool,
	show_uptime: bool,
	on_open_stream: Option<ChannelHandler>,
	on_open_channel: Option<ChannelHandler>,
	on_open_category: Option<ChannelHandler>,
}

impl fmt::Debug for StreamCard {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("StreamCard")
			.field("channel", &self.channel)
			.field("show_category", &self.show_category)
			.field("show_uptime", &self.show_uptime)
			.finish_non_exhaustive()
	}
}

impl StreamCard {
	/// The card of `channel`'s stream.
	pub fn new(channel: StreamChannel) -> Self {
		Self {
			channel,
			show_category: true,
			show_uptime: false,
			on_open_stream: None,
			on_open_channel: None,
			on_open_category: None,
		}
	}

	/// Leaves the category out, as a list of one category's streams does, and gives the title a
	/// second line in its place.
	pub fn without_category(mut self) -> Self {
		self.show_category = false;
		self
	}

	/// Adds how long the stream has been live beside its category.
	pub fn with_uptime(mut self) -> Self {
		self.show_uptime = true;
		self
	}

	/// Called to open the stream.
	pub fn on_open_stream(
		mut self, handler: impl Fn(&StreamChannel, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_stream = Some(Rc::new(handler));
		self
	}

	/// Called to open the stream's channel.
	pub fn on_open_channel(
		mut self, handler: impl Fn(&StreamChannel, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_channel = Some(Rc::new(handler));
		self
	}

	/// Called to open the stream's category, if it has one.
	pub fn on_open_category(
		mut self, handler: impl Fn(&StreamChannel, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_category = Some(Rc::new(handler));
		self
	}
}

impl RenderOnce for StreamCard {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let channel = Rc::new(self.channel);
		let name = channel.name().clone();
		let on_surface = Hsla::from(scheme.on_surface);
		let on_surface_variant = Hsla::from(scheme.on_surface_variant);
		let ripple = on_surface.alpha(0.1);
		let on_open_category = self
			.on_open_category
			.filter(|_| !channel.category_id.is_empty());
		let category_color = if on_open_category.is_some() {
			scheme.primary.into()
		} else {
			on_surface_variant
		};
		let uptime = (channel.uptime(SystemTime::now())).filter(|_| self.show_uptime);

		let identity = div()
			.id("channel")
			.flex()
			.items_center()
			.max_w_full()
			.rounded(radius::XS)
			.child(
				div()
					.flex_none()
					.accessibility(Accessibility::hidden)
					.child(
						AvatarRing::new(name.clone(), AVATAR).image_url(channel.avatar_url.clone()),
					),
			)
			.child(
				div()
					.ml(spacing::SM)
					.min_w_0()
					.type_style(typography::CARD_NAME)
					.text_color(on_surface)
					.truncate()
					.child(name),
			)
			.when(channel.is_partner, |identity| {
				identity.child(
					verified_icon()
						.ml(px(5.))
						.size(VERIFIED)
						.text_color(scheme.primary),
				)
			});
		let title = title(&channel, self.show_category, on_surface_variant, window, cx);
		let category = div()
			.id("category")
			.max_w_full()
			.rounded(radius::XS)
			.type_style(typography::CARD_DETAIL)
			.text_color(category_color)
			.truncate()
			.child(or(&channel.category, "Live"));
		let category = opens(
			category,
			"Open category",
			&channel,
			on_open_category,
			ripple,
		)
		.touch_target(px(48.));
		let category = match uptime {
			None => category.into_any_element(),
			Some(uptime) => beside_uptime(category, uptime, on_surface_variant).into_any_element(),
		};

		let stream = opens(
			thumbnail(&channel),
			"Open stream",
			&channel,
			self.on_open_stream,
			ripple,
		);
		shell(channel.id.clone(), window, cx).child(stream).child(
			details()
				.child(
					opens(
						identity,
						"Open channel",
						&channel,
						self.on_open_channel,
						ripple,
					)
					.touch_target(px(48.)),
				)
				.child(title)
				.when(self.show_category, |details| details.child(category)),
		)
	}
}

/// The title of `channel`'s stream in `color`, on a line above its category if the card
/// `shows_category`, or on two lines in its place, which a long press shows whole in a tooltip that
/// hides itself.
fn title(
	channel: &StreamChannel, shows_category: bool, color: Hsla, window: &mut Window, cx: &mut App,
) -> TooltipBox {
	let title = or(&channel.title, "Live now");
	let shown = div()
		.type_style(typography::CARD_TITLE)
		.text_color(color)
		.child(title.clone());
	let shown = if shows_category {
		shown.truncate()
	} else {
		shown
			.min_h(typography::CARD_TITLE.line_height * 2.)
			.line_clamp(2)
			.text_ellipsis()
	};
	// A key alone would share the state with the other cards that the view shows.
	let tooltip = window.with_id(channel.id.clone(), |window| {
		window.use_keyed_state("title", cx, |_, _| {
			TooltipState::new(/* persistent= */ false)
		})
	});
	TooltipBox::new(&tooltip, RichTooltip::new().child(title))
		.max_w_full()
		.child(shown)
}

/// `category`, as wide as its name, with `uptime`, how long the stream has been live, at the end of
/// its line.
fn beside_uptime(category: impl IntoElement, uptime: String, color: Hsla) -> Div {
	div()
		.flex()
		.w_full()
		.gap(spacing::SM)
		.child(
			div()
				.flex()
				.items_start()
				.flex_1()
				.min_w_0()
				.child(category),
		)
		.child(
			div()
				.flex_none()
				.type_style(typography::CARD_DETAIL)
				.text_color(color)
				.accessibility(|text| text.label(format!("Live for {uptime}")))
				.child(uptime),
		)
}

/// The placeholder of a [`StreamCard`] while a list loads.
#[derive(Debug, Default, IntoElement)]
#[must_use]
pub struct StreamCardSkeleton {
	without_category: bool,
}

impl StreamCardSkeleton {
	/// The placeholder of a card.
	pub fn new() -> Self {
		Self::default()
	}

	/// Makes this the placeholder of a card [without a category](StreamCard::without_category).
	pub fn without_category(mut self) -> Self {
		self.without_category = true;
		self
	}
}

impl RenderOnce for StreamCardSkeleton {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let line = |height: f32| Skeleton::new().h(px(height)).rounded_full();
		let last_line = if self.without_category {
			line(14.).w(relative(0.92))
		} else {
			line(12.).w(px(104.))
		};
		shell("stream-skeleton", window, cx)
			.child(
				thumbnail_frame()
					.child(Skeleton::new().size_full())
					.child(viewers_place().child(line(19.).w(px(49.)))),
			)
			.child(
				details()
					.child(
						div()
							.flex()
							.items_center()
							.w_full()
							.child(Skeleton::new().flex_none().size(AVATAR).rounded_full())
							.child(line(16.).ml(spacing::SM).flex_1().max_w(px(116.))),
					)
					.child(line(14.).w(relative(0.92)))
					.child(last_line),
			)
	}
}

/// The card itself, which a stream and its placeholder fill alike: a tone apart from the screen
/// behind it, with no border.
fn shell(id: impl Into<ElementId>, window: &Window, cx: &App) -> Stateful<Div> {
	div()
		.id(id)
		.flex()
		.items_center()
		.gap(spacing::MD)
		.w_full()
		.pl(INSET)
		.pr(spacing::MD)
		.py(INSET)
		.rounded(radius::LG)
		.bg(color_scheme(window, cx).surface_container_low)
}

fn details() -> Div {
	div()
		.flex()
		.flex_col()
		.items_start()
		.flex_1()
		.min_w_0()
		.gap(spacing::XS)
}

fn thumbnail_frame() -> Div {
	div()
		.flex_none()
		.w(relative(1. / 3.))
		.min_w(px(116.))
		.max_w(px(124.))
		.aspect_ratio(16. / 9.)
}

fn viewers_place() -> Div {
	div().absolute().left(px(6.)).bottom(px(6.))
}

fn thumbnail(channel: &StreamChannel) -> Stateful<Div> {
	let url = channel.thumbnail_url.as_deref();
	let seed = channel.login.clone();
	let picture = remote_image(
		url.map(|url| sized_url(url, 320, 180).into()),
		ImageCachePolicy::Memory,
		move || {
			div()
				.size_full()
				.bg(placeholder_background(&seed))
				.into_any_element()
		},
	);
	let viewers = viewers_place()
		.flex()
		.items_center()
		.gap(spacing::XS)
		.px(px(6.))
		.py(px(3.))
		.rounded_full()
		.bg(black().alpha(0.6))
		.type_style(typography::BADGE)
		.text_color(white())
		.child(live_dot(px(7.)))
		.child(compact_count(channel.viewer_count));
	let label = format!("{}, {} viewers", channel.name(), channel.viewer_count);
	thumbnail_frame()
		.id("stream")
		.rounded(radius::SM)
		.accessibility(|stream| stream.label(label))
		.child(
			div()
				.size_full()
				.rounded(radius::SM)
				.overflow_hidden()
				.child(picture),
		)
		.child(viewers)
}

/// `element` with a click, which `label` describes and `ripple` shows, that gives `channel` to
/// `handler`, and not to what the element is in.
fn opens(
	element: Stateful<Div>, label: &'static str, channel: &Rc<StreamChannel>,
	handler: Option<ChannelHandler>, ripple: Hsla,
) -> Stateful<Div> {
	element.when_some(handler, |element, handler| {
		let channel = Rc::clone(channel);
		element
			.ripple(ripple)
			.accessibility(|element| element.role(Role::Button).click_label(label))
			.on_click(move |_, window, cx| {
				cx.stop_propagation();
				handler(&channel, window, cx);
			})
	})
}

fn or(text: &SharedString, fallback: &'static str) -> SharedString {
	if text.is_empty() {
		fallback.into()
	} else {
		text.clone()
	}
}
