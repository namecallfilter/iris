use std::time::Duration;

use super::super::message::{
	ChatMessage, Chatter, Moderation, ModerationAction, ModerationEvent, ModerationTarget,
	NoticeKind, PrivateNotice, UserNotice,
};

/// The name that a chatter goes by, with their login if it isn't the same.
pub fn display_name(chatter: &Chatter) -> String {
	if chatter.display_name.is_empty() {
		chatter.login.clone()
	} else if chatter.display_name.to_lowercase() == chatter.login {
		chatter.display_name.clone()
	} else {
		format!("{} ({})", chatter.display_name, chatter.login)
	}
}

pub fn sender_name(message: &ChatMessage) -> String {
	let sender = message.sender.as_ref();
	sender.map_or_else(
		|| "Unknown user".to_owned(),
		|sender| display_name(&sender.chatter),
	)
}

pub fn user_notice(notice: &UserNotice) -> String {
	let text = match &notice.kind {
		NoticeKind::Announcement if notice.text.is_empty() => "Announcement",
		_ => &notice.text,
	};
	match notice.kind {
		NoticeKind::Subscription {
			prepaid_months: Some(months),
			..
		} if !text.contains("in advance") => format!("{text} They paid for {months} months in advance."),
		_ => text.to_owned(),
	}
}

pub fn private_notice(notice: &PrivateNotice) -> String {
	match notice {
		PrivateNotice::Server { text } | PrivateNotice::Callout { text, .. } => text.clone(),
		PrivateNotice::WatchStreak { streams } => {
			format!("You have watched {streams} streams in a row.")
		}
	}
}

pub fn moderation_event(event: &ModerationEvent) -> String {
	let login = event.login.as_deref().unwrap_or("Somebody");
	match event.target {
		ModerationTarget::Everyone => "A moderator cleared the chat.".to_owned(),
		ModerationTarget::Message { .. } => format!("A message from {login} was deleted."),
		ModerationTarget::Chatter { .. } => restriction(login, event.moderation.action),
	}
}

/// What was done to the chatter `name`.
pub fn restriction(name: &str, action: ModerationAction) -> String {
	match action {
		ModerationAction::Timeout(duration) => {
			format!("{name} was timed out for {}.", duration_text(duration))
		}
		ModerationAction::Ban => format!("{name} was banned."),
		ModerationAction::Delete | ModerationAction::Clear => {
			format!("Messages from {name} were deleted.")
		}
	}
}

/// Stands for the text of a message that should no longer be read, where somebody answers it.
pub const DELETED_PARENT: &str = "Message deleted";

/// Why a message that is shown all the same should not be read.
pub fn moderation_label(moderation: &Moderation) -> String {
	match moderation.action {
		ModerationAction::Delete | ModerationAction::Clear => "Deleted".to_owned(),
		ModerationAction::Timeout(duration) => format!("Timed out for {}", duration_text(duration)),
		ModerationAction::Ban => "Banned".to_owned(),
	}
}

/// Tells `duration` in the largest unit that it is a multiple of.
pub fn duration_text(duration: Duration) -> String {
	let seconds = duration.as_secs();
	let units = [(86_400, "day"), (3_600, "hour"), (60, "minute")];
	let unit = units
		.into_iter()
		.find(|(length, _)| seconds > 0 && seconds.is_multiple_of(*length));
	let (length, name) = unit.unwrap_or((1, "second"));
	counted(seconds / length, name)
}

/// `count` of what `name` is, which takes an s in the plural.
pub fn counted(count: u64, name: &str) -> String {
	let plural = if count == 1 { "" } else { "s" };
	format!("{count} {name}{plural}")
}

#[cfg(test)]
mod tests {
	use jiff::Timestamp;

	use super::*;

	#[test]
	fn durations_are_told_in_their_largest_unit() {
		for (seconds, text) in [
			(0, "0 seconds"),
			(1, "1 second"),
			(60, "1 minute"),
			(90, "90 seconds"),
			(7_200, "2 hours"),
			(1_209_600, "14 days"),
		] {
			assert_eq!(duration_text(Duration::from_secs(seconds)), text);
		}
	}

	#[test]
	fn a_name_comes_with_the_login_if_that_differs() {
		for (display_name, name) in [
			("Some_One", "Some_One"),
			("", "some_one"),
			("누군가", "누군가 (some_one)"),
		] {
			let chatter = Chatter {
				id: "1".to_owned(),
				login: "some_one".to_owned(),
				display_name: display_name.to_owned(),
			};
			assert_eq!(super::display_name(&chatter), name);
		}
	}

	#[test]
	fn moderation_says_what_happened_to_whom() {
		let event = |target, login: Option<&str>, action| ModerationEvent {
			target,
			login: login.map(str::to_owned),
			moderation: Moderation {
				action,
				at: Timestamp::UNIX_EPOCH,
			},
		};
		let id = || "1".to_owned();
		let timeout = ModerationAction::Timeout(Duration::from_mins(10));
		for (event, text) in [
			(
				event(ModerationTarget::Chatter { id: id() }, Some("bob"), timeout),
				"bob was timed out for 10 minutes.",
			),
			(
				event(
					ModerationTarget::Chatter { id: id() },
					None,
					ModerationAction::Ban,
				),
				"Somebody was banned.",
			),
			(
				event(
					ModerationTarget::Message { id: id() },
					Some("bob"),
					ModerationAction::Delete,
				),
				"A message from bob was deleted.",
			),
			(
				event(ModerationTarget::Everyone, None, ModerationAction::Clear),
				"A moderator cleared the chat.",
			),
		] {
			assert_eq!(moderation_event(&event), text);
		}
	}

	#[test]
	fn a_subscription_tells_how_long_it_was_paid_for() {
		let notice = |text: &str| UserNotice {
			kind: NoticeKind::Subscription {
				is_prime: false,
				prepaid_months: Some(6),
			},
			text: text.to_owned(),
		};
		assert_eq!(
			user_notice(&notice("Bob subscribed at Tier 1.")),
			"Bob subscribed at Tier 1. They paid for 6 months in advance."
		);
		let complete = "Bob subscribed at Tier 1 for 6 months in advance.";
		assert_eq!(user_notice(&notice(complete)), complete);
	}
}
