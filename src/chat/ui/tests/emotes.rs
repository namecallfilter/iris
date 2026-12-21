use gpui::android::{Environment, Role};
use gpui::prelude::*;
use gpui::{WindowAppearance, px};
use gpui_android_wire::PropId;
use serde_json::json;

use super::super::super::assets::{ChatAssetStore, ChatAssets, Providers};
use super::super::super::mock_twitch::MockTwitch;
use super::super::emote_picker::EmotePicker;
use super::room::{Room, channel, client, operation, serve, wait};
use super::screen::Screen;
use crate::api::test_server::Reply;
use crate::settings::PreferencesStore;
use crate::ui::tests::screen::{Screen as LaidOutScreen, phone_screen};

fn open_picker(room: &mut Room) {
	room.screen.tap("Show emotes");
}

#[test]
fn a_picked_emote_goes_where_the_cursor_is() {
	let mut room = Room::signed_in();
	room.screen.write("hello");
	open_picker(&mut room);
	room.screen.until(|screen| screen.says("chanHi"));
	room.screen.tap("chanHi");
	assert_eq!(room.screen.composer().text, "hello chanHi ");
	room.screen.tap("chanHi");
	assert_eq!(room.screen.composer().text, "hello chanHi chanHi ");
	assert!(!room.screen.is_disabled("Send message"));
}

#[test]
fn a_screen_reader_is_told_that_the_categories_of_emotes_are_tabs() {
	let mut room = Room::signed_in();
	open_picker(&mut room);
	let is_selected = |room: &Room, name: &str| {
		let view = room.screen.view(room.screen.taps(name));
		assert_eq!(view.role, Some(Role::Tab), "{name:?} is a tab");
		view.is(PropId::Selected)
	};
	assert!(is_selected(&room, "Channel") && !is_selected(&room, "Global"));
	room.screen.tap("Global");
	assert!(!is_selected(&room, "Channel") && is_selected(&room, "Global"));
}

#[test]
fn emotes_are_picked_by_category() {
	let mut room = Room::signed_in();
	open_picker(&mut room);
	room.screen.until(|screen| screen.says("chanHi"));

	room.screen.tap("Global");
	for token in ["Kappa", "LUL", "Kappa"] {
		room.screen.tap(token);
	}
	assert!(!room.screen.says("chanHi"));
	room.screen.tap("Unlocked");
	room.screen.until(|screen| screen.says("subWave"));
	room.screen.tap("subWave");
	assert_eq!(room.screen.composer().text, "Kappa LUL Kappa subWave ");

	room.screen.tap("Recent");
	assert_eq!(
		picked_from(&room.screen),
		["subWave", "Kappa", "LUL"],
		"the latest first, and once"
	);
	let image = room.screen.only(|view| view.image.contains("id-subWave"));
	assert!(room.screen.view(image).image.starts_with("https://"));
	for _ in 0..2 {
		room.screen.tap("LUL");
	}
	assert_eq!(
		room.screen.composer().text,
		"Kappa LUL Kappa subWave LUL LUL "
	);
	assert_eq!(
		picked_from(&room.screen),
		["subWave", "Kappa", "LUL"],
		"what is picked from the recent ones stays where it is"
	);
}

/// The names of the categories that the picker has a tab for.
fn tabs(screen: &Screen) -> Vec<&str> {
	let mut shown = screen.texts_in("emote-picker");
	shown.retain(|text| TABS.contains(text));
	shown
}

#[test]
fn a_category_that_loads_keeps_its_tab_and_shows_its_progress() {
	let mut room = Room::open(/* is_signed_in= */ true, |request| {
		(operation(request) == "UnlockedChatEmotes").then_some(Reply::Never)
	});
	open_picker(&mut room);
	for name in ["Unlocked", "Channel"] {
		room.screen.tap(name);
		let views = room.screen.views_in("emote-picker");
		assert!(
			views.iter().any(|view| view.label == "Loading emotes"),
			"{name} is loading"
		);
	}
}

