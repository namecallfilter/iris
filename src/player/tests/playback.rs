use std::net::TcpStream;
use std::time::Duration;

use gpui::android::TestApp;
use reqwest::Url;
use serde_json::{Value, json};

use super::host::Host;
use super::phone::{Phone, SIGNATURE, TOKEN, live, video};
use crate::api::test_server::{Reply, Server};
use crate::player::hls::{Quality, QualitySelection, SupportedCodecs};
use crate::player::host::supported_codecs;
use crate::player::{PlayerController, PlayerError, PlayerState};

const FULL_HD: Quality = Quality {
	height: 1080,
	frame_rate: Some(60),
};
const HD: Quality = Quality {
	height: 720,
	frame_rate: Some(30),
};

fn track(id: &str, quality: Quality, supported: bool) -> Value {
	json!({
		"id": id,
		"height": quality.height,
		"frame_rate": quality.frame_rate,
		"supported": supported,
		"selected": true,
	})
}

/// Where the player loads the master playlist from.
fn master_url(phone: &Phone) -> Url {
	let player = phone.host.stream("playback").expect("a player is open");
	Url::parse(player["uri"].as_str().unwrap()).unwrap()
}

fn wait_until_closed(phone: &mut Phone, playlists: &Url) {
	let address = ("127.0.0.1", playlists.port().unwrap());
	(phone.host).wait_until("the end of the playlist server", |_| {
		TcpStream::connect(address).is_err()
	});
}

#[test]
fn the_codecs_besides_h264_are_those_that_the_phone_has_decoders_of() {
	let mut host = Host::new(TestApp::new());
	let codecs = host.app.update(|cx| supported_codecs(cx));
	host.sync();
	let codecs = host
		.app
		.block_on(codecs)
		.expect("the phone tells its decoders");
	assert_eq!(codecs, SupportedCodecs {
		hevc: true,
		av1: false
	});
}

#[test]
fn plays_a_live_stream() {
	let mut phone = Phone::new();
	assert_eq!(phone.state(), None);

	phone.update(|player, cx| player.open(live("chess"), cx));
	assert_eq!(phone.state(), Some(PlayerState::Buffering));
	let controls = phone
		.media_controls()
		.expect("Android's media controls are open");
	assert_eq!(controls["metadata"]["title"], "chess plays chess");
	assert_eq!(controls["commands"], "intercept");
	assert_eq!(phone.timeline()["state"], "buffering");
	phone.wait_for_player();
	assert_eq!(phone.request().body["variables"]["login"], "chess");
	assert_eq!(master_url(&phone).host_str(), Some("127.0.0.1"));
	let player = phone.host.stream("playback").unwrap();
	assert_eq!(player["playing"], true);
	assert_eq!(
		player["audio"],
		json!({"focus": true, "pause_when_noisy": true, "content_type": "movie", "usage": "media"}),
		"it gives way to calls and pauses as the headphones go"
	);
	assert_eq!(
		player["wake_mode"], "network",
		"it streams on with the screen off"
	);
	assert_eq!(player["id3_emsg_schemes"], json!(["urn:twitch:id3"]));
	assert_eq!(player["buffering"]["max_millis"], 6_000);
	assert_eq!(phone.state(), Some(PlayerState::Buffering));
	assert!(phone.read(PlayerController::video).is_some());

	phone.host.plays(&json!({}));
	assert_eq!(phone.state(), Some(PlayerState::Playing));
	let player = phone.host.stream("playback").unwrap()["player"].clone();
	assert_eq!(
		phone.host.calls("session_set_player").last().unwrap()["player"],
		player
	);
	let timeline = phone.timeline();
	assert_eq!(timeline["state"], "playing");
	assert_eq!(timeline["duration_millis"], Value::Null);
	assert_eq!(phone.read(|player, _| player.position()), None);
	assert_eq!(phone.read(PlayerController::duration), None);
	assert_eq!(
		phone.read(PlayerController::buffered_ahead),
		Some(Duration::from_secs(2))
	);
	phone.host.take_calls();

	phone.update(PlayerController::toggle_playing);
	phone
		.host
		.plays(&json!({"playing": false, "is_playing": false}));
	assert_eq!(phone.state(), Some(PlayerState::Paused));
	phone.update(PlayerController::toggle_playing);
	// What was next has passed meanwhile.
	let calls = phone.host.take_calls();
	assert!(
		calls.ends_with(&[
			"seek_to_live",
			"set_playing",
			"set_keep_screen_on",
			"set_picture_in_picture_on_leave",
			"session_set_timeline"
		]),
		"{calls:?}"
	);
}

