//! A live chat that holds its messages back until the video shows what they are about.

use std::time::Duration;

use gpui_android_wire::PropId;
use jiff::{SignedDuration, Timestamp};

use super::super::ChatVideo;
use super::room::{Room, wait};
use super::screen::Screen;

/// Has Bob write `text` as the message `id`, which Twitch says he sent at `sent_at`.
fn receive(room: &mut Room, id: &str, text: &str, sent_at: Timestamp) {
	let sent_at = sent_at.as_millisecond();
	let line = format!(
		"@id={id};user-id=5;tmi-sent-ts={sent_at};display-name=Bob :bob!b@b PRIVMSG #channel :{text}\r\n"
	);
	wait(room.irc.send(&line));
}

fn counts_down(screen: &Screen) -> bool {
	let texts = screen.texts();
	texts
		.iter()
		.any(|text| text.starts_with("Chat will sync in "))
}

#[test]
fn messages_wait_for_the_video_and_the_chat_says_when_it_is_in_sync() {
	let mut room = Room::signed_in();
	room.play(ChatVideo::playing(Some(Duration::from_secs(5)), None));
	assert_eq!(room.status(), ["Auto · 5.0s"]);
	assert!(
		!room.screen.says("Auto · 5.0s"),
		"it is not over the composer"
	);

	receive(&mut room, "1", "hello", Timestamp::now());
	room.screen.until(counts_down);
	assert!(!room.screen.says("Bob: hello"));
	let texts = room.screen.texts();
	let notice = texts
		.iter()
		.find(|text| text.starts_with("Chat will sync in "));
	let notice = (*notice.unwrap()).to_owned();
	assert!(
		!room.screen.is_within(&notice, PropId::BorderLeftWidth)
			&& !room.screen.says("Only visible to you"),
		"what the app says of the chat is plain"
	);
	room.screen
		.until(|screen| screen.says("Bob: hello") && !counts_down(screen));

	receive(&mut room, "2", "again", Timestamp::now());
	room.screen.until(|screen| screen.says("Bob: again"));
	assert!(!counts_down(&room.screen), "the chat says so once");
}

#[test]
fn the_chat_waits_by_twitchs_clock() {
	let mut room = Room::signed_in();
	let ahead = SignedDuration::from_mins(1);
	room.play(ChatVideo::playing(
		Some(Duration::from_secs(5)),
		Some(-ahead),
	));
	receive(&mut room, "1", "hello", Timestamp::now() - ahead);
	room.screen.until(counts_down);
	assert!(
		!room.screen.says("Bob: hello"),
		"this device's clock is a minute ahead of Twitch's"
	);
	room.screen.until(|screen| screen.says("Bob: hello"));
}

#[test]
fn what_the_user_writes_shows_at_once() {
	let mut room = Room::signed_in();
	room.play(ChatVideo::playing(Some(Duration::from_secs(10)), None));
	receive(&mut room, "1", "hello", Timestamp::now());
	room.screen.write("mine");
	room.screen.submit();
	wait(room.irc.receive()).unwrap();
	wait(
		room.irc
			.send("@id=mine :tmi.twitch.tv USERSTATE #channel\r\n"),
	);
	room.screen.until(|screen| screen.says("Viewer: mine"));
	assert!(!room.screen.says("Bob: hello"));
}

#[test]
fn the_user_can_choose_how_long_the_chat_waits() {
	let mut room = Room::signed_in();
	room.play(ChatVideo::playing(None, None));
	assert_eq!(room.status(), [""; 0], "the latency is not known yet");

	room.prefer(|chat| {
		chat.auto_sync = false;
		chat.manual_delay_seconds = 5.;
	});
	assert_eq!(room.status(), ["Delay · 5.0s"]);
	receive(&mut room, "1", "hello", Timestamp::now());
	room.screen.until(counts_down);

	room.prefer(|chat| chat.manual_delay_seconds = 0.);
	room.screen
		.until(|screen| screen.says("Bob: hello") && !counts_down(screen));
	assert_eq!(room.status(), [""; 0]);
}
