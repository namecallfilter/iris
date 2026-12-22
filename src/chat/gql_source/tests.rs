use std::sync::Arc;

use serde_json::{Value, json};
use tokio::runtime::Builder;

use super::super::history::ChatHistory;
use super::super::message::InlineMedia;
use super::*;
use crate::api::Session;
use crate::api::test_server::{Reply as Answer, Server};

fn wait<T>(future: impl Future<Output = T>) -> T {
	let runtime = Builder::new_current_thread().build().unwrap();
	runtime.block_on(future)
}

/// A source that is signed in and reaches only `server`.
fn source(server: &Server) -> TwitchChatSource {
	let client = TwitchClient::with_endpoint(&server.endpoint).unwrap();
	let session = Session::new("token", None, Arc::new(|| Box::pin(async { None })));
	client.sign_in(session.unwrap());
	TwitchChatSource::new(client)
}

fn sender(id: &str) -> Value {
	json!({"id": id, "login": format!("login{id}"), "displayName": format!("Name{id}")})
}

fn chatter(id: &str) -> Chatter {
	Chatter {
		id: id.to_owned(),
		login: format!("login{id}"),
		display_name: format!("Name{id}"),
	}
}

fn message(id: &str) -> Value {
	json!({
		"id": id,
		"sentAt": "2026-01-01T00:00:00Z",
		"deletedAt": null,
		"sender": sender("5"),
		"senderChatColor": "#FF0000",
		"senderBadges": [{"setID": "vip", "version": "1"}],
		"sourceChannel": null,
		"content": {"text": "Hello", "fragments": [{"text": "Hello", "content": null}]},
		"parentMessage": null,
		"threadParentMessage": null,
	})
}

fn recent(messages: &[Value]) -> Vec<ChatMessage> {
	let data = json!({"channel": {"recentChatMessages": messages}});
	let server = Server::script([Answer::data(&data)]);
	let messages = wait(source(&server).recent_messages("1")).unwrap();
	assert_eq!(
		server.received().body["variables"],
		json!({"channelID": "1"})
	);
	messages
}

#[test]
fn a_deleted_message_is_marked_as_one() {
	let mut deleted = message("deleted");
	deleted["deletedAt"] = json!("2026-01-01T00:00:09Z");
	let messages = recent(&[message("kept"), deleted]);
	let moderation = Moderation {
		action: ModerationAction::Delete,
		at: "2026-01-01T00:00:09Z".parse().unwrap(),
	};
	let marks: Vec<_> = messages.iter().map(|message| message.moderation).collect();
	assert_eq!(marks, [None, Some(moderation)]);
}

#[test]
fn what_was_deleted_while_the_chat_was_away_is_not_readable_afterwards() {
	let mut history = ChatHistory::new(10);
	for message in recent(&[message("seen")]) {
		history.push(message);
	}
	assert_eq!(history.find("seen").unwrap().moderation, None);

	let deleted = ["seen", "missed"].map(|id| {
		let mut deleted = message(id);
		deleted["deletedAt"] = json!("2026-01-01T00:00:09Z");
		deleted
	});
	history.backfill(recent(&deleted));
	for id in ["seen", "missed"] {
		let message = history.find(id).unwrap();
		assert!(message.moderation.is_some(), "{id} is deleted");
	}
}

#[test]
fn a_message_keeps_who_sent_it_and_its_pictures() {
	let mut full = message("full");
	full["sourceChannel"] = json!({"id": "9"});
	full["content"] = json!({"text": "Hi Kappa wave sly", "fragments": [
		{"text": "Hi ", "content": null},
		{"text": "Kappa", "content": {"__typename": "Emote", "emoteID": "25"}},
		{"text": " ", "content": null},
		{"text": "wave", "content": {
			"__typename": "GifContent", "gifID": "g", "gifURL": "https://images.test/g.gif",
		}},
		{"text": " ", "content": null},
		{"text": "sly", "content": {
			"__typename": "GifContent", "gifID": "h", "gifURL": "http://images.test/h.gif",
		}},
	]});
	let [message] = &recent(&[full])[..] else {
		panic!("there is one message");
	};
	assert_eq!(message.source_channel_id.as_deref(), Some("9"));
	let badge = Badge {
		set_id: "vip".to_owned(),
		version: "1".to_owned(),
	};
	assert_eq!(
		message.sender,
		Some(Sender {
			chatter: chatter("5"),
			color: Some(0xff_0000),
			badges: vec![badge],
		})
	);
	assert_eq!(message.body.text(), "Hi Kappa wave sly");
	let emote = InlineMedia {
		range: 3..8,
		content: Media::Emote {
			id: "25".to_owned(),
		},
	};
	let gif = InlineMedia {
		range: 9..13,
		content: Media::Gif {
			id: "g".to_owned(),
			url: "https://images.test/g.gif".to_owned(),
		},
	};
	assert_eq!(message.body.media(), [emote, gif], "only HTTPS is loaded");
}

#[test]
fn a_message_whose_fragments_lack_something_is_plain_text() {
	let mut bare = message("bare");
	bare["content"] = json!({"text": "Kappa Hello", "fragments": [
		{"text": "Kappa", "content": {"__typename": "Emote", "emoteID": "25"}},
	]});
	let body = &recent(&[bare])[0].body;
	assert_eq!(
		*body,
		MessageBody::new("Kappa Hello".to_owned(), Vec::new())
	);
}

