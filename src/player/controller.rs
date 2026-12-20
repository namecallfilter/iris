use std::time::Duration;

use gpui::android::{AppExt, ContextExt, WindowExt};
use gpui::prelude::*;
use gpui::{App, Bounds, Entity, EventEmitter, Pixels, SharedString, Subscription, Task, Window};
use gpui_android_video::{
	Playback, PlaybackState, Player, SessionCommand, SessionPlaybackState, SessionTimeline,
};
use jiff::SignedDuration;

use super::engine::{Engine, Mode};
use super::error::PlayerError;
use super::hls::{AdProgress, HlsSession, Quality, QualitySelection};
use super::host::{
	self, MediaControls, Metadata, NowPlaying, Presentation, Presenter, follow, log_end,
};
use super::program::{Access, Program, ProgramSource};
use super::watch_time::WatchTime;
use crate::api::TwitchClient;
use crate::settings::PreferencesStore;

/// How far a double tap, an accessibility service's step or a skip in Android's media controls
/// moves a video.
pub(super) const SKIP: Duration = Duration::from_secs(10);

/// What the player does with its program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayerState {
	/// It plays once enough is loaded.
	Buffering,
	Playing,
	Paused,
	Ended,
	/// It stopped with [`PlayerController::error`], until [`PlayerController::retry`].
	Failed,
}

/// What happens to the player without the app's doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayerEvent {
	/// The user closed the picture-in-picture window, and with it the program.
	PictureInPictureDismissed,
}

/// Plays one program at a time, for views that observe it.
///
/// It plays only while the user can see the app, which includes its picture-in-picture window, and
/// plays on in the background only with [`QualitySelection::AudioOnly`]. [`open`](Self::open),
/// [`close`](Self::close) and dropping the controller stop what plays, with everything that runs
/// for it.
///
/// Twitch is told of each minute that a signed-in user watches of a live stream.
#[derive(Debug)]
pub struct PlayerController {
	client: TwitchClient,
	preferences: Entity<PreferencesStore>,
	current: Option<Current>,
	quality: QualitySelection,
	activity: Activity,
	picture_in_picture: PictureInPicture,
	/// Where the [`view`](Self::view) is in the window, once that is known.
	video_bounds: Option<Bounds<Pixels>>,
	presenter: Presenter,
	media_controls: Controls,
	pub(super) watch_time: WatchTime,
	_subscriptions: [Subscription; 4],
	_picture_in_picture: Task<()>,
}

#[derive(Debug)]
struct Current {
	program: Program,
	stream: Stream,
	/// Where a video is, or will start once it has loaded.
	position: Duration,
	/// Whether it plays, or will once it can.
	is_playing: bool,
	/// Whether it was paused only until the user can see it again.
	resumes: bool,
}

#[derive(Debug)]
enum Stream {
	Loading {
		_load: Task<()>,
	},
	Open {
		engine: Entity<Engine>,
		_changes: Subscription,
	},
	Failed(PlayerError),
}

/// How much of the app the user sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Activity {
	Stopped,
	Started,
	Resumed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PictureInPicture {
	Closed,
	Open,
	/// The window is gone, and Android has yet to tell whether the user went back to the app or
	/// closed it.
	Leaving,
}

/// Android's media controls of the program, in the service that Android lets an app play without a
/// window for.
#[derive(Debug)]
enum Controls {
	Off,
	On {
		controls: MediaControls,
		_commands: Task<()>,
	},
	/// Android ended them.
	Ended,
}

impl EventEmitter<PlayerEvent> for PlayerController {}

impl Activity {
	fn of(window: &Window) -> Self {
		if window.is_activity_resumed() {
			Self::Resumed
		} else if window.is_activity_started() {
			Self::Started
		} else {
			Self::Stopped
		}
	}
}

impl PlayerController {
	/// A controller that plays nothing yet, for the app that `window` shows. It asks Twitch with
	/// `client`.
	#[must_use]
	pub fn new(
		client: TwitchClient, preferences: Entity<PreferencesStore>, window: &mut Window,
		cx: &mut Context<Self>,
	) -> Self {
		Self {
			watch_time: WatchTime::new(client.clone(), Duration::from_mins(1)),
			client,
			current: None,
			quality: QualitySelection::Auto,
			activity: Activity::of(window),
			picture_in_picture: PictureInPicture::Closed,
			video_bounds: None,
			presenter: Presenter::default(),
			media_controls: Controls::Off,
			_subscriptions: [
				cx.observe_activity_start(window, |this, window, cx| {
					this.activity_changed(Activity::of(window), cx);
				}),
				cx.observe_activity_resumption(window, |this, window, cx| {
					this.activity_changed(Activity::of(window), cx);
				}),
				cx.observe(&preferences, |this, _, cx| this.present(cx)),
				cx.on_release(|this, cx| this.presenter.present(&Presentation::default(), cx)),
			],
			_picture_in_picture: follow(
				cx,
				cx.picture_in_picture_changes(),
				Self::picture_in_picture_changed,
				log_end,
			),
			preferences,
		}
	}

