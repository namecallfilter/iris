mod chat;
mod phone;

use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{any, thread};

use gpui::android::{AppExt, DragEnded, RangeAction, SystemBarIcons};
use gpui::{Bounds, Pixels, point, px, size};
use gpui_android_wire::{NodeKind, PropId};
use serde_json::{Value, json};

use self::phone::{Phone, stream, video};
use super::overlay::CONTROLS_STAY;
use super::seek_bar::SeekBar;
use crate::api::test_server::Reply;
use crate::chat::test_room::operation;
use crate::player::{PlayerScreen, PlayerScreenEvent, Show};
use crate::ui::{ThemeMode, set_theme};

fn track(id: &str, height: u32, frame_rate: u32) -> Value {
	json!({
		"id": id,
		"height": height,
		"frame_rate": frame_rate,
		"supported": true,
		"selected": true,
	})
}

/// The arguments of the calls of `name` that the app made since the last time.
fn told(phone: &mut Phone, name: &str) -> Vec<Value> {
	let calls = phone.host.calls(name).into_iter().cloned().collect();
	phone.host.take_calls();
	calls
}

#[test]
fn an_upright_phone_shows_the_chat_under_the_video_and_a_turned_one_fills_the_screen() {
	let mut phone = Phone::watching_stream();
	let video = phone.video().expect("the video is shown");
	assert!(phone.tagged("chat").is_some());
	assert!(phone.says("Channel") && phone.says("Chess all day"));
	assert!(phone.has("Enter landscape"));

	phone.host.take_calls();
	phone.tap("Enter landscape");
	assert_eq!(told(&mut phone, "set_screen_orientation"), [
		json!({"orientation": "landscape"})
	]);
	phone.turn(true);
	assert_eq!(told(&mut phone, "set_fullscreen"), [
		json!({"fullscreen": true})
	]);
	assert_eq!(
		phone.video(),
		Some(video),
		"the video plays on in the same view"
	);
	assert!(
		phone.tagged("chat").is_none(),
		"the chat is closed at first"
	);

	phone.tap("Show chat");
	assert!(phone.tagged("chat").is_some());
	assert!(phone.tagged("chat-handle").is_some());
	phone.tap("Hide chat");
	assert!(phone.tagged("chat").is_none());

	phone.tap("Exit landscape");
	assert_eq!(told(&mut phone, "set_screen_orientation"), [
		json!({"orientation": "portrait"})
	]);
	phone.turn(false);
	assert_eq!(told(&mut phone, "set_fullscreen"), [
		json!({"fullscreen": false})
	]);
	assert_eq!(phone.video(), Some(video));
	assert!(phone.tagged("chat").is_some());
}

#[test]
fn the_system_bars_have_light_icons_over_the_video_that_fills_the_screen() {
	let icons = |phone: &mut Phone| {
		let screen = phone.screen();
		(screen.status_bar_icons, screen.navigation_bar_icons)
	};
	for (theme, upright) in [
		(ThemeMode::Light, SystemBarIcons::Dark),
		(ThemeMode::Dark, SystemBarIcons::Light),
	] {
		let mut phone = Phone::watching_stream();
		phone.screen().app.update(|cx| set_theme(theme, cx));
		phone.turn(true);
		let light = Some(SystemBarIcons::Light);
		assert_eq!(icons(&mut phone), (light, light), "{theme:?}");
		phone.turn(false);
		assert_eq!(
			icons(&mut phone),
			(Some(upright), Some(upright)),
			"{theme:?}"
		);
	}
}

#[test]
fn the_screen_is_not_rendered_again_as_the_video_plays_on() {
	let mut phone = Phone::watching_video();
	phone.player_tells(&json!({"position_millis": 61_000}));
	let rendered: Vec<&str> = phone.screen().app.update(|cx| {
		let renders = cx.last_renders().iter();
		renders.map(|render| render.view_type).collect()
	});
	assert!(
		rendered.contains(&any::type_name::<SeekBar>()),
		"the seek bar shows where the video is: {rendered:?}"
	);
	assert!(
		!rendered.contains(&any::type_name::<PlayerScreen>()),
		"{rendered:?}"
	);
}

