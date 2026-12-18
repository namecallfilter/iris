//! A past broadcast in a channel's list, and its placeholder.

use gpui::android::ImageCachePolicy;
use gpui::components::TypeStyleExt;
use gpui::material_symbols::PLAY_ARROW;
use gpui::prelude::*;
use gpui::{App, Div, Hsla, Pixels, SharedString, Stateful, Window, black, div, px, white};
use jiff::Timestamp;

use crate::api::Video;
use crate::ui::{Skeleton, color_scheme, compact_count, radius, remote_image, spacing, typography};

const THUMBNAIL_WIDTH: Pixels = px(148.);

/// `video` with its length, title, age at `now`, category and views.
pub fn video_card(video: &Video, now: Timestamp, window: &Window, cx: &App) -> Stateful<Div> {
	let scheme = color_scheme(window, cx);
	let muted = Hsla::from(scheme.on_surface_variant);
	let title = video.title.as_deref().filter(|title| !title.is_empty());
	let published = video.published_at.or(video.created_at);
	let detail = |text: SharedString| {
		div()
			.type_style(typography::CARD_DETAIL)
			.text_color(muted)
			.child(text)
	};
	let age = published.map(|published| detail(age(published, now).into()));
	let category = (video.game.as_ref())
		.map(|game| detail(game.name.clone().into()).text_color(scheme.primary));
	let separator = (age.is_some() && category.is_some()).then(|| detail("·".into()));
	let about = (age.is_some() || category.is_some()).then(|| {
		div()
			.flex()
			.flex_wrap()
			.gap_x(spacing::XS)
			.children(age)
			.children(separator)
			.children(category)
	});
	let views = video
		.view_count
		.map(|views| detail(format!("{} views", compact_count(views)).into()));
	shell()
		.id(video.id.clone())
		.rounded(radius::SM)
		.child(thumbnail(
			video,
			muted,
			scheme.surface_container_highest.into(),
		))
		.child(
			details()
				.child(
					div()
						.type_style(typography::CARD_NAME)
						.text_color(scheme.on_surface)
						.line_clamp(2)
						.text_ellipsis()
						.child(title.unwrap_or("Untitled broadcast").to_owned()),
				)
				.children(about)
				.children(views),
		)
}

/// The placeholder of a [`video_card`] while the list loads.
pub fn video_card_skeleton() -> Div {
	let line = |height: f32| Skeleton::new().h(px(height)).rounded_full();
	shell()
		.child(thumbnail_frame().child(Skeleton::new().size_full()))
		.child(
			details()
				.child(line(16.).w_full())
				.child(line(13.).w(px(120.)))
				.child(line(13.).w(px(72.))),
		)
}

fn shell() -> Div {
	div().flex().gap(spacing::MD).w_full()
}

fn details() -> Div {
	div().flex().flex_col().flex_1().min_w_0().gap(spacing::XS)
}

fn thumbnail_frame() -> Div {
	div()
		.relative()
		.flex_none()
		.w(THUMBNAIL_WIDTH)
		.aspect_ratio(16. / 9.)
		.rounded(radius::SM)
		.overflow_hidden()
}

/// The video's picture with its length over it, or an icon on `container` in `muted` while it has
/// none.
fn thumbnail(video: &Video, muted: Hsla, container: Hsla) -> Div {
	let missing = move || {
		div()
			.flex()
			.items_center()
			.justify_center()
			.size_full()
			.bg(container)
			.child(PLAY_ARROW.svg().size(px(30.)).text_color(muted))
			.into_any_element()
	};
	thumbnail_frame()
		.child(remote_image(
			Some(video.preview_thumbnail_url.clone().into()),
			ImageCachePolicy::Memory,
			missing,
		))
		.when_some(video.length_seconds, |thumbnail, seconds| {
			thumbnail.child(
				div()
					.absolute()
					.left(px(6.))
					.bottom(px(6.))
					.px(px(6.))
					.py(px(3.))
					.rounded_full()
					.bg(black().alpha(0.6))
					.type_style(typography::BADGE)
					.text_color(white())
					.child(length(seconds)),
			)
		})
}

/// `seconds` as a player shows them, as in `1:02:03` and `4:05`.
fn length(seconds: u64) -> String {
	let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
	if hours > 0 {
		format!("{hours}:{minutes:02}:{seconds:02}")
	} else {
		format!("{minutes}:{seconds:02}")
	}
}

/// How long before `now` something was `published`, in its largest whole unit.
fn age(published: Timestamp, now: Timestamp) -> String {
	let minutes = now.duration_since(published).as_mins();
	let (count, unit) = match minutes {
		..1 => return "just now".to_owned(),
		1..60 => (minutes, "minute"),
		60..1_440 => (minutes / 60, "hour"),
		1_440..43_200 => (minutes / 1_440, "day"),
		43_200..525_600 => (minutes / 43_200, "month"),
		525_600.. => (minutes / 525_600, "year"),
	};
	let plural = if count == 1 { "" } else { "s" };
	format!("{count} {unit}{plural} ago")
}

#[cfg(test)]
mod tests {
	use jiff::{SignedDuration, Timestamp};

	use super::{age, length};

	#[test]
	fn a_length_has_hours_only_if_it_lasts_one() {
		for (seconds, shown) in [
			(0, "0:00"),
			(65, "1:05"),
			(3_599, "59:59"),
			(3_723, "1:02:03"),
			(172_800, "48:00:00"),
		] {
			assert_eq!(length(seconds), shown);
		}
	}

	#[test]
	fn an_age_is_in_its_largest_whole_unit() {
		let now: Timestamp = "2026-06-15T12:00:00Z".parse().unwrap();
		for (minutes, shown) in [
			(-5, "just now"),
			(0, "just now"),
			(1, "1 minute ago"),
			(59, "59 minutes ago"),
			(60, "1 hour ago"),
			(1_439, "23 hours ago"),
			(2_880, "2 days ago"),
			(43_200, "1 month ago"),
			(1_051_200, "2 years ago"),
		] {
			let published = now - SignedDuration::from_mins(minutes);
			assert_eq!(age(published, now), shown);
		}
	}
}
