//! What the player has Android and the app's Android code do.

use std::time::{Duration, Instant};

use gpui::android::{AppExt, HostCall, HostError, HostItems, PictureInPicture};
use gpui::prelude::*;
use gpui::{App, Bounds, Pixels, SharedString, Task, TaskExt, size};
use gpui_android_video::{
	Artwork, Background, BackgroundSession, BackgroundSessionOptions, CommandHandling, Player,
	SessionCommand, SessionPlaybackState, SessionTimeline, decoders,
};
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

/// What Android's media controls show of the program that plays.
#[derive(Debug)]
pub(super) struct NowPlaying {
	pub metadata: Metadata,
	/// The player of the program, once it has opened.
	pub player: Option<Player>,
	/// Where the program is, which for a video with ads in it is not where its player is.
	pub timeline: SessionTimeline,
}

/// What Android's media controls name the program by.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Metadata {
	pub title: SharedString,
	/// The name of the channel.
	pub artist: SharedString,
	/// The address of the channel's picture.
	pub artwork: Option<SharedString>,
}

impl Metadata {
	fn background(&self) -> Background<'_> {
		Background {
			artwork: self.artwork.as_deref().map(Artwork::Uri),
			..Background::new(&self.title, &self.artist)
		}
	}
}

/// Android's media controls of what the app plays: one media session in the video plugin's
/// `AudioPlaybackService`, which lets the app play on without a window. What the user asks of them
/// comes in the stream that [`MediaControls::open`] returns, and they close once that is dropped.
#[derive(Debug)]
pub(super) struct MediaControls {
	session: BackgroundSession,
	told: NowPlaying,
	/// When `told.timeline` was told.
	at: Instant,
}

impl MediaControls {
	pub(super) fn open(now_playing: NowPlaying, cx: &mut App) -> (Self, HostItems<SessionCommand>) {
		let (session, commands) = BackgroundSession::open(cx, &BackgroundSessionOptions {
			metadata: now_playing.metadata.background(),
			player: now_playing.player,
			// The controller plays on a live stream from its live edge, and moves a video in its
			// program.
			commands: CommandHandling::Intercept,
			..BackgroundSessionOptions::default()
		});
		tell(cx, session.set_timeline(cx, Some(now_playing.timeline)));
		let controls = Self {
			session,
			told: now_playing,
			at: Instant::now(),
		};
		(controls, commands)
	}

	/// Tells Android of each change of what `now_playing` says.
	pub(super) fn show(&mut self, now_playing: &NowPlaying, cx: &App) {
		let told = &mut self.told;
		if told.metadata != now_playing.metadata {
			let metadata = &now_playing.metadata;
			tell(cx, self.session.set_metadata(cx, &metadata.background()));
			told.metadata.clone_from(metadata);
		}
		if told.player != now_playing.player {
			told.player = now_playing.player;
			tell(cx, self.session.set_player(cx, now_playing.player));
		}
		if !self.shows(&now_playing.timeline) {
			self.told.timeline = now_playing.timeline;
			self.at = Instant::now();
			tell(
				cx,
				self.session.set_timeline(cx, Some(now_playing.timeline)),
			);
		}
	}

	/// Whether Android shows `timeline`, whose position it moves on by itself.
	fn shows(&self, timeline: &SessionTimeline) -> bool {
		let told = &self.told.timeline;
		let moved = match told.state {
			SessionPlaybackState::Playing => self.at.elapsed().mul_f32(told.speed),
			_ => Duration::ZERO,
		};
		let mut from_told = *timeline;
		from_told.position = told.position;
		(told.position + moved).abs_diff(timeline.position) < POSITION_TOLERANCE
			&& *told == from_told
	}
}

/// What Android does for the video. It does nothing by default.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Presentation {
	/// Whether the screen stays on for the video.
	pub keeps_screen_on: bool,
	/// How the video goes on in picture-in-picture as the user leaves the app, if it does.
	pub picture_in_picture: Option<PictureInPicture>,
}

/// Tells Android of each change of a [`Presentation`].
#[derive(Debug, Default)]
pub(super) struct Presenter {
	told: Presentation,
}

impl Presenter {
	pub(super) fn present(&mut self, presentation: &Presentation, cx: &App) {
		if presentation.keeps_screen_on != self.told.keeps_screen_on {
			self.told.keeps_screen_on = presentation.keeps_screen_on;
			cx.set_keep_screen_on(presentation.keeps_screen_on);
		}
		if presentation.picture_in_picture != self.told.picture_in_picture {
			self.told.picture_in_picture = presentation.picture_in_picture;
			cx.set_picture_in_picture_on_leave(presentation.picture_in_picture);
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
	PictureInPicture::new(PICTURE_RATIO).with_source_rect_hint(video.map(picture))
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