#[test]
fn the_chat_beside_a_turned_video_keeps_the_width_that_the_user_gives_it() {
	let mut phone = Phone::watching_stream();
	phone.turn(true);
	phone.tap("Show chat");
	let handle = phone.tagged("chat-handle").unwrap();
	let width = |phone: &mut Phone| phone.preferences_now().playback.landscape_chat_width;
	assert_eq!(width(&mut phone), None);

	phone
		.screen()
		.app
		.range_action(handle, RangeAction::Increment);
	phone.sync();
	assert_eq!(width(&mut phone), Some((288. + 24.) / 800.));

	let value = phone.host.app.view(handle).drags.expect("the handle drags");
	let ended = DragEnded::Settled {
		snap: None,
		number: 1_000.,
	};
	phone.screen().app.drag_ended(value, ended);
	phone.sync();
	assert_eq!(
		width(&mut phone),
		Some(480. / 800.),
		"the video keeps its room"
	);
}

#[test]
fn the_controls_hide_while_the_video_plays_and_a_tap_shows_them() {
	let mut phone = Phone::watching_stream();
	assert!(phone.tagged("controls").is_some());
	let shown = Instant::now();
	phone.until("the controls' hiding", |phone| {
		phone.tagged("controls").is_none()
	});
	assert!(shown.elapsed() >= Duration::from_secs(2));

	phone.tap_video();
	assert!(phone.tagged("controls").is_some());
	phone.tap("Pause");
	assert_eq!(
		told(&mut phone, "set_playing").last().unwrap()["playing"],
		false
	);
	phone.player_tells(&json!({"playing": false, "is_playing": false}));
	phone.host.run();
	assert!(phone.has("Play"), "a paused video keeps its controls");
	phone.tap_video();
	assert!(phone.tagged("controls").is_none());
}

#[test]
fn the_controls_hide_again_once_a_quality_is_picked() {
	let mut phone = Phone::watching_stream();
	phone.tap("Video quality");
	thread::sleep(CONTROLS_STAY + Duration::from_millis(500));
	phone.sync();
	assert!(phone.tagged("controls").is_some(), "the sheet is in use");
	phone.tap("Auto");
	phone.until("the controls' hiding", |phone| {
		phone.tagged("controls").is_none()
	});
}

#[test]
fn a_screen_reader_keeps_the_controls_and_leaves_the_video_nothing_to_do() {
	let mut phone = Phone::watching_video();
	phone.change(|environment| environment.touch_exploration_enabled = true);
	thread::sleep(CONTROLS_STAY + Duration::from_millis(500));
	phone.host.run();
	phone.sync();
	assert!(phone.tagged("controls").is_some());
	let surface = phone.tagged("player-surface").unwrap();
	let surface = phone.host.app.view(surface);
	assert_eq!(surface.label, "Video");
	assert!(!surface.is(PropId::Clickable), "a tap would change nothing");
	assert!(phone.has("Place in the video"));
}

#[test]
fn why_a_stream_does_not_play_and_what_to_do_have_room_under_the_header() {
	let mut phone = Phone::watching_stream();
	let error = json!({"code": 2004, "message": "ERROR_CODE_IO_BAD_HTTP_STATUS"});
	phone.player_tells(&json!({"state": "idle", "error": error}));
	phone.until_says("Channel is offline");
	assert!(phone.tagged("controls").is_some());
	phone.change(|environment| environment.viewport_size = size(px(360.), px(640.)));
	assert_eq!(
		phone.misfits(),
		[""; 0],
		"a small phone has room for all of it"
	);
	assert!(phone.shows_whole("Channel is offline"));
	assert!(phone.shows_whole("Try again"));

	// What it says scrolls at large text, under what to do.
	phone.change(|environment| environment.font_scale = 2.);
	for is_landscape in [false, true] {
		phone.turn(is_landscape);
		assert_eq!(phone.misfits(), [""; 0], "landscape: {is_landscape}");
		assert!(phone.shows_whole("Try again"), "landscape: {is_landscape}");
	}
	assert!(phone.has("Exit landscape"), "the phone turns upright again");
	assert!(phone.has("Show chat"));
}

