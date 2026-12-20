use gpui::android::{Environment, Role};
use gpui::prelude::*;
use gpui::{WindowAppearance, px};
use gpui_android_wire::PropId;

use super::super::super::assets::{ChatAssetStore, ChatAssets, Providers};
use super::super::super::mock_twitch::MockTwitch;
use super::super::emote_picker::EmotePicker;
use super::room::{Room, channel, client, operation, serve};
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
	room.screen.tap("Recent");
	assert!(room.screen.says("Emotes you use will appear here."));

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
	let server = serve(|_| None);
	let client = client(&server, /* is_signed_in= */ true);
	let (_twitch, dial) = MockTwitch::new();
	let providers = Providers::local(&server.origin, dial);
	let mut screen = LaidOutScreen::with_state(
		WindowAppearance::Dark,
		move |cx| {
			let preferences = cx.new(|_| PreferencesStore::default());
			let store = ChatAssetStore::new(client, providers);
			let assets = cx.new(|cx| ChatAssets::new(store, channel(), preferences, cx));
			cx.new(|cx| EmotePicker::new(assets, cx))
		},
		|picker, _, _| picker.clone(),
	);
	for font_scale in [1., 1.3] {
		let phone = phone_screen(360., 640., font_scale);
		assert!(screen.shows_whole(&phone, "Recent"));
		assert_eq!(screen.misfits(&phone), [""; 0], "at {font_scale}");
	}
}
