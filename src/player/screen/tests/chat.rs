//! The chat beside the player, and what the user does there.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use gpui::{px, size};
use gpui_android_wire::{PropId, ValueSource};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::phone::{Phone, stream, video};
use super::told;
use crate::api::test_server::{Reply, Request};
use crate::chat::mock_twitch::MockSocket;
use crate::chat::test_room::{chat_access, operation, wait, written};
use crate::engagement::tests::poll;
use crate::player::PlayerScreenEvent;
use crate::ui::tests::fit::Area;
use crate::ui::{FADE_HEIGHT, ThemeMode, set_theme};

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
	phone.tap("Chat options");
	phone.tap("Chatters");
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
	phone.tap("User options");
	phone.tap("Block");
	phone.tap("Block user");
	phone.until_says("Hidden, as you blocked this user.");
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
	phone.tap("User options");
	phone.tap("Report");
	assert_eq!(phone.take_events(), [PlayerScreenEvent::OpenReport(
		"bob".into()
	)]);
	assert!(
		phone.tagged("mini-player").is_none(),
		"the report covers the player"
	);

	open_bob(&mut phone);
	phone.tap("@bob");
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
	phone.tap("User options");
	phone.tap("Block");
	phone.tap("Block user");
	phone.until_says("Couldn't block Bob. Try again.");
	assert_eq!(phone.host.calls("show_toast"), [&json!(null); 0]);

	phone.tap("User options");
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
	phone.tap("Chat options");
	assert!(phone.says("Refresh emotes and badges"));
	assert!(!phone.says("Chatters") && !phone.says("Reconnect"));
}

/// A poll that started a minute before, and a message that Mod pinned, in the live channel.
fn twitch_with_poll_and_pin() -> impl FnMut(&Request) -> Option<Reply> + Send + 'static {
	let started = (Timestamp::now() - SignedDuration::from_mins(1)).to_string();
	move |request| {
		Some(Reply::data(&match operation(request) {
			"ViewablePoll" => {
				let mut poll = poll("ACTIVE", [3, 1], None);
				poll["user"]["viewablePoll"]["startedAt"] = json!(started);
				poll
			}
			"PinnedChat" => {
				let pin = json!({"node": {
					"id": "pin",
					"startsAt": "1970-01-01T00:00:00Z",
					"endsAt": null,
					"pinnedBy": {"id": "9", "login": "mod", "displayName": "Mod"},
					"pinnedMessage": written("rules", "Read the rules", None),
				}});
				json!({"channel": {"pinnedChatMessages": {"edges": [pin]}}})
			}
			_ => return None,
		}))
	}
}

