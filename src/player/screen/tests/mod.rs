mod chat;
mod phone;

use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{any, thread};

use gpui::android::{AppExt, DragEnded, RangeAction};
use gpui::{Bounds, Corners, Edges, Pixels, point, px, size};
use gpui_android_wire::{DefiniteLength, NodeKind, PropId, SystemBarIcons, ValueSource};
use serde_json::{Value, json};

use self::phone::{Phone, stream, stream_live_for, video};
use super::overlay::CONTROLS_STAY;
use super::seek_bar::SeekBar;
use crate::api::test_server::Reply;
use crate::chat::test_room::operation;
use crate::player::{PlayerScreen, PlayerScreenEvent, Show};
use crate::ui::tests::fit::Area;
use crate::ui::{TITLE_TOOLTIP_STAYS, ThemeMode, set_theme};

/// How far the icon of a button over the video is from the edges of the button.
const ICON_IN_CONTROL: f32 = 12.;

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
	let (answer, answered) = mpsc::channel::<()>();
	let (ask, asked) = mpsc::channel::<()>();
	let mut phone = Phone::with_twitch(move |request| {
		if operation(request) == "VodChat" && request.body["variables"]["offsetSeconds"] == 60 {
			// The chat loads anew for where the video plays, once the test lets it.
			let _ = ask.send(());
			let _ = answered.recv();
		}
		None
	});
	phone.watch(video());
	phone.plays();
	// The chat renders once it has loaded, so it is done before the frame that the test looks at.
	phone.until("the chat asks for where the video plays", |_| {
		asked.try_recv().is_ok()
	});
	phone.until("the chat's loading anew", |phone| {
		phone.has("Connecting to chat")
	});
	drop(answer);
	phone.until_says("No messages yet.");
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
fn the_handle_of_the_chat_beside_a_turned_video_takes_no_room_and_lights_up_while_held() {
	let mut phone = Phone::watching_stream();
	phone.turn(true);
	phone.tap("Show chat");
	let [handle, video, chat] = ["chat-handle", "video", "chat"].map(|tag| {
		let node = phone.tagged(tag).unwrap();
		phone.area(node)
	});
	assert_eq!(
		chat.left, video.right,
		"nothing is between the video and the chat"
	);
	assert_eq!(
		(handle.left, handle.right),
		(video.right - 12., video.right + 12.),
		"the handle is as far over the video as over the chat"
	);
	let handle_node = phone.tagged("chat-handle").unwrap();
	let drawer = phone.host.app.parent(handle_node);
	assert!(
		phone.area(drawer).holds(handle),
		"a touch reaches all of the handle"
	);
	assert!(
		phone.host.app.view(handle_node).is(PropId::Clickable),
		"Android presses the handle as the finger holds it"
	);
	let sources = phone.screen().sources.values();
	assert!(
		sources
			.into_iter()
			.any(|source| matches!(source, ValueSource::Pressed { .. })),
		"the edge shows while the finger holds the handle"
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
	assert!(phone.says("1,234") && phone.has("1,234 viewers"));
	let latency = phone.tagged("latency").unwrap();
	assert_eq!(phone.host.app.view(latency).label, "Latency not known");
	phone.tap("Go to live");
	assert_eq!(told(&mut phone, "seek_to_live").len(), 1);
}

#[test]
fn a_stream_tells_to_the_second_how_long_it_has_been_live() {
	let mut phone = Phone::new();
	phone.watch(stream_live_for(Duration::from_hours(1)));
	phone.plays();
	// A paused stream keeps its controls.
	phone.player_tells(&json!({"playing": false, "is_playing": false}));
	let uptime = |phone: &Phone| {
		let texts = phone.host.app.texts();
		let uptime = texts.into_iter().find(|text| text.starts_with("1:00:"));
		uptime.map(str::to_owned)
	};
	let shown = uptime(&phone).expect("the uptime is in hours, minutes and seconds");
	assert!(phone.has(&format!("Live for {shown}")));
	phone.until("the next second", |phone| {
		uptime(phone).is_some_and(|uptime| uptime != shown)
	});
}

#[test]
fn holding_the_title_shows_it_whole_for_a_moment_and_opens_no_channel() {
	let mut phone = Phone::watching_stream();
	let title = phone.tagged("live-title").unwrap();
	let held = phone.host.app.parent(title);
	phone.screen().app.long_press(held, 0., 0.);
	phone.sync();
	let titles = |phone: &Phone| {
		phone
			.host
			.app
			.all(|view| view.text == "Chess all day")
			.len()
	};
	assert_eq!(titles(&phone), 2, "the tooltip has the whole title");
	assert_eq!(phone.take_events(), [], "the channel is not opened");
	thread::sleep(TITLE_TOOLTIP_STAYS + Duration::from_millis(500));
	phone.host.run();
	phone.sync();
	assert_eq!(titles(&phone), 1, "the tooltip hides by itself");
	assert!(phone.tagged("controls").is_some(), "the title is read");

	phone.screen().app.click(held);
	phone.sync();
	assert_eq!(phone.take_events(), [PlayerScreenEvent::OpenChannel(
		"channel".into()
	)]);
}

#[test]
fn the_controls_over_a_turned_video_go_past_the_camera_as_near_to_both_sides() {
	let mut phone = Phone::watching_stream();
	for cutout in [
		Edges::default(),
		Edges {
			left: px(52.),
			..Edges::default()
		},
		Edges {
			right: px(52.),
			..Edges::default()
		},
	] {
		phone.change(|environment| {
			environment.safe_area = cutout;
			environment.window_insets.stable = cutout;
		});
		phone.turn(true);
		assert_eq!(rows_from_sides(&mut phone), [(12., 12.); 2], "{cutout:?}");
		phone.tap("Show chat");
		assert_eq!(
			rows_from_sides(&mut phone),
			[(12., 4.); 2],
			"beside the chat with {cutout:?}"
		);
		phone.tap("Hide chat");
		phone.turn(false);
	}
}

/// How far the icons' buttons, or what is as far in as their icons are, are from the left and the
/// right of the video in the row over it and in the one under it.
fn rows_from_sides(phone: &mut Phone) -> [(f32, f32); 2] {
	let video = phone.tagged("video").expect("the video is shown");
	let video = phone.area(video);
	let mut of = |label: &str| {
		let node = phone.host.app.only(|view| view.label == label);
		phone.area(node)
	};
	let from_right = |area: Area| video.right - area.right;
	[
		(of("Minimize player").left, from_right(of("Video quality"))),
		(
			of("1,234 viewers").left - ICON_IN_CONTROL,
			from_right(of("Exit landscape")),
		),
	]
}

#[test]
fn the_controls_over_a_turned_video_reach_its_top_and_bottom_but_for_the_shown_bars() {
	let mut phone = Phone::watching_stream();
	let from_ends = |phone: &mut Phone| {
		let minimize = phone.host.app.only(|view| view.label == "Minimize player");
		let rotate = phone.host.app.only(|view| view.label == "Exit landscape");
		(phone.area(minimize).top, 400. - phone.area(rotate).bottom)
	};

	// The full screen hides the system bars, which take no room even as a swipe shows them over
	// the video for a moment.
	let bars = Edges {
		top: px(24.),
		bottom: px(16.),
		..Edges::default()
	};
	phone.change(|environment| {
		environment.display_corner_radii = Corners::all(px(58.));
		environment.window_insets.stable = bars;
	});
	phone.turn(true);
	assert_eq!(from_ends(&mut phone), (0., 0.));
	phone.turn(false);

	phone.change(|environment| environment.safe_area = bars);
	phone.turn(true);
	assert_eq!(from_ends(&mut phone), (24., 16.));
}

#[test]
fn the_quality_sheet_offers_the_tracks_and_audio_alone() {
	let mut phone = Phone::watching_stream();
	phone.host.emit(
		"tracks",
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
fn a_turned_phone_scrolls_to_the_qualities_that_it_has_no_room_for() {
	let mut phone = Phone::watching_stream();
	phone.host.emit(
		"tracks",
		&json!([
			track("1080", 1080, 60),
			track("720", 720, 60),
			track("480", 480, 30),
			track("360", 360, 30),
			track("160", 160, 30),
		]),
	);
	phone.turn(true);
	phone.tap("Video quality");
	assert!(phone.shows_whole("Quality") && !phone.shows_whole("Audio only"));
	let sheet = phone.tagged("quality-sheet").unwrap();
	assert!(
		phone.area(sheet).bottom <= 400.,
		"the sheet ends on the phone"
	);
	assert_eq!(phone.misfits(), [""; 0], "what is out of sight scrolls");
}

#[test]
fn the_seek_bar_shows_where_the_finger_is_and_moves_the_video_there() {
	let mut phone = Phone::watching_video();
	assert!(phone.says("1:00") && phone.says("1:00:00"));
	let bar = phone.tagged("seek-bar").unwrap();
	let value = phone.host.app.view(bar).drags.expect("the bar drags");

	phone.screen().app.drag_started(value);
	phone.screen().app.value_changed(value, 600.);
	phone.sync();
	assert!(phone.tagged("seek-preview").is_some());
	assert!(phone.says("10:00"));
	phone.player_tells(&json!({"position_millis": 61_000}));
	assert!(phone.says("10:00"), "the thumb stays under the finger");
	phone.host.playback["position_millis"] = json!(600_000);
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
	phone.screen().app.laid_out_in_window(surface, bounds);
	phone.host.take_calls();
	phone.screen().app.double_tap(surface, 10., 10.);
	phone.sync();
	assert!(phone.says("−10 s"));
	let seeks = told(&mut phone, "seek_to");
	assert_eq!(seeks.last().unwrap()["millis"], 50_000);
}

#[test]
fn a_double_tap_on_the_right_of_a_turned_stream_shows_or_hides_the_chat() {
	let mut phone = Phone::watching_stream();
	phone.turn(true);
	let double_tap = |phone: &mut Phone, width: f32, x: f32| {
		let surface = phone.tagged("player-surface").unwrap();
		let bounds = Bounds::new(point(px(0.), px(0.)), size(px(width), px(400.)));
		phone.screen().app.laid_out_in_window(surface, bounds);
		phone.screen().app.double_tap(surface, x, 200.);
		phone.sync();
	};
	double_tap(&mut phone, 800., 399.);
	assert!(
		phone.tagged("chat").is_none(),
		"the left half shows no chat"
	);
	double_tap(&mut phone, 800., 400.);
	assert!(phone.tagged("chat").is_some());
	double_tap(&mut phone, 512., 300.);
	assert!(phone.tagged("chat").is_none());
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
	let laid_out = |phone: &mut Phone, frame: Bounds<Pixels>| {
		let video = phone.tagged("video").expect("the video is shown");
		phone.screen().app.laid_out_in_window(video, frame);
		phone.sync();
		let calls = told(phone, "set_picture_in_picture_on_leave");
		calls
			.last()
			.map(|call| call["picture"]["source_rect_hint"].clone())
	};
	let under_the_status_bar = bounds(0., 24., 400., 225.);
	assert_eq!(
		laid_out(&mut phone, under_the_status_bar),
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
		laid_out(&mut phone, bounds(0., 0., 488., 400.)),
		Some(json!(bounds(0., 62.75, 488., 274.5)))
	);

	phone.turn(false);
	phone.back();
	let in_the_bar = bounds(8., 736., 128., 72.);
	assert_eq!(
		laid_out(&mut phone, in_the_bar),
		Some(json!(in_the_bar)),
		"the mini-player's video is where the bar is"
	);
}

#[test]
fn android_shows_the_channel_s_picture_with_what_plays() {
	let mut phone = Phone::new();
	phone.watch(stream());
	let controls = phone.host.stream("background_session").unwrap();
	assert_eq!(
		controls["metadata"]["artwork"],
		json!({"uri": "https://images.test/channel.png"})
	);
}

#[test]
fn the_player_closes_once_android_ends_its_audio_in_the_background() {
	let mut phone = Phone::watching_stream();
	phone.tap("Video quality");
	phone.tap("Audio only");
	phone.screen().app.activity_resumed(false);
	phone.screen().app.activity_started(false);
	phone.host.end("background_session");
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

/// Lets go of the upright video that the finger pulled down, which settles where it was or, at
/// `snap` 1, pulled away.
fn pull(phone: &mut Phone, snap: usize) {
	let video = phone.tagged("video").unwrap();
	let pull = phone
		.host
		.app
		.view(video)
		.drags
		.expect("the video is pulled down");
	let player = phone.tagged("player").unwrap();
	assert_eq!(
		phone.host.app.view(player).slides,
		Some((pull, DefiniteLength::Dp(800.))),
		"the player follows the finger down the window"
	);
	let number = [0., 1.][snap];
	let settled = DragEnded::Settled {
		snap: Some(snap),
		number,
	};
	phone.screen().app.drag_ended(pull, settled);
	phone.sync();
}

#[test]
fn pulling_the_upright_video_down_far_enough_minimizes_the_player() {
	let mut phone = Phone::watching_video();
	let video = phone.video();
	pull(&mut phone, 0);
	assert!(
		phone.tagged("vod-title").is_some(),
		"a short pull is undone"
	);
	pull(&mut phone, 1);
	assert!(phone.tagged("mini-player").is_some());
	assert_eq!(phone.video(), video);

	phone.tap("Chess yesterday");
	phone.turn(true);
	let video = phone.tagged("video").unwrap();
	assert_eq!(
		phone.host.app.view(video).drags,
		None,
		"a turned video is not pulled"
	);
}

#[test]
fn without_the_mini_player_pulling_the_video_down_closes_it() {
	let mut phone = Phone::watching_stream();
	phone.prefer(|preferences| preferences.playback.mini_player = false);
	pull(&mut phone, 1);
	assert!(phone.tagged("mini-player").is_none());
	assert_eq!(phone.video(), None);
	assert!(!phone.host.streams().contains(&"playback"));
}

#[test]
fn the_back_gesture_minimizes_the_player_that_it_shrank() {
	let mut phone = Phone::watching_stream();
	let back = phone.back_value();
	let handler = phone.back_handler().unwrap();
	phone.screen().app.value_changed(back, 1.);
	phone.screen().app.settled_back(handler);
	phone.sync();
	assert!(phone.tagged("mini-player").is_some());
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
	let (answer, answered) = mpsc::channel::<()>();
	let mut phone = Phone::with_twitch(move |request| {
		if operation(request) != "VideoDetails" {
			return None;
		}
		// Twitch answers once the test lets it.
		let _ = answered.recv();
		Some(Reply::data(&json!({"video": {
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
		}})))
	});
	phone.watch(Show::linked_video("123"));
	assert!(phone.says("Video 123"));
	let controls = phone.host.stream("background_session").unwrap();
	assert_eq!(controls["metadata"]["title"], "Video 123");
	phone.host.take_calls();
	drop(answer);
	phone.until_says("Chess yesterday");
	assert!(phone.says("Channel"));
	let told = told(&mut phone, "session_set_metadata");
	assert_eq!(
		told.last().unwrap()["metadata"],
		json!({"title": "Chess yesterday", "artist": "Channel", "artwork": null}),
		"Android's media controls name the video too"
	);
	phone.until("the replay's opening", |phone| {
		phone.tagged("chat").is_some()
	});
}
