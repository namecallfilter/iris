use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, ready};
use gpui::android::Role;
use gpui_android_wire::PropId;

use super::super::super::assets::{ChatAssetStore, Providers};
use super::super::super::mock_twitch::{MockTwitch, message};
use super::super::super::source::{
	FetchError, VodChatSource, VodComment, VodCommentPage, VodPageStart,
};
use super::super::super::vod::VodChat;
use super::super::ChatPanel;
use super::room::{
	Room, channel, client, enter, open_window, operation, recent, serve, wait, written,
};
use super::screen::Screen;
use crate::api::test_server::{Reply, Server};
use crate::ui::{ThemeMode, set_theme};

#[test]
fn a_message_has_its_badges_emotes_links_and_names() {
	let mut room = Room::signed_in();
	let tags = "display-name=Bob;badges=vip/1;color=#FF0000;emotes=25:3-7";
	room.send_line("1", tags, "Hi Kappa see twitch.tv/a @Ann");
	let text = "VIP Bob: Hi Kappa see twitch.tv/a @Ann";
	room.screen.until(|screen| screen.says(text));

	let row = room.screen.view_that_says(text).unwrap();
	let emote = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/light/2.0";
	assert_eq!(row.images(), [
		("VIP".to_owned(), "https://images.test/vip.png"),
		("Kappa".to_owned(), emote),
	]);
	let links = ["VIP", "Bob", "Kappa", "twitch.tv/a", "@Ann"];
	assert_eq!(row.links(), links);

	for link in links {
		room.screen.tap_link(link);
	}
	assert_eq!(*room.taps.borrow(), [
		"Twitch badge VIP https://images.test/vip.png".to_owned(),
		"user bob".to_owned(),
		format!("Twitch emote Kappa {emote}"),
		"open https://twitch.tv/a".to_owned(),
		"user ann".to_owned(),
	]);
}

#[test]
fn a_gif_is_drawn_under_the_text_of_its_message() {
	let mut room = Room::signed_in();
	let url = "https://media.giphy.com/media/a/giphy.gif";
	room.send_line(
		"1",
		&format!("display-name=Bob;gifs=5-9|g|{url}"),
		"look [GIF]",
	);
	room.screen.until(|screen| screen.says("Bob: look "));

	let views = room.screen.views();
	let text = views
		.iter()
		.position(|view| view.text == "Bob: look ")
		.unwrap();
	assert_eq!(
		views[text].images(),
		[],
		"the GIF is not in the line of text"
	);
	let gif = views.iter().position(|view| view.label == "[GIF]").unwrap();
	assert!(text < gif, "the GIF is under the text");
	assert_eq!(views[gif].role, Some(Role::Image));
	assert_eq!(views[gif + 1].image, url);
}

#[test]
fn badges_and_emotes_can_be_turned_off() {
	let mut room = Room::signed_in();
	let tags = "display-name=Bob;badges=vip/1;emotes=25:0-4";
	room.send_line("1", tags, "Kappa");
	room.screen.until(|screen| screen.says("VIP Bob: Kappa"));
	room.prefer(|chat| {
		chat.show_badges = false;
		chat.twitch_emotes = false;
	});
	let row = room.screen.view_that_says("Bob: Kappa").unwrap();
	assert_eq!(row.images(), []);
}

#[test]
fn emotes_are_drawn_for_the_theme_that_the_user_chose() {
	let mut room = Room::signed_in();
	room.send_line("1", "display-name=Bob;emotes=25:0-4", "Kappa");
	room.screen.until(|screen| screen.says("Bob: Kappa"));
	for (mode, theme) in [(ThemeMode::Dark, "dark"), (ThemeMode::Light, "light")] {
		room.screen.app.update(|cx| set_theme(mode, cx));
		room.screen.sync();
		let row = room.screen.view_that_says("Bob: Kappa").unwrap();
		let emote = format!("https://static-cdn.jtvnw.net/emoticons/v2/25/default/{theme}/2.0");
		assert_eq!(row.images(), [("Kappa".to_owned(), emote.as_str())]);
	}
}

#[test]
fn scrolling_up_pauses_the_chat_until_the_user_jumps_to_the_latest_message() {
	let mut room = Room::signed_in();
	room.receive("1", "one");
	room.receive("2", "two");
	assert!(!room.screen.has("jump-to-latest"));

	room.screen.scroll(/* is_at_end= */ false);
	assert_eq!(room.screen.texts_in("jump-to-latest"), ["Jump to latest"]);
	room.receive("3", "three");
	assert_eq!(room.screen.texts_in("jump-to-latest"), ["1 new message"]);
	room.receive("4", "four");
	assert_eq!(room.screen.texts_in("jump-to-latest"), ["2 new messages"]);
	assert_eq!(room.screen.jumps, 0);

	room.screen.tap("2 new messages");
	assert_eq!(room.screen.jumps, 1);
	assert!(
		room.screen.has("jump-to-latest"),
		"it stays until the list is at the end"
	);
	room.screen.scroll(/* is_at_end= */ true);
	assert!(!room.screen.has("jump-to-latest"));

	room.screen.scroll(/* is_at_end= */ false);
	room.screen.scroll(/* is_at_end= */ true);
	assert!(!room.screen.has("jump-to-latest"));
}

