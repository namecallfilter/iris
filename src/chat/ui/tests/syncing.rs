//! A live chat that holds its messages back until the video shows what they are about.

use std::time::Duration;

use jiff::Timestamp;

use super::room::{Room, wait};
use super::screen::Screen;

/// Has Bob write `text` as the message `id` just now.
fn receive_now(room: &mut Room, id: &str, text: &str) {
	let sent_at = Timestamp::now().as_millisecond();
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
	room.play(Some(Duration::from_secs(2)));
	assert_eq!(room.screen.texts_in("room-status"), ["Auto · 2.0s"]);

	receive_now(&mut room, "1", "hello");
	room.screen.until(counts_down);
	assert!(!room.screen.says("Bob: hello"));
	room.screen
		.until(|screen| screen.says("Bob: hello") && !counts_down(screen));

	receive_now(&mut room, "2", "again");
	room.screen.until(|screen| screen.says("Bob: again"));
	assert!(!counts_down(&room.screen), "the chat says so once");
}

#[test]
fn what_the_user_writes_shows_at_once() {
	let mut room = Room::signed_in();
	room.play(Some(Duration::from_secs(10)));
	receive_now(&mut room, "1", "hello");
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
	room.play(None);
	assert!(
		!room.screen.has("room-status"),
		"the latency is not known yet"
	);

	room.prefer(|chat| {
		chat.auto_sync = false;
		chat.manual_delay_seconds = 5.;
	});
	assert_eq!(room.screen.texts_in("room-status"), ["Delay · 5.0s"]);
	receive_now(&mut room, "1", "hello");
	room.screen.until(counts_down);

	room.prefer(|chat| chat.manual_delay_seconds = 0.);
	room.screen
		.until(|screen| screen.says("Bob: hello") && !counts_down(screen));
	assert!(!room.screen.has("room-status"));
}
