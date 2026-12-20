//! The suggestions that complete the word that the user writes.

use gpui::android::Environment;
use gpui::px;
use serde_json::json;

use super::room::{Room, operation};
use crate::api::test_server::Reply;

/// A chat whose list of chatters has the moderator Bobby and the viewer Bobcat.
fn room() -> Room {
	Room::open(/* is_signed_in= */ true, |request| {
		(operation(request) == "Chatters").then(|| {
			let chatters = |logins: &[&str]| -> Vec<_> {
				logins.iter().map(|login| json!({"login": login})).collect()
			};
			let list = json!({
				"count": 3,
				"broadcasters": [],
				"moderators": chatters(&["bobby"]),
				"vips": [],
				"staff": [],
				"chatbots": [],
				"viewers": chatters(&["bobcat", "bob"]),
			});
			Reply::data(&json!({"user": {"channel": {"chatters": list}}}))
		})
	})
}

fn focus(room: &mut Room, is_focused: bool) {
	let input = room.screen.app.find_tag("composer").unwrap();
	room.screen.app.focus_changed(is_focused.then_some(input));
	room.screen.sync();
}

#[test]
fn chatters_are_suggested_for_a_mention_and_complete_it() {
	let mut room = room();
	room.receive("1", "hi");
	focus(&mut room, true);
	room.screen.write("hey @BO");
	room.screen
		.until(|screen| screen.texts_in("suggestions") == ["Bob", "bobby", "bobcat"]);

	room.screen.tap("bobby");
	assert_eq!(room.screen.composer().text, "hey @bobby ");
	assert!(!room.screen.has("suggestions"));

	room.screen.write("hey @bobby @chan");
	assert_eq!(room.screen.texts_in("suggestions"), ["Channel"]);
}

#[test]
fn emotes_are_suggested_unless_the_user_turns_that_off() {
	let mut room = room();
	focus(&mut room, true);
	room.screen.write("so :ka");
	room.screen
		.until(|screen| screen.texts_in("suggestions") == ["Kappa"]);
	let views = room.screen.views();
	assert!(views.iter().any(|view| view.image.contains("/id-Kappa/")));
	room.screen.tap("Kappa");
	assert_eq!(room.screen.composer().text, "so Kappa ");

	room.screen.write("so Kappa wav");
	room.screen
		.until(|screen| screen.texts_in("suggestions") == ["subWave"]);

	room.prefer(|chat| chat.emote_autocomplete = false);
	assert!(!room.screen.has("suggestions"));
	room.screen.write("so Kappa wave @bob");
	room.screen.until(|screen| screen.has("suggestions"));
}

#[test]
fn suggestions_hide_while_the_user_is_elsewhere() {
	let mut room = room();
	room.receive("1", "hi");
	room.screen.write("@b");
	assert!(!room.screen.has("suggestions"));

	focus(&mut room, true);
	room.screen.until(|screen| screen.has("suggestions"));
	room.screen.tap("Show emotes");
	assert!(room.screen.has("emote-picker") && !room.screen.has("suggestions"));
	room.screen.tap("Hide the emotes");
	focus(&mut room, true);
	assert!(room.screen.has("suggestions"));

	focus(&mut room, false);
	assert!(!room.screen.has("suggestions"));
}

/// Has the keyboard cover `height` dp of the bottom of the screen.
fn keyboard(room: &mut Room, height: f32) {
	let mut environment = Environment::default();
	environment.window_insets.ime.bottom = px(height);
	room.screen.app.environment_changed(environment);
	room.screen.sync();
}

#[test]
fn putting_the_keyboard_away_leaves_the_composer_and_its_suggestions() {
	let mut room = room();
	room.receive("1", "hi");
	focus(&mut room, true);
	room.screen.write("@b");
	room.screen.until(|screen| screen.has("suggestions"));
	keyboard(&mut room, 300.);
	assert!(room.screen.has("suggestions"));
	keyboard(&mut room, 0.);
	assert!(!room.screen.has("suggestions"));
	assert_eq!(
		room.screen.composer().text,
		"@b",
		"what the user wrote stays"
	);

	room.screen.tap("Show emotes");
	focus(&mut room, true);
	keyboard(&mut room, 300.);
	assert!(
		!room.screen.has("emote-picker"),
		"the keyboard takes its place"
	);
	keyboard(&mut room, 0.);
	assert!(room.screen.has("emote-picker") && !room.screen.has("suggestions"));
}
