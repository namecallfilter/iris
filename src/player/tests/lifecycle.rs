//! What plays as the user leaves the app and comes back, and what is left once it stops.

use serde_json::{Value, json};

use super::phone::{Phone, live};
use crate::player::hls::QualitySelection;
use crate::player::{PlayerController, PlayerEvent, PlayerState};

/// The streams that the controller has open while nothing plays.
const IDLE: [&str; 2] = ["media_actions", "picture_in_picture_changes"];

fn plays_in_the_background(phone: &Phone) -> bool {
	phone.host.stream("audio_playback").is_some()
}

fn set_playing(phone: &Phone) -> Vec<bool> {
	let calls = phone.host.calls("set_playing").into_iter();
	calls.map(|call| call["playing"] == true).collect()
}

/// Has the player do what it was last told.
fn obey(phone: &mut Phone) {
	let playing = *set_playing(phone).last().unwrap();
	phone
		.host
		.plays(&json!({"playing": playing, "is_playing": playing}));
	phone.host.take_calls();
}

fn assert_nothing_is_left(phone: &Phone) {
	assert_eq!(phone.media_session(), Value::Null);
	assert_eq!(
		phone.host.calls("set_keep_screen_on").last().unwrap()["keep_on"],
		false
	);
	let on_leave = phone.host.calls("set_picture_in_picture_on_leave");
	assert_eq!(on_leave.last().unwrap()["aspect_ratio"], Value::Null);
}

#[test]
fn nothing_is_left_of_a_program_that_is_closed() {
	let mut phone = Phone::watching("chess");
	assert!(plays_in_the_background(&phone));
	phone.update(PlayerController::close);
	assert_eq!(phone.host.streams(), IDLE);
	assert_nothing_is_left(&phone);
	assert_eq!(phone.state(), None);
}

#[test]
fn nothing_is_left_of_a_controller_that_is_dropped() {
	let mut phone = Phone::watching("chess");
	phone.controller = None;
	phone.host.app.update(|_| {});
	phone.host.sync();
	assert_eq!(phone.host.streams(), [""; 0]);
	assert_nothing_is_left(&phone);
}

#[test]
fn a_video_waits_for_the_user_to_come_back() {
	let mut phone = Phone::watching("chess");
	phone.leave();
	assert_eq!(set_playing(&phone), [false]);
	assert!(!plays_in_the_background(&phone));
	obey(&mut phone);
	assert_eq!(phone.state(), Some(PlayerState::Paused));

	// A headset's button does not play what the user can't see.
	phone.host.emit("media_actions", &json!("play"));
	assert_eq!(set_playing(&phone), [false]);
	phone.host.take_calls();

	phone.enter();
	assert!(plays_in_the_background(&phone));
	assert_eq!(phone.host.calls("seek_to_live").len(), 1);
	assert_eq!(set_playing(&phone), [true]);
}

#[test]
fn a_video_that_the_user_paused_stays_paused() {
	let mut phone = Phone::watching("chess");
	phone.update(|player, cx| player.set_playing(false, cx));
	obey(&mut phone);
	phone.leave();
	phone.enter();
	assert_eq!(set_playing(&phone), [false; 0]);
	assert_eq!(phone.state(), Some(PlayerState::Paused));
}

#[test]
fn a_program_that_loads_while_the_user_is_away_waits_too() {
	let mut phone = Phone::new();
	phone.update(|player, cx| player.open(live("chess"), cx));
	phone.leave();
	phone.wait_for_player();
	assert_eq!(phone.host.stream("playback").unwrap()["playing"], false);
	phone
		.host
		.plays(&json!({"playing": false, "is_playing": false}));
	phone.host.take_calls();
	phone.enter();
	assert_eq!(set_playing(&phone), [true]);
}

#[test]
fn audio_plays_on_in_the_background() {
	let mut phone = Phone::watching("chess");
	phone.select(QualitySelection::AudioOnly);
	let on_leave = phone.host.calls("set_picture_in_picture_on_leave");
	assert_eq!(on_leave.last().unwrap()["aspect_ratio"], Value::Null);
	phone.host.take_calls();

	phone.leave();
	assert_eq!(phone.host.take_calls(), [""; 0]);
	assert!(plays_in_the_background(&phone));
	assert_eq!(phone.state(), Some(PlayerState::Playing));

	phone.host.emit("media_actions", &json!("pause"));
	assert_eq!(set_playing(&phone), [false]);
	obey(&mut phone);
	assert!(plays_in_the_background(&phone));
	phone.host.emit("media_actions", &json!("play"));
	assert_eq!(set_playing(&phone), [true]);
}

