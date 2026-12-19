//! What the player has Android and the app's Android code do.

use std::time::{Duration, Instant};

use gpui::android::{
	AppExt, HostCall, HostError, HostItems, HostStream, MediaSession, PictureInPicture,
	PlaybackState,
};
use gpui::prelude::*;
use gpui::{App, Bounds, Pixels, Task, TaskExt, size};
use gpui_android_video::decoders;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::hls::SupportedCodecs;

/// The shape of nearly all of Twitch's streams. A picture-in-picture window has it, and shows others
/// with bars.
const PICTURE_RATIO: f32 = 16. / 9.;
/// How far the position that Android shows may be off.
const POSITION_TOLERANCE: Duration = Duration::from_secs(1);

/// Asks which of the video codecs besides H.264 the phone has decoders of.
pub(super) fn supported_codecs(
	cx: &App,
) -> impl Future<Output = Result<SupportedCodecs, HostError>> + use<> {
	let (hevc, av1) = (decoders(cx, "video/hevc"), decoders(cx, "video/av01"));
	async move {
		Ok(SupportedCodecs {
			hevc: !hevc.await?.is_empty(),
			av1: !av1.await?.is_empty(),
		})
	}
}

/// Runs the app's `AudioPlaybackService` while it is open, which lets the app play on without a
/// window. It ends when Android ends the service.
#[derive(Debug, Serialize)]
pub(super) struct AudioPlayback;

impl HostStream for AudioPlayback {
	type Item = ();

	const NAME: &'static str = "io.github.namecallfilter.iris.audio_playback";
}

/// What Android shows of the playback, and does for it. Nothing plays by default.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Presentation {
	pub session: Option<MediaSession>,
	/// Whether the screen stays on for the video.
	pub keeps_screen_on: bool,
	/// How the video goes on in picture-in-picture as the user leaves the app, if it does.
	pub picture_in_picture: Option<PictureInPicture>,
}

/// Tells Android of each change of a [`Presentation`].
#[derive(Debug)]
pub(super) struct Presenter {
	told: Presentation,
	at: Instant,
}

impl Presenter {
	pub(super) fn new() -> Self {
		Self {
			told: Presentation::default(),
			at: Instant::now(),
		}
	}

	pub(super) fn present(&mut self, presentation: &Presentation, cx: &App) {
		if !self.shows(presentation) {
			cx.set_media_session(presentation.session.as_ref());
			self.told.session.clone_from(&presentation.session);
			self.at = Instant::now();
		}
		if presentation.keeps_screen_on != self.told.keeps_screen_on {
			self.told.keeps_screen_on = presentation.keeps_screen_on;
			cx.set_keep_screen_on(presentation.keeps_screen_on);
		}
		if presentation.picture_in_picture != self.told.picture_in_picture {
			self.told.picture_in_picture = presentation.picture_in_picture;
			cx.set_picture_in_picture_on_leave(presentation.picture_in_picture);
		}
	}

	/// Whether Android shows the session of `presentation`, whose position it moves on by itself.
	fn shows(&self, presentation: &Presentation) -> bool {
		let (told, session) = match (&self.told.session, &presentation.session) {
			(Some(told), Some(session)) => (told, session),
			(None, None) => return true,
			_ => return false,
		};
		let moved = match told.state {
			PlaybackState::Playing => self.at.elapsed().mul_f32(told.speed),
			PlaybackState::Paused | PlaybackState::Buffering => Duration::ZERO,
		};
		let position = told.position + moved;
		position.abs_diff(session.position) < POSITION_TOLERANCE
			&& *told
				== MediaSession {
					position: told.position,
					..session.clone()
				}
	}
}

/// Picture-in-picture for the video at `video` in the window, if that is known, which Android then
/// animates into the small window and out of it. A video with bars beside it fills only the middle
/// of `video`.
pub(super) fn picture_in_picture(video: Option<Bounds<Pixels>>) -> PictureInPicture {
	let picture = |video: Bounds<Pixels>| {
		let picture = size(
			video.size.width.min(video.size.height * PICTURE_RATIO),
			video
				.size
				.height
				.min(video.size.width * PICTURE_RATIO.recip()),
		);
		Bounds::centered_at(video.center(), picture)
	};
	PictureInPicture {
		aspect_ratio: PICTURE_RATIO,
		source_rect_hint: video.map(picture),
	}
}

pub(super) fn enter_picture_in_picture(picture: PictureInPicture, cx: &App) {
	cx.foreground_executor()
		.spawn(cx.enter_picture_in_picture(picture))
		.detach_and_log_err(cx);
}

/// Does `call`, and logs the reason if it fails.
pub(super) fn tell(cx: &App, call: HostCall<()>) {
	cx.foreground_executor().spawn(call).detach_and_log_err(cx);
}

/// Gives `on_item` each of `items`, and then `on_end` why there are no more, if the host says.
pub(super) fn follow<T: 'static, I: DeserializeOwned + 'static>(
	cx: &Context<T>, mut items: HostItems<I>,
	on_item: impl Fn(&mut T, I, &mut Context<T>) + 'static,
	on_end: impl FnOnce(&mut T, Option<HostError>, &mut Context<T>) + 'static,
) -> Task<()> {
	cx.spawn(async move |this, cx| {
		let reason = loop {
			match items.next().await {
				Some(Ok(item)) => {
					if this.update(cx, |this, cx| on_item(this, item, cx)).is_err() {
						return;
					}
				}
				Some(Err(error)) => break Some(error),
				None => break None,
			}
		};
		// Nothing is left to end once the entity is gone.
		let _ = this.update(cx, |this, cx| on_end(this, reason, cx));
	})
}

/// Logs why a stream that the player can do without has ended.
pub(super) fn log_end<T>(_: &mut T, reason: Option<HostError>, _: &mut Context<T>) {
	if let Some(error) = reason {
		log::error!("the player is told no more: {error}");
	}
}
