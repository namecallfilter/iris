use gpui::android::{Environment, Role};
use gpui::px;
use gpui_android_wire::PropId;

use super::room::{Room, operation};
use crate::api::test_server::Reply;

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
	let mut shown = room.screen.texts_in("emote-picker");
	shown.retain(|text| ["Kappa", "LUL", "subWave"].contains(text));
	assert_eq!(
		shown,
		["subWave", "LUL", "Kappa"],
		"the latest first, and once"
	);
	let image = room.screen.only(|view| view.image.contains("id-subWave"));
	assert!(room.screen.view(image).image.starts_with("https://"));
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