#[test]
fn without_low_latency_the_player_loads_as_much_as_media3_does() {
	let mut phone = Phone::new();
	phone.prefer(|preferences| preferences.playback.low_latency = false);
	phone.watch(live("chess"));
	let player = phone.host.stream("playback").unwrap();
	assert_eq!(player["buffering"], Value::Null);
}

#[test]
fn plays_a_video_from_where_the_user_left_it() {
	let mut phone = Phone::new();
	phone.update(|player, cx| player.open(video(Duration::from_secs(90)), cx));
	phone.wait_for_player();
	assert_eq!(phone.request().body["variables"]["vodID"], "123");
	// The playlist tells the player where to start, which it does not know before it has read that.
	let start = Some(Duration::from_secs(90));
	assert_eq!(phone.read(|player, _| player.position()), start);
	phone.host.plays(&json!({
		"state": "buffering",
		"is_playing": false,
		"position_millis": 0,
		"duration_millis": null,
	}));
	assert_eq!(phone.read(|player, _| player.position()), start);

	phone.host.plays(&json!({
		"state": "ready",
		"is_playing": true,
		"position_millis": 90_000,
		"duration_millis": 3_600_000,
	}));
	let duration = Duration::from_hours(1);
	assert_eq!(phone.read(PlayerController::duration), Some(duration));
	assert_eq!(phone.timeline()["position_millis"], 90_000);
	assert_eq!(phone.timeline()["duration_millis"], 3_600_000);

	phone.host.take_calls();
	phone.ask(&json!({"command": "seek_to", "position_millis": 1_800_000}));
	assert_eq!(phone.host.calls("seek_to")[0]["millis"], 1_800_000);
	let position = Some(Duration::from_mins(30));
	assert_eq!(phone.read(|player, _| player.position()), position);
	assert_eq!(phone.timeline()["position_millis"], 1_800_000);
	phone.host.take_calls();
	phone.ask(&json!({"command": "seek_back"}));
	phone.ask(&json!({"command": "seek_forward"}));
	let seeks = phone.host.calls("seek_to").into_iter();
	let seeks: Vec<&Value> = seeks.map(|seek| &seek["millis"]).collect();
	assert_eq!(seeks, [1_790_000, 1_800_000]);

	phone.update(|player, cx| player.seek_to(Duration::from_hours(2), cx));
	assert_eq!(phone.read(|player, _| player.position()), Some(duration));
}

#[test]
fn a_video_that_the_player_cannot_move_is_loaded_from_there() {
	let mut phone = Phone::new();
	phone.update(|player, cx| player.open(video(Duration::ZERO), cx));
	phone.update(PlayerController::toggle_playing);
	phone.wait_for_player();
	let first = master_url(&phone);

	// The player has not read the video yet, so it may have only a part of it.
	let position = Duration::from_mins(5);
	phone.update(|player, cx| player.seek_to(position, cx));
	assert_eq!(phone.host.calls("seek_to"), [""; 0]);
	wait_until_closed(&mut phone, &first);
	phone.wait_for_player();
	assert_ne!(master_url(&phone), first);
	assert_eq!(phone.host.stream("playback").unwrap()["playing"], false);
	assert_eq!(phone.state(), Some(PlayerState::Paused));
	assert_eq!(phone.read(|player, _| player.position()), Some(position));
}

#[test]
fn a_video_that_twitch_moved_past_is_loaded_from_where_it_was() {
	let mut phone = Phone::new();
	phone.watch(video(Duration::ZERO));
	let left_behind = master_url(&phone);
	phone.host.plays(&json!({
		"state": "idle",
		"is_playing": false,
		"error": {"code": 1002, "message": "ERROR_CODE_BEHIND_LIVE_WINDOW"},
	}));
	assert_eq!(phone.state(), Some(PlayerState::Buffering));
	phone.wait_for_player();
	assert_ne!(master_url(&phone), left_behind);
	let position = Some(Duration::from_mins(1));
	assert_eq!(phone.read(|player, _| player.position()), position);
}

#[test]
fn a_video_starts_at_its_start_again_after_its_end() {
	let mut phone = Phone::new();
	phone.watch(video(Duration::ZERO));
	phone
		.host
		.plays(&json!({"state": "ended", "is_playing": false, "position_millis": 3_600_000}));
	assert_eq!(phone.state(), Some(PlayerState::Ended));
	phone.host.take_calls();

	phone.update(PlayerController::toggle_playing);
	assert_eq!(phone.host.calls("seek_to")[0]["millis"], 0);
	assert_eq!(phone.host.calls("set_playing")[0]["playing"], true);
}

