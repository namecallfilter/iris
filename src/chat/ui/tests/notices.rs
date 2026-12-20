//! What Twitch, its moderators and the app say in a chat beside the messages.

use gpui::material_symbols::{
	AUTO_AWESOME, CAMPAIGN, CROWN, DOMINO_MASK, LOCK, MODE_HEAT, REDEEM, STAR, Symbol,
};
use gpui_android_wire::PropId;

use super::super::message_row::MODERATOR_SWORD;
use super::room::{Room, wait};

/// Twitch's green for its moderators, as `0xRRGGBBAA`.
const GREEN: u32 = 0x00ad_03ff;

/// Has Twitch tell that Bob did what `said` says, as a notice of `tags`.
fn notice(room: &mut Room, id: &str, tags: &str, said: &str) {
	let system = said.replace(' ', "\\s");
	let line = format!(
		"@id={id};{tags};user-id=5;login=bob;display-name=Bob;tmi-sent-ts=1000;system-msg={system} \
		:tmi.twitch.tv USERNOTICE #channel\r\n"
	);
	wait(room.irc.send(&line));
	room.screen.until(|screen| screen.says(said));
}

/// Has a moderator do to Bob what `tags` say.
fn moderate(room: &mut Room, tags: &str) {
	let line = format!("@{tags};tmi-sent-ts=2000 :tmi.twitch.tv CLEARCHAT #channel :bob\r\n");
	wait(room.irc.send(&line));
}

/// The icons in the row that stands out and says `text`, and the colors of the line along it and of
/// its background.
fn marks(room: &Room, text: &str) -> (Vec<String>, Option<u32>, Option<u32>) {
	let row = room.screen.views_around(text, PropId::BorderLeftWidth);
	let icons = row.iter().filter(|view| !view.icon.is_empty());
	let icons = icons.map(|view| view.icon.clone()).collect();
	(icons, row[0].border_color, row[0].background)
}

fn filled(symbol: Symbol) -> String {
	symbol
		.filled_path()
		.unwrap_or(symbol.outlined_path())
		.to_owned()
}

fn outlined(symbol: Symbol) -> String {
	symbol.outlined_path().to_owned()
}

#[test]
fn each_notice_stands_out_with_the_icon_of_what_happened() {
	let mut room = Room::signed_in();
	let cases = [
		("msg-id=sub", "Bob subscribed.", Some(filled(STAR))),
		(
			"msg-id=resub;msg-param-sub-plan=Prime",
			"Bob subscribed with Prime.",
			Some(outlined(CROWN)),
		),
		("msg-id=subgift", "Bob gifted a sub.", Some(filled(REDEEM))),
		(
			"msg-id=anonsubgift",
			"An anonymous user gifted a sub.",
			Some(outlined(DOMINO_MASK)),
		),
		(
			"msg-id=viewermilestone;msg-param-category=watch-streak",
			"Bob watched 3 streams in a row.",
			Some(outlined(MODE_HEAT)),
		),
		(
			"msg-id=announcement",
			"Bob announced.",
			Some(filled(CAMPAIGN)),
		),
		(
			"msg-id=bitsbadgetier",
			"Bob earned a badge.",
			Some(filled(STAR)),
		),
		(
			"msg-id=raid;msg-param-viewerCount=5",
			"5 raiders from Bob have joined!",
			None,
		),
	];
	let mut primary = None;
	for (at, (tags, said, icon)) in cases.into_iter().enumerate() {
		notice(&mut room, &at.to_string(), tags, said);
		let (icons, border, background) = marks(&room, said);
		assert_eq!(icons, Vec::from_iter(icon), "{tags}");
		assert_ne!(border, Some(GREEN), "{tags}");
		let first = *primary.get_or_insert((border, background));
		assert_eq!((border, background), first, "{tags}");
	}

	let said = "Bob has been a moderator for 1 year.";
	notice(
		&mut room,
		"mod",
		"msg-id=modiversary;msg-param-months=12",
		said,
	);
	let (icons, border, background) = marks(&room, said);
	assert_eq!(icons, [outlined(MODERATOR_SWORD)]);
	assert_eq!(border, Some(GREEN));
	assert_ne!(
		background,
		primary.unwrap().1,
		"the background is green too"
	);
}

