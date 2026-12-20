use std::time::Duration;

use gpui::ListOffset;
use jiff::Timestamp;

use super::super::super::message::{
	Chatter, Moderation, ModerationEvent, ModerationTarget, Sender, UserNotice,
};
use super::super::super::mock_twitch::message;
use super::*;

fn messages(ids: &str) -> Vec<Arc<ChatMessage>> {
	let ids = ids.split_whitespace();
	ids.map(|id| Arc::new(message(id, 0))).collect()
}

fn ids(messages: &[Arc<ChatMessage>]) -> Vec<&str> {
	messages.iter().map(|message| &*message.id).collect()
}

/// A timeline that shows `ids`, and whose row `at` is the first in sight.
fn scrolled_to(shown: &str, at: usize) -> Timeline {
	let mut timeline = Timeline::default();
	timeline.show(messages(shown));
	timeline.list().scroll_to(ListOffset {
		item_ix: at,
		offset_in_item: px(0.),
	});
	timeline.scrolled(/* is_away= */ true);
	timeline
}

#[test]
fn the_message_in_sight_stays_there_whatever_changes_around_it() {
	for (before, after, unread) in [
		("a b c d", "a b c d e f", 2),
		("a b c d", "b c d", 0),
		("a b c d", "c d e", 1),
		("a b c d", "a x b y c d", 0),
		("a b c d", "a c d", 0),
		("a b c d", "x c y", 1),
		("a b c d", "d a b c", 0),
	] {
		let mut timeline = scrolled_to(before, 2);
		timeline.show(messages(after));
		let expected = ids(timeline.messages()).iter().position(|&id| id == "c");
		let top = timeline.list().logical_scroll_top();
		assert_eq!(ids(timeline.messages()).join(" "), after);
		assert_eq!(timeline.list().item_count(), timeline.messages().len());
		assert_eq!(Some(top.item_ix), expected, "{before} to {after}");
		assert_eq!(timeline.unread(), unread, "{before} to {after}");
	}
}

#[test]
fn only_what_comes_while_the_user_reads_back_is_unread() {
	let mut timeline = Timeline::default();
	timeline.show(messages("a b"));
	assert_eq!((timeline.is_away(), timeline.unread()), (false, 0));

	assert!(timeline.scrolled(/* is_away= */ true));
	assert!(!timeline.scrolled(/* is_away= */ true));
	timeline.show(messages("a b c"));
	timeline.show(messages("b c d e"));
	assert_eq!((timeline.is_away(), timeline.unread()), (true, 3));

	assert!(timeline.scrolled(/* is_away= */ false));
	assert_eq!((timeline.is_away(), timeline.unread()), (false, 0));
	timeline.show(messages("b c d e f"));
	assert_eq!(timeline.unread(), 0);
}

#[test]
fn another_chat_is_shown_from_its_latest_message() {
	let mut timeline = scrolled_to("a b c", 0);
	timeline.show(messages("x y"));
	assert_eq!(ids(timeline.messages()), ["x", "y"]);
	assert_eq!(timeline.list().item_count(), 2);
	assert!(!timeline.is_away());
	assert_eq!(timeline.unread(), 0);
}

fn shown(history: &[ChatMessage], change: impl FnOnce(&mut ChatPreferences)) -> Vec<String> {
	let mut preferences = ChatPreferences::default();
	change(&mut preferences);
	let history: Vec<_> = history.iter().cloned().map(Arc::new).collect();
	let shown = shown_messages(history.iter(), &preferences);
	ids(&shown).into_iter().map(str::to_owned).collect()
}

fn moderated(id: &str, sender: &str, action: Option<ModerationAction>) -> ChatMessage {
	let chatter = Chatter {
		id: sender.to_owned(),
		login: sender.to_owned(),
		display_name: sender.to_owned(),
	};
	ChatMessage {
		sender: Some(Sender {
			chatter,
			color: None,
			badges: Vec::new(),
		}),
		moderation: action.map(|action| Moderation {
			action,
			at: Timestamp::UNIX_EPOCH,
		}),
		..message(id, 0)
	}
}

#[test]
fn moderated_messages_are_hidden_unless_the_user_wants_them() {
	let timeout = ModerationAction::Timeout(Duration::from_secs(60));
	let history = [
		moderated("fine", "ann", None),
		moderated("deleted", "ann", Some(ModerationAction::Delete)),
		moderated("timeout-1", "bob", Some(timeout)),
		moderated("ban", "cat", Some(ModerationAction::Ban)),
		moderated("timeout-2", "bob", Some(timeout)),
	];
	assert_eq!(
		shown(&history, |_| {}),
		["fine", "ban", "timeout-2"],
		"one notice stands for all messages of a chatter"
	);
	let without_notices = shown(&history, |preferences| {
		preferences.show_moderation_notices = false;
	});
	assert_eq!(without_notices, ["fine"]);
	let all = shown(&history, |preferences| {
		preferences.show_deleted_messages = true;
	});
	assert_eq!(all, ["fine", "deleted", "timeout-1", "ban", "timeout-2"]);
}

#[test]
fn each_kind_of_notice_can_be_turned_off() {
	let notice = |kind| {
		MessageKind::Notice(UserNotice {
			kind,
			text: String::new(),
		})
	};
	let moderation = MessageKind::Moderation(ModerationEvent {
		target: ModerationTarget::Everyone,
		login: None,
		moderation: Moderation {
			action: ModerationAction::Delete,
			at: Timestamp::UNIX_EPOCH,
		},
	});
	let history = [
		("raid", notice(NoticeKind::Raid { viewer_count: 1 })),
		("announcement", notice(NoticeKind::Announcement)),
		("gift", notice(NoticeKind::Gift { is_anonymous: true })),
		("moderation", moderation),
		(
			"streak",
			MessageKind::Private(PrivateNotice::WatchStreak { streams: 3 }),
		),
	];
	let history = history.map(|(id, kind)| ChatMessage {
		kind,
		..message(id, 0)
	});
	let all = shown(&history, |_| {});
	assert_eq!(all, [
		"raid",
		"announcement",
		"gift",
		"moderation",
		"streak"
	]);
	let off = |hidden: &str| {
		shown(&history, |chat| match hidden {
			"raid" => chat.show_raid_notices = false,
			"announcement" => chat.show_announcements = false,
			"gift" => chat.show_subscription_notices = false,
			"moderation" => chat.show_moderation_notices = false,
			_ => chat.show_watch_streak_popups = false,
		})
	};
	for hidden in &all {
		let rest: Vec<_> = all.iter().filter(|id| *id != hidden).cloned().collect();
		assert_eq!(off(hidden), rest);
	}
}

#[test]
fn a_list_in_another_place_starts_at_the_latest_message() {
	let mut timeline = scrolled_to("a b c d", 1);
	timeline.show(messages("a b c d e"));
	assert_eq!((timeline.is_away(), timeline.unread()), (true, 1));

	timeline.start_at_latest();
	assert_eq!((timeline.is_away(), timeline.unread()), (false, 0));
	assert_eq!(timeline.list().logical_scroll_top().item_ix, 5);
	timeline.show(messages("a b c d e f"));
	assert_eq!(timeline.unread(), 0, "it follows what comes");
	assert_eq!(timeline.list().logical_scroll_top().item_ix, 6);
}
