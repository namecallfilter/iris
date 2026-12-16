//! A channel's round picture.

use gpui::native::ImageCachePolicy;
use gpui::prelude::*;
use gpui::{
	App, FontWeight, Pixels, SharedString, Window, div, linear_color_stop, linear_gradient, px,
	white,
};

use super::color_scheme;
use super::remote_image::{placeholder_background, remote_image};

const RING_WIDTH: Pixels = px(3.);

/// A channel's round picture, with a ring around it while the channel is live.
///
/// A channel without a picture, or whose picture does not load, has its initials in its place.
#[derive(Debug, IntoElement)]
#[must_use]
pub struct AvatarRing {
	size: Pixels,
	name: SharedString,
	image_url: Option<SharedString>,
	live: bool,
}

impl AvatarRing {
	/// The picture, `size` across with its ring, of the channel whose display name is `name`.
	pub fn new(name: impl Into<SharedString>, size: Pixels) -> Self {
		Self {
			size,
			name: name.into(),
			image_url: None,
			live: false,
		}
	}

	/// The address of the channel's picture, if it has one.
	pub fn image_url(mut self, image_url: Option<SharedString>) -> Self {
		self.image_url = image_url;
		self
	}

	/// Whether the channel is live, which the ring around the picture says.
	pub fn live(mut self, live: bool) -> Self {
		self.live = live;
		self
	}
}

impl RenderOnce for AvatarRing {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let Self { size, name, .. } = self;
		let fallback = move || {
			div()
				.flex()
				.items_center()
				.justify_center()
				.size_full()
				.bg(placeholder_background(&name))
				.text_color(white())
				.text_size(size * 0.28)
				.font_weight(FontWeight::BLACK)
				.child(initials(&name))
				.into_any_element()
		};
		div()
			.flex_none()
			.size(size)
			.rounded_full()
			.when(self.live, |ring| {
				ring.p(RING_WIDTH).bg(linear_gradient(
					135.,
					linear_color_stop(scheme.tertiary, 0.),
					linear_color_stop(scheme.primary, 1.),
				))
			})
			.child(
				div()
					.size_full()
					.rounded_full()
					.overflow_hidden()
					.child(remote_image(
						self.image_url,
						ImageCachePolicy::MemoryAndDisk,
						fallback,
					)),
			)
	}
}

/// The first letters of the first two words of `name`, or `CH` if it has none.
fn initials(name: &str) -> String {
	let letters = name.split_whitespace().take(2);
	let initials: String = letters
		.filter_map(|word| word.chars().next())
		.flat_map(char::to_uppercase)
		.collect();
	if initials.is_empty() {
		"CH".to_owned()
	} else {
		initials
	}
}