#[test]
fn a_show_is_said_to_load_until_it_plays() {
	let (answer, answered) = mpsc::channel::<()>();
	let mut phone = Phone::with_twitch(move |request| {
		if operation(request) == "PlaybackAccessToken" {
			// Twitch answers once the test lets it.
			let _ = answered.recv();
		}
		None
	});
	phone.watch(stream());
	assert!(phone.has("Loading"));
	assert!(!phone.has("Play"), "nothing plays that could be paused");
	drop(answer);
	phone.plays();
	assert!(!phone.has("Loading"));
}

#[test]
fn a_stream_tells_how_far_behind_it_is_and_goes_to_live() {
	let mut phone = Phone::watching_stream();
	assert!(phone.says("1.2K viewers"));
	let latency = phone.tagged("latency").unwrap();
	assert_eq!(phone.host.app.view(latency).label, "Latency not known");
	phone.tap("Go to live");
	assert_eq!(told(&mut phone, "seek_to_live").len(), 1);
}

#[test]
fn the_quality_sheet_offers_the_tracks_and_audio_alone() {
	let mut phone = Phone::watching_stream();
	phone.host.emit(
		"video_tracks",
		&json!([track("1080", 1080, 60), track("720", 720, 30)]),
	);
	phone.sync();
	phone.tap("Video quality");
	assert!(phone.tagged("quality-sheet").is_some());
	for quality in ["Auto", "1080p60", "720p", "Audio only"] {
		assert!(phone.says(quality), "{quality}");
	}

	phone.tap("Audio only");
	phone.until("the sheet's closing", |phone| {
		phone.tagged("quality-sheet").is_none()
	});
	assert_eq!(phone.video(), None);
	assert!(phone.says("Audio only"));
	assert!(
		!phone.has("Picture-in-picture"),
		"no picture is left for it"
	);
}

#[test]
fn the_seek_bar_shows_where_the_finger_is_and_moves_the_video_there() {
	let mut phone = Phone::watching_video();
	assert!(phone.says("1:00") && phone.says("1:00:00"));
	let bar = phone.tagged("seek-bar").unwrap();
	let value = phone.host.app.view(bar).drags.expect("the bar drags");

	phone.screen().app.value_changed(value, 600.);
	phone.host.playback["position_millis"] = json!(600_000);
	phone.sync();
	assert!(phone.tagged("seek-preview").is_some());
	assert!(phone.says("10:00"));
	phone.host.take_calls();
	let ended = DragEnded::Settled {
		snap: None,
		number: 600.,
	};
	phone.screen().app.drag_ended(value, ended);
	phone.sync();
	assert_eq!(
		told(&mut phone, "seek_to").last().unwrap()["millis"],
		600_000
	);
	assert!(phone.tagged("seek-preview").is_none());

	phone.player_tells(&json!({"state": "buffering", "position_millis": 600_000}));
	assert!(phone.says("Going to 10:00"));
	phone.player_tells(&json!({"state": "ready"}));
	assert!(!phone.says("Going to 10:00"));

	phone.screen().app.range_action(bar, RangeAction::Increment);
	phone.sync();
	let seeks = told(&mut phone, "seek_to");
	assert_eq!(seeks.last().unwrap()["millis"], 610_000);
}

#[test]
fn a_double_tap_skips_ten_seconds_of_a_video() {
	let mut phone = Phone::watching_video();
	let surface = phone.tagged("player-surface").unwrap();
	let bounds = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(225.)));
	phone.screen().app.laid_out(surface, bounds);
	phone.host.take_calls();
	phone.screen().app.double_tap(surface, 10., 10.);
	phone.sync();
	assert!(phone.says("−10 s"));
	let seeks = told(&mut phone, "seek_to");
	assert_eq!(seeks.last().unwrap()["millis"], 50_000);
}