	/// Plays `program` in place of what plays now.
	pub fn open(&mut self, program: Program, cx: &mut Context<Self>) {
		let start = match program.source {
			ProgramSource::Live { .. } => Duration::ZERO,
			ProgramSource::Video { start, .. } => start,
		};
		self.load(program, start, /* plays= */ true, cx);
	}

	/// Stops what plays. The app also calls this once it has signed the user
	/// [in](TwitchClient::sign_in) or [out](TwitchClient::sign_out), since Twitch let only the user
	/// before watch it.
	pub fn close(&mut self, cx: &mut Context<Self>) {
		if self.current.take().is_some() {
			self.changed(cx);
		}
	}

	/// Names the program that plays as more becomes known of it, such as whose video it is, which
	/// Android's media controls then show.
	pub fn describe(
		&mut self, title: SharedString, channel: SharedString, artwork: Option<SharedString>,
		cx: &mut Context<Self>,
	) {
		if let Some(current) = &mut self.current {
			let program = &mut current.program;
			(program.title, program.channel, program.artwork) = (title, channel, artwork);
			self.present(cx);
		}
	}

	/// Loads the program again and plays it, a video from where it is.
	pub fn retry(&mut self, cx: &mut Context<Self>) {
		self.load_again(/* plays= */ true, cx);
	}

	/// Plays on, or pauses. A live stream plays on from the live edge, and a program that has ended
	/// or failed from its start or from where it failed.
	pub fn set_playing(&mut self, playing: bool, cx: &mut Context<Self>) {
		let may_play = self.may_play();
		let state = self.state(cx);
		let Some(current) = &mut self.current else {
			return;
		};
		current.resumes = playing && !may_play;
		current.is_playing = playing && may_play;
		let playing = current.is_playing;
		match state {
			Some(PlayerState::Failed) if playing => return self.retry(cx),
			Some(PlayerState::Ended) if playing && current.is_live() => return self.retry(cx),
			Some(PlayerState::Ended) if playing => self.seek_to(Duration::ZERO, cx),
			_ => {}
		}
		if let Some(Stream::Open { engine, .. }) = self.current.as_ref().map(|c| &c.stream) {
			engine.update(cx, |engine, cx| engine.set_playing(playing, cx));
		}
		self.changed(cx);
	}

	pub fn toggle_playing(&mut self, cx: &mut Context<Self>) {
		let is_playing = matches!(
			self.state(cx),
			Some(PlayerState::Buffering | PlayerState::Playing)
		);
		self.set_playing(!is_playing, cx);
	}

	/// Moves a video to `position`. A live stream has only its [live edge](Self::seek_to_live).
	pub fn seek_to(&mut self, position: Duration, cx: &mut Context<Self>) {
		let position = position.min(self.duration(cx).unwrap_or(Duration::MAX));
		let Some(current) = (self.current.as_mut()).filter(|current| !current.is_live()) else {
			return;
		};
		current.position = position;
		match &current.stream {
			Stream::Open { engine, .. } if engine.read(cx).has_whole_video() => {
				engine.update(cx, |engine, cx| engine.seek_to(position, cx));
			}
			Stream::Open { .. } | Stream::Loading { .. } => {
				// A player that played to the end plays on from wherever it is moved.
				let played_to_end = current
					.playback(cx)
					.is_some_and(|playback| playback.ended && playback.playing);
				let plays = current.is_playing || current.resumes || played_to_end;
				return self.load_again(plays, cx);
			}
			Stream::Failed(_) => {}
		}
		self.changed(cx);
	}

	/// Moves a live stream to the live edge.
	pub fn seek_to_live(&mut self, cx: &mut Context<Self>) {
		if let Some(Current {
			program: Program {
				source: ProgramSource::Live { .. },
				..
			},
			stream: Stream::Open { engine, .. },
			..
		}) = &self.current
		{
			engine.update(cx, |engine, cx| engine.seek_to_live(cx));
		}
	}

