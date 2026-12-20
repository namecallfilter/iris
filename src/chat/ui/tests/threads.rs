//! The threads of replies, which the quote of a reply opens.

use serde_json::{Value, json};

use super::room::{Room, operation, written};
use crate::api::test_server::Reply;

/// What Bob answered to the message `root` of Bob, as the chat has it.
const ANSWER: &str = "reply-parent-msg-id=root;reply-parent-user-id=5;reply-parent-user-login=bob;\
	reply-parent-display-name=Bob;reply-parent-msg-body=a\\squestion;\
	reply-thread-parent-msg-id=root;reply-thread-parent-user-login=bob";

/// What Cat wrote as the message `id` in answer to `parent`, in the thread of `root`.
fn answer(id: &str, text: &str, parent: &str) -> Value {
	let mut message = written(id, text, None);
	let bob = json!({"id": "5", "login": "bob", "displayName": "Bob"});
	let content = json!({"text": "…", "fragments": []});
	message["parentMessage"] =
		json!({"id": parent, "deletedAt": null, "sender": bob, "content": content});
	message["threadParentMessage"] = json!({"id": "root", "sender": bob});
	message
}

/// What Twitch says of the thread of `root`: the answer that the chat missed, and one to an answer
/// that it shows.
fn thread() -> Value {
	let root = written("root", "a question", None);
	let replies = [
		answer("early", "an early answer", "root"),
		answer("nested", "a nested answer", "reply"),
	];
	let mut thread = root;
	thread["replies"] = json!({"nodes": replies, "totalCount": 2});
	json!({"message": thread})
}

/// A chat that shows a question and an answer to it, and whose thread Twitch tells with `replies`.
fn room(mut replies: impl FnMut() -> Reply + Send + 'static) -> Room {
	let mut room = Room::open(/* is_signed_in= */ true, move |request| {
		(operation(request) == "ChatReplies").then(|| {
			assert_eq!(request.body["variables"]["messageID"], "root");
			replies()
		})
	});
	room.receive("root", "a question");
	room.send_line("reply", &format!("display-name=Bob;{ANSWER}"), "an answer");
	room.screen
		.until(|screen| screen.says("Replying to Bob: a question"));
	room
}

#[test]
fn the_quote_of_a_reply_opens_its_thread_with_what_twitch_and_the_chat_have() {
	let mut attempts = 0;
	let mut room = room(move || {
		attempts += 1;
		if attempts == 1 {
			Reply::Status(500)
		} else {
			Reply::data(&thread())
		}
	});
	room.screen.tap("Replying to Bob: a question");
	room.screen
		.until(|screen| screen.says("Couldn't load the replies."));
	assert_eq!(room.screen.texts_in("thread"), [
		"Replies",
		"Reply",
		"Couldn't load the replies.",
		"Try again",
		"Bob: a question",
		"Bob: an answer",
	]);

	room.screen.tap("Try again");
	room.screen
		.until(|screen| screen.says("Cat: a nested answer"));
	assert_eq!(room.screen.texts_in("thread"), [
		"Replies",
		"Reply",
		"Bob: a question",
		"Cat: an early answer",
		"Bob: an answer",
		"Cat: a nested answer",
	]);
}

#[test]
fn the_thread_is_answered_from_its_sheet() {
	let mut room = room(|| Reply::data(&thread()));
	room.screen.tap("Replying to Bob: a question");
	room.screen.until(|screen| screen.has("thread"));
	room.screen.tap("Reply");
	assert!(!room.screen.has("thread"));
	assert_eq!(room.screen.texts_in("reply"), [
		"Replying to",
		"Bob: a question"
	]);

	room.screen.tap("Replying to Bob: a question");
	room.screen
		.until(|screen| screen.says("Cat: an early answer"));
	room.screen.long_press("Cat: an early answer");
	assert!(!room.screen.has("thread"));
	assert_eq!(room.screen.texts_in("reply"), [
		"Replying to",
		"Cat: an early answer"
	]);
}

#[test]
fn a_thread_that_twitch_no_longer_has_is_told_so() {
	let mut room = room(|| Reply::data(&json!({"message": null})));
	room.screen.tap("Replying to Bob: a question");
	room.screen
		.until(|screen| screen.says("This thread is no longer available."));
	assert_eq!(room.screen.texts_in("thread"), [
		"Replies",
		"Reply",
		"This thread is no longer available.",
		"Bob: a question",
		"Bob: an answer",
	]);
}
