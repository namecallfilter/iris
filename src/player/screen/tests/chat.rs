//! The chat beside the player, and what the user does there.

use std::thread;
use std::time::Duration;

use serde_json::json;

use super::phone::{Phone, stream, video};
use crate::api::test_server::{Reply, Request};
use crate::chat::test_room::{operation, wait};
use crate::engagement::tests::poll;
use crate::player::PlayerScreenEvent;

/// Bob, whom the user can block, among the chatters of the channel.
fn twitch_with_bob(request: &Request) -> Option<Reply> {
	let bob = json!({
		"id": "5",
		"login": "bob",
		"displayName": "Bob",
		"isPartner": false,
		"profileImageURL": null,
		"createdAt": "2019-03-05T10:30:00Z",
		"chatColor": null,
		"displayBadges": [],
		"relationship": null,
	});
	let logins = |logins: &[&str]| {
		json!(
			logins
				.iter()
				.map(|login| json!({"login": login}))
				.collect::<Vec<_>>()
		)
	};
	Some(Reply::data(&match operation(request) {
		"Chatters" => json!({"user": {"channel": {"chatters": {
			"count": 2,
			"broadcasters": logins(&["channel"]),
			"moderators": [],
			"vips": [],
			"staff": [],
			"chatbots": [],
			"viewers": logins(&["bob"]),
		}}}}),
		"ChatUser" => json!({"targetUser": bob, "channelViewer": null}),
		"BlockUser" => json!({"blockUser": {"targetUser": {"id": "5"}}}),
		"ViewablePoll" => poll("ACTIVE", [3, 1], None),
		_ => return None,
	}))
}

/// Opens the card of Bob from the chatters of the channel.
fn open_bob(phone: &mut Phone) {
	phone.tap("Who is in the chat");
	phone.until_says("bob");
	phone.tap("bob");
	phone.until_says("Account created · March 5, 2019");
}

#[test]
fn what_a_blocked_user_wrote_is_hidden_also_where_a_reply_quotes_it() {
	let mut phone = Phone::with_twitch(twitch_with_bob);
	phone.sign_in(Some("viewer"));
	phone.watch(stream());
	phone.plays();
	let mut irc = phone.join_chat();
	let line = |id: &str, (user, name): (u32, &str), tags: &str, text: &str| {
		let login = name.to_lowercase();
		format!(
			"@id={id};user-id={user};display-name={name};tmi-sent-ts=1000;{tags} \
			 :{login}!{login}@{login} PRIVMSG #channel :{text}\r\n"
		)
	};
	wait(irc.send(&line("1", (5, "Bob"), "", "a secret")));
	let quote = "reply-parent-msg-id=1;reply-parent-user-id=5;reply-parent-user-login=bob;\
		reply-parent-display-name=Bob;reply-parent-msg-body=a\\ssecret";
	wait(irc.send(&line("2", (6, "Cat"), quote, "never mind")));
	phone.until_says("Replying to Bob: a secret");

	open_bob(&mut phone);
	phone.tap("Block");
	phone.tap("Block user");
	phone.until_says("Blocked");
	assert!(!phone.says("Bob: a secret"));
	assert!(phone.says("Replying to a blocked user"));
	assert!(phone.says("Cat: never mind"));
	let block = phone.received("BlockUser");
	assert_eq!(block.body["variables"], json!({"targetUserID": "5"}));
}

#[test]
fn the_card_of_a_chatter_leads_to_their_channel_and_to_the_report() {
	let mut phone = Phone::with_twitch(twitch_with_bob);
	phone.watch(stream());
	phone.plays();
	let _irc = phone.join_chat();
	open_bob(&mut phone);
	phone.tap("Report");
	assert_eq!(phone.take_events(), [PlayerScreenEvent::OpenReport(
		"bob".into()
	)]);
	assert!(
		phone.tagged("live-title").is_some(),
		"the report covers the player"
	);

	open_bob(&mut phone);
	phone.tap("Open channel");
	assert_eq!(phone.take_events(), [PlayerScreenEvent::OpenChannel(
		"bob".into()
	)]);
	assert!(phone.tagged("mini-player").is_some());
}

#[test]
fn a_block_that_fails_is_told_by_the_users_card_or_else_by_a_toast() {
	let mut phone = Phone::with_twitch(|request| {
		if operation(request) == "BlockUser" {
			thread::sleep(Duration::from_millis(300));
			return Some(Reply::error("refused"));
		}
		twitch_with_bob(request)
	});
	phone.sign_in(Some("viewer"));
	phone.watch(stream());
	phone.plays();
	let _irc = phone.join_chat();
	open_bob(&mut phone);
	phone.host.take_calls();
	phone.tap("Block");
	phone.tap("Block user");
	phone.until_says("Couldn't block Bob. Try again.");
	assert_eq!(phone.host.calls("show_toast"), [&json!(null); 0]);

	phone.tap("Block");
	phone.tap("Block user");
	phone.back();
	phone.until("the toast", |phone| {
		!phone.host.calls("show_toast").is_empty()
	});
	let toasts = phone.host.calls("show_toast");
	assert_eq!(toasts[0]["text"], "Bob could not be blocked.");
}

#[test]
fn the_polls_of_a_live_channel_show_over_its_chat() {
	let mut phone = Phone::with_twitch(twitch_with_bob);
	phone.sign_in(Some("viewer"));
	phone.watch(stream());
	phone.plays();
	let asked = phone.received("ViewablePoll");
	assert_eq!(asked.body["variables"]["login"], "channel");
	phone.until_says("Next game?");

	phone.watch(video());
	phone.plays();
	assert!(!phone.says("Next game?"));
	assert!(phone.says("Chat replay"));
	assert!(!phone.has("Who is in the chat"));
}

#[test]
fn another_account_watches_the_video_again_from_where_it_was() {
	let mut phone = Phone::watching_video();
	phone.host.take_calls();
	phone.sign_in(Some("viewer"));
	let token = loop {
		let token = phone.received("PlaybackAccessToken");
		if token.header("authorization").is_some() {
			break token;
		}
	};
	assert_eq!(token.header("authorization"), Some("OAuth viewer"));
	assert_eq!(token.body["variables"]["isVod"], true);
	phone.until("the video's opening again", |phone| {
		phone.host.stream("playback").is_some()
	});
	assert!(phone.tagged("vod-title").is_some());
	assert!(phone.says("--:--"), "the video is loaded again");
	assert!(phone.says("1:00"), "from where it was");
}
