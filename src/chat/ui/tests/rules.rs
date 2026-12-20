//! The rules of a chat, which a user accepts before they write there.

use serde_json::Value;

use super::room::{Room, chat_access};
use super::screen::Screen;

/// A chat with two rules, which the user has yet to accept.
fn room() -> Room {
	let mut room = Room::open(/* is_signed_in= */ true, |request| {
		chat_access(request, &["Be kind.", "No spam."], &Value::Null)
	});
	room.screen.until(|screen| !can_write(screen));
	room
}

/// Whether the user can write as usual, rather than be shown something once they tap the field.
fn can_write(screen: &Screen) -> bool {
	screen.composer().hint == "Send a message"
}

const RULES: [&str; 6] = [
	"Chat Rules",
	"1.",
	"Be kind.",
	"2.",
	"No spam.",
	"Okay, Got It!",
];

#[test]
fn a_user_accepts_the_rules_once_before_they_write() {
	let mut room = room();
	room.screen.tap("Send a message");
	assert_eq!(room.screen.texts_in("chat-rules"), RULES);

	room.screen.tap("Okay, Got It!");
	room.screen
		.until(|screen| !screen.has("chat-rules") && can_write(screen));
	let accepted = room.preferences().accepted_chat_rules;
	assert!(accepted.contains("77", "1"));
	assert_eq!(
		serde_json::to_value(accepted).unwrap(),
		serde_json::json!(["77:1"])
	);
}

#[test]
fn the_rules_come_before_the_emotes() {
	let mut room = room();
	room.screen.tap("Show emotes");
	assert_eq!(room.screen.texts_in("chat-rules"), RULES);
	assert!(!room.screen.has("emote-picker"));

	room.screen.tap("Okay, Got It!");
	room.screen.tap("Show emotes");
	assert!(room.screen.has("emote-picker"));
}

#[test]
fn the_rules_come_before_a_reply() {
	let mut room = room();
	room.receive("1", "a question");
	room.screen.long_press("Bob: a question");
	assert_eq!(room.screen.texts_in("chat-rules"), RULES);

	room.screen.tap("Okay, Got It!");
	room.screen.until(can_write);
	assert_eq!(room.screen.texts_in("reply"), [
		"Replying to",
		"Bob: a question"
	]);
}

#[test]
fn the_rules_accepted_for_the_channel_are_not_shown_again() {
	let mut room = room();
	room.remember(|preferences| preferences.accepted_chat_rules.insert("77", "2"));
	assert!(!can_write(&room.screen));
	room.remember(|preferences| preferences.accepted_chat_rules.insert("77", "1"));
	room.screen.until(can_write);
}