	/// Plays `quality` of this program and of those after it, each if it has that quality.
	pub fn select_quality(&mut self, quality: QualitySelection, cx: &mut Context<Self>) {
		self.quality = quality;
		if let Some(Stream::Open { engine, .. }) = self.current.as_ref().map(|c| &c.stream) {
			engine.update(cx, |engine, cx| engine.select_quality(quality, cx));
		}
		self.settle(cx);
	}

	/// Shows the app in a picture-in-picture window, in which a view of the app shows
	/// [`view`](Self::view) alone.
	pub fn enter_picture_in_picture(&self, cx: &App) {
		host::enter_picture_in_picture(host::picture_in_picture(self.video_bounds), cx);
	}

	/// Says where the [`view`](Self::view) is in the window, which Android then animates into
	/// picture-in-picture and out of it.
	pub fn set_video_bounds(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
		self.video_bounds = Some(bounds);
		self.present(cx);
	}

	#[must_use]
	pub fn is_in_picture_in_picture(&self) -> bool {
		self.picture_in_picture == PictureInPicture::Open
	}

	#[must_use]
	pub fn program(&self) -> Option<&Program> {
		self.current.as_ref().map(|current| &current.program)
	}

	/// What the player does with the program, or `None` if there is none.
	#[must_use]
	pub fn state(&self, cx: &App) -> Option<PlayerState> {
		let current = self.current.as_ref()?;
		if matches!(current.stream, Stream::Failed(_)) {
			return Some(PlayerState::Failed);
		}
		let playback = current.playback(cx);
		let is_silenced = playback.is_some_and(|playback| playback.playing && !playback.is_playing);
		Some(match playback.map(|playback| playback.state) {
			Some(PlaybackState::Ended) => PlayerState::Ended,
			_ if !current.is_playing => PlayerState::Paused,
			// As for a call, after which it plays on by itself.
			Some(PlaybackState::Ready) if is_silenced => PlayerState::Paused,
			Some(PlaybackState::Ready) => PlayerState::Playing,
			Some(PlaybackState::Buffering | PlaybackState::Idle) | None => PlayerState::Buffering,
		})
	}

	/// Why the program does not play, while it [failed](PlayerState::Failed).
	#[must_use]
	pub fn error(&self) -> Option<&PlayerError> {
		match &self.current.as_ref()?.stream {
			Stream::Failed(error) => Some(error),
			Stream::Loading { .. } | Stream::Open { .. } => None,
		}
	}

	/// The player on the host, whose view shows the video, once the program has loaded.
	#[must_use]
	pub fn video(&self, cx: &App) -> Option<Player> {
		Some(self.engine(cx)?.player())
	}

	/// Where a video is. While it plays this is told twice a second.
	#[must_use]
	pub fn position(&self) -> Option<Duration> {
		let current = self.current.as_ref()?;
		(!current.is_live()).then_some(current.position)
	}

	/// How long a video is, once that is known.
	#[must_use]
	pub fn duration(&self, cx: &App) -> Option<Duration> {
		let current = self.current.as_ref()?;
		current
			.playback(cx)?
			.duration
			.filter(|_| !current.is_live())
	}

	/// How much is loaded ahead of what plays.
	#[must_use]
	pub fn buffered_ahead(&self, cx: &App) -> Option<Duration> {
		let playback = self.current.as_ref()?.playback(cx)?;
		Some(playback.buffered.saturating_sub(playback.position))
	}

	/// The qualities that the user can choose from, best first, once they are known.
	#[must_use]
	pub fn qualities(&self, cx: &App) -> Vec<Quality> {
		self.engine(cx).map_or_else(Vec::new, Engine::qualities)
	}

	/// What the user chose, or [`QualitySelection::Auto`] if the program doesn't have that.
	#[must_use]
	pub fn quality(&self, cx: &App) -> QualitySelection {
		let qualities = self.qualities(cx);
		match self.quality {
			QualitySelection::Fixed(quality)
				if !qualities.is_empty() && !qualities.contains(&quality) =>
			{
				QualitySelection::Auto
			}
			quality => quality,
		}
	}

	/// How far a live stream is behind the broadcast, or was when it last played on.
	#[must_use]
	pub fn latency(&self, cx: &App) -> Option<Duration> {
		self.engine(cx)?.latency()
	}

	/// How far Twitch's clock is ahead of this device's, once the stream told of it.
	#[must_use]
	pub fn clock_offset(&self, cx: &App) -> Option<SignedDuration> {
		self.engine(cx)?.clock_offset()
	}

	/// How far the program is through the ads that Twitch put into it, while one plays. A video
	/// stays where it is for that time.
	#[must_use]
	pub fn ad(&self, cx: &App) -> Option<AdProgress> {
		self.engine(cx)?.ad()
	}