#[test]
fn a_video_plays_on_from_where_the_user_goes_back_to_after_its_end() {
	let mut phone = Phone::new();
	phone.watch(video(Duration::ZERO));
	// The player does not have the whole video.
	phone
		.host
		.plays(&json!({"state": "ended", "is_playing": false, "duration_millis": null}));
	phone.update(|player, cx| player.seek_to(Duration::from_secs(30), cx));
	assert_eq!(phone.state(), Some(PlayerState::Buffering));
	phone.wait_for_player();
	assert_eq!(phone.host.stream("playback").unwrap()["playing"], true);
}

#[test]
fn a_video_that_a_call_silences_is_paused_until_then() {
	let mut phone = Phone::new();
	phone.watch(video(Duration::ZERO));
	phone.host.plays(&json!({"is_playing": false}));
	assert_eq!(phone.state(), Some(PlayerState::Paused));
	assert_eq!(phone.timeline()["state"], "paused");
	phone.host.take_calls();
	phone.update(PlayerController::toggle_playing);
	assert_eq!(phone.host.calls("set_playing")[0]["playing"], true);

	phone.host.plays(&json!({"is_playing": true}));
	assert_eq!(phone.state(), Some(PlayerState::Playing));
}

#[test]
fn a_live_stream_that_ended_is_loaded_again() {
	let mut phone = Phone::watching("chess");
	phone.request();
	phone
		.host
		.plays(&json!({"state": "ended", "is_playing": false}));
	let ended = master_url(&phone);
	phone.update(PlayerController::toggle_playing);
	assert_eq!(phone.state(), Some(PlayerState::Buffering));
	phone.wait_for_player();
	assert_ne!(master_url(&phone), ended);
	assert_eq!(phone.request().body["variables"]["login"], "chess");
}

#[test]
fn another_program_takes_the_place_of_the_one_before() {
	let mut phone = Phone::watching("chess");
	phone.request();
	let before = master_url(&phone);
	let controls = phone.media_controls().cloned();

	phone.update(|player, cx| player.open(live("go"), cx));
	assert_eq!(phone.host.streams(), [
		"picture_in_picture_changes",
		"background_session"
	]);
	assert_eq!(
		phone.media_controls().cloned(),
		controls,
		"the same media session goes on"
	);
	assert_eq!(phone.metadata()["title"], "go plays chess");
	let players = |phone: &Phone| {
		let calls = phone.host.calls("session_set_player").into_iter();
		calls.map(|call| call["player"].clone()).collect::<Vec<_>>()
	};
	assert_eq!(
		players(&phone),
		[Value::Null],
		"it waits for the next player"
	);
	wait_until_closed(&mut phone, &before);
	phone.wait_for_player();
	assert_eq!(phone.request().body["variables"]["login"], "go");
	phone.host.plays(&json!({}));
	assert_eq!(phone.state(), Some(PlayerState::Playing));
	let player = phone.host.stream("playback").unwrap()["player"].clone();
	assert_eq!(players(&phone).last(), Some(&player));
}

#[test]
fn a_program_that_is_closed_while_it_loads_never_plays() {
	let mut phone = Phone::with_twitch(Server::start(|_| Reply::Never));
	phone.update(|player, cx| player.open(live("chess"), cx));
	phone
		.host
		.wait_until("the request", |host| !host.calls("decoders").is_empty());
	phone.host.run();
	phone.request();
	phone.update(PlayerController::close);
	assert_eq!(phone.state(), None);
	assert_eq!(phone.media_controls(), None);
	assert_eq!(phone.host.streams(), ["picture_in_picture_changes"]);
}

#[test]
fn a_failure_shows_until_the_user_tries_again() {
	let mut phone = Phone::new();
	phone.watch(video(Duration::ZERO));
	let failed = master_url(&phone);
	phone.host.plays(&json!({
		"state": "idle",
		"is_playing": false,
		"position_millis": 120_000,
		"error": {"code": 2004, "message": "ERROR_CODE_IO_BAD_HTTP_STATUS"},
	}));
	assert_eq!(phone.state(), Some(PlayerState::Failed));
	let message = phone.read(|player, _| player.error().unwrap().to_string());
	assert!(message.contains("2004"), "{message}");
	assert_eq!(phone.host.stream("playback"), None);
	assert_eq!(phone.media_controls(), None);
	wait_until_closed(&mut phone, &failed);

	phone.host.take_calls();
	phone.update(PlayerController::retry);
	assert_eq!(phone.state(), Some(PlayerState::Buffering));
	phone.wait_for_player();
	let position = Some(Duration::from_mins(2));
	assert_eq!(phone.read(|player, _| player.position()), position);
}

