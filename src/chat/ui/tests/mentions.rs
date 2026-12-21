//! The names of chatters: in messages, in what they answer, in the one the user answers, in the
//! suggestions and in what the user writes.

use gpui_android_wire::PropId;
use serde_json::json;

use super::room::{Room, assets, operation};
use super::screen::{Screen, Styled, View};
use crate::api::test_server::Reply;

/// The color that Bob chose, as he writes in it.
const BLUE: u32 = 0x0000_ffff;
const KAPPA: &str = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/light/2.0";

/// A name in bold, in `color`.
const fn name(color: Option<u32>) -> Styled {
	Styled {
		color,
		is_bold: true,
	}
}

/// The parts of `view` that are in a color or weight of their own, apart from `sender`.
fn styled_apart_from(view: &View, sender: &str) -> Vec<(String, Styled)> {
	let styled = view.styled().into_iter();
	styled.filter(|(part, _)| part != sender).collect()
}

/// Has Bob write `text` in his color, with `tags`, and waits until `shown` is.
fn bob_writes(room: &mut Room, tags: &str, text: &str, shown: &str) {
	room.send_line("1", &format!("display-name=Bob;color=#0000FF;{tags}"), text);
	room.screen.until(|screen| screen.says(shown));
}

/// Has Cat write `text` as the message `id`, with `tags`, and waits until it is shown.
fn cat_writes(room: &mut Room, id: &str, tags: &str, text: &str) {
	room.send_from("6", "cat", id, &format!("display-name=Cat;{tags}"), text);
	let shown = format!("Cat: {text}");
	room.screen.until(|screen| screen.says(&shown));
}

fn shown<'a>(screen: &'a Screen, text: &str) -> &'a View {
	screen.view_that_says(text).unwrap()
}

#[test]
fn names_of_chatters_are_in_their_colors_and_lead_to_them() {
	let mut room = Room::signed_in();
	bob_writes(&mut room, "", "hi", "Bob: hi");
	let text = "@bob hey bob, @Ann and Bobby";
	cat_writes(&mut room, "2", "", text);

	let row = shown(&room.screen, &format!("Cat: {text}"));
	assert_eq!(styled_apart_from(row, "Cat"), [
		("@bob".to_owned(), name(Some(BLUE))),
		("bob".to_owned(), name(Some(BLUE))),
		("@Ann".to_owned(), name(None)),
	]);
	assert_eq!(row.links(), ["Cat", "@bob", "bob", "@Ann"]);
	room.screen.tap_link("bob");
	assert_eq!(*room.taps.borrow(), ["user bob"]);
}

#[test]
fn only_an_answer_or_a_mention_with_an_at_highlights_a_message_to_the_user() {
	let mut room = Room::signed_in();
	room.send_from("77", "viewer", "1", "display-name=Viewer", "hello");
	room.screen.until(|screen| screen.says("Viewer: hello"));
	room.receive("2", "hey viewer");
	room.receive("3", "hey @Viewer");

	let is_highlighted = |room: &Room, text| room.screen.is_within(text, PropId::BorderLeftWidth);
	assert!(!is_highlighted(&room, "Bob: hey viewer"));
	assert!(is_highlighted(&room, "Bob: hey @Viewer"));
	let bare = styled_apart_from(shown(&room.screen, "Bob: hey viewer"), "Bob");
	assert_eq!(bare.len(), 1);
	assert_eq!(bare[0].0, "viewer", "the name is a name all the same");
}

#[test]
fn a_quote_has_the_color_of_whom_it_answers_and_the_emotes_of_what_they_wrote() {
	let mut room = Room::signed_in();
	bob_writes(&mut room, "emotes=25:0-4", "Kappa hi", "Bob: Kappa hi");
	let parent = "reply-parent-msg-id=1;reply-parent-user-id=5;reply-parent-user-login=bob;\
		reply-parent-display-name=Bob;reply-parent-msg-body=Kappa\\shi";
	room.send_from(
		"6",
		"cat",
		"2",
		&format!("display-name=Cat;{parent}"),
		"@bob yes",
	);

	let quote = "Replying to Bob: Kappa hi";
	room.screen.until(|screen| screen.says(quote));
	assert!(
		room.screen.says("Cat: yes"),
		"the answer leaves out whom it answers"
	);
	let quote = shown(&room.screen, quote);
	assert_eq!(quote.styled(), [("Bob".to_owned(), name(Some(BLUE)))]);
	assert_eq!(quote.images(), [("Kappa".to_owned(), KAPPA)]);
}

#[test]
fn the_message_to_answer_has_its_badges_name_and_emotes() {
	let mut room = Room::signed_in();
	let text = "VIP Bob: Kappa what?";
	bob_writes(&mut room, "badges=vip/1;emotes=25:0-4", "Kappa what?", text);
	room.screen.long_press(text);

	assert_eq!(room.screen.texts_in("reply"), ["Replying to", text]);
	let replied = room.screen.views_in("reply");
	let replied = replied.iter().find(|view| view.text == text).unwrap();
	assert_eq!(replied.images(), [
		("VIP".to_owned(), "https://images.test/vip.png"),
		("Kappa".to_owned(), KAPPA),
	]);
	assert_eq!(replied.styled(), [("Bob".to_owned(), name(Some(BLUE)))]);
}

#[test]
fn names_that_the_user_writes_are_in_their_colors() {
	let mut room = Room::signed_in();
	bob_writes(&mut room, "", "hi", "Bob: hi");
	room.screen.write("@bob hi bob @ann Kappa cat");
	assert_eq!(room.screen.composer().styled(), [
		("@bob".to_owned(), name(Some(BLUE))),
		("bob".to_owned(), name(Some(BLUE))),
		("@ann".to_owned(), name(None)),
	]);

	room.send_from("6", "cat", "2", "display-name=Cat;color=#0000FF", "hey");
	room.screen.until(|screen| {
		let styled = screen.composer().styled();
		styled.last() == Some(&("cat".to_owned(), name(Some(BLUE))))
	});
}

#[test]
fn the_broadcaster_is_in_their_color_before_they_write() {
	const VIOLET: u32 = 0x8a2b_e2ff;
	let mut room = Room::open(/* is_signed_in= */ true, |request| {
		(operation(request) == "ChatAssets").then(|| {
			let mut assets = assets();
			assets["user"]["chatColor"] = json!("#8A2BE2");
			Reply::data(&assets)
		})
	});
	room.receive("1", "hi channel");
	room.screen.until(|screen| {
		let row = shown(screen, "Bob: hi channel");
		styled_apart_from(row, "Bob") == [("channel".to_owned(), name(Some(VIOLET)))]
	});

	let input = room.screen.app.find_tag("composer").unwrap();
	room.screen.app.focus_changed(Some(input));
	room.screen.write("@cha");
	room.screen
		.until(|screen| screen.texts_in("suggestions") == ["Channel"]);
	let suggested = room.screen.views_in("suggestions");
	let suggested = suggested
		.iter()
		.find(|view| view.text == "Channel")
		.unwrap();
	assert_eq!(suggested.styled(), [(
		"Channel".to_owned(),
		name(Some(VIOLET))
	)]);
}
