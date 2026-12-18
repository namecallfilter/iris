//! The modes of a room, and how they keep a user from writing.

use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::room::{Room, operation, wait};
use super::screen::Screen;
use crate::api::test_server::{Reply, Request};

fn modes(tags: &str) -> String {
	format!("@room-id=1;{tags} :tmi.twitch.tv ROOMSTATE #channel\r\n")
}

/// What Twitch says of the user in the room, who follows the channel as `follower` has it.
fn access(request: &Request, follower: &Value) -> Option<Reply> {
	(operation(request) == "ChatAccess").then(|| {
		Reply::data(&json!({"user": {
			"id": "1",
			"displayName": "Channel",
			"chatSettings": {"rules": []},
			"self": {
				"follower": follower,
				"isModerator": false,
				"isVIP": false,
				"chatRestrictedReasons": null,
				"lastRecentChatMessageAt": null,
				"banStatus": null,
			},
		}}))
	})
}

fn followed(ago: SignedDuration) -> Value {
	json!({"followedAt": (Timestamp::now() - ago).to_string()})
}

/// Whether the user can write as usual, rather than be told why not once they tap the field.
fn can_write(screen: &Screen) -> bool {
	screen.composer().hint == "Send a message"
}

#[test]
fn the_room_modes_are_shown_apart_from_the_hint() {
	let since = followed(SignedDuration::from_hours(1));
	let mut room = Room::open(
		// is_signed_in=
		true,
		move |request| access(request, &since),
	);
	assert!(!room.screen.has("room-status"));

	wait(
		room.irc
			.send(&modes("followers-only=10;slow=30;emote-only=1;r9k=1")),
	);
	let shown = [
		"Followers · 10m",
		"Slow mode · 30s",
		"Emotes only",
		"Unique chat",
	];
	room.screen
		.until(|screen| screen.texts_in("room-status") == shown);
	assert!(can_write(&room.screen));

	wait(
		room.irc
			.send(&modes("followers-only=-1;slow=0;emote-only=0;r9k=0")),
	);
	room.screen.until(|screen| !screen.has("room-status"));
}

#[test]
fn a_user_who_does_not_follow_is_told_so_and_can_follow() {
	let mut room = Room::open(/* is_signed_in= */ true, |request| {
		if operation(request) == "FollowUser" {
			let follow = json!({"followedAt": Timestamp::now().to_string()});
			let data = json!({"followUser": {"follow": follow, "error": null}});
			return Some(Reply::data(&data));
		}
		access(request, &Value::Null)
	});
	wait(room.irc.send(&modes("followers-only=0")));
	room.screen
		.until(|screen| screen.texts_in("room-status") == ["Followers only"]);
	room.screen.until(|screen| !can_write(screen));

	room.screen.tap("Send a message");
	assert_eq!(room.screen.texts_in("chat-gate"), [
		"Followers-Only Chat",
		"You need to be a follower of Channel to chat.",
		"Follow",
	]);
	room.screen.tap("Follow");
	room.screen
		.until(|screen| !screen.has("chat-gate") && can_write(screen));
}

#[test]
fn a_new_follower_is_told_how_long_until_they_can_write() {
	let since = followed(SignedDuration::from_secs(58));
	let mut room = Room::open(
		// is_signed_in=
		true,
		move |request| access(request, &since),
	);
	wait(room.irc.send(&modes("followers-only=1")));
	room.screen.until(|screen| !can_write(screen));

	room.screen.tap("Show emotes");
	assert!(!room.screen.has("emote-picker"));
	let texts = room.screen.texts_in("chat-gate");
	assert_eq!(texts[0], "Followers-Only Chat");
	assert!(
		texts[1].starts_with("You need to be a follower for 1 minute to chat, and you have 0:0"),
		"{texts:?}"
	);
	room.screen
		.until(|screen| !screen.has("chat-gate") && can_write(screen));
}

#[test]
fn only_subscribers_can_write_in_a_room_for_subscribers() {
	let mut room = Room::open(
		// is_signed_in=
		true,
		|request| access(request, &Value::Null),
	);
	wait(room.irc.send(&modes("subs-only=1")));
	room.screen.until(|screen| !can_write(screen));

	room.screen.tap("Send a message");
	assert_eq!(room.screen.texts_in("chat-gate"), [
		"Subscribers-Only Chat",
		"Only Channel's subscribers can chat right now. Subscribe to join in.",
		"Subscribe",
	]);
	room.screen.tap("Subscribe");
	assert_eq!(*room.taps.borrow(), [
		"open https://www.twitch.tv/subs/channel"
	]);

	let subscriber = "@badges=subscriber/12 :tmi.twitch.tv USERSTATE #channel\r\n";
	wait(room.irc.send(subscriber));
	room.screen
		.until(|screen| !screen.has("chat-gate") && can_write(screen));
}