#[test]
fn a_gift_from_twitch_s_anonymous_account_is_anonymous() {
	let mut room = Room::signed_in();
	let said = "An anonymous gifter gifted a sub.";
	notice(&mut room, "1", "msg-id=subgift;user-id=274598607", said);
	assert_eq!(marks(&room, said).0, [outlined(DOMINO_MASK)]);
}

#[test]
fn a_notice_twitch_says_nothing_about_stands_out_with_only_its_message() {
	let mut room = Room::signed_in();
	let line = "@id=1;msg-id=resub;user-id=5;login=bob;display-name=Bob;tmi-sent-ts=1000 \
		:tmi.twitch.tv USERNOTICE #channel :still here\r\n";
	wait(room.irc.send(line));
	room.screen.until(|screen| screen.says("Bob: still here"));
	assert_eq!(marks(&room, "Bob: still here").0, Vec::<String>::new());
}

#[test]
fn a_first_or_highlighted_message_says_so_above_it() {
	let mut room = Room::signed_in();
	room.send_line("1", "display-name=Bob;first-msg=1", "hello");
	room.screen.until(|screen| screen.says("Bob: hello"));
	let (icons, ..) = marks(&room, "Bob: hello");
	assert_eq!(icons, [outlined(AUTO_AWESOME)]);
	assert!(room.screen.says("First-time chatter"));

	room.send_line(
		"2",
		"display-name=Bob;msg-id=highlighted-message",
		"look at me",
	);
	room.screen.until(|screen| screen.says("Bob: look at me"));
	assert_eq!(marks(&room, "Bob: look at me").0, Vec::<String>::new());
	assert!(room.screen.says("Highlighted message"));

	room.prefer(|chat| chat.highlight_first_messages = false);
	assert!(!room.screen.is_within("Bob: hello", PropId::BorderLeftWidth));
	assert!(!room.screen.says("First-time chatter"));
}

#[test]
fn what_twitch_tells_only_the_user_stands_out_under_a_lock() {
	let mut room = Room::signed_in();
	let notice = "@msg-id=host_on :tmi.twitch.tv NOTICE #channel :Now hosting.\r\n";
	wait(room.irc.send(notice));
	room.screen.until(|screen| screen.says("Now hosting."));
	let (icons, ..) = marks(&room, "Now hosting.");
	assert_eq!(icons, [outlined(LOCK)]);
	assert!(room.screen.says("Only visible to you"));
}

#[test]
fn a_moderated_message_is_faint_over_what_keeps_its_sender_from_chatting() {
	let mut room = Room::signed_in();
	room.prefer(|chat| chat.show_deleted_messages = true);
	room.receive("1", "a secret");
	assert!(!room.screen.is_within("Bob: a secret", PropId::Opacity));

	moderate(&mut room, "target-user-id=5;ban-duration=600");
	let timeout = "Bob was timed out for 600s";
	room.screen.until(|screen| screen.says(timeout));
	assert!(room.screen.is_within("Bob: a secret", PropId::Opacity));
	assert!(!room.screen.is_within(timeout, PropId::Opacity));

	moderate(&mut room, "target-user-id=5");
	room.screen
		.until(|screen| screen.says("Bob was permanently banned"));
	assert!(!room.screen.says(timeout));

	room.prefer(|chat| chat.show_moderation_notices = false);
	assert!(!room.screen.says("Bob was permanently banned"));
	assert!(room.screen.is_within("Bob: a secret", PropId::Opacity));
}

#[test]
fn a_moderation_that_no_message_shows_stands_out_on_its_own() {
	let mut room = Room::signed_in();
	moderate(&mut room, "target-user-id=5;ban-duration=30");
	let said = "bob was timed out for 30 seconds.";
	room.screen.until(|screen| screen.says(said));
	assert_eq!(marks(&room, said).0, Vec::<String>::new());

	wait(
		room.irc
			.send("@tmi-sent-ts=3000 :tmi.twitch.tv CLEARCHAT #channel\r\n"),
	);
	room.screen.until(|screen| screen.says("Chat was cleared."));
	assert!(
		room.screen
			.is_within("Chat was cleared.", PropId::BorderLeftWidth)
	);
}