#[test]
fn audio_stops_with_the_service_that_android_ends() {
	let mut phone = Phone::watching("chess");
	phone.select(QualitySelection::AudioOnly);
	phone.leave();
	phone.host.end("audio_playback");
	assert_eq!(phone.state(), None);
	assert_eq!(phone.host.streams(), IDLE);
	assert_nothing_is_left(&phone);
}

#[test]
fn a_service_that_ends_in_front_of_the_user_is_not_missed_until_they_leave() {
	let mut phone = Phone::watching("chess");
	phone.select(QualitySelection::AudioOnly);
	phone.host.end("audio_playback");
	phone.host.plays(&json!({}));
	assert_eq!(phone.state(), Some(PlayerState::Playing));
	assert!(!plays_in_the_background(&phone));

	phone.host.take_calls();
	phone.leave();
	assert_eq!(set_playing(&phone), [false]);
	obey(&mut phone);
	phone.enter();
	assert!(plays_in_the_background(&phone));
	assert_eq!(set_playing(&phone), [true]);
}

#[test]
fn only_a_video_that_plays_goes_into_picture_in_picture() {
	let mut phone = Phone::new();
	let enters = |phone: &Phone| {
		let calls = phone.host.calls("set_picture_in_picture_on_leave");
		calls
			.last()
			.is_some_and(|call| !call["aspect_ratio"].is_null())
	};
	phone.update(|player, cx| player.open(live("chess"), cx));
	assert!(enters(&phone));
	phone.wait_for_player();

	phone
		.host
		.plays(&json!({"playing": false, "is_playing": false}));
	assert!(!enters(&phone));
	phone
		.host
		.plays(&json!({"playing": true, "is_playing": true}));
	assert!(enters(&phone));
	phone.prefer(|preferences| preferences.playback.picture_in_picture = false);
	assert!(!enters(&phone));
	phone.prefer(|preferences| preferences.playback.picture_in_picture = true);
	assert!(enters(&phone));
	phone.host.plays(&json!({"state": "ended"}));
	assert!(!enters(&phone));
}

#[test]
fn plays_on_in_picture_in_picture() {
	let mut phone = Phone::watching("chess");
	phone.update(|player, cx| player.enter_picture_in_picture(cx));
	assert_eq!(phone.host.take_calls(), ["enter_picture_in_picture"]);
	phone.enter_picture_in_picture();
	assert!(phone.read(|player, _| player.is_in_picture_in_picture()));
	assert_eq!(phone.host.take_calls(), [""; 0]);
	assert!(plays_in_the_background(&phone));

	// The screen turns off and on.
	phone.host.app.activity_started(false);
	phone.host.sync();
	obey(&mut phone);
	phone.host.app.activity_started(true);
	phone.host.sync();
	assert_eq!(set_playing(&phone), [true]);
	obey(&mut phone);

	// The user goes back to the app.
	phone.host.emit("picture_in_picture_changes", &json!(false));
	assert!(!phone.read(|player, _| player.is_in_picture_in_picture()));
	phone.host.app.activity_resumed(true);
	phone.host.sync();
	assert_eq!(phone.state(), Some(PlayerState::Playing));
	assert_eq!(phone.take_events(), []);
	phone.leave();
	assert_eq!(phone.state(), Some(PlayerState::Paused));
}

#[test]
fn closing_the_picture_in_picture_window_closes_the_program() {
	let dismissed = [PlayerEvent::PictureInPictureDismissed];
	for tells_of_the_window_first in [true, false] {
		let mut phone = Phone::watching("chess");
		phone.enter_picture_in_picture();
		if tells_of_the_window_first {
			phone.host.emit("picture_in_picture_changes", &json!(false));
			assert_eq!(phone.state(), Some(PlayerState::Playing));
		}
		phone.host.app.activity_started(false);
		phone.host.sync();
		if !tells_of_the_window_first {
			phone.host.emit("picture_in_picture_changes", &json!(false));
		}
		assert_eq!(phone.state(), None);
		assert_eq!(phone.take_events(), dismissed);
		assert_eq!(phone.host.streams(), IDLE);
		assert_nothing_is_left(&phone);
	}
}