#[test]
fn what_was_deleted_while_the_chat_was_away_does_not_come_back() {
	let mut loads = 0;
	let mut room = Room::open(/* is_signed_in= */ true, move |request| {
		(operation(request) == "RecentChat").then(|| {
			loads += 1;
			let deleted_at = (loads > 1).then_some("1970-01-01T00:00:09Z");
			let mut messages = vec![written("seen", "a secret", deleted_at)];
			if loads > 1 {
				messages.push(written("missed", "another secret", deleted_at));
				messages.push(written("kept", "no secret", None));
			}
			Reply::data(&recent(&messages))
		})
	});
	room.screen.until(|screen| screen.says("Cat: a secret"));

	wait(room.irc.send(":tmi.twitch.tv RECONNECT\r\n"));
	room.screen
		.until(|screen| screen.says("Reconnecting to chat…"));
	room.irc = wait(room.twitch.join());
	room.screen
		.until(|screen| screen.says("Cat: no secret") && !screen.says("Reconnecting to chat…"));
	assert!(!room.screen.says("Cat: a secret"));
	assert!(!room.screen.says("Cat: another secret"));

	room.prefer(|chat| chat.show_deleted_messages = true);
	let shown = room.screen.texts();
	let messages = shown.into_iter().filter(|text| text.contains("secret"));
	let shown: Vec<_> = messages.collect();
	assert_eq!(shown, [
		"Cat: a secret",
		"Cat: another secret",
		"Cat: no secret"
	]);
	let is_faint = |text| room.screen.is_within(text, PropId::Opacity);
	assert!(is_faint("Cat: a secret") && is_faint("Cat: another secret"));
	assert!(!is_faint("Cat: no secret"));
}

#[test]
fn a_deleted_message_is_not_readable_in_its_replies() {
	let mut room = Room::signed_in();
	room.receive("parent", "a secret");
	let parent = "reply-parent-msg-id=parent;reply-parent-user-id=5;reply-parent-user-login=bob;\
		reply-parent-display-name=Bob;reply-parent-msg-body=a\\ssecret";
	room.send_line("reply", &format!("display-name=Bob;{parent}"), "never mind");
	room.screen
		.until(|screen| screen.says("Replying to Bob: a secret"));

	let deletion = "@login=bob;target-msg-id=parent;tmi-sent-ts=2000 \
		:tmi.twitch.tv CLEARMSG #channel :a secret\r\n";
	wait(room.irc.send(deletion));
	room.screen.until(|screen| !screen.says("Bob: a secret"));
	let shown = room.screen.texts();
	assert!(!shown.iter().any(|text| text.contains("a secret")));
	assert!(room.screen.says("Bob: never mind"));

	room.prefer(|chat| chat.show_deleted_messages = true);
	assert!(room.screen.says("Replying to Bob: a secret"));
}

#[test]
fn badges_that_did_not_load_are_loaded_again() {
	let mut attempts = 0;
	let mut room = Room::open(/* is_signed_in= */ false, move |request| {
		(operation(request) == "ChatAssets").then(|| {
			attempts += 1;
			(attempts == 1).then_some(Reply::Status(503))
		})?
	});
	room.send_line("1", "display-name=Bob;badges=vip/1", "hello");
	room.screen.until(|screen| screen.says("VIP Bob: hello"));
}

#[test]
fn a_chat_without_messages_says_why() {
	let (mut screen, mut twitch, _taps, _shown, _server) =
		enter(/* is_signed_in= */ true, |_| None);
	assert!(screen.says("Connecting to chat"));
	let mut irc = wait(twitch.join());
	screen.until(|screen| screen.says("No messages yet."));
	let suspended = "@msg-id=msg_channel_suspended :tmi.twitch.tv NOTICE #channel :Gone.\r\n";
	wait(irc.send(suspended));
	screen.until(|screen| screen.says("Gone."));
	assert_eq!(screen.composer().hint, "Chat is not available");
}

/// Has a comment at each of these seconds, or no chat.
struct Video(Option<[u64; 2]>);

impl VodChatSource for Video {
	fn comment_page(
		&self, _video_id: &str, _start: VodPageStart,
	) -> BoxFuture<'static, Result<VodCommentPage, FetchError>> {
		let page = self.0.map(|seconds| VodCommentPage {
			comments: seconds.map(comment).into(),
			next_cursor: None,
		});
		ready(page.ok_or(FetchError::Permanent)).boxed()
	}
}

fn comment(second: u64) -> VodComment {
	VodComment {
		offset: Duration::from_secs(second),
		message: message(&second.to_string(), 0),
	}
}

/// Shows the recorded chat of `video`, which is at its tenth second.
fn replay(video: Video) -> (Screen, Rc<VodChat>, Server) {
	let position = Duration::from_secs(10);
	let chat = VodChat::start("7".to_owned(), position, Arc::new(video)).unwrap();
	let server = serve(|_| None);
	let (_twitch, dial) = MockTwitch::new();
	let providers = Providers::local(&server.origin, dial);
	let assets = ChatAssetStore::new(client(&server, /* is_signed_in= */ true), providers);
	let chat = Rc::new(chat);
	let shown = Rc::clone(&chat);
	let (app, _) = open_window(move |preferences, cx| {
		ChatPanel::replay(&shown, channel(), &assets, preferences, cx)
	});
	(Screen::new(app), chat, server)
}

#[test]
fn a_recorded_chat_follows_the_video_and_takes_no_messages() {
	let (mut screen, chat, _server) = replay(Video(Some([5, 60])));
	screen.until(|screen| screen.says("Unknown user: text of 5"));
	assert!(!screen.says("Unknown user: text of 60"));
	assert!(screen.ignores_long_press("Unknown user: text of 5"));
	assert!(!screen.has("composer"));

	for second in 11..=60 {
		chat.set_position(Duration::from_secs(second));
	}
	screen.until(|screen| screen.says("Unknown user: text of 60"));
}

#[test]
fn a_video_can_have_no_chat() {
	let (mut screen, _chat, _server) = replay(Video(None));
	screen.until(|screen| screen.says("This chat is not available."));
}
