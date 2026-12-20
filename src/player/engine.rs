//! One program that plays: its playlists, and the player that loads them.

use std::cmp::Reverse;
use std::time::{Duration, Instant};

use gpui::android::HostError;
use gpui::prelude::*;
use gpui::{Task, TaskExt};
use gpui_android_video::{
	Audio, AudioContentType, AudioUsage, Media, Playback, Player, TimedMetadata, Track, TrackKind,
	TrackSelection, WakeMode,
};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::watch;

use super::error::PlayerError;
use super::hls::{AdProgress, HlsSession, HlsStatus, Quality, QualitySelection};
use super::host::{follow, log_end, tell};
use super::latency::{EMSG_SCHEMES, Measurement, estimate, recorded_at_ms};
use super::speed::{LOW_LATENCY_BUFFERING, SpeedControl};

/// Media3's `ERROR_CODE_BEHIND_LIVE_WINDOW`, after which a player plays on from the live edge.
const BEHIND_LIVE_WINDOW: i32 = 1002;
/// How often the player is asked how far it is while it plays.
const POLL_INTERVAL: Duration = Duration::from_millis(500);
/// A seek to the live edge by less than this is not worth the pause that it takes.
const MIN_LIVE_SEEK: Duration = Duration::from_millis(100);
/// The same for a seek to where Media3 starts a stream. That place moves on by a segment of two
/// seconds at a time, and the player loads for about a second there.
const MIN_RESTART: Duration = Duration::from_secs(3);
/// How far a video can play on between two times that the player tells where it is.
const MAX_STEP: Duration = Duration::from_secs(2);

/// How an [`Engine`] plays.
#[derive(Debug, Clone, Copy)]
pub(super) enum Mode {
	Live { low_latency: bool },
	Video { start: Duration },
}

/// Plays one program. Dropping it stops the playback, the server of the playlists and everything
/// that they load.
#[derive(Debug)]
pub(super) struct Engine {
	player: Player,
	is_live: bool,
	/// What the player does, with its places in a video rather than in the playlists of that.
	playback: Option<Playback>,
	/// Where a video is, or starts.
	position: Duration,
	/// Whether the playlists of a video have moved on past where that is.
	is_left_behind: bool,
	tracks: Vec<Track>,
	quality: QualitySelection,
	/// What the player was told to play of the video.
	video: TrackSelection,
	/// What the playlists told.
	status: watch::Receiver<HlsStatus>,
	measurement: Option<Measurement>,
	latency: Option<Duration>,
	ad: Option<AdProgress>,
	/// Adjusts the speed of a low-latency stream.
	speed: Option<SpeedControl>,
	error: Option<PlayerError>,
	polling: Option<Task<()>>,
	_streams: [Task<()>; 3],
	_playlists: HlsSession,
}

impl Engine {
	pub(super) fn new(
		playlists: HlsSession, mode: Mode, quality: QualitySelection, playing: bool,
		cx: &mut Context<Self>,
	) -> Self {
		let low_latency = matches!(mode, Mode::Live { low_latency: true });
		let (player, playback) = Player::open(cx, &Media {
			playing,
			buffering: low_latency.then_some(LOW_LATENCY_BUFFERING),
			id3_emsg_schemes: EMSG_SCHEMES,
			audio: Audio {
				content_type: Some(AudioContentType::Movie),
				usage: Some(AudioUsage::Media),
				..Audio::new()
			},
			// The player streams on in the background while the screen is off.
			wake_mode: Some(WakeMode::Network),
			..Media::new(playlists.master_url())
		});
		let tracks = player.tracks(cx, TrackKind::Video);
		let metadata = player.metadata(cx);
		let mut engine = Self {
			player,
			is_live: matches!(mode, Mode::Live { .. }),
			playback: None,
			position: match mode {
				Mode::Live { .. } => Duration::ZERO,
				Mode::Video { start } => start,
			},
			is_left_behind: false,
			tracks: Vec::new(),
			quality,
			video: TrackSelection::Auto,
			status: playlists.status(),
			measurement: None,
			latency: None,
			ad: None,
			speed: low_latency.then(SpeedControl::new),
			error: None,
			polling: None,
			_streams: [
				follow(cx, playback, Self::played, |engine, reason, cx| {
					let error =
						reason.unwrap_or_else(|| HostError::Failed("the player closed".into()));
					engine.error = Some(error.into());
					cx.notify();
				}),
				follow(
					cx,
					tracks,
					|engine, tracks, cx| {
						engine.tracks = tracks;
						engine.pick_video(cx);
						cx.notify();
					},
					log_end,
				),
				follow(
					cx,
					metadata,
					|engine, metadata, _| engine.measure(&metadata),
					log_end,
				),
			],
			_playlists: playlists,
		};
		engine.pick_video(cx);
		engine
	}

	pub(super) const fn player(&self) -> Player {
		self.player
	}

