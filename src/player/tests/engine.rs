//! What the player is told to do by what it and the playlists tell.

use std::time::{Duration, Instant};

use gpui::android::TestApp;
use gpui::prelude::*;
use gpui::{Context, Entity};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::runtime;

use super::host::Host;
use crate::player::engine::{Engine, Mode};
use crate::player::hls::mock_twitch::{live_session, video_session};
use crate::player::hls::{AdProgress, HlsSession, QualitySelection};

/// Twitch's time as a live stream loads. The device's clock is far from it, and how long loading
/// takes does not change it.
const SERVER_TIME: Timestamp = Timestamp::constant(1_785_000_000, 0);

struct Stream {
	host: Host,
	engine: Entity<Engine>,
	started: Instant,
}

impl Stream {
	fn new(low_latency: bool, ads: &str) -> Self {
		let playlist = format!(
			"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:1\n#EXT-X-DATERANGE:ID=\"playlist\",X-SERVER-TIME=\"{}\"\n{ads}#EXTINF:2,\n1.ts\n",
			SERVER_TIME.as_second(),
		);
		let mut stream = Self::play(live_session(&playlist), Mode::Live { low_latency });
		stream.plays_behind(Duration::from_secs(5));
		stream.host.take_calls();
		stream
	}

	fn play(playlists: impl Future<Output = HlsSession>, mode: Mode) -> Self {
		let started = Instant::now();
		let runtime = runtime::Builder::new_current_thread()
			.enable_all()
			.build()
			.unwrap();
		let playlists = runtime.block_on(playlists);
		let mut host = Host::new(TestApp::new());
		let engine = host.app.update(|cx| {
			cx.new(|cx| Engine::new(playlists, mode, QualitySelection::Auto, true, cx))
		});
		host.sync();
		Self {
			host,
			engine,
			started,
		}
	}

	/// Plays what was recorded `ago`, as of [`SERVER_TIME`].
	fn plays_behind(&mut self, ago: Duration) {
		let window = (SERVER_TIME - ago).as_millisecond();
		self.host.plays(&json!({
			"playing": true,
			"is_playing": true,
			"state": "ready",
			"live": {"offset_millis": 0, "window_start_epoch_millis": window - 60_000},
		}));
	}

	/// Has the stream tell that Twitch received what plays `ago`, as of [`SERVER_TIME`].
	fn tells(&mut self, ago: Duration) {
		let received = SERVER_TIME - ago;
		let segment = json!({"transc_r": received.as_millisecond()}).to_string();
		let text = json!({"id": "TXXX", "description": "segmentmetadata", "values": [segment]});
		(self.host).emit(
			"metadata",
			&json!({"position_millis": 60_000, "frames": [{"text": text}]}),
		);
	}

	fn update(&mut self, update: impl FnOnce(&mut Engine, &mut Context<Engine>)) {
		let engine = &self.engine;
		self.host.app.update(|cx| engine.update(cx, update));
		self.host.sync();
	}

	fn read<R>(&mut self, read: impl FnOnce(&Engine) -> R) -> R {
		let engine = &self.engine;
		self.host.app.update(|cx| read(engine.read(cx)))
	}

	/// Asserts that the latency was `seconds` at [`SERVER_TIME`], since when it grew by no more
	/// than the time that the test took.
	#[track_caller]
	fn assert_latency(&mut self, seconds: u64) {
		let latency = self.read(Engine::latency).expect("the latency is known");
		let expected = Duration::from_secs(seconds);
		let most = expected + self.started.elapsed();
		assert!(
			(expected..=most).contains(&latency),
			"{latency:?} is not from {expected:?} to {most:?}"
		);
	}

	/// The speed that the player was last told, if it was since the last time.
	fn speed(&mut self) -> Option<f64> {
		let calls = self.host.calls("set_speed");
		let speed = calls.last().map(|call| call["speed"].as_f64().unwrap());
		self.host.take_calls();
		speed
	}
}

const PAUSED: &str = r#"{"playing": false, "is_playing": false}"#;

#[test]
fn speeds_up_behind_the_live_edge_while_the_stream_tells_its_latency() {
	let mut stream = Stream::new(true, "");
	stream.assert_latency(5);
	assert_eq!(stream.speed(), None);

	stream.tells(Duration::from_secs(8));
	stream.plays_behind(Duration::from_secs(5));
	stream.assert_latency(8);
	let speed = stream.speed().unwrap();
	assert!((speed - 1.1).abs() < 0.001, "{speed}");

	let paused: Value = serde_json::from_str(PAUSED).unwrap();
	stream.host.plays(&paused);
	assert_eq!(stream.speed(), Some(1.));
	stream.assert_latency(8);

	// What the stream told before the pause holds no more.
	stream.plays_behind(Duration::from_secs(5));
	stream.assert_latency(5);
	assert_eq!(stream.speed(), None);
}