#[test]
fn a_reply_belongs_to_its_thread_or_starts_one_at_its_parent() {
	let content = json!({"text": "Parent", "fragments": [{"text": "Parent", "content": null}]});
	let mut first = message("first");
	first["parentMessage"] = json!({
		"id": "parent", "deletedAt": null, "sender": sender("2"), "content": content,
	});
	let mut later = first.clone();
	later["id"] = json!("later");
	later["parentMessage"]["deletedAt"] = json!("2026-01-01T00:00:09Z");
	later["threadParentMessage"] = json!({"id": "root", "sender": sender("3")});

	let replies = recent(&[first, later]).into_iter();
	let replies: Vec<_> = replies.map(|message| message.reply.unwrap()).collect();
	for (reply, thread_id, login, is_moderated) in [
		(&replies[0], "parent", "login2", false),
		(&replies[1], "root", "login3", true),
	] {
		assert_eq!(reply.is_parent_moderated, is_moderated);
		assert_eq!(reply.parent_id, "parent");
		assert_eq!(reply.parent_sender, Some(chatter("2")));
		assert_eq!(reply.parent_body.text(), "Parent");
		assert_eq!(reply.thread_id, thread_id);
		assert_eq!(reply.thread_login.as_deref(), Some(login));
	}
}

#[test]
fn a_pin_has_its_message_and_who_pinned_it() {
	let pin = json!({"node": {
		"id": "pin",
		"startsAt": "2026-01-01T00:00:00Z",
		"endsAt": "2026-01-01T01:00:00Z",
		"pinnedBy": sender("2"),
		"pinnedMessage": message("message"),
	}});
	let pins =
		|edges: &Value| Answer::data(&json!({"channel": {"pinnedChatMessages": {"edges": edges}}}));
	let server = Server::script([pins(&json!([pin])), pins(&json!([]))]);
	let source = source(&server);
	let pin = wait(source.pinned_message("1")).unwrap().unwrap();
	assert_eq!((&*pin.id, &*pin.message.id), ("pin", "message"));
	assert_eq!(pin.pinned_by, Some(chatter("2")));
	assert_eq!(pin.starts_at, "2026-01-01T00:00:00Z".parse().unwrap());
	assert_eq!(pin.ends_at, Some("2026-01-01T01:00:00Z".parse().unwrap()));
	assert_eq!(wait(source.pinned_message("1")).unwrap(), None);
}

#[test]
fn only_what_can_pass_is_worth_another_attempt() {
	for (answer, error) in [
		(Answer::Status(503), FetchError::Transient),
		(Answer::Status(403), FetchError::Permanent),
		(
			Answer::data(&json!({"channel": null})),
			FetchError::Permanent,
		),
	] {
		let server = Server::script([answer]);
		assert_eq!(wait(source(&server).recent_messages("1")), Err(error));
	}
}

#[test]
fn comments_are_paged_by_offset_and_then_by_cursor() {
	let comment = |id: &str, offset: u64| {
		json!({"cursor": format!("after-{id}"), "node": {
			"id": id,
			"contentOffsetSeconds": offset,
			"createdAt": null,
			"commenter": sender("5"),
			"message": {
				"userColor": "#00FF00",
				"userBadges": [{"setID": "vip", "version": "1"}],
				"fragments": [
					{"text": "Hi ", "emote": null},
					{"text": "Kappa", "emote": {"emoteID": "25"}},
				],
			},
		}})
	};
	let page = |edge: Value, has_next: bool| {
		let comments = json!({"edges": [edge], "pageInfo": {"hasNextPage": has_next}});
		Answer::data(&json!({"video": {"comments": comments}}))
	};
	let server = Server::script([
		page(comment("one", 12), true),
		page(comment("two", 60), false),
	]);
	let source = source(&server);

	let start = VodPageStart::Offset(Duration::from_secs(10));
	let page = wait(source.comment_page("7", start)).unwrap();
	let [comment] = &page.comments[..] else {
		panic!("the page has one comment: {page:?}");
	};
	assert_eq!(comment.offset, Duration::from_secs(12));
	assert_eq!(comment.message.body.text(), "Hi Kappa");
	assert_eq!(comment.message.body.media()[0].range, 3..8);
	let sender = comment.message.sender.as_ref().unwrap();
	assert_eq!(
		(&sender.chatter, sender.color),
		(&chatter("5"), Some(0xff00))
	);
	assert_eq!(sender.badges.len(), 1);
	assert_eq!(page.next_cursor.as_deref(), Some("after-one"));

	let next = VodPageStart::Cursor(page.next_cursor.unwrap());
	let page = wait(source.comment_page("7", next)).unwrap();
	assert_eq!(page.next_cursor, None);

	let [first, second] = [server.received(), server.received()].map(|request| request.body);
	assert_eq!(first["variables"]["videoID"], "7");
	assert_eq!(first["variables"]["offsetSeconds"], 10);
	assert_eq!(second["variables"]["cursor"], "after-one");
}