#[test]
fn a_channel_that_is_not_live_is_said_to_be_offline() {
	let mut phone = Phone::watching_stream();
	let error = json!({"code": 2004, "message": "ERROR_CODE_IO_BAD_HTTP_STATUS"});
	phone.player_tells(&json!({"state": "idle", "error": error}));
	phone.until_says("Channel is offline");
	assert!(phone.says("The stream has ended or has not started yet."));
	phone.host.take_calls();
	phone.tap("Try again");
	phone.until("the stream's loading again", |phone| {
		phone.host.streams().contains(&"playback")
	});
}

#[test]
fn picture_in_picture_shows_the_video_alone_until_the_user_closes_it() {
	let mut phone = Phone::watching_stream();
	let video = phone.video();
	phone.tap("Picture-in-picture");
	assert_eq!(told(&mut phone, "enter_picture_in_picture").len(), 1);
	phone.screen().app.activity_resumed(false);
	phone.host.emit("picture_in_picture_changes", &json!(true));
	phone.sync();
	assert_eq!(phone.video(), video);
	assert_eq!(
		phone.host.app.texts(),
		[""; 0],
		"nothing but the video is shown"
	);

	phone.screen().app.activity_started(false);
	phone.host.emit("picture_in_picture_changes", &json!(false));
	phone.sync();
	assert_eq!(phone.video(), None);
	assert!(phone.tagged("mini-player").is_none());
	assert!(!phone.host.streams().contains(&"playback"));
}

#[test]
fn picture_in_picture_grows_out_of_where_the_video_is() {
	let mut phone = Phone::watching_stream();
	let bounds =
		|x, y, width, height| Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
	let laid_out = |phone: &mut Phone, tag: &str, frame: Bounds<Pixels>| {
		let node = phone.tagged(tag).expect("the view is shown");
		phone.screen().app.laid_out(node, frame);
		phone.sync();
		let calls = told(phone, "set_picture_in_picture_on_leave");
		calls
			.last()
			.map(|call| call["picture"]["source_rect_hint"].clone())
	};
	let under_the_status_bar = bounds(0., 24., 400., 225.);
	assert_eq!(
		laid_out(&mut phone, "video", under_the_status_bar),
		Some(json!(under_the_status_bar))
	);
	phone.tap("Picture-in-picture");
	let entered = told(&mut phone, "enter_picture_in_picture");
	assert_eq!(
		entered[0]["picture"]["source_rect_hint"],
		json!(under_the_status_bar)
	);

	// Beside the chat of a turned phone, the video has bars above and below it.
	phone.turn(true);
	phone.tap("Show chat");
	assert_eq!(
		laid_out(&mut phone, "video", bounds(0., 0., 488., 400.)),
		Some(json!(bounds(0., 62.75, 488., 274.5)))
	);

	phone.turn(false);
	phone.back();
	laid_out(&mut phone, "player", bounds(0., 728., 400., 72.));
	assert_eq!(
		laid_out(&mut phone, "video", bounds(0., 0., 128., 72.)),
		Some(json!(bounds(0., 728., 128., 72.))),
		"the mini-player's video is where the bar is"
	);
}

#[test]
fn android_shows_the_channel_s_picture_with_what_plays() {
	let mut phone = Phone::new();
	phone.watch(stream());
	let sessions = told(&mut phone, "set_media_session");
	assert_eq!(
		sessions.last().unwrap()["artwork"],
		"https://images.test/channel.png"
	);
}

#[test]
fn the_player_closes_once_android_ends_its_audio_in_the_background() {
	let mut phone = Phone::watching_stream();
	phone.tap("Video quality");
	phone.tap("Audio only");
	phone.screen().app.activity_resumed(false);
	phone.screen().app.activity_started(false);
	phone.host.end("audio_playback");
	phone.screen().app.activity_started(true);
	phone.screen().app.activity_resumed(true);
	phone.sync();
	assert!(phone.tagged("live-title").is_none());
	assert!(phone.tagged("chat").is_none());

	phone.watch(stream());
	phone.plays();
	assert!(phone.tagged("live-title").is_some());
}

