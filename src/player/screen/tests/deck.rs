//! How the deck of what happens in a live channel and the chat under it share the room that they have.

use gpui::{px, size};
use serde_json::json;

use super::chat::bob_says;
use super::phone::{Phone, stream};
use crate::api::test_server::Reply;
use crate::chat::mock_twitch::MockSocket;
use crate::chat::test_room::operation;
use crate::engagement::tests::prediction;

/// How tall the lines of messages are that the chat keeps in sight at a font scale of 1.
const LEAST_MESSAGES: f32 = 2.5 * 14. * 1.4;

const TOO_MANY: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"];

/// A phone that shows, over the chat of a stream, an open prediction with `outcomes`, and the
/// connection to the chat.
fn predicting(outcomes: &'static [&'static str]) -> (Phone, MockSocket) {
	let mut phone = Phone::chatting(move |request| {
		if operation(request) != "Predictions" {
			return None;
		}
		let mut data = prediction();
		let event = &mut data["user"]["channel"]["activePredictionEvents"][0];
		event["title"] = json!("Who wins the next game?");
		let outcome = event["outcomes"][0].clone();
		let outcomes = outcomes.iter().map(|&title| {
			let mut outcome = outcome.clone();
			outcome["id"] = json!(title);
			outcome["title"] = json!(title);
			outcome
		});
		event["outcomes"] = outcomes.collect();
		Some(Reply::data(&data))
	});
	phone.watch(stream());
	phone.plays();
	let irc = phone.join_chat();
	phone.until_says("Who wins the next game?");
	(phone, irc)
}

/// Has the phone be `width` by `height`, with its text at `font_scale` times its own size, and
/// returns how tall its messages are, and where the field to write one in ends.
fn resize(phone: &mut Phone, (width, height): (f32, f32), font_scale: f32) -> (f32, f32) {
	phone.change(|environment| {
		environment.viewport_size = size(px(width), px(height));
		environment.font_scale = font_scale;
	});
	let messages = phone.tagged("messages").expect("the chat is shown");
	let messages = phone.area(messages);
	let field = phone.tagged("composer").expect("the user can chat");
	(messages.bottom - messages.top, phone.area(field).bottom)
}

#[test]
fn an_open_card_beside_a_landscape_video_shows_whole() {
	let (mut phone, _irc) = predicting(&["Nodirbek", "Keymer", "Draw"]);
	phone.turn(true);
	phone.tap("Show chat");
	let (messages, _) = resize(&mut phone, (923., 411.), 1.);
	assert!(messages > LEAST_MESSAGES - 1., "{messages}");
	let [deck, card] = ["highlights", "prediction"].map(|tag| {
		let node = phone.tagged(tag).unwrap();
		phone.area(node)
	});
	assert!(deck.holds(card), "{card:?} in {deck:?}");
}

#[test]
fn a_card_with_too_much_in_it_leaves_the_chat_a_few_lines_and_the_field() {
	let (mut phone, _irc) = predicting(&TOO_MANY);
	for (is_landscape, window) in [(false, (360., 640.)), (true, (640., 360.))] {
		phone.turn(is_landscape);
		if is_landscape {
			phone.tap("Show chat");
		}
		for font_scale in [1., 2.] {
			let (messages, field) = resize(&mut phone, window, font_scale);
			let least = LEAST_MESSAGES * font_scale;
			assert!((messages - least).abs() < 1., "{messages} at {font_scale}");
			assert!(field <= window.1, "{field} at {font_scale}");
		}
	}
	let (messages, field) = resize(&mut phone, (640., 160.), 2.);
	assert!(messages < LEAST_MESSAGES * 2., "{messages}");
	assert!(field <= 160., "the keyboard leaves it in sight: {field}");
}

#[test]
fn the_pill_that_jumps_to_the_latest_message_stays_over_the_messages() {
	let (mut phone, mut irc) = predicting(&TOO_MANY);
	bob_says(&mut irc, "1", "hello");
	phone.until_says("Bob: hello");
	phone.turn(true);
	phone.tap("Show chat");
	phone.screen().scroll(0..1);
	for font_scale in [0.7, 1., 2.] {
		resize(&mut phone, (640., 360.), font_scale);
		let [messages, pill] = ["messages", "jump-to-latest"].map(|tag| {
			let node = phone.tagged(tag).unwrap();
			phone.area(node)
		});
		assert!(messages.holds(pill), "{pill:?} in {messages:?}");
	}
}