#[test]
fn a_category_that_did_not_load_keeps_its_tab_and_one_without_emotes_has_none() {
	let mut room = Room::open(/* is_signed_in= */ true, |request| {
		(request.path == "/bttv/3/cached/emotes/global").then_some(Reply::Status(500))
	});
	open_picker(&mut room);
	room.screen
		.until(|screen| tabs(screen) == ["Channel", "Global", "Unlocked", "BTTV"]);
	room.screen.tap("BTTV");
	room.screen
		.until(|screen| screen.says("Emotes did not load.") && screen.says("Retry"));
}

#[test]
fn the_first_other_category_is_shown_for_a_channel_without_emotes() {
	let mut room = Room::open(/* is_signed_in= */ true, |request| {
		(operation(request) == "UnlockedChatEmotes").then(|| {
			let emote = json!({"id": "id-subWave", "token": "subWave"});
			let sets = json!({
				"edges": [{"cursor": "", "node": {"emotes": [emote]}}],
				"pageInfo": {"hasNextPage": false},
			});
			let own = json!({"availableEmoteSetsPaginated": sets});
			Reply::data(&json!({"channel": {"self": own}}))
		})
	});
	open_picker(&mut room);
	room.screen
		.until(|screen| tabs(screen) == ["Global", "Unlocked"]);
	assert_eq!(picked_from(&room.screen), ["Kappa", "LUL"]);

	room.screen.tap("Kappa");
	assert_eq!(tabs(&room.screen), ["Recent", "Global", "Unlocked"]);
	assert_eq!(
		picked_from(&room.screen),
		["Kappa", "LUL"],
		"the emotes stay where the user picks them"
	);
}

#[test]
fn the_picker_says_so_where_there_is_no_emote_at_all() {
	let mut room = Room::signed_in();
	open_picker(&mut room);
	room.screen.until(|screen| screen.says("chanHi"));
	room.prefer(|chat| chat.show_emotes = false);
	assert_eq!(room.screen.texts_in("emote-picker"), [
		"There are no emotes here."
	]);
	room.prefer(|chat| chat.show_emotes = true);
	assert!(room.screen.says("chanHi"));
}

#[test]
fn a_category_that_gets_emotes_later_has_its_tab_in_its_place() {
	let mut loads = 0;
	let mut room = Room::open(/* is_signed_in= */ true, move |request| {
		let body = match request.path.as_str() {
			"/bttv/3/cached/users/twitch/1" => {
				loads += 1;
				if loads == 1 {
					return Some(Reply::Status(404));
				}
				let emote = json!({"id": "n1", "code": "newEmote"});
				json!({"channelEmotes": [emote], "sharedEmotes": []})
			}
			"/ffz/v1/set/global" => {
				let urls = json!({"2": "https://cdn.frankerfacez.com/emote/1/2"});
				let emote =
					json!({"id": 1, "name": "LilZ", "width": 32, "height": 32, "urls": urls});
				json!({"default_sets": [3], "sets": {"3": {"emoticons": [emote]}}})
			}
			_ => return None,
		};
		Some(Reply::Body(body.to_string()))
	});
	open_picker(&mut room);
	room.screen
		.until(|screen| tabs(screen) == ["Channel", "Global", "Unlocked", "FFZ"]);

	let mut bttv = room.accept_emotes("sockets.betterttv.net");
	wait(bttv.receive_json());
	let created = json!({"name": "emote_create", "data": {"channel": "twitch:1", "emote": {}}});
	wait(bttv.send(&created.to_string()));
	room.screen
		.until(|screen| tabs(screen) == ["Channel", "Global", "Unlocked", "BTTV", "FFZ"]);
	assert_eq!(picked_from(&room.screen), ["chanHi"]);
}

/// The tokens of the emotes that the picker shows.
fn picked_from(screen: &Screen) -> Vec<&str> {
	let mut shown = screen.texts_in("emote-picker");
	shown.retain(|text| !TABS.contains(text));
	shown
}

const TABS: [&str; 7] = [
	"Recent", "Channel", "Global", "Unlocked", "7TV", "BTTV", "FFZ",
];