#[test]
fn a_minimized_player_plays_on_in_a_bar_until_it_is_closed() {
	let mut phone = Phone::watching_video();
	let video = phone.video();
	phone.back();
	assert!(phone.tagged("mini-player").is_some());
	assert_eq!(phone.video(), video);
	assert_eq!(phone.back_handler(), None, "back leaves the app");
	assert!(phone.says("Chess yesterday"));

	phone.tap("Pause");
	assert_eq!(
		told(&mut phone, "set_playing").last().unwrap()["playing"],
		false
	);
	phone.tap("Chess yesterday");
	assert!(phone.tagged("vod-title").is_some());
	assert_eq!(phone.video(), video);

	phone.tap("Minimize player");
	phone.tap("Close player");
	assert!(phone.tagged("mini-player").is_none());
	assert!(!phone.host.streams().contains(&"playback"));
}

#[test]
fn a_minimized_player_shows_headphones_while_only_the_sound_plays() {
	let icons = |phone: &Phone| {
		phone
			.host
			.app
			.all(|view| view.kind == Some(NodeKind::Svg))
			.len()
	};
	let mut phone = Phone::watching_stream();
	phone.back();
	let with_video = icons(&phone);

	phone.tap("Chess all day");
	phone.tap("Video quality");
	phone.tap("Audio only");
	phone.until("the sheet's closing", |phone| {
		phone.tagged("quality-sheet").is_none()
	});
	phone.back();
	assert_eq!(icons(&phone), with_video + 1);
}

#[test]
fn a_minimized_player_has_room_for_large_text() {
	let mut phone = Phone::watching_video();
	phone.change(|environment| environment.font_scale = 2.);
	phone.back();
	assert!(phone.tagged("mini-player").is_some());
	assert_eq!(phone.misfits(), [""; 0]);
	let video = phone.host.app.only(|view| view.label == "Video");
	assert_eq!(
		phone.host.app.taps("Video"),
		Some(video),
		"a tap expands it"
	);
}

#[test]
fn without_the_mini_player_leaving_the_player_closes_it() {
	let mut phone = Phone::watching_stream();
	phone.prefer(|preferences| preferences.playback.mini_player = false);
	phone.tap("Back");
	assert!(phone.tagged("mini-player").is_none());
	assert_eq!(phone.video(), None);
	assert!(!phone.host.streams().contains(&"playback"));
}

#[test]
fn the_same_stream_opens_where_it_is_and_another_takes_its_place() {
	let mut phone = Phone::watching_stream();
	phone.back();
	phone.host.take_calls();
	phone.watch(stream());
	assert!(phone.tagged("live-title").is_some());
	assert_eq!(phone.host.take_calls(), [""; 0], "the stream plays on");

	phone.watch(video());
	phone.plays();
	assert!(phone.tagged("vod-title").is_some());
	assert!(phone.says("Chess yesterday"));
}

#[test]
fn the_channel_and_the_category_open_under_a_minimized_player() {
	let mut phone = Phone::watching_stream();
	phone.tap("Channel");
	assert_eq!(phone.take_events(), [PlayerScreenEvent::OpenChannel(
		"channel".into()
	)]);
	assert!(phone.tagged("mini-player").is_some());

	phone.tap("Chess all day");
	phone.tap("Chess");
	assert_eq!(phone.take_events(), [PlayerScreenEvent::OpenCategory {
		id: "chess".into(),
		name: "Chess".into(),
	}]);
}

#[test]
fn a_linked_video_shows_whose_it_is_once_twitch_says() {
	let mut phone = Phone::with_twitch(|request| {
		let details = json!({"video": {
			"id": "123",
			"title": "Chess yesterday",
			"owner": {
				"id": "1",
				"login": "channel",
				"displayName": "Channel",
				"isPartner": false,
				"profileImageURL": null,
			},
			"game": {"id": "chess", "displayName": "Chess"},
		}});
		(request.body["operationName"] == "VideoDetails").then(|| Reply::data(&details))
	});
	phone.watch(Show::linked_video("123"));
	assert!(phone.says("Video 123"));
	phone.until_says("Chess yesterday");
	assert!(phone.says("Channel"));
	phone.until("the replay's opening", |phone| {
		phone.tagged("chat").is_some()
	});
}