#[test]
fn loading_returns_to_the_streams_own_speed() {
	let mut stream = Stream::new(true, "");
	stream.tells(Duration::from_secs(8));
	stream.plays_behind(Duration::from_secs(5));
	assert!(stream.speed().is_some());
	stream
		.host
		.plays(&json!({"is_playing": false, "state": "buffering"}));
	assert_eq!(stream.speed(), Some(1.));
}

#[test]
fn a_stream_without_low_latency_keeps_its_speed() {
	let mut stream = Stream::new(false, "");
	stream.tells(Duration::from_secs(20));
	stream.plays_behind(Duration::from_secs(5));
	stream.assert_latency(20);
	assert_eq!(stream.speed(), None);
}

#[test]
fn ads_play_at_their_own_speed() {
	let start = SERVER_TIME - Duration::from_secs(20);
	let ad = |id: u32| {
		let start = start + Duration::from_secs(u64::from(id) * 30);
		format!(
			"#EXT-X-DATERANGE:ID=\"stitched-ad-{id}\",CLASS=\"twitch-stitched-ad\",START-DATE=\"{start}\",DURATION=30,X-TV-TWITCH-AD-POD-LENGTH=\"2\",X-TV-TWITCH-AD-POD-POSITION=\"{id}\",X-TV-TWITCH-AD-COMMERCIAL-ID=\"1\"\n"
		)
	};
	let mut stream = Stream::new(true, &format!("{}{}", ad(0), ad(1)));
	let progress: Option<AdProgress> = stream.read(Engine::ad);
	let progress = progress.unwrap();
	assert_eq!((progress.current, progress.total), (1, 2));
	assert_eq!(progress.remaining, Duration::from_secs(45));
	stream.tells(Duration::from_secs(8));
	stream.plays_behind(Duration::from_secs(5));
	assert_eq!(stream.speed(), None);

	// Before the ads.
	stream.plays_behind(Duration::from_secs(30));
	assert_eq!(stream.read(Engine::ad), None);
	assert!(stream.speed().is_some());
	stream.plays_behind(Duration::from_secs(5));
	assert_eq!(stream.speed(), Some(1.));
}

#[test]
fn asks_the_player_where_it_is_only_while_it_plays() {
	let mut stream = Stream::new(true, "");
	let asks = |host: &mut Host| !host.calls("current_playback").is_empty();
	stream.host.playback["position_millis"] = json!(61_000);
	stream.host.wait_until("a question to the player", asks);
	let engine = stream.engine.clone();
	stream.host.wait_until("the answer", |host| {
		host.app.update(|cx| {
			let playback = engine.read(cx).playback();
			playback.is_some_and(|playback| playback.position == Duration::from_secs(61))
		})
	});

	let paused: Value = serde_json::from_str(PAUSED).unwrap();
	stream.host.plays(&paused);
	stream.host.take_calls();
	for _ in 0..140 {
		stream.host.run();
	}
	assert!(!asks(&mut stream.host));
}

#[test]
fn a_player_that_the_stream_left_behind_goes_on_at_the_live_edge() {
	let mut stream = Stream::new(true, "");
	stream.host.plays(&json!({
		"state": "idle",
		"is_playing": false,
		"error": {"code": 1002, "message": "ERROR_CODE_BEHIND_LIVE_WINDOW"},
	}));
	assert_eq!(stream.host.take_calls(), ["seek_to_live", "prepare"]);
	stream.update(|engine, _| assert!(engine.take_error().is_none()));
}

#[test]
fn seeks_to_the_live_edge_never_go_back() {
	let mut stream = Stream::new(true, "");
	let seek = |stream: &mut Stream| {
		stream.update(|engine, cx| engine.seek_to_live(cx));
		stream.host.run();
	};
	seek(&mut stream);
	assert_eq!(stream.host.take_calls(), ["seek_to_live"]);

	stream.tells(Duration::from_secs(8));
	stream.plays_behind(Duration::from_secs(5));
	stream.host.take_calls();
	stream.host.playback["position_millis"] = json!(62_000);
	seek(&mut stream);
	// From 8 seconds behind to where 2 seconds that are loaded ahead allow, of at least 6 seconds.
	let position = stream.host.calls("seek_to")[0]["millis"].as_u64().unwrap();
	assert!((63_000..=65_000).contains(&position), "{position}");
	stream.host.take_calls();

	// It is there now.
	seek(&mut stream);
	assert_eq!(stream.host.take_calls(), [""; 0]);
}

