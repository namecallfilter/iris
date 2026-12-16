use serde_json::{Value, json};

use super::room::{Room, operation, wait, written};
use crate::api::test_server::Reply;

/// A chat where Mod pinned `message`.
fn with_pin(message: &Value) -> Room {
	let pin = json!({"node": {
		"id": "pin",
		"startsAt": "1970-01-01T00:00:00Z",
		"endsAt": null,
		"pinnedBy": {"id": "9", "login": "mod", "displayName": "Mod"},
		"pinnedMessage": message,
	}});
	let pins = json!({"channel": {"pinnedChatMessages": {"edges": [pin]}}});
	let mut room = Room::open(/* is_signed_in= */ false, move |request| {
		(operation(request) == "PinnedChat").then(|| Reply::data(&pins))
	});
	let mut hermes = wait(room.twitch.accept_hermes());
	wait(hermes.subscribe());
	room.screen.until(|screen| screen.has("pin"));
	room
}

#[test]
fn a_deleted_message_is_not_readable_as_a_pin() {
	let deleted_at = Some("1970-01-01T00:00:09Z");
	let mut room = with_pin(&written("rules", "a secret", deleted_at));
	let shown = ["Pinned by Mod", "Messages from Cat were deleted."];
	assert_eq!(room.screen.texts_in("pin"), shown);
	room.screen.tap("Show the whole pinned message");
	assert_eq!(room.screen.texts_in("pin"), shown);
}

#[test]
fn a_pin_stays_above_the_chat_until_it_is_closed() {
	let mut room = with_pin(&written("rules", "Read twitch.tv/rules", None));
	let shown = ["Pinned by Mod", "Cat: Read twitch.tv/rules"];
	assert_eq!(room.screen.texts_in("pin"), shown);

	room.screen.tap("Show the whole pinned message");
	assert_eq!(room.screen.texts_in("pin"), shown);
	room.screen.tap_link("twitch.tv/rules");
	assert_eq!(*room.taps.borrow(), ["open https://twitch.tv/rules"]);

	room.screen.tap("Hide the pinned message");
	assert!(!room.screen.has("pin"));
	room.receive("1", "hello");
	assert!(!room.screen.has("pin"));
}

fn raid(kind: &str, id: &str, viewers: u64) -> Value {
	json!({"type": kind, "raid": {
		"id": id, "source_id": "1", "target_id": "2", "target_login": "target",
		"target_display_name": "Target", "target_profile_image": "https://images.test/a.png",
		"viewer_count": viewers, "remaining_duration_seconds": 90,
		"transition_jitter_seconds": 5,
	}})
}

#[test]
fn a_raid_leads_to_its_target_and_can_be_hidden() {
	let mut room = Room::open(/* is_signed_in= */ false, |_| None);
	let mut hermes = wait(room.twitch.accept_hermes());
	let [_, raids] = wait(hermes.subscribe());
	wait(hermes.notify(&raids, "1", &raid("raid_update_v2", "first", 1)));
	let gathering = "channel is raiding Target with 1 viewer.";
	room.screen.until(|screen| screen.says(gathering));
	room.screen.tap_link("Target");
	assert_eq!(*room.taps.borrow(), ["user target"]);

	wait(hermes.notify(&raids, "2", &raid("raid_go_v2", "first", 20)));
	let going = "The raid on Target has started with 20 viewers.";
	room.screen.until(|screen| screen.says(going));
	room.screen.tap("Hide the raid");
	assert!(!room.screen.has("raid"));

	wait(hermes.notify(&raids, "3", &raid("raid_update_v2", "second", 3)));
	let another = "channel is raiding Target with 3 viewers.";
	room.screen.until(|screen| screen.says(another));
}
