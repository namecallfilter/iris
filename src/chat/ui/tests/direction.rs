//! A chat goes from left to right whatever language a name or a message is in, and its colors,
//! pictures and taps stay on the letters that they are for.

use super::room::{Room, wait};
use super::screen::Styled;

/// The Arabic name in a text, in an isolate of its own.
const ISOLATED: &str = "\u{2068}نيروو\u{2069}";
/// The name with the login of the one who has it, as the chat writes who sent a message.
const NEROO: &str = "\u{2068}نيروو\u{2069} (neroo_0)";
const VIOLET: Styled = Styled {
	color: Some(0x8a2b_e2ff),
	is_bold: true,
};

/// Has the user with the Arabic name write `text` in their color as the message `id`, with more
/// `tags`, and waits until `shown` is.
fn neroo_writes(room: &mut Room, id: &str, tags: &str, text: &str, shown: &str) {
	let tags = format!("display-name=نيروو;color=#8A2BE2;{tags}");
	room.send_from("8", "neroo_0", id, &tags, text);
	room.screen.until(|screen| screen.says(shown));
}

#[test]
fn a_message_of_a_right_to_left_name_starts_at_the_left_with_every_part_in_its_place() {
	let mut room = Room::signed_in();
	let text = format!("\u{200E}VIP {NEROO}: Kappa سلام twitch.tv/a @Ann");
	neroo_writes(
		&mut room,
		"1",
		"badges=vip/1;emotes=25:0-4",
		"Kappa سلام twitch.tv/a @Ann",
		&text,
	);

	let row = room.screen.view_that_says(&text).unwrap();
	let emote = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/light/2.0";
	assert_eq!(row.images(), [
		("VIP".to_owned(), "https://images.test/vip.png"),
		("Kappa".to_owned(), emote),
	]);
	assert!(row.styled().contains(&(NEROO.to_owned(), VIOLET)));
	let links = ["VIP", NEROO, "Kappa", "twitch.tv/a", "@Ann"];
	assert_eq!(row.links(), links);
	for link in links {
		room.screen.tap_link(link);
	}
	assert_eq!(*room.taps.borrow(), [
		"Twitch badge VIP https://images.test/vip.png".to_owned(),
		"user neroo_0".to_owned(),
		format!("Twitch emote Kappa {emote}"),
		"open https://twitch.tv/a".to_owned(),
		"user ann".to_owned(),
	]);
}

#[test]
fn a_right_to_left_name_in_a_message_keeps_the_words_around_it_in_order() {
	let mut room = Room::signed_in();
	let hi = format!("\u{200E}{NEROO}: hi");
	neroo_writes(&mut room, "1", "", "hi", &hi);
	room.send_line("2", "display-name=Bob", "@نيروو 100 نيروو, @سارا hi");
	let text = format!("\u{200E}Bob: @{ISOLATED} 100 {ISOLATED}, @\u{2068}سارا\u{2069} hi");
	room.screen.until(|screen| screen.says(&text));

	let row = room.screen.view_that_says(&text).unwrap();
	let mention = format!("@{ISOLATED}");
	let styled = row.styled();
	assert_eq!(styled[1..3], [
		(mention.clone(), VIOLET),
		(ISOLATED.to_owned(), VIOLET)
	]);
	assert_eq!(styled[3].0, "@\u{2068}سارا\u{2069}");
	assert_eq!(row.links(), ["Bob", &mention, ISOLATED]);
	room.screen.tap_link(&mention);
	assert_eq!(*room.taps.borrow(), ["user neroo_0"]);
}

#[test]
fn what_is_said_of_a_right_to_left_name_starts_at_the_left() {
	let mut room = Room::signed_in();
	room.prefer(|chat| chat.show_deleted_messages = true);
	let question = format!("\u{200E}{NEROO}: سلام");
	neroo_writes(&mut room, "1", "", "سلام", &question);
	room.screen.long_press(&question);
	assert_eq!(room.screen.texts_in("reply"), ["Replying to", &question]);

	let parent = "reply-parent-msg-id=1;reply-parent-user-id=8;reply-parent-user-login=neroo_0;\
		reply-parent-display-name=نيروو;reply-parent-msg-body=سلام";
	room.send_line("2", &format!("display-name=Bob;{parent}"), "@نيروو hi");
	let quote = format!("\u{200E}Replying to {NEROO}: سلام");
	room.screen.until(|screen| screen.says(&quote));
	let quote = room.screen.view_that_says(&quote).unwrap();
	assert_eq!(quote.styled(), [(NEROO.to_owned(), VIOLET)]);
	assert!(room.screen.says("Bob: hi"));

	let ban = "@target-user-id=8;tmi-sent-ts=2000 :tmi.twitch.tv CLEARCHAT #channel :neroo_0\r\n";
	wait(room.irc.send(ban));
	let banned = format!("\u{200E}{NEROO} was permanently banned");
	room.screen.until(|screen| screen.says(&banned));

	let subscribed = "@id=3;msg-id=sub;user-id=8;login=neroo_0;display-name=نيروو;\
		tmi-sent-ts=1000;system-msg=نيروو\\ssubscribed. :tmi.twitch.tv USERNOTICE #channel\r\n";
	wait(room.irc.send(subscribed));
	room.screen
		.until(|screen| screen.says("\u{200E}نيروو subscribed."));
}

#[test]
fn a_suggested_right_to_left_name_starts_at_the_left() {
	let mut room = Room::signed_in();
	let hi = format!("\u{200E}{NEROO}: hi");
	neroo_writes(&mut room, "1", "", "hi", &hi);
	let input = room.screen.app.find_tag("composer").unwrap();
	room.screen.app.focus_changed(Some(input));
	room.screen.write("@neroo");

	let name = format!("\u{200E}{ISOLATED}");
	room.screen
		.until(|screen| screen.texts_in("suggestions") == [name.as_str()]);
	let suggested = room.screen.views_in("suggestions");
	let suggested = suggested.iter().find(|view| view.text == name).unwrap();
	assert_eq!(suggested.styled(), [(name.clone(), VIOLET)]);
	room.screen.tap(&name);
	assert_eq!(room.screen.composer().text, "@neroo_0 ");
}