	fn engine<'a>(&self, cx: &'a App) -> Option<&'a Engine> {
		self.current.as_ref()?.engine(cx)
	}

	/// Loads the program from where it is, and plays it if `plays`.
	fn load_again(&mut self, plays: bool, cx: &mut Context<Self>) {
		if let Some(current) = self.current.take() {
			self.load(current.program, current.position, plays, cx);
		}
	}

	fn load(&mut self, program: Program, position: Duration, plays: bool, cx: &mut Context<Self>) {
		let preferences = self.preferences.read(cx).preferences();
		let low_latency = preferences.playback.low_latency;
		let (client, ad_proxy) = (self.client.clone(), preferences.ad_proxy.clone());
		let (source, codecs) = (program.source.clone(), host::supported_codecs(cx));
		let load = cx.spawn(async move |this, cx| {
			let opened = async {
				let access = Access {
					position,
					client,
					codecs: codecs.await?,
					low_latency,
					ad_proxy,
				};
				let opening = source.open(access);
				cx.background_executor().spawn(opening).await
			}
			.await;
			// Nothing is left to play the program once the controller is gone.
			let _ = this.update(cx, |this, cx| this.loaded(opened, low_latency, cx));
		});
		let may_play = self.may_play();
		self.current = Some(Current {
			program,
			stream: Stream::Loading { _load: load },
			position,
			is_playing: plays && may_play,
			resumes: plays && !may_play,
		});
		self.changed(cx);
	}

	fn loaded(
		&mut self, opened: Result<HlsSession, PlayerError>, low_latency: bool,
		cx: &mut Context<Self>,
	) {
		let Some(current) = &mut self.current else {
			return;
		};
		match opened {
			Ok(playlists) => {
				let mode = if current.is_live() {
					Mode::Live { low_latency }
				} else {
					Mode::Video {
						start: current.position,
					}
				};
				let (quality, is_playing) = (self.quality, current.is_playing);
				let engine = cx.new(|cx| Engine::new(playlists, mode, quality, is_playing, cx));
				current.stream = Stream::Open {
					_changes: cx
						.observe(&engine, |this, engine, cx| this.engine_changed(&engine, cx)),
					engine,
				};
			}
			Err(error) => current.fail(error),
		}
		self.changed(cx);
	}

	fn engine_changed(&mut self, engine: &Entity<Engine>, cx: &mut Context<Self>) {
		let Some(current) = &mut self.current else {
			return;
		};
		if let Some(playback) = engine.read(cx).playback() {
			current.position = playback.position;
			current.is_playing = playback.playing && !playback.ended;
		}
		if engine.read(cx).is_left_behind() {
			let plays = current.is_playing;
			return self.load_again(plays, cx);
		}
		if let Some(error) = engine.update(cx, |engine, _| engine.take_error()) {
			current.fail(error);
		}
		self.changed(cx);
	}

	fn act(&mut self, command: SessionCommand, cx: &mut Context<Self>) {
		let position = self.position();
		match command {
			SessionCommand::Play => self.set_playing(true, cx),
			SessionCommand::Pause | SessionCommand::Stop => self.set_playing(false, cx),
			SessionCommand::SeekTo(position) => self.seek_to(position, cx),
			SessionCommand::SeekBack if let Some(position) = position => {
				self.seek_to(position.saturating_sub(SKIP), cx);
			}
			SessionCommand::SeekForward if let Some(position) = position => {
				self.seek_to(position + SKIP, cx);
			}
			// The media controls offer no other.
			_ => {}
		}
	}

	fn activity_changed(&mut self, activity: Activity, cx: &mut Context<Self>) {
		self.activity = activity;
		match (self.picture_in_picture, activity) {
			(PictureInPicture::Leaving, Activity::Stopped) => {
				return self.dismiss_picture_in_picture(cx);
			}
			(PictureInPicture::Leaving, Activity::Resumed) => {
				self.picture_in_picture = PictureInPicture::Closed;
			}
			_ => {}
		}
		self.settle(cx);
	}

	fn picture_in_picture_changed(&mut self, is_open: bool, cx: &mut Context<Self>) {
		self.picture_in_picture = match (is_open, self.picture_in_picture, self.activity) {
			(true, ..) => PictureInPicture::Open,
			(false, PictureInPicture::Open, Activity::Stopped) => {
				return self.dismiss_picture_in_picture(cx);
			}
			(false, PictureInPicture::Open, Activity::Started) => PictureInPicture::Leaving,
			(false, shown, Activity::Started | Activity::Stopped) => shown,
			(false, _, Activity::Resumed) => PictureInPicture::Closed,
		};
		cx.notify();
	}

	fn dismiss_picture_in_picture(&mut self, cx: &mut Context<Self>) {
		self.picture_in_picture = PictureInPicture::Closed;
		if self.current.is_some() {
			self.close(cx);
			cx.emit(PlayerEvent::PictureInPictureDismissed);
		}
	}

	/// Whether the user sees the app, or it may play without that.
	fn may_play(&self) -> bool {
		self.activity != Activity::Stopped
			|| (self.quality == QualitySelection::AudioOnly
				&& matches!(self.media_controls, Controls::On { .. }))
	}

	/// Pauses the program if it may not play now, and plays it on once it may again.
	fn settle(&mut self, cx: &mut Context<Self>) {
		let wants_to_play =
			(self.current.as_ref()).is_some_and(|current| current.is_playing || current.resumes);
		let is_playing = (self.current.as_ref()).is_some_and(|current| current.is_playing);
		if wants_to_play && is_playing != self.may_play() {
			self.set_playing(true, cx);
		} else {
			self.changed(cx);
		}
	}

	fn changed(&mut self, cx: &mut Context<Self>) {
		self.present(cx);
		let is_playing = self.state(cx) == Some(PlayerState::Playing);
		let watched = self.current.as_ref().filter(|_| is_playing);
		self.watch_time
			.watch(watched.and_then(Current::live_channel), cx);
		cx.notify();
	}

	fn present(&mut self, cx: &mut Context<Self>) {
		let presentation = self.presentation(cx);
		self.presenter.present(&presentation, cx);

		let now_playing = self.now_playing(cx).filter(|_| self.may_play());
		match (&mut self.media_controls, now_playing) {
			(_, None) => self.media_controls = Controls::Off,
			(Controls::On { controls, .. }, Some(now_playing)) => controls.show(&now_playing, cx),
			(Controls::Ended, Some(_)) => {}
			(Controls::Off, Some(now_playing)) => {
				// Android lets an app start the service only while the user sees the app.
				let (controls, commands) = MediaControls::open(now_playing, cx);
				self.media_controls = Controls::On {
					controls,
					_commands: follow(cx, commands, Self::act, |this, reason, cx| {
						log_end(this, reason, cx);
						this.media_controls = Controls::Ended;
						if this.activity == Activity::Stopped {
							this.close(cx);
						}
					}),
				};
			}
		}
	}

	fn presentation(&self, cx: &App) -> Presentation {
		let shows_video = matches!(
			self.state(cx),
			Some(PlayerState::Buffering | PlayerState::Playing)
		) && self.quality != QualitySelection::AudioOnly;
		let preferences = self.preferences.read(cx).preferences().playback;
		Presentation {
			keeps_screen_on: shows_video,
			picture_in_picture: (shows_video && preferences.picture_in_picture)
				.then(|| host::picture_in_picture(self.video_bounds)),
		}
	}

	/// What Android's media controls show of the program, while it plays or is paused.
	fn now_playing(&self, cx: &App) -> Option<NowPlaying> {
		let state = match self.state(cx)? {
			PlayerState::Buffering => SessionPlaybackState::Buffering,
			PlayerState::Playing => SessionPlaybackState::Playing,
			PlayerState::Paused => SessionPlaybackState::Paused,
			PlayerState::Ended | PlayerState::Failed => return None,
		};
		let program = self.program()?;
		Some(NowPlaying {
			metadata: Metadata {
				title: program.title.clone(),
				artist: program.channel.clone(),
				artwork: program.artwork.clone(),
			},
			player: self.video(cx),
			timeline: SessionTimeline::new(self.position().unwrap_or_default(), state)
				.with_duration(self.duration(cx)),
		})
	}
}

impl Current {
	fn is_live(&self) -> bool {
		self.live_channel().is_some()
	}

	/// The login of the channel whose live stream it is.
	fn live_channel(&self) -> Option<&str> {
		match &self.program.source {
			ProgramSource::Live { login } => Some(login),
			ProgramSource::Video { .. } => None,
		}
	}

	fn engine<'a>(&self, cx: &'a App) -> Option<&'a Engine> {
		match &self.stream {
			Stream::Open { engine, .. } => Some(engine.read(cx)),
			Stream::Loading { .. } | Stream::Failed(_) => None,
		}
	}

	fn playback<'a>(&self, cx: &'a App) -> Option<&'a Playback> {
		self.engine(cx)?.playback()
	}

	fn fail(&mut self, error: PlayerError) {
		log::warn!("the program does not play: {error}");
		self.stream = Stream::Failed(error);
		self.is_playing = false;
		self.resumes = false;
	}
}
