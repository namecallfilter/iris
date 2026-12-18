use std::time::Duration;

use gpui::android::{
	AccessibleElement, Bound, CubicBezier, Drag, DragEnded, DrivenElement, DrivenValue,
	MeasuredElement, RangeAction, Role, Timing,
};
use gpui::components::TypeStyleExt;
use gpui::prelude::*;
use gpui::{
	Axis, Bounds, Div, Entity, Hsla, Pixels, Size, Subscription, Task, Window, black, div, px,
	relative, size, white,
};

use super::format::clock;
use super::storyboard::Storyboard;
use crate::api::{MutedSegment, TwitchClient, VodSeekMetadata};
use crate::player::{PlayerController, PlayerState};
use crate::ui::{color_scheme, live_red, radius, spacing, typography};

/// How far a double tap or an accessibility service's step moves a video.
const STEP: Duration = Duration::from_secs(10);
const PREVIEW_WIDTH: Pixels = px(160.);
/// The handle on the line, which stands up from it as Material's expressive slider's does.
const HANDLE: Size<Pixels> = size(px(4.), px(28.));
const LINE: Pixels = px(8.);

/// Where a video is, and what the user moves it with: a line from its start to its end, with the
/// parts that have no sound and a picture of where the finger is.
pub(super) struct SeekBar {
	player: Entity<PlayerController>,
	/// How many seconds into the video the thumb is, which the finger moves.
	thumb: Entity<DrivenValue>,
	press: Entity<DrivenValue>,
	/// The number that the thumb was last put at or that its drag last told.
	told: f32,
	/// Where the finger has dragged the thumb to.
	seeking: Option<Duration>,
	/// Where the video goes, until it is there.
	target: Option<Target>,
	/// How long the video is, which the player does not know while it loads the video again.
	duration: Option<Duration>,
	muted: Vec<MutedSegment>,
	storyboard: Option<Storyboard>,
	width: Pixels,
	_metadata: Task<()>,
	_subscriptions: [Subscription; 3],
}

/// A place that the video goes to.
#[derive(Debug, Clone, Copy)]
struct Target {
	position: Duration,
	/// Whether the player has loaded since it was told to go there.
	has_loaded: bool,
}

/// Which way to [`skip`](SeekBar::skip).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Skip {
	Back,
	Ahead,
}

impl SeekBar {
	/// The bar of the video `video_id`, which `player` plays.
	pub fn new(
		player: Entity<PlayerController>, client: TwitchClient, video_id: String,
		cx: &mut Context<Self>,
	) -> Self {
		let thumb = cx.new(|cx| DrivenValue::free(0., cx));
		let at_once = Timing::tween(Duration::ZERO, CubicBezier::LINEAR);
		let mut this = Self {
			press: cx.new(|cx| DrivenValue::pressed(at_once, at_once, cx)),
			told: 0.,
			seeking: None,
			target: None,
			duration: None,
			muted: Vec::new(),
			storyboard: None,
			width: px(0.),
			_metadata: load_metadata(client, video_id, cx),
			_subscriptions: [
				cx.observe(&player, |this, _, cx| this.player_changed(cx)),
				cx.observe(&thumb, |this, thumb, cx| {
					let number = thumb.read(cx).number();
					if number.total_cmp(&this.told).is_ne() {
						this.told = number;
						this.seeking = Some(seconds(number));
						cx.notify();
					}
				}),
				cx.subscribe(&thumb, |this, _, ended: &DragEnded, cx| {
					this.seeking = None;
					this.told = ended.number();
					match ended {
						DragEnded::Settled { number, .. } => this.go_to(seconds(*number), cx),
						DragEnded::Cancelled(_) => this.follow(cx),
					}
				}),
			],
			player,
			thumb,
		};
		this.player_changed(cx);
		this
	}

	/// Whether the user is looking for a place in the video.
	pub const fn is_seeking(&self) -> bool {
		self.seeking.is_some()
	}

	/// Where the video goes, until it is there. That can take seconds, as a video with ads in it is
	/// loaded again for each place.
	pub fn target(&self) -> Option<Duration> {
		self.target.map(|target| target.position)
	}