	/// What the player does, once it has told.
	pub(super) fn playback(&self) -> Option<&Playback> {
		self.playback.as_ref()
	}

	/// Takes why the playback stopped, if it did. The engine plays no more then.
	pub(super) fn take_error(&mut self) -> Option<PlayerError> {
		self.error.take()
	}

	/// Whether a video can only play on once its playlists are loaded anew from where it is.
	pub(super) fn is_left_behind(&self) -> bool {
		self.is_left_behind
	}

	/// Whether the player can go to any place in its video. Otherwise the playlists have to be
	/// loaded anew from there.
	pub(super) fn has_whole_video(&self) -> bool {
		let is_read = (self.playback.as_ref()).is_some_and(|playback| playback.duration.is_some());
		is_read && self.status.borrow().video_part.is_none()
	}

	/// How far a live stream was behind the broadcast when it last played on.
	pub(super) fn latency(&self) -> Option<Duration> {
		self.latency
	}

	/// How far Twitch's clock is ahead of this device's, once the playlists told of it.
	pub(super) fn clock_offset(&self) -> Option<SignedDuration> {
		let offset_ms = self.status.borrow().server_clock_offset_ms?;
		Some(SignedDuration::from_millis(offset_ms))
	}

	pub(super) fn ad(&self) -> Option<AdProgress> {
		self.ad
	}

	/// The qualities that the user can choose from, best first.
	pub(super) fn qualities(&self) -> Vec<Quality> {
		let mut qualities: Vec<Quality> = self.tracks.iter().filter_map(quality_of).collect();
		qualities.sort_unstable_by_key(|quality| Reverse(*quality));
		qualities.dedup();
		qualities
	}

	/// Plays `quality`, or what the connection allows if the program doesn't have it.
	pub(super) fn select_quality(&mut self, quality: QualitySelection, cx: &Context<Self>) {
		self.quality = quality;
		self.pick_video(cx);
	}

	/// Plays on, or pauses. A live stream plays on from the live edge.
	pub(super) fn set_playing(&mut self, playing: bool, cx: &Context<Self>) {
		let is_paused = self
			.playback
			.as_ref()
			.is_some_and(|playback| !playback.playing);
		if playing && self.is_live && is_paused {
			self.measurement = None;
			tell(cx, self.player.seek_to_live(cx));
		}
		tell(cx, self.player.set_playing(cx, playing));
	}

	/// Moves a video that [the player has whole](Self::has_whole_video) to `position`.
	pub(super) fn seek_to(&mut self, position: Duration, cx: &mut Context<Self>) {
		// The position stays where the user put it until the player tells of the seek.
		if let Some(playback) = &mut self.playback {
			playback.position = position;
		}
		tell(cx, self.player.seek_to(cx, position));
		cx.notify();
	}

	/// Moves a live stream to the live edge, unless it is there.
	pub(super) fn seek_to_live(&mut self, cx: &Context<Self>) {
		let now = Instant::now();
		let measured = (self.measurement).and_then(|measurement| measurement.latency(now));
		let Some((latency, speed)) = measured.zip(self.speed.as_ref()) else {
			return tell(cx, self.player.seek_to_live(cx));
		};
		let target = speed.target();
		let behind = latency.saturating_sub(target);
		// Media3 starts a stream further behind than a good connection allows. But the target can be
		// further behind still, such as just after the connection was gone.
		if (self.behind_live_start()).is_some_and(|start| start > behind.max(MIN_RESTART)) {
			self.measurement = None;
			return tell(cx, self.player.seek_to_live(cx));
		}
		if behind <= MIN_LIVE_SEEK {
			return;
		}
		self.measurement = Some(Measurement::new(target, now));
		let (player, playback) = (self.player, self.player.playback(cx));
		cx.spawn(async move |_, cx| {
			// The position is from the start of what the stream still has, which moves on.
			let position = playback.await?.position;
			cx.update(|cx| player.seek_to(cx, position + behind)).await
		})
		.detach_and_log_err(cx);
	}

	/// How far what plays is behind where Media3 starts the stream.
	fn behind_live_start(&self) -> Option<Duration> {
		let playback = self.playback.as_ref()?;
		let playback_ms = recorded_at_ms(playback.live?, playback.position)?;
		let start_ms = self.status.borrow().live_start_ms?;
		u64::try_from(start_ms - playback_ms)
			.ok()
			.map(Duration::from_millis)
	}

	fn pick_video(&mut self, cx: &Context<Self>) {
		let video = match self.quality {
			QualitySelection::Auto => TrackSelection::Auto,
			QualitySelection::AudioOnly => TrackSelection::Off,
			QualitySelection::Fixed(quality) => (self.tracks.iter())
				.find(|track| quality_of(track) == Some(quality))
				.map_or(TrackSelection::Auto, |track| {
					TrackSelection::Track(track.id.clone())
				}),
		};
		if video != self.video {
			tell(
				cx,
				self.player
					.select_track(cx, TrackKind::Video, video.clone()),
			);
			self.video = video;
		}
	}