#[test]
fn what_happens_in_a_live_channel_lies_in_one_deck_with_the_newest_in_front() {
	let mut phone = Phone::with_twitch(twitch_with_poll_and_pin());
	phone.watch(stream());
	phone.plays();
	let _irc = phone.join_chat();
	let mut hermes = wait(phone.chat.accept_hermes());
	let [_, raids] = wait(hermes.subscribe());
	phone.until("the deck", |phone| phone.has("Show all highlights"));
	assert!(
		phone.says("Cat: Read the rules"),
		"the pin is newer than the poll"
	);
	assert!(!phone.says("Next game?"));

	phone.tap("Show all highlights");
	assert!(phone.has("Pinned by Mod") && phone.says("Next game?"));
	assert!(phone.says("Cat: Read the rules") && phone.says("Chess\u{A0}75%"));
	assert!(!phone.says("75%"), "each card is collapsed");
	phone.tap("Next game?");
	assert!(phone.says("75%") && !phone.has("Pinned by Mod"));

	let raid = json!({"type": "raid_update_v2", "raid": {
		"id": "raid", "source_id": "1", "target_id": "2", "target_login": "target",
		"target_display_name": "Target", "target_profile_image": null,
		"viewer_count": 20, "remaining_duration_seconds": 90, "transition_jitter_seconds": 5,
	}});
	wait(hermes.notify(&raids, "1", &raid));
	phone.until_says("channel is raiding Target with 20 viewers.");
	assert!(!phone.says("75%"), "the raid that arrived is in front");

	assert_eq!(phone.misfits(), [""; 0]);
	phone.tap("Show all highlights");
	assert_eq!(phone.misfits(), [""; 0], "spread");
	phone.tap("Raid on Target");
	assert!(phone.says("channel is raiding Target with 20 viewers."));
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

/// Has Bob write `text` in the chat.
pub(super) fn bob_says(irc: &mut MockSocket, id: &str, text: &str) {
	let line = format!(
		"@id={id};user-id=5;display-name=Bob;tmi-sent-ts=1000 :bob!b@b PRIVMSG #channel :{text}\r\n"
	);
	wait(irc.send(&line));
}

#[test]
fn the_options_of_a_live_chat_tell_its_room_modes_and_connect_it_anew() {
	let mut phone = Phone::watching_stream();
	let mut irc = phone.join_chat();
	phone.tap("Chat options");
	wait(irc.send("@room-id=1;slow=30;emote-only=1 :tmi.twitch.tv ROOMSTATE #channel\r\n"));
	phone.until_says("Slow mode · 30s");
	assert!(phone.tagged("chat-options-modes").is_some());
	let emotes_only = phone.host.app.all(|view| view.text == "Emotes only");
	assert_eq!(
		emotes_only.len(),
		1,
		"over its options, not over the composer"
	);
	for option in [
		"Chat only",
		"Refresh emotes and badges",
		"Reconnect",
		"Chatters",
		"Settings",
	] {
		assert!(phone.says(option), "{option}");
	}
	assert!(!phone.says("Chat rules"));
	phone.tap("Reconnect");
	let _irc = wait(phone.chat.join());
	assert!(phone.tagged("chat-options").is_none());
}

#[test]
fn the_rules_of_a_live_chat_are_among_its_options() {
	let mut phone = Phone::chatting(|request| chat_access(request, &["Be kind."], &Value::Null));
	phone.watch(stream());
	phone.plays();
	let _irc = phone.join_chat();
	phone.tap("Chat options");
	phone.until_says("Chat rules");
	phone.tap("Chat rules");
	assert!(phone.tagged("chat-options").is_none());
	assert!(phone.says("1.") && phone.says("Be kind."));
	phone.tap("Okay, Got It!");
	assert!(!phone.says("Be kind."));
	let accepted = phone.preferences_now().accepted_chat_rules;
	assert!(accepted.contains("id-viewer", "1"));
}

#[test]
fn a_turned_phone_scrolls_to_the_options_of_a_chat_that_it_has_no_room_for() {
	let mut phone = Phone::chatting(|request| chat_access(request, &["Be kind."], &Value::Null));
	phone.watch(stream());
	phone.plays();
	let _irc = phone.join_chat();
	phone.change(|environment| environment.viewport_size = size(px(780.), px(360.)));
	phone.tap("Show chat");
	phone.tap("Chat options");
	phone.until_says("Chat rules");
	assert!(!phone.shows_whole("Settings"));
	let options = phone.tagged("chat-options").unwrap();
	assert!(phone.area(options).bottom <= 360., "they end on the phone");
	assert_eq!(phone.misfits(), [""; 0], "what is out of sight scrolls");
}

#[test]
fn the_emotes_and_badges_of_the_chat_can_be_loaded_again() {
	let loads = Arc::new(AtomicUsize::new(0));
	let counted = Arc::clone(&loads);
	let mut phone = Phone::with_twitch(move |request| {
		if operation(request) == "ChatAssets" {
			counted.fetch_add(1, Ordering::SeqCst);
		}
		None
	});
	phone.watch(stream());
	phone.plays();
	let _irc = phone.join_chat();
	phone.until("the emotes' loading", |_| loads.load(Ordering::SeqCst) > 0);
	let loaded = loads.load(Ordering::SeqCst);
	phone.host.take_calls();
	phone.tap("Chat options");
	phone.tap("Refresh emotes and badges");
	phone.until("the emotes' loading again", |_| {
		loads.load(Ordering::SeqCst) > loaded
	});
	let toasts = phone.host.calls("show_toast");
	assert_eq!(toasts[0]["text"], "Reloading emotes and badges");
}

#[test]
fn the_settings_are_a_tap_away_from_the_chat() {
	let mut phone = Phone::watching_stream();
	let _irc = phone.join_chat();
	phone.tap("Chat options");
	phone.tap("Settings");
	assert_eq!(phone.take_events(), [PlayerScreenEvent::OpenSettings]);
	assert!(phone.tagged("mini-player").is_some());
}

#[test]
fn the_chat_can_have_the_screen_while_the_video_waits() {
	let mut phone = Phone::watching_stream();
	let _irc = phone.join_chat();
	phone.prefer(|preferences| {
		preferences.chat.auto_sync = false;
		preferences.chat.manual_delay_seconds = 5.;
	});
	let video = phone.video();
	phone.host.take_calls();

	phone.tap("Chat options");
	assert!(phone.says("Delay · 5.0s"), "among the options");
	phone.tap("Chat only");
	assert!(phone.tagged("chat-only-header").is_some());
	assert_eq!(phone.video(), video, "the video keeps its view");
	assert_eq!(
		told(&mut phone, "set_playing").last().unwrap()["playing"],
		false
	);
	assert!(!phone.says("Delay · 5.0s"), "no video waits");
	phone.turn(true);
	assert_eq!(told(&mut phone, "set_fullscreen"), [json!(null); 0]);
	assert!(phone.tagged("chat-only-header").is_some());

	phone.tap("Chat options");
	phone.tap("Show video");
	assert!(phone.tagged("chat-only-header").is_none());
	assert_eq!(phone.video(), video);
	assert_eq!(phone.host.calls("set_fullscreen"), [
		&json!({"fullscreen": true})
	]);
	assert_eq!(
		told(&mut phone, "set_playing").last().unwrap()["playing"],
		true
	);
	phone.turn(false);
	phone.tap("Chat options");
	assert!(phone.says("Delay · 5.0s"));
}

#[test]
fn a_video_comes_back_from_a_chat_alone_in_the_same_view() {
	let show_video: fn(&mut Phone) = |phone| {
		phone.tap("Chat options");
		phone.tap("Show video");
	};
	for leave in [show_video, Phone::back] {
		let mut phone = Phone::watching_stream();
		let _irc = phone.join_chat();
		let video = phone.video();
		phone.tap("Chat options");
		phone.tap("Chat only");
		assert_eq!(phone.video(), video);
		leave(&mut phone);
		assert!(phone.tagged("chat-only-header").is_none());
		assert_eq!(phone.video(), video);
	}
}

/// Where the messages of the chat that has the screen to itself fade out.
fn fade(phone: &mut Phone) -> Area {
	let fade = phone.tagged("header-fade").expect("the messages fade out");
	let list = phone.screen().list();
	let area = phone.area(fade);
	assert!((area.bottom - area.top - f32::from(FADE_HEIGHT)).abs() < 0.01);
	assert_eq!((area.left, area.right), (0., 400.));
	assert!(
		(area.top - phone.area(list).top).abs() < 0.01,
		"it starts where the messages do"
	);
	area
}

#[test]
fn messages_fade_out_under_the_header_over_a_chat_alone_and_not_the_first_at_the_top() {
	for theme in [ThemeMode::Light, ThemeMode::Dark] {
		let mut phone = Phone::watching_stream();
		phone.screen().app.update(|cx| set_theme(theme, cx));
		let mut irc = phone.join_chat();
		bob_says(&mut irc, "1", "one");
		phone.until_says("Bob: one");
		assert!(phone.tagged("header-fade").is_none(), "over the video's");
		phone.tap("Chat options");
		phone.tap("Chat only");
		let header = phone.tagged("chat-only-header").unwrap();
		let header = phone.area(header);
		assert!((fade(&mut phone).top - header.bottom).abs() < 0.01);

		let shown = phone.tagged("header-fade").unwrap();
		let (scrolled, stops) = &phone.host.app.view(shown).moved[&PropId::Opacity];
		assert_eq!(stops[..], [(0., 0.), (f32::from(FADE_HEIGHT), 1.)]);
		assert!(matches!(
			phone.host.app.sources[scrolled],
			ValueSource::ScrollOffset { .. }
		));

		phone.tap("Chat options");
		phone.tap("Show video");
		assert!(phone.tagged("header-fade").is_none());
	}
}

#[test]
fn messages_fade_out_under_the_cards_over_a_chat_alone() {
	let mut phone = Phone::with_twitch(twitch_with_bob);
	phone.watch(stream());
	phone.plays();
	let mut irc = phone.join_chat();
	bob_says(&mut irc, "1", "one");
	phone.until_says("Bob: one");
	phone.until_says("Next game?");
	phone.tap("Chat options");
	phone.tap("Chat only");
	let vote = phone.screen().only(|view| view.text == "Vote");
	let vote = phone.area(vote);
	assert!(fade(&mut phone).top >= vote.bottom);
}

#[test]
fn a_recorded_chat_alone_fades_out_under_the_header_too() {
	let mut phone = Phone::with_twitch(|request| {
		(operation(request) == "VodChat").then(|| {
			let comment = json!({
				"id": "1",
				"createdAt": null,
				"contentOffsetSeconds": 59,
				"commenter": {"id": "6", "login": "cat", "displayName": "Cat"},
				"message": {
					"fragments": [{"text": "one", "emote": null}],
					"userBadges": null,
					"userColor": null,
				},
			});
			Reply::data(&json!({"video": {"comments": {
				"edges": [{"cursor": "1", "node": comment}],
				"pageInfo": {"hasNextPage": false},
			}}}))
		})
	});
	phone.watch(video());
	phone.plays();
	phone.until_says("Cat: one");
	phone.tap("Chat options");
	phone.tap("Chat only");
	fade(&mut phone);
}

#[test]
fn holding_the_title_over_the_chat_alone_shows_it_whole_for_a_moment() {
	let mut phone = Phone::watching_stream();
	let _irc = phone.join_chat();
	phone.tap("Chat options");
	phone.tap("Chat only");
	let titles = |phone: &Phone| {
		phone
			.host
			.app
			.all(|view| view.text == "Chess all day")
			.len()
	};
	let shown = titles(&phone);
	let title = phone.tagged("chat-only-title").unwrap();
	let held = phone.host.app.parent(title);
	phone.screen().app.long_press(held, 0., 0.);
	phone.sync();
	assert_eq!(titles(&phone), shown + 1, "the tooltip has the whole title");
	assert_eq!(phone.take_events(), [], "the channel is not opened");
	phone.until("the tooltip's hiding by itself", |phone| {
		titles(phone) == shown
	});
}

#[test]
fn a_stream_that_ended_leaves_the_chat_the_screen() {
	let mut phone = Phone::watching_stream();
	let _irc = phone.join_chat();
	phone.tap("Chat options");
	phone.tap("Chat only");
	phone.player_tells(&json!({"state": "ended"}));
	phone.tap("Chat options");
	assert!(phone.says("Show video"));
	assert!(
		phone.screen().taps("Show video").is_none(),
		"there is no video"
	);
}

#[test]
fn the_chat_follows_the_latest_message_where_the_phone_shows_it_anew() {
	let mut phone = Phone::watching_stream();
	let mut irc = phone.join_chat();
	bob_says(&mut irc, "1", "one");
	phone.until_says("Bob: one");
	// What the host tells of the list as it lays out the screen for its new size.
	phone.screen().scroll(0..1);
	bob_says(&mut irc, "2", "two");
	phone.until("the jump to the latest message", |phone| {
		phone.tagged("jump-to-latest").is_some()
	});

	phone.turn(true);
	phone.tap("Show chat");
	assert!(phone.tagged("jump-to-latest").is_none());
	bob_says(&mut irc, "3", "three");
	phone.until_says("Bob: three");
	assert!(phone.tagged("jump-to-latest").is_none());

	phone.screen().scroll(0..1);
	phone.turn(false);
	bob_says(&mut irc, "4", "four");
	phone.until_says("Bob: four");
	assert!(phone.tagged("jump-to-latest").is_none());
}

#[test]
fn a_tapped_emote_tells_what_it_is_and_copies_or_opens_it() {
	let mut phone = Phone::watching_stream();
	let mut irc = phone.join_chat();
	let line = "@id=1;user-id=5;display-name=Bob;tmi-sent-ts=1000;emotes=25:0-4 \
		:bob!b@b PRIVMSG #channel :Kappa hi\r\n";
	wait(irc.send(line));
	phone.until_says("Bob: Kappa hi");
	let row = phone.screen().only(|view| view.text == "Bob: Kappa hi");
	// The second part that takes taps, after the name.
	phone.screen().app.click_text(row, 1);
	phone.sync();
	assert!(phone.says("Kappa") && phone.says("Twitch emote"));
	let url = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/2.0";
	let clipboard = |phone: &mut Phone| {
		let item = phone.screen().app.update(|cx| cx.read_from_clipboard());
		item.and_then(|item| item.text())
	};

	phone.host.take_calls();
	phone.tap("Copy name");
	assert_eq!(clipboard(&mut phone).as_deref(), Some("Kappa"));
	phone.tap("Copy image URL");
	assert_eq!(clipboard(&mut phone).as_deref(), Some(url));
	let toasts = phone.host.calls("show_toast");
	let toasts: Vec<_> = toasts.iter().map(|toast| &toast["text"]).collect();
	assert_eq!(toasts, ["Name copied", "Image URL copied"]);
	phone.tap("Open in browser");
	assert_eq!(phone.host.calls("open_url")[0]["url"], url);
	assert!(phone.says("Twitch emote"), "the sheet stays open");

	phone.back();
	assert!(!phone.says("Twitch emote"));
}

#[test]
fn the_card_of_a_chatter_shows_their_messages_as_the_chat_does() {
	let mut phone = Phone::with_twitch(twitch_with_bob);
	phone.watch(stream());
	phone.plays();
	let mut irc = phone.join_chat();
	bob_says(&mut irc, "1", "one");
	phone.until_says("Bob: one");
	let row = phone.screen().only(|view| view.text == "Bob: one");
	phone.screen().app.click_text(row, 0);
	phone.sync();
	phone.until_says("Account created · March 5, 2019");
	let rows = |phone: &Phone| -> Vec<String> {
		let texts = phone.host.app.texts().into_iter();
		// The card tells when each was sent before it.
		let rows = texts.filter(|text| text.contains(" Bob: "));
		rows.map(str::to_owned).collect()
	};
	assert_eq!(rows(&phone).len(), 1, "{:?}", phone.host.app.texts());

	bob_says(&mut irc, "2", "two");
	phone.until("the card to show the new message", |phone| {
		rows(phone).len() == 2
	});
	assert!(rows(&phone)[1].ends_with("Bob: two"), "the newest is last");
}