	pub fn skip(&mut self, skip: Skip, cx: &mut Context<Self>) {
		let at = self.position(cx);
		let to = match skip {
			Skip::Back => at.saturating_sub(STEP),
			Skip::Ahead => at + STEP,
		};
		self.go_to(to, cx);
	}

	fn go_to(&mut self, position: Duration, cx: &mut Context<Self>) {
		let position = position.min(self.duration.unwrap_or(Duration::MAX));
		self.target = Some(Target {
			position,
			has_loaded: false,
		});
		(self.player).update(cx, |player, cx| player.seek_to(position, cx));
		self.follow(cx);
	}

	/// Where the video is, or will be once it has gone where the user wants it.
	fn position(&self, cx: &Context<Self>) -> Duration {
		let position = self.player.read(cx).position();
		self.target().or(position).unwrap_or_default()
	}

	fn player_changed(&mut self, cx: &mut Context<Self>) {
		let player = self.player.read(cx);
		let (state, duration, position) =
			(player.state(cx), player.duration(cx), player.position());
		self.duration = duration.or(self.duration);
		if let Some(target) = &mut self.target {
			let is_loading = state == Some(PlayerState::Buffering) || duration.is_none();
			target.has_loaded |= is_loading;
			// A player that goes to a place that it has loaded tells it as it plays on from there.
			let is_there = match state {
				Some(PlayerState::Failed) => true,
				_ if is_loading => false,
				_ => target.has_loaded || position != Some(target.position),
			};
			if is_there {
				self.target = None;
			}
		}
		self.follow(cx);
	}

	/// Puts the thumb where the video is, unless the finger has it.
	fn follow(&mut self, cx: &mut Context<Self>) {
		let is_held = self.is_seeking() || self.press.read(cx).number() > 0.;
		if !is_held {
			self.told = (self.position(cx).as_secs_f32()).min(self.end());
			let told = self.told;
			self.thumb.update(cx, |thumb, cx| thumb.set(told, cx));
		}
		cx.notify();
	}

	/// The number of the thumb at the end of the video.
	fn end(&self) -> f32 {
		self.duration.map_or(0., |duration| duration.as_secs_f32())
	}

	/// Which part of the video's length `position` is at.
	fn part(&self, position: Duration) -> f32 {
		let Some(duration) = self.duration.filter(|duration| !duration.is_zero()) else {
			return 0.;
		};
		position.div_duration_f32(duration).min(1.)
	}

	fn line(&self, played: Hsla, cx: &Context<Self>) -> Div {
		let part = |from: f32, to: f32, color: Hsla| {
			div()
				.absolute()
				.top_0()
				.bottom_0()
				.left(relative(from))
				.w(relative(to - from))
				.bg(color)
		};
		let muted = self.muted.iter().map(|segment| {
			let start = Duration::from_secs(segment.offset);
			let end = start.saturating_add(Duration::from_secs(segment.duration));
			part(self.part(start), self.part(end), live_red().into())
		});
		let buffered = self.player.read(cx).buffered_ahead(cx).unwrap_or_default();
		let buffered = self.part(self.position(cx).saturating_add(buffered));
		let whole = [(0., relative(0.)), (self.end().max(1.), relative(1.))];
		div()
			.relative()
			.w_full()
			.h(LINE)
			.rounded(radius::PILL)
			.overflow_hidden()
			.bg(white().opacity(0.3))
			.child(part(0., buffered, white().opacity(0.3)))
			.child(
				div()
					.absolute()
					.top_0()
					.bottom_0()
					.left_0()
					.rounded(radius::PILL)
					.bg(played)
					.bind(&self.thumb, Bound::width(whole)),
			)
			.children(muted)
	}

	fn thumb(&self, color: Hsla) -> Div {
		let whole = [(0., relative(0.)), (self.end().max(1.), relative(1.))];
		div()
			.absolute()
			.inset_0()
			.bind(&self.thumb, Bound::translate_x(whole))
			.child(
				div()
					.absolute()
					.left(-HANDLE.width / 2.)
					.top(relative(0.5))
					.mt(-HANDLE.height / 2.)
					.w(HANDLE.width)
					.h(HANDLE.height)
					.rounded(radius::PILL)
					.bg(color),
			)
	}

