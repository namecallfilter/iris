use super::room::{Room, enter, wait};
use super::screen::{Screen, View};

/// Has Twitch confirm the next message, and returns the line that sent it.
fn confirm(room: &mut Room, id: &str) -> String {
	let line = wait(room.irc.receive()).unwrap();
	let confirmation = format!("@id={id} :tmi.twitch.tv USERSTATE #channel\r\n");
	wait(room.irc.send(&confirmation));
	line
}

#[test]
fn a_message_is_sent_once_and_the_composer_is_empty_again() {
	let mut room = Room::signed_in();
	assert_eq!(room.screen.composer().hint, "Send a message");
	assert!(!room.screen.says("Send message"));
	room.screen.write("   ");
	assert!(!room.screen.says("Send message"));

	room.screen.write("hello Kappa");
	room.screen.tap("Send message");
	assert!(room.screen.is_disabled("Send message"), "it is on its way");
	room.screen.submit();
	assert_eq!(
		confirm(&mut room, "mine"),
		"PRIVMSG #channel :hello Kappa\r\n"
	);
	room.screen
		.until(|screen| screen.composer().text.is_empty());
	assert!(room.screen.says("Viewer: hello Kappa"));
	assert!(!room.screen.says("Send message"));

	room.screen.write("again");
	room.screen.submit();
	assert_eq!(confirm(&mut room, "mine-2"), "PRIVMSG #channel :again\r\n");
}

#[test]
fn the_emotes_that_the_user_sends_are_drawn() {
	let mut room = Room::signed_in();
	room.screen.write("Kappa subWave");
	room.screen.submit();
	confirm(&mut room, "mine");
	let is_drawn = |view: &View| {
		view.images()
			== [
				(
					"Kappa".to_owned(),
					"https://static-cdn.jtvnw.net/emoticons/v2/id-Kappa/default/light/2.0",
				),
				(
					"subWave".to_owned(),
					"https://static-cdn.jtvnw.net/emoticons/v2/id-subWave/default/light/2.0",
				),
			]
	};
	room.screen.until(|screen| {
		screen
			.view_that_says("Viewer: Kappa subWave")
			.is_some_and(is_drawn)
	});
}

#[test]
fn what_the_user_writes_meanwhile_is_kept() {
	let mut room = Room::signed_in();
	room.screen.write("first");
	room.screen.submit();
	room.screen.write("second");
	confirm(&mut room, "mine");
	room.screen
		.until(|screen| !screen.is_disabled("Send message"));
	assert!(room.screen.says("Viewer: first"));
	assert_eq!(room.screen.composer().text, "second");
}

#[test]
fn a_long_press_answers_a_message() {
	let mut room = Room::signed_in();
	room.receive("parent", "a question");
	room.screen.long_press("Bob: a question");
	assert_eq!(room.screen.texts_in("reply"), [
		"Replying to",
		"Bob: a question"
	]);
	room.screen.tap("Cancel the reply");
	assert!(!room.screen.has("reply"));

	room.screen.long_press("Bob: a question");
	room.screen.write("an answer");
	room.screen.submit();
	assert_eq!(
		confirm(&mut room, "mine"),
		"@reply-parent-msg-id=parent PRIVMSG #channel :an answer\r\n"
	);
	room.screen.until(|screen| !screen.has("reply"));
	assert!(room.screen.says("Viewer: an answer"));
	assert!(room.screen.says("Replying to Bob: a question"));
}

#[test]
fn a_hidden_message_is_not_readable_as_the_one_to_answer() {
	let mut room = Room::signed_in();
	room.receive("parent", "a secret");
	room.screen.long_press("Bob: a secret");
	room.screen.write("an answer");
	let timeout = "@target-user-id=5;ban-duration=600;tmi-sent-ts=2000 \
		:tmi.twitch.tv CLEARCHAT #channel :bob\r\n";
	wait(room.irc.send(timeout));
	let notice = "Bob was timed out for 10 minutes.";
	room.screen.until(|screen| screen.says(notice));
	assert_eq!(room.screen.texts_in("reply"), [
		"Replying to",
		"Bob: Message deleted"
	]);

	room.screen.submit();
	room.screen
		.until(|screen| screen.says("Not sent: this can't be replied to."));
	assert_eq!(room.screen.composer().text, "an answer");
	room.screen.tap("Cancel the reply");
	assert!(room.screen.ignores_long_press(notice));
}

