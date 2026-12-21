//! Where the parts of an upright player go as it is pulled down.

use gpui::android::{Bound, Corner, DrivenElement, DrivenValue};
use gpui::{Bounds, Entity, Hsla, Pixels, Point, point, px};

use crate::ui::radius;

/// How far along the way what is behind the video at the top of the window is gone.
const BACKGROUND_GONE: f32 = 0.01;
/// How far along the way the controls over the video, and the chat, are gone.
const CONTROLS_GONE: f32 = 0.15;
const CHAT_GONE: f32 = 0.6;
/// How far along the way the bar shows whole.
const BAR_SHOWN: f32 = 0.04;

/// The way that a player goes from where it fills an upright window to where the user leaves it,
/// which the host moves it along as a value goes from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct WayDown {
	/// How far the middle of the video goes.
	video: Point<Pixels>,
	/// How far down the chat goes.
	chat: Pixels,
	/// How large the video is in the bar for what it is in the window, if it ends in the bar.
	scale: Option<f32>,
}

impl WayDown {
	/// Down out of a window as high as `height`.
	pub fn out_of_window(height: Pixels) -> Self {
		Self {
			video: point(px(0.), height),
			chat: height,
			scale: None,
		}
	}

	/// From where the video is in the window at `from` to where the bar shows it, at `to`. The chat
	/// stays under the video.
	pub fn into_bar(from: Bounds<Pixels>, to: Bounds<Pixels>) -> Self {
		Self {
			video: to.center() - from.center(),
			chat: to.bottom() - from.bottom(),
			scale: Some(to.size.width / from.size.width),
		}
	}

	/// How far down the finger moves the video.
	pub const fn travel(self) -> Pixels {
		self.video.y
	}

	/// How large what is over the video is drawn to be `size` in the bar.
	pub fn size_for_bar(self, size: Pixels) -> Pixels {
		size / self.scale.unwrap_or(1.)
	}

	/// Moves `place`, which the video fills.
	pub fn moves<E: DrivenElement>(self, place: E, at: &Entity<DrivenValue>) -> E {
		let Point { x, y } = self.video;
		place
			.bind(at, Bound::translate_x([(0., px(0.)), (1., x)]))
			.bind(at, Bound::translate_y([(0., px(0.)), (1., y)]))
	}

	/// Shrinks `video` to the size that the bar shows it at, with the bar's corners.
	pub fn shrinks<E: DrivenElement>(self, video: E, at: &Entity<DrivenValue>) -> E {
		let Some(scale) = self.scale else {
			return video;
		};
		let corners = [
			Corner::TopLeft,
			Corner::TopRight,
			Corner::BottomRight,
			Corner::BottomLeft,
		];
		let rounded = self.size_for_bar(radius::SM);
		corners
			.into_iter()
			.fold(video, |video, corner| {
				let stops = [(0., px(0.)), (1., rounded)];
				video.bind(at, Bound::corner_radius(corner, stops))
			})
			.bind(at, Bound::scale_x([(0., 1.), (1., scale)]))
			.bind(at, Bound::scale_y([(0., 1.), (1., scale)]))
	}

	/// Moves `chat` down under the video, and fades it out over the bar.
	pub fn drops<E: DrivenElement>(self, chat: E, at: &Entity<DrivenValue>) -> E {
		let chat = chat.bind(at, Bound::translate_y([(0., px(0.)), (1., self.chat)]));
		self.fades_out(chat, at, CHAT_GONE)
	}

	/// Fades out `controls`, which are over the video and not in the bar.
	pub fn hides<E: DrivenElement>(self, controls: E, at: &Entity<DrivenValue>) -> E {
		self.fades_out(controls, at, CONTROLS_GONE)
	}

	fn fades_out<E: DrivenElement>(self, element: E, at: &Entity<DrivenValue>, gone: f32) -> E {
		if self.scale.is_none() {
			return element;
		}
		element.bind(at, Bound::opacity([(0., 1.), (gone, 0.)]))
	}
}

/// Shows `bar`, where the video is to go, as soon as the player is pulled.
pub(super) fn shows_bar<E: DrivenElement>(bar: E, at: &Entity<DrivenValue>) -> E {
	bar.bind(at, Bound::hidden_at(0.))
		.bind(at, Bound::opacity([(0., 0.), (BAR_SHOWN, 1.)]))
}

/// Has `color` behind the player in `root` until it is pulled, and nothing from then on.
pub(super) fn uncovers<E: DrivenElement>(
	root: E, at: &Entity<DrivenValue>, color: impl Into<Hsla>,
) -> E {
	let color = color.into();
	root.bind(
		at,
		Bound::background([(0., color), (BACKGROUND_GONE, color.alpha(0.))]),
	)
}