#[test]
fn a_seek_to_the_live_edge_leaves_what_is_loaded_after_the_connection_was_gone() {
	// The last is of a channel that does not broadcast with low latency.
	for playlist in ["#EXT-X-TWITCH-PREFETCH:2.ts", "#EXT-X-TARGETDURATION:6"] {
		assert_leaves_what_is_loaded(playlist);
	}
}

fn assert_leaves_what_is_loaded(playlist: &str) {
	// Media3 starts the streams within the first 1.5 seconds of it.
	let playlist_start = SERVER_TIME - Duration::from_secs(6);
	let mut stream = Stream::new(
		true,
		&format!("#EXT-X-PROGRAM-DATE-TIME:{playlist_start}\n{playlist}\n"),
	);
	let mut seek = |behind| {
		stream.tells(Duration::from_secs(behind));
		stream.plays_behind(Duration::from_secs(behind));
		stream.host.take_calls();
		stream.update(|engine, cx| engine.seek_to_live(cx));
		stream.host.run();
		stream.host.take_calls()
	};
	assert_eq!(seek(20), ["seek_to_live"]);
	// The target is still further behind than these, and loading takes what a seek would gain.
	assert_eq!(seek(6), [""; 0]);
	assert_eq!(seek(3), [""; 0]);
}

/// When the part of the video starts that the playlists list, and the ad in it.
const PART_START: &str = "2026-07-28T12:00:00Z";

/// A player that started 605 seconds into a video whose playlists list 30 seconds from 600 on,
/// after an ad of 15 seconds and before another.
fn stitched_video() -> Stream {
	let playlist = format!(
		"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-IVS-TOTALDURATION:3600\n#EXT-X-IVS-CONTENT-OFFSET:600\n#EXT-X-DATERANGE:ID=\"stitched-ad-1\",START-DATE=\"{PART_START}\",DURATION=15\n#EXT-X-DATERANGE:ID=\"stitched-ad-2\",START-DATE=\"2026-07-28T12:00:45Z\",DURATION=10\n#EXT-X-PROGRAM-DATE-TIME:{PART_START}\n#EXTINF:15,\nad.ts\n#EXTINF:30,\n60.ts\n"
	);
	Stream::play(video_session(&playlist), Mode::Video {
		start: Duration::from_secs(605),
	})
}

/// What a player does that is `position` seconds into what the playlists list, which starts
/// `moved` seconds after they first did.
fn in_part(position: u64, moved: i64) -> Value {
	let start: Timestamp = PART_START.parse().unwrap();
	json!({
		"playing": true,
		"is_playing": true,
		"position_millis": position * 1_000,
		"buffered_millis": (position + 10) * 1_000,
		"duration_millis": 45_000,
		"live": {
			"offset_millis": 0,
			"window_start_epoch_millis": start.as_millisecond() + moved * 1_000,
		},
	})
}

#[test]
fn a_video_with_ads_is_told_as_a_whole() {
	let mut video = stitched_video();
	let seconds = |video: &mut Stream| {
		video.read(|engine| {
			let playback = engine.playback().unwrap();
			assert_eq!(playback.duration, Some(Duration::from_hours(1)));
			let position = playback.position.as_secs();
			assert_eq!(playback.buffered.as_secs(), position + 10);
			position
		})
	};
	video.host.plays(&in_part(5, 0));
	assert_eq!(seconds(&mut video), 600);
	let ad = video.read(Engine::ad).unwrap();
	assert_eq!(ad.remaining, Duration::from_secs(10));
	assert!(!video.read(Engine::has_whole_video));

	video.host.plays(&in_part(20, 0));
	assert_eq!(seconds(&mut video), 605);
	assert_eq!(video.read(Engine::ad), None);
	// The playlists have moved on by the ad.
	video.host.plays(&in_part(8, 15));
	assert_eq!(seconds(&mut video), 608);
	assert!(!video.read(Engine::is_left_behind));
}

#[test]
fn a_video_with_ads_stays_where_the_user_paused_it() {
	let mut video = stitched_video();
	video.host.plays(&in_part(20, 0));
	let position = |video: &mut Stream| video.read(|e| e.playback().unwrap().position.as_secs());

	let mut moved_past = in_part(0, 47);
	moved_past["playing"] = json!(false);
	moved_past["is_playing"] = json!(false);
	video.host.plays(&moved_past);
	assert_eq!(position(&mut video), 605);
	// The playlists start in the second ad now, which the player has not come to.
	assert_eq!(video.read(Engine::ad), None);
	assert!(!video.read(Engine::is_left_behind));

	video.host.plays(&json!({"playing": true}));
	assert_eq!(position(&mut video), 605);
	assert!(video.read(Engine::is_left_behind));
}