#[test]
fn sending_takes_the_user_to_the_latest_message() {
	let mut room = Room::signed_in();
	room.receive("1", "one");
	room.screen.scroll(/* is_at_end= */ false);
	room.screen.write("hello");
	room.screen.submit();
	assert_eq!(room.screen.jumps, 0);
	confirm(&mut room, "mine");
	room.screen.until(|screen| screen.jumps == 1);
	room.screen.scroll(/* is_at_end= */ true);
	assert!(!room.screen.has("jump-to-latest"));
}

#[test]
fn a_message_that_twitch_refuses_stays_with_the_reason() {
	let mut room = Room::signed_in();
	room.receive("parent", "a question");
	room.screen.long_press("Bob: a question");
	room.screen.write("too soon");
	room.screen.submit();
	wait(room.irc.receive()).unwrap();
	let refusal = "@msg-id=msg_slowmode :tmi.twitch.tv NOTICE #channel :Wait 5 seconds.\r\n";
	wait(room.irc.send(refusal));
	room.screen.until(|screen| screen.says("Wait 5 seconds."));
	assert_eq!(room.screen.composer().text, "too soon");
	assert!(room.screen.has("reply"));

	room.screen.submit();
	assert!(!room.screen.says("Wait 5 seconds."));
	confirm(&mut room, "mine");
	room.screen
		.until(|screen| screen.composer().text.is_empty());
}

#[test]
fn the_small_button_beside_the_compact_field_opens_the_options_until_there_is_something_to_send() {
	let mut room = Room::signed_in();
	let height =
		|screen: &Screen, label: &str| screen.view(screen.only(|view| view.label == label)).height;
	let field = room
		.screen
		.view(room.screen.app.find_tag("composer-field").unwrap())
		.height;
	assert_eq!(field, Some(48.), "as tall as a touch takes");
	assert_eq!(height(&room.screen, "Show emotes"), Some(40.));
	assert_eq!(height(&room.screen, "Chat options"), Some(40.));

	room.screen.write("hi");
	assert!(!room.screen.says("Chat options"));
	assert_eq!(height(&room.screen, "Send message"), Some(40.));

	room.screen.write("");
	room.screen.tap("Chat options");
	assert_eq!(*room.taps.borrow(), ["options"]);
}

fn asks_to_sign_in(screen: &mut Screen, message: &str, action: &str) {
	screen.until(|screen| screen.says(message));
	assert!(!screen.has("composer"));
	screen.tap(action);
}

#[test]
fn a_user_who_is_signed_out_can_read_and_is_asked_to_sign_in() {
	let mut room = Room::open(/* is_signed_in= */ false, |_| None);
	room.receive("1", "hello");
	assert!(room.screen.ignores_long_press("Bob: hello"));
	asks_to_sign_in(&mut room.screen, "Sign in to chat.", "Sign in");
	room.screen.tap("Chat options");
	assert_eq!(*room.taps.borrow(), ["sign in", "options"]);
}

#[test]
fn a_user_whose_session_ended_is_asked_to_sign_in_again() {
	let (mut screen, mut twitch, taps, _shown, _server) =
		enter(/* is_signed_in= */ true, |_| None);
	let mut irc = wait(twitch.join());
	wait(irc.send(":tmi.twitch.tv NOTICE * :Login authentication failed\r\n"));
	let ended = "Your Twitch session has ended.";
	asks_to_sign_in(&mut screen, ended, "Sign in again");
	assert_eq!(*taps.borrow(), ["sign in"]);
}
