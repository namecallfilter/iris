use std::rc::Rc;
use std::time::SystemTime;

use gpui::components::TypeStyleExt;
use gpui::native::{
	Accessibility, AccessibleElement, ImageCachePolicy, ImageElement, RippleElement, Role,
};
use gpui::prelude::*;
use gpui::{App, Div, Hsla, ObjectFit, SharedString, Window, black, div, img, px, relative, white};

use crate::ui::{
	AvatarRing, StreamChannel, color_scheme, compact_count, live_red, radius, spacing, typography,
};

pub(super) type LiveHandler = Rc<dyn Fn(&StreamChannel, &mut Window, &mut App)>;

/// A followed channel that is live, with how long it has been. A tap on it opens the stream.
#[derive(IntoElement)]
pub(super) struct LiveCard {
	pub channel: StreamChannel,
	pub on_open: LiveHandler,
}

impl RenderOnce for LiveCard {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let Self { channel, on_open } = self;
		let on_surface = Hsla::from(scheme.on_surface);
		let name = channel.name().clone();
		let uptime = (channel.started_at).map(|started| uptime(started, SystemTime::now()));

		let identity = div()
			.flex()
			.items_center()
			.gap(spacing::SM)
			.child(
				div()
					.flex_none()
					.accessibility(Accessibility::hidden)
					.child(
						AvatarRing::new(name.clone(), px(32.))
							.image_url(channel.avatar_url.clone())
							.live(true),
					),
			)
			.child(
				div()
					.min_w_0()
					.type_style(typography::CARD_NAME)
					.text_color(on_surface)
					.truncate()
					.child(name),
			);
		let title = div()
			.type_style(typography::CARD_TITLE)
			.text_color(on_surface.alpha(0.86))
			.truncate()
			.child(or(&channel.title, "Live now"));
		let stream = div()
			.flex()
			.gap(spacing::SM)
			.type_style(typography::CARD_DETAIL)
			.text_color(on_surface.alpha(0.58))
			.child(
				div()
					.flex_1()
					.min_w_0()
					.truncate()
					.child(or(&channel.category, "Live")),
			)
			.children(uptime.map(|uptime| {
				div()
					.flex_none()
					.accessibility(|text| text.label(format!("Live for {uptime}")))
					.child(uptime)
			}));

		div()
			.id(channel.id.clone())
			.flex()
			.items_center()
			.gap(spacing::MD)
			.w_full()
			.min_h(px(86.))
			.px(spacing::SM)
			.py(px(6.))
			.rounded(px(12.))
			.border_1()
			.border_color(scheme.outline_variant.alpha(0.24))
			.bg(scheme.surface)
			.child(thumbnail(&channel).bg(scheme.surface_container_highest))
			.child(
				div()
					.flex()
					.flex_col()
					.flex_1()
					.min_w_0()
					.gap(px(6.))
					.child(identity)
					.child(title)
					.child(stream),
			)
			.ripple(on_surface.alpha(0.1))
			.accessibility(|card| card.role(Role::Button).click_label("Open stream"))
			.on_click(move |_, window, cx| on_open(&channel, window, cx))
	}
}

fn thumbnail(channel: &StreamChannel) -> Div {
	let viewers = channel.viewer_count;
	let picture = channel.thumbnail_url.as_ref().map(|url| {
		let url = url.replace("{width}", "320").replace("{height}", "180");
		img(url)
			.size_full()
			.cache_policy(ImageCachePolicy::Memory)
			.object_fit(ObjectFit::Cover)
	});
	div()
		.flex_none()
		.w(relative(1. / 3.))
		.min_w(px(116.))
		.max_w(px(124.))
		.aspect_ratio(16. / 9.)
		.rounded(radius::SM)
		.overflow_hidden()
		.children(picture)
		.child(
			div()
				.absolute()
				.left(px(6.))
				.bottom(px(3.))
				.flex()
				.items_center()
				.gap(spacing::XS)
				.px(px(6.))
				.py(px(3.))
				.rounded_full()
				.bg(black().alpha(0.52))
				.type_style(typography::BADGE)
				.text_color(white())
				.child(div().flex_none().size(px(7.)).rounded_full().bg(live_red()))
				.child(
					div()
						.accessibility(|text| text.label(format!("{viewers} viewers")))
						.child(compact_count(viewers)),
				),
		)
}

fn or(text: &SharedString, fallback: &'static str) -> SharedString {
	if text.is_empty() {
		fallback.into()
	} else {
		text.clone()
	}
}

/// How long a stream that began at `started` has been live at `now`, which is no time at all if
/// the phone's clock is behind Twitch's.
fn uptime(started: SystemTime, now: SystemTime) -> String {
	let minutes = now.duration_since(started).unwrap_or_default().as_secs() / 60;
	match (minutes / 60, minutes % 60) {
		(0, minutes) => format!("{minutes}m"),
		(hours, minutes) => format!("{hours}h {minutes}m"),
	}
}

#[cfg(test)]
mod tests {
	use std::time::{Duration, SystemTime};

	use super::uptime;

	#[test]
	fn uptime_is_in_hours_and_minutes() {
		let started = SystemTime::UNIX_EPOCH + Duration::from_hours(1);
		for (seconds, shown) in [
			(0, "0m"),
			(59 * 60 + 59, "59m"),
			(60 * 60, "1h 0m"),
			(26 * 60 * 60 + 5 * 60, "26h 5m"),
		] {
			assert_eq!(
				uptime(started, started + Duration::from_secs(seconds)),
				shown
			);
		}
		assert_eq!(uptime(started, SystemTime::UNIX_EPOCH), "0m");
	}
}