	/// The time and the picture of where the finger is.
	fn preview(&self) -> Option<Div> {
		let position = self.seeking?;
		let picture = self.storyboard.as_ref();
		let picture = picture.map(|storyboard| storyboard.picture(position, PREVIEW_WIDTH));
		let middle = self.width * self.part(position);
		let left =
			(middle - PREVIEW_WIDTH / 2.).clamp(px(0.), (self.width - PREVIEW_WIDTH).max(px(0.)));
		let preview = div()
			.test_tag("seek-preview")
			.absolute()
			.bottom(px(44.))
			.left(left)
			.w(PREVIEW_WIDTH)
			.flex()
			.flex_col()
			.items_center()
			.gap(spacing::XS)
			.children(picture.map(|picture| picture.rounded(radius::SM).bg(black())))
			.child(
				div()
					.px(spacing::SM)
					.py(spacing::XS)
					.rounded(radius::PILL)
					.bg(black().opacity(0.7))
					.type_style(typography::TILE_LABEL)
					.child(clock(position)),
			);
		Some(preview)
	}
}

fn seconds(number: f32) -> Duration {
	Duration::try_from_secs_f32(number).unwrap_or_default()
}

fn load_metadata(client: TwitchClient, video_id: String, cx: &Context<SeekBar>) -> Task<()> {
	cx.spawn(async move |this, cx| {
		let metadata = match client.cached(VodSeekMetadata { video_id }).await {
			Ok(metadata) => metadata,
			Err(error) => return log::debug!("the seek bar has no metadata: {error}"),
		};
		let shown = this.update(cx, |this, cx| {
			this.muted.clone_from(&metadata.muted_segments);
			cx.notify();
		});
		let Some(url) = metadata.previews_url.clone().filter(|_| shown.is_ok()) else {
			return;
		};
		let storyboard = Storyboard::load(url).await;
		// The task ends with what it updates.
		let _ = this.update(cx, |this, _| this.storyboard = storyboard);
	})
}

impl Render for SeekBar {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		// The overlay is dark in both themes, so the bar keeps the purple that reads on it.
		let played = Hsla::from(color_scheme(window, cx).primary_fixed_dim);
		let shown = self.seeking.unwrap_or_else(|| self.position(cx));
		let length = self.duration.map_or_else(|| "--:--".to_owned(), clock);
		let end = self.end();
		let measured = cx.listener(|this: &mut Self, bounds: &Bounds<Pixels>, _, cx| {
			this.width = bounds.size.width;
			cx.notify();
		});
		let asked = cx.listener(
			|this: &mut Self, action: &RangeAction, _, cx| match action {
				RangeAction::Set(number) => this.go_to(seconds(*number), cx),
				RangeAction::Increment => this.skip(Skip::Ahead, cx),
				RangeAction::Decrement => this.skip(Skip::Back, cx),
				_ => {}
			},
		);
		let track = div()
			.id("seek-bar")
			.test_tag("seek-bar")
			.relative()
			.flex()
			.items_center()
			.flex_1()
			.min_w_0()
			.h(px(48.))
			.mx(spacing::MD)
			.occlude()
			.on_layout(measured)
			.child(self.line(played, cx))
			.child(self.thumb(played))
			.when(self.duration.is_some(), |track| {
				let drag = Drag::position(Axis::Horizontal, &self.thumb);
				track
					.presses(&self.press)
					.drag(drag.bounds(0.0..=end).presses(&self.press))
					.on_range_action(asked)
			})
			.accessibility(|track| {
				track
					.role(Role::Slider)
					.label("Place in the video")
					.range(0.0..=end.max(1.), shown.as_secs_f32().min(end))
					.state_description(format!("{} of {length}", clock(shown)))
					.disabled(self.duration.is_none())
			})
			.children(self.preview());
		let time = |text: String| {
			div()
				.flex_none()
				.type_style(typography::TILE_LABEL)
				.text_color(white())
				.child(text)
		};
		div()
			.flex()
			.flex_1()
			.min_w_0()
			.items_center()
			.child(time(clock(shown)))
			.child(track)
			.child(time(length))
	}
}
