//! A past broadcast in a channel's list, and its placeholder.

use std::time::{Duration, SystemTime};

use gpui::android::{
	AccessibleElement, ContextExt, ImageCachePolicy, RippleElement, Role, TouchTargetElement,
	WindowExt,
};
use gpui::components::TypeStyleExt;
use gpui::material_symbols::PLAY_ARROW;
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Div, Edges, Entity, Hsla, Pixels, SharedString, Stateful, Subscription, Task,
	Window, black, div, px, white,
};
use jiff::Timestamp;

use crate::api::Video;
use crate::ui::{
	HoldableTitle, Skeleton, color_scheme, compact_count, radius, remote_image, spacing, typography,
};

const THUMBNAIL_WIDTH: Pixels = px(148.);
/// The space between the lines about the video.
const LINE_GAP: Pixels = spacing::XS;

/// `video` with its length, title, age at `now`, category and views. A video that is still being
/// recorded shows `recording` in place of the length that Twitch gave. A tap on the category calls
/// `on_open_category`, if there is one, and a long press on the title shows it whole.
pub fn video_card(
	video: &Video, recording: Option<Entity<RecordingLength>>,
	on_open_category: Option<impl Fn(&mut Window, &mut App) + 'static>, now: Timestamp,
	window: &Window, cx: &App,
) -> Stateful<Div> {
	let scheme = color_scheme(window, cx);
	let muted = Hsla::from(scheme.on_surface_variant);
	let title = video.title.as_deref().filter(|title| !title.is_empty());
	let title = SharedString::new(title.unwrap_or("Untitled broadcast"));
	let published = video.published_at.or(video.created_at);
	let detail = |text: SharedString| {
		div()
			.type_style(typography::CARD_DETAIL)
			.text_color(muted)
			.child(text)
	};
	let age = published.map(|published| detail(age(published, now).into()));
	let category = (video.game.as_ref()).map(|game| {
		detail(game.name.clone().into())
			.id("category")
			.rounded(radius::XS)
			.text_color(scheme.primary)
			.when_some(on_open_category, |category, open| {
				category
					.hit_slop(Edges {
						top: LINE_GAP,
						bottom: LINE_GAP,
						..Edges::default()
					})
					.ripple(Hsla::from(scheme.on_surface).alpha(0.1))
					.accessibility(|category| {
						category.role(Role::Button).click_label("Open category")
					})
					.on_click(move |_, window, cx| {
						cx.stop_propagation();
						open(window, cx);
					})
			})
	});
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
			&title,
			recording,
			muted,
			scheme.surface_container_highest.into(),
		))
		.child(
			details()
				.child(HoldableTitle::new(
					"title",
					title,
					div()
						.type_style(typography::CARD_NAME)
						.text_color(scheme.on_surface)
						.line_clamp(2)
						.text_ellipsis(),
				))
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
	div().flex().flex_col().flex_1().min_w_0().gap(LINE_GAP)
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

/// The picture of the video called `title` with its length, or `recording`, over it, or an icon on
/// `container` in `muted` while it has none.
fn thumbnail(
	video: &Video, title: &str, recording: Option<Entity<RecordingLength>>, muted: Hsla,
	container: Hsla,
) -> Div {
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
	let length: Option<AnyElement> = match recording {
		Some(recording) => Some(recording.into_any_element()),
		None => (video.length_seconds).map(|seconds| length(seconds).into_any_element()),
	};
	thumbnail_frame()
		.child(
			// A screen reader reads the title apart from the card, which has to say what it plays.
			div()
				.size_full()
				.accessibility(|picture| picture.label(format!("Past broadcast: {title}")))
				.child(remote_image(
					Some(video.preview_thumbnail_url.clone().into()),
					ImageCachePolicy::Memory,
					missing,
				)),
		)
		.when_some(length, |thumbnail, length| {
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
					.child(length),
			)
		})
}

/// The length so far of a video that is still being recorded, which grows by a second each second
/// while the window is in sight, and renders only itself as it does.
#[derive(Debug)]
pub struct RecordingLength {
	since: SystemTime,
}

impl RecordingLength {
	/// The length of a video whose recording started `since`.
	pub fn new(since: SystemTime) -> Self {
		Self { since }
	}
}

impl Render for RecordingLength {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let since = self.since;
		window.use_keyed_state("tick", cx, |window, cx| Ticks::new(since, window, cx));
		let recorded = SystemTime::now().duration_since(since).unwrap_or_default();
		div().child(length(recorded.as_secs()))
	}
}

/// What notifies at each whole second after `since` while the Activity that shows the window is
/// started, and once as it starts again.
struct Ticks {
	since: SystemTime,
	ticking: Option<Task<()>>,
	_start: Subscription,
}

impl Ticks {
	fn new(since: SystemTime, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let mut ticks = Self {
			since,
			ticking: None,
			_start: cx.observe_activity_start(window, |ticks, window, cx| {
				let started = window.is_activity_started();
				ticks.tick_while(started, cx);
				if started {
					cx.notify();
				}
			}),
		};
		ticks.tick_while(window.is_activity_started(), cx);
		ticks
	}

	fn tick_while(&mut self, started: bool, cx: &mut Context<Self>) {
		const SECOND: Duration = Duration::from_secs(1);
		let since = self.since;
		self.ticking = started.then(|| {
			cx.spawn(async move |ticks, cx| {
				loop {
					let elapsed = SystemTime::now().duration_since(since).unwrap_or_default();
					let into_second = Duration::from_nanos(elapsed.subsec_nanos().into());
					(cx.background_executor())
						.timer(SECOND.saturating_sub(into_second))
						.await;
					// The ticks end with the length that they are for.
					if ticks.update(cx, |_, cx| cx.notify()).is_err() {
						return;
					}
				}
			})
		});
	}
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
