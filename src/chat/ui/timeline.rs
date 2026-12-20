use std::collections::HashSet;
use std::sync::Arc;

use gpui::android::ListStateExt;
use gpui::{ListAlignment, ListState, px};

use super::super::message::{
	ChatMessage, MessageKind, ModerationAction, NoticeKind, PrivateNotice,
};
use crate::settings::ChatPreferences;

/// The messages of a chat that are shown, and the list that shows them. The list stays at its
/// latest message until the user scrolls it away from there.
pub struct Timeline {
	messages: Vec<Arc<ChatMessage>>,
	list: ListState,
	is_away: bool,
	unread: usize,
}

impl Default for Timeline {
	fn default() -> Self {
		Self {
			messages: Vec::new(),
			list: ListState::new(0, ListAlignment::Bottom, px(0.)),
			is_away: false,
			unread: 0,
		}
	}
}

impl Timeline {
	#[must_use]
	pub fn messages(&self) -> &[Arc<ChatMessage>] {
		&self.messages
	}

	#[must_use]
	pub const fn list(&self) -> &ListState {
		&self.list
	}

	/// Whether the user scrolled away from the latest message.
	#[must_use]
	pub const fn is_away(&self) -> bool {
		self.is_away
	}

	/// How many messages came since the user scrolled away.
	#[must_use]
	pub const fn unread(&self) -> usize {
		self.unread
	}

	/// Takes in where the list was scrolled to, and returns whether that is a change.
	pub fn scrolled(&mut self, is_away: bool) -> bool {
		let is_change = self.is_away != is_away;
		self.is_away = is_away;
		if !is_away {
			self.unread = 0;
		}
		is_change
	}

	/// Scrolls down to the latest message a frame at a time. The user is away until the list
	/// tells it is there.
	pub fn jump_to_latest(&self) {
		self.list.animate_scroll_to_end();
	}

	/// Has the next list that shows the messages start at the latest one, and follow the messages
	/// that come from there. Where the user had a list in one place is not where they are in a list
	/// in another, and what a host told of a list while it laid it out for another place is not
	/// where the user scrolled.
	pub fn start_at_latest(&mut self) {
		self.list.scroll_to_end();
		self.scrolled(/* is_away= */ false);
	}

	/// Shows `messages`, and keeps the rows of those that were shown already.
	pub fn show(&mut self, messages: Vec<Arc<ChatMessage>>) {
		let ids: Option<HashSet<&str>> = (!self.continues_in(&messages))
			.then(|| messages.iter().map(|message| message.id.as_str()).collect());
		let is_kept =
			|message: &Arc<ChatMessage>| ids.as_ref().is_none_or(|ids| ids.contains(&*message.id));
		if !self.messages.iter().any(is_kept) {
			self.list.reset(messages.len());
			self.scrolled(/* is_away= */ false);
			self.messages = messages;
			return;
		}
		let mut old = self.messages.as_slice();
		// The rows before this one are those of `messages`.
		let mut row = 0;
		while let Some(next) = old.first() {
			if messages
				.get(row)
				.is_some_and(|message| is_same(message, next))
			{
				row += 1;
				old = &old[1..];
				continue;
			}
			let gone = old.iter().take_while(|message| !is_kept(message)).count();
			let moved_by = messages[row..]
				.iter()
				.position(|message| is_same(message, next));
			if let (0, Some(inserted)) = (gone, moved_by) {
				self.list.splice(row..row, inserted);
				row += inserted;
			} else {
				// A message that now comes earlier has its new row already.
				let removed = gone.max(1);
				self.list.splice(row..row + removed, 0);
				old = &old[removed..];
			}
		}
		let added = messages.len() - row;
		self.list.splice(row..row, added);
		if self.is_away {
			self.unread += added;
		}
		self.messages = messages;
	}

	/// Whether `messages` are those that are shown, and maybe some after them.
	fn continues_in(&self, messages: &[Arc<ChatMessage>]) -> bool {
		let pairs = self.messages.iter().zip(messages);
		!self.messages.is_empty()
			&& self.messages.len() <= messages.len()
			&& pairs.into_iter().all(|(old, new)| is_same(old, new))
	}
}

fn is_same(one: &Arc<ChatMessage>, other: &Arc<ChatMessage>) -> bool {
	Arc::ptr_eq(one, other) || one.id == other.id
}

/// Returns those of `history` that the user wants to see.
pub fn shown_messages<'a>(
	history: impl DoubleEndedIterator<Item = &'a Arc<ChatMessage>>, preferences: &ChatPreferences,
) -> Vec<Arc<ChatMessage>> {
	let mut restricted = HashSet::new();
	let shown = history.rev().filter(|message| {
		if !is_wanted(&message.kind, preferences) {
			return false;
		}
		let Some(moderation) = &message.moderation else {
			return true;
		};
		let is_restriction = matches!(
			moderation.action,
			ModerationAction::Timeout(_) | ModerationAction::Ban
		);
		// The latest message of a chatter who can't write stands for all that are hidden.
		let mut is_notice = || {
			let sender = message.sender.as_ref();
			sender.is_some_and(|sender| restricted.insert(sender.chatter.id.as_str()))
		};
		preferences.show_deleted_messages
			|| preferences.show_moderation_notices && is_restriction && is_notice()
	});
	let mut shown: Vec<_> = shown.map(Arc::clone).collect();
	shown.reverse();
	shown
}

const fn is_wanted(kind: &MessageKind, preferences: &ChatPreferences) -> bool {
	match kind {
		MessageKind::Text
		| MessageKind::Action
		| MessageKind::Private(
			PrivateNotice::Server { .. }
			| PrivateNotice::System { .. }
			| PrivateNotice::Callout { .. },
		) => true,
		MessageKind::Private(PrivateNotice::WatchStreak { .. }) => {
			preferences.show_watch_streak_popups
		}
		MessageKind::Moderation(_) => preferences.show_moderation_notices,
		MessageKind::Notice(notice) => match notice.kind {
			NoticeKind::Announcement => preferences.show_announcements,
			NoticeKind::Raid { .. } => preferences.show_raid_notices,
			NoticeKind::ModeratorAnniversary { .. } => true,
			NoticeKind::Subscription { .. }
			| NoticeKind::Gift { .. }
			| NoticeKind::WatchStreak
			| NoticeKind::Other(_) => preferences.show_subscription_notices,
		},
	}
}

#[cfg(test)]
mod tests;
