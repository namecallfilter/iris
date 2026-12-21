use gpui::WindowAppearance;
use jiff::Timestamp;
use serde_json::{Value, json};

use super::super::super::message::{ChatMessage, Chatter, MessageBody};
use super::super::super::mock_twitch::message;
use super::super::super::source::PinnedMessage;
use super::super::banners::pin_highlight;
use super::room::{Room, look, operation, wait, written};
use crate::api::test_server::Reply;
use crate::ui::tests::screen::Screen;

const RULES: &str = "Be kind to each other, keep to English, do not ask for a turn in the game, \
                     and read the rest of the rules before you write.";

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
	let shown = ["Pinned by", "Mod", "Messages from Cat were deleted."];
	assert_eq!(room.screen.texts_in("pin"), shown);
	room.screen.tap("Show the whole pinned message");
	assert_eq!(room.screen.texts_in("pin"), shown);
}

#[test]
fn a_pin_stays_above_the_chat_until_it_is_closed() {
	let mut room = with_pin(&written("rules", "Read twitch.tv/rules", None));
	let shown = ["Pinned by", "Mod", "Cat: Read twitch.tv/rules"];
	assert_eq!(room.screen.texts_in("pin"), shown);
	assert!(room.screen.says("Pinned by Mod"), "to a screen reader");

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

#[test]
fn a_raid_on_a_right_to_left_name_reads_from_the_left() {
	let mut room = Room::open(/* is_signed_in= */ false, |_| None);
	let mut hermes = wait(room.twitch.accept_hermes());
	let [_, raids] = wait(hermes.subscribe());
	let mut raid = raid("raid_update_v2", "first", 1);
	raid["raid"]["target_display_name"] = json!("نيروو");
	raid["raid"]["target_profile_image"] = Value::Null;
	wait(hermes.notify(&raids, "1", &raid));
	let name = "\u{2068}نيروو\u{2069} (target)";
	let gathering = format!("\u{200E}channel is raiding {name} with 1 viewer.");
	room.screen.until(|screen| screen.says(&gathering));
	assert!(
		room.screen.says("ن"),
		"the initial of the name is its picture"
	);
	room.screen.tap_link(name);
	assert_eq!(*room.taps.borrow(), ["user target"]);
}

#[test]
fn a_pin_of_a_right_to_left_name_reads_from_the_left() {
	let mut message = written("rules", "سلام", None);
	message["sender"]["displayName"] = json!("نيروو");
	let mut room = with_pin(&message);
	let shown = [
		"Pinned by",
		"Mod",
		"\u{200E}\u{2068}نيروو\u{2069} (cat): سلام",
	];
	assert_eq!(room.screen.texts_in("pin"), shown);
	room.screen.tap("Show the whole pinned message");
	assert_eq!(room.screen.texts_in("pin"), shown);
}

/// The card of a pin that `pinner` made and that ends in a while.
fn pin_card(pinner: &'static str, is_expanded: bool) -> Screen {
	let pin = PinnedMessage {
		id: "pin".to_owned(),
		message: ChatMessage {
			body: MessageBody::new(RULES.to_owned(), Vec::new()),
			..message("rules", 1)
		},
		pinned_by: Some(Chatter {
			id: "9".to_owned(),
			login: pinner.to_lowercase(),
			display_name: pinner.to_owned(),
		}),
		starts_at: Timestamp::UNIX_EPOCH,
		ends_at: Some(Timestamp::MAX),
	};
	Screen::with_state(
		WindowAppearance::Dark,
		|cx| look(|_, _, _| {}, cx),
		move |look, window, cx| {
			let look = look.message_look(window, cx);
			pin_highlight(&look, &pin, is_expanded, |_, _, _| {}, |_, _, _| {}).card
		},
	)
}

#[test]
fn a_pin_says_on_one_line_who_made_it_and_the_name_goes_last() {
	let mut screen = pin_card("ModeratorName", /* is_expanded= */ false);
	for (width, font_scale, says_all) in [(344., 1., true), (252., 1., false), (344., 1.5, false)] {
		let phone = screen.move_to_phone(width, 640., font_scale);
		assert!(
			screen.shows_whole(&phone, "ModeratorName"),
			"{width} at {font_scale}"
		);
		assert_eq!(
			screen.shows_whole(&phone, "Pinned by"),
			says_all,
			"{width} at {font_scale}"
		);
	}
}

#[test]
fn a_pin_takes_the_width_of_its_card_and_shows_two_lines_until_it_is_opened() {
	let lines = |screen: &mut Screen, width, font_scale| {
		let phone = screen.move_to_phone(width, 640., font_scale);
		let text = screen.only(|view| view.text.contains(RULES));
		let area = screen.area(&phone, text);
		assert!(area.left <= 17. && area.right >= width - 17., "{area:?}");
		(area.bottom - area.top) / (14. * 1.4 * font_scale)
	};
	let mut collapsed = pin_card("Mod", /* is_expanded= */ false);
	let mut open = pin_card("Mod", /* is_expanded= */ true);
	for (width, font_scale) in [(344., 1.), (344., 2.), (252., 1.), (252., 2.)] {
		assert!((lines(&mut collapsed, width, font_scale) - 2.).abs() < 0.1);
		assert!(lines(&mut open, width, font_scale) > 3.);
		let phone = open.move_to_phone(width, 640., font_scale);
		let mut misfits = open.misfits(&phone);
		misfits.retain(|misfit| !misfit.contains("Pinned by"));
		assert_eq!(misfits, [""; 0], "{width} at {font_scale}");
	}
}