#[test]
fn a_refusal_by_twitch_is_a_failure() {
	let mut phone = Phone::with_twitch(Server::start(|_| Reply::Status(503)));
	phone.update(|player, cx| player.open(live("chess"), cx));
	phone.host.take_calls();
	let controller = phone.controller().clone();
	phone.host.wait_until("the failure", |host| {
		host.app.update(|cx| controller.read(cx).error().is_some())
	});
	phone.read(|player, _| {
		assert!(matches!(player.error(), Some(PlayerError::Access(_))));
	});
	assert_eq!(phone.host.stream("playback"), None);
}

#[test]
fn offers_the_qualities_that_the_phone_can_play() {
	let mut phone = Phone::watching("chess");
	assert_eq!(phone.read(PlayerController::qualities), []);
	phone.select(QualitySelection::Fixed(HD));
	assert_eq!(phone.host.take_calls(), [""; 0]);

	let uhd = Quality {
		height: 2160,
		frame_rate: Some(60),
	};
	phone.host.emit(
		"tracks",
		&json!([
			track("main:0", HD, true),
			track("main:1", uhd, false),
			track("main:2", FULL_HD, true),
			track("main:3", FULL_HD, true),
			{"id": "main:4", "supported": true, "selected": false},
		]),
	);
	assert_eq!(phone.read(PlayerController::qualities), [FULL_HD, HD]);
	assert_eq!(phone.host.stream("tracks").unwrap()["kind"], "video");
	let call = &phone.host.calls("select_track")[0];
	assert_eq!(
		(&call["kind"], &call["selection"]),
		(&json!("video"), &json!({"track": "main:0"}))
	);
	phone.host.take_calls();

	for (quality, selection) in [
		(QualitySelection::Fixed(FULL_HD), json!({"track": "main:2"})),
		(QualitySelection::AudioOnly, json!("off")),
		(QualitySelection::Auto, json!("auto")),
	] {
		phone.select(quality);
		phone.select(quality);
		let calls = phone.host.calls("select_track");
		assert_eq!(calls.len(), 1);
		assert_eq!(calls[0]["selection"], selection);
		assert_eq!(phone.read(PlayerController::quality), quality);
		phone.host.take_calls();
	}
}

#[test]
fn the_quality_stays_for_the_next_program_that_has_it() {
	let mut phone = Phone::watching("chess");
	phone.host.emit(
		"tracks",
		&json!([track("main:0", HD, true), track("main:1", FULL_HD, true)]),
	);
	let fixed = QualitySelection::Fixed(FULL_HD);
	phone.select(fixed);

	phone.watch(live("go"));
	assert_eq!(phone.read(PlayerController::quality), fixed);
	phone
		.host
		.emit("tracks", &json!([track("main:0", HD, true)]));
	assert_eq!(
		phone.read(PlayerController::quality),
		QualitySelection::Auto
	);
	assert_eq!(phone.host.take_calls(), [""; 0]);

	phone.watch(live("chess"));
	phone
		.host
		.emit("tracks", &json!([track("main:0", FULL_HD, true)]));
	assert_eq!(phone.read(PlayerController::quality), fixed);
	assert_eq!(phone.host.take_calls(), ["select_track"]);
}

#[test]
fn nothing_shows_the_secrets_of_the_playback() {
	let mut phone = Phone::watching("chess");
	let controls = phone.media_controls().unwrap().to_string();
	let url = master_url(&phone);
	let secret = url.path_segments().unwrap().next().unwrap().to_owned();
	assert!(secret.len() >= 32);
	phone.host.plays(&json!({
		"state": "idle",
		"error": {"code": 2000, "message": "ERROR_CODE_IO_UNSPECIFIED"},
	}));
	let shown = phone.read(|player, _| {
		format!(
			"{player:?} {:?} {}",
			player.error(),
			player.error().unwrap()
		)
	});
	for hidden in [TOKEN, SIGNATURE, &secret] {
		assert!(!shown.contains(hidden), "{shown}");
		assert!(!controls.contains(hidden), "{controls}");
	}
}