#[test]
fn the_channel_offers_only_the_emotes_of_it_that_the_user_can_send() {
	let mut attempts = 0;
	let mut room = Room::open(/* is_signed_in= */ true, move |request| {
		(operation(request) == "UnlockedChatEmotes").then(|| {
			attempts += 1;
			(attempts == 1).then_some(Reply::Status(500))
		})?
	});
	open_picker(&mut room);
	room.screen
		.until(|screen| screen.says("Emotes did not load."));
	assert!(
		!room.screen.says("chanHi") && !room.screen.says("chanLocked"),
		"what the user can send is not known yet"
	);
	room.screen.tap("Retry");
	room.screen.until(|screen| screen.says("chanHi"));
	assert!(!room.screen.says("chanLocked"));
}

#[test]
fn the_emotes_used_in_any_chat_are_the_recent_ones_of_those_that_can_be_sent_here() {
	let mut room = Room::signed_in();
	room.remember(|preferences| {
		for token in ["otherChannelEmote", "chanLocked", "Kappa", "subWave"] {
			preferences.recent_emotes.add(token);
		}
	});
	open_picker(&mut room);
	room.screen.until(|screen| tabs(screen).contains(&"Recent"));
	room.screen.tap("Recent");
	room.screen
		.until(|screen| picked_from(screen) == ["subWave", "Kappa"]);
}

#[test]
fn the_picker_closes_with_its_button_and_with_back() {
	let mut room = Room::signed_in();
	open_picker(&mut room);
	assert!(room.screen.has("emote-picker"));
	room.screen.tap("Hide the emotes");
	assert!(!room.screen.has("emote-picker"));

	open_picker(&mut room);
	let picker = room.screen.app.find_tag("emote-picker").unwrap();
	room.screen.app.back(picker, /* gesture= */ false);
	room.screen.sync();
	assert!(!room.screen.has("emote-picker"));
}

#[test]
fn the_picker_makes_room_for_the_keyboard() {
	let mut room = Room::signed_in();
	open_picker(&mut room);
	for (keyboard, is_shown) in [(300., false), (0., true)] {
		let mut environment = Environment::default();
		environment.window_insets.ime.bottom = px(keyboard);
		room.screen.app.environment_changed(environment);
		room.screen.sync();
		assert_eq!(room.screen.has("emote-picker"), is_shown, "{keyboard}");
	}
}

#[test]
fn emotes_that_did_not_load_can_be_tried_again() {
	let mut attempts = 0;
	let mut room = Room::open(/* is_signed_in= */ true, move |request| {
		(operation(request) == "UnlockedChatEmotes").then(|| {
			attempts += 1;
			(attempts == 1).then_some(Reply::Status(500))
		})?
	});
	open_picker(&mut room);
	room.screen.tap("Unlocked");
	room.screen
		.until(|screen| screen.says("Emotes did not load."));
	room.screen.tap("Retry");
	room.screen.until(|screen| screen.says("subWave"));
	assert!(!room.screen.says("Emotes did not load."));
}

#[test]
fn the_name_of_every_category_of_emotes_shows_whole_in_a_row_that_scrolls() {
	// Only a category without emotes has no tab, so those of the providers don't load.
	let server =
		serve(|request| (operation(request) != "ChatAssets").then_some(Reply::Status(500)));
	let client = client(&server, /* is_signed_in= */ true);
	let (_twitch, dial) = MockTwitch::new();
	let providers = Providers::local(&server.origin, dial);
	let mut screen = LaidOutScreen::with_state(
		WindowAppearance::Dark,
		move |cx| {
			let preferences = cx.new(|cx| {
				let mut store = PreferencesStore::default();
				store.update(|preferences| preferences.recent_emotes.add("Kappa"), cx);
				store
			});
			let store = ChatAssetStore::new(client, providers);
			let assets = cx.new(|cx| ChatAssets::new(store, channel(), preferences, cx));
			cx.new(|cx| EmotePicker::new(assets, cx))
		},
		|picker, _, _| picker.clone(),
	);
	screen.until(|screen| TABS.iter().all(|name| screen.says(name)));
	for font_scale in [1., 1.3] {
		let phone = phone_screen(360., 640., font_scale);
		assert!(screen.shows_whole(&phone, "Recent"));
		assert_eq!(screen.misfits(&phone), [""; 0], "at {font_scale}");
	}
}