	fn measure(&mut self, metadata: &TimedMetadata) {
		if let Some(server_ms) = self.server_ms()
			&& let Some(measurement) = Measurement::read(metadata, server_ms, Instant::now())
		{
			self.measurement = Some(measurement);
		}
	}

	/// Twitch's time, in milliseconds since the Unix epoch, once the playlists told of it.
	fn server_ms(&self) -> Option<i64> {
		let offset_ms = self.status.borrow().server_clock_offset_ms?;
		Some(Timestamp::now().as_millisecond() + offset_ms)
	}

	/// Takes in what the player does now.
	fn played(&mut self, mut playback: Playback, cx: &mut Context<Self>) {
		if (playback.error)
			.take_if(|error| error.code == BEHIND_LIVE_WINDOW)
			.is_some()
		{
			if self.is_live {
				tell(cx, self.player.seek_to_live(cx));
				tell(cx, self.player.prepare(cx));
			} else {
				self.is_left_behind = true;
			}
		}
		if let Some(error) = playback.error.take() {
			self.error = Some(PlayerError::Playback(error));
		}
		let playback_ms = playback
			.live
			.and_then(|live| recorded_at_ms(live, playback.position));
		self.ad = playback_ms
			.and_then(|playback_ms| AdProgress::at(&self.status.borrow().ad_cues, playback_ms));
		if self.is_live {
			self.follow_live_edge(&playback, playback_ms, cx);
		} else {
			self.follow_video(&mut playback, playback_ms);
		}
		if !playback.is_playing {
			self.polling = None;
		} else if self.polling.is_none() {
			self.polling = Some(self.poll(cx));
		}
		self.playback = Some(playback);
		cx.notify();
	}

	/// Works out where the player is in its video, and changes `playback` to tell that.
	/// `playback_ms` is where it is on the timeline of the playlists, if they have one.
	fn follow_video(&mut self, playback: &mut Playback, playback_ms: Option<i64>) {
		let ahead = playback.buffered.saturating_sub(playback.position);
		if playback.duration.is_none() {
			playback.position = self.position;
		} else if let HlsStatus {
			video_part: Some(part),
			ad_cues,
			..
		} = &*self.status.borrow()
		{
			let position = playback_ms.map_or(part.offset + playback.position, |playback_ms| {
				part.position_at(playback_ms, ad_cues)
			});
			// A player that the part has moved past tells the start of the part for where it is.
			let is_past = playback.position.is_zero() && position > self.position + MAX_STEP;
			self.is_left_behind |= is_past && playback.playing;
			if is_past {
				self.ad = None;
				playback.position = self.position;
			} else {
				playback.position = position;
			}
			playback.duration = Some(part.duration);
		}
		playback.buffered = playback.position + ahead;
		self.position = playback.position;
	}

	/// Works out where the player is in a live stream, and adjusts its speed to that.
	/// `recorded_ms` is when what plays was recorded, if the playlists tell.
	fn follow_live_edge(
		&mut self, playback: &Playback, recorded_ms: Option<i64>, cx: &Context<Self>,
	) {
		let now = Instant::now();
		if !playback.is_playing {
			self.measurement = None;
		}
		let measured = (self.measurement).and_then(|measurement| measurement.latency(now));
		if playback.is_playing {
			let estimated = || estimate(self.server_ms()?, recorded_ms?);
			self.latency = measured.or_else(estimated);
		}
		let Some(control) = &mut self.speed else {
			return;
		};
		let changed = match measured.filter(|_| self.ad.is_none()) {
			Some(latency) => {
				let ahead = playback.buffered.saturating_sub(playback.position);
				control.adjust(latency, ahead, now)
			}
			None => control.suspend(),
		};
		if let Some(speed) = changed {
			tell(cx, self.player.set_speed(cx, speed));
		}
	}

	/// Asks the player again and again what it does, since it tells only of changes.
	fn poll(&self, cx: &Context<Self>) -> Task<()> {
		let player = self.player;
		cx.spawn(async move |engine, cx| {
			loop {
				cx.background_executor().timer(POLL_INTERVAL).await;
				let playback = cx.update(|cx| player.playback(cx)).await;
				let playback = match playback {
					Ok(playback) => playback,
					Err(error) => return log::warn!("the player does not tell: {error}"),
				};
				if engine
					.update(cx, |engine, cx| engine.played(playback, cx))
					.is_err()
				{
					return;
				}
			}
		})
	}
}

/// The quality of a track that the phone can play.
fn quality_of(track: &Track) -> Option<Quality> {
	let height = track.height.filter(|_| track.supported)?;
	Some(Quality::new(height, track.frame_rate.map(f64::from)))
}
