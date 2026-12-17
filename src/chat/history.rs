use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use super::message::{
	ChatMessage, MessageKind, Moderation, ModerationAction, ModerationEvent, ModerationTarget,
	Reply,
};

/// How many of the latest moderation events are applied to messages that are loaded after them.
const MODERATIONS: usize = 256;

/// The latest messages of a chat, oldest first and without repetitions.
#[derive(Debug, Clone)]
pub struct ChatHistory {
	capacity: usize,
	messages: VecDeque<Arc<ChatMessage>>,
	/// The IDs of `messages`.
	ids: HashSet<String>,
	moderations: VecDeque<ModerationEvent>,
	received: u64,
}

impl ChatHistory {
	pub(super) fn new(capacity: usize) -> Self {
		Self {
			capacity,
			messages: VecDeque::new(),
			ids: HashSet::new(),
			moderations: VecDeque::new(),
			received: 0,
		}
	}

	pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Arc<ChatMessage>> + ExactSizeIterator {
		self.messages.iter()
	}

	#[must_use]
	pub fn len(&self) -> usize {
		self.messages.len()
	}

	#[must_use]
	pub fn is_empty(&self) -> bool {
		self.messages.is_empty()
	}

	#[must_use]
	pub fn find(&self, id: &str) -> Option<&Arc<ChatMessage>> {
		if !self.ids.contains(id) {
			return None;
		}
		self.messages.iter().rev().find(|message| message.id == id)
	}

	/// How many messages were added at the end so far, including those that are gone.
	#[must_use]
	pub const fn received(&self) -> u64 {
		self.received
	}

	/// Adds `message` at the end, and returns `false` if it is there already.
	pub(super) fn push(&mut self, mut message: ChatMessage) -> bool {
		if !self.ids.insert(message.id.clone()) {
			return false;
		}
		if let Some(reply) = &mut message.reply
			&& let Some(parent) = self.find(&reply.parent_id)
		{
			reply.is_parent_moderated |= parent.moderation.is_some();
		}
		self.messages.push_back(Arc::new(message));
		self.received += 1;
		self.evict();
		true
	}

	/// Adds earlier messages where they belong. Of those that are there already, it takes only the
	/// moderation, which IRC doesn't repeat if it happened while the chat was disconnected.
	pub(super) fn backfill(&mut self, messages: Vec<ChatMessage>) {
		for mut message in messages {
			if !self.ids.insert(message.id.clone()) {
				let mut latest = self.messages.iter_mut().rev();
				let is_parent_moderated = has_moderated_parent(&message);
				if (message.moderation.is_some() || is_parent_moderated)
					&& let Some(known) = latest.find(|known| known.id == message.id)
				{
					let known = Arc::make_mut(known);
					known.moderation = known.moderation.or(message.moderation);
					if let Some(reply) = &mut known.reply {
						reply.is_parent_moderated |= is_parent_moderated;
					}
				}
				continue;
			}
			for event in &self.moderations {
				if message.sent_at > event.moderation.at {
					continue;
				}
				if event.concerns(&message) && event.changes(&message) {
					message.moderation = Some(event.moderation);
				}
				if let Some(reply) = &mut message.reply {
					reply.is_parent_moderated |= event.concerns_parent(reply);
				}
			}
			self.messages.push_back(Arc::new(message));
		}
		let messages = self.messages.make_contiguous();
		messages.sort_by_key(|message| message.sent_at);
		self.evict();
	}

	/// Marks the messages that `event` is about, or adds a notice if there are none.
	pub(super) fn moderate(&mut self, event: ModerationEvent) {
		let mut is_visible = false;
		for message in &mut self.messages {
			if let MessageKind::Moderation(notice) = &message.kind {
				let is_same =
					notice.target == event.target && event.target != ModerationTarget::Everyone;
				if is_same {
					is_visible = true;
					if notice.moderation.at <= event.moderation.at {
						Arc::make_mut(message).kind = MessageKind::Moderation(event.clone());
					}
				}
			} else if event.concerns(message) {
				is_visible = true;
				if event.changes(message) {
					Arc::make_mut(message).moderation = Some(event.moderation);
				}
			}
			let reply = message.reply.as_ref();
			if reply.is_some_and(|reply| !reply.is_parent_moderated && event.concerns_parent(reply))
				&& let Some(reply) = &mut Arc::make_mut(message).reply
			{
				reply.is_parent_moderated = true;
			}
		}
		if !is_visible || event.target == ModerationTarget::Everyone {
			self.push(event.notice());
		}
		if self.moderations.len() == MODERATIONS {
			self.moderations.pop_front();
		}
		self.moderations.push_back(event);
	}

	fn evict(&mut self) {
		while self.messages.len() > self.capacity {
			if let Some(evicted) = self.messages.pop_front() {
				self.ids.remove(&evicted.id);
			}
		}
	}
}

fn has_moderated_parent(message: &ChatMessage) -> bool {
	let reply = message.reply.as_ref();
	reply.is_some_and(|reply| reply.is_parent_moderated)
}

impl ModerationEvent {
	fn concerns(&self, message: &ChatMessage) -> bool {
		if matches!(
			message.kind,
			MessageKind::Private(_) | MessageKind::Moderation(_)
		) {
			return false;
		}
		match &self.target {
			ModerationTarget::Message { id } => message.id == *id,
			ModerationTarget::Chatter { id } => {
				let sender = message.sender.as_ref();
				sender.is_some_and(|sender| sender.chatter.id == *id)
			}
			ModerationTarget::Everyone => true,
		}
	}

	/// Whether the event concerns the message that `reply` answers.
	fn concerns_parent(&self, reply: &Reply) -> bool {
		match &self.target {
			ModerationTarget::Message { id } => reply.parent_id == *id,
			ModerationTarget::Chatter { id } => {
				let sender = reply.parent_sender.as_ref();
				sender.is_some_and(|sender| sender.id == *id)
			}
			ModerationTarget::Everyone => true,
		}
	}

	/// Whether the event replaces what is known about a message that it concerns. Timeouts and bans
	/// tell more than deletions.
	fn changes(&self, message: &ChatMessage) -> bool {
		let restricts = matches!(
			self.moderation.action,
			ModerationAction::Timeout(_) | ModerationAction::Ban
		);
		message
			.moderation
			.is_none_or(|known: Moderation| restricts && known.at <= self.moderation.at)
	}

	fn notice(&self) -> ChatMessage {
		let target = match &self.target {
			ModerationTarget::Message { id } | ModerationTarget::Chatter { id } => id,
			ModerationTarget::Everyone => "everyone",
		};
		let at = self.moderation.at;
		let id = format!("moderation-{}-{target}", at.as_millisecond());
		ChatMessage::new(id, at, MessageKind::Moderation(self.clone()))
	}
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use jiff::Timestamp;

	use super::super::message::{Chatter, PrivateNotice, Sender};
	use super::super::mock_twitch::message;
	use super::*;

	fn message_from(user: &str, id: &str, second: i64) -> ChatMessage {
		let chatter = Chatter {
			id: user.to_owned(),
			login: user.to_owned(),
			display_name: user.to_owned(),
		};
		ChatMessage {
			sender: Some(Sender {
				chatter,
				color: None,
				badges: Vec::new(),
			}),
			..message(id, second)
		}
	}

	fn event(target: ModerationTarget, action: ModerationAction, second: i64) -> ModerationEvent {
		let at = Timestamp::from_second(second).unwrap();
		ModerationEvent {
			target,
			login: None,
			moderation: Moderation { action, at },
		}
	}

	fn chatter(id: &str) -> ModerationTarget {
		ModerationTarget::Chatter { id: id.to_owned() }
	}

	fn ids(history: &ChatHistory) -> Vec<&str> {
		history.iter().map(|message| message.id.as_str()).collect()
	}

	fn actions(history: &ChatHistory) -> Vec<Option<ModerationAction>> {
		let moderations = history.iter().map(|message| message.moderation);
		moderations
			.map(|moderation| moderation.map(|moderation| moderation.action))
			.collect()
	}

	#[test]
	fn keeps_the_latest_messages_once() {
		let mut history = ChatHistory::new(3);
		for id in ["a", "b", "b", "c", "a", "d"] {
			history.push(message(id, 0));
		}
		assert_eq!(ids(&history), ["b", "c", "d"]);
		assert_eq!(history.received(), 4);
		assert_eq!(history.ids.len(), 3);
		assert!(history.find("a").is_none());
		assert_eq!(history.find("c").unwrap().id, "c");
	}

	#[test]
	fn backfill_goes_where_it_belongs_without_repetitions() {
		let mut history = ChatHistory::new(4);
		for (id, second) in [("c", 3), ("e", 5)] {
			history.push(message(id, second));
		}
		let backfill = [("d", 4), ("a", 1), ("c", 3), ("b", 2), ("b", 2)];
		history.backfill(backfill.map(|(id, second)| message(id, second)).to_vec());
		assert_eq!(ids(&history), ["b", "c", "d", "e"]);
		assert_eq!(history.ids.len(), 4);
		assert_eq!(history.received(), 2);
	}

	#[test]
	fn moderation_marks_the_messages_it_is_about() {
		let mut history = ChatHistory::new(10);
		history.push(message_from("alice", "a1", 1));
		history.push(message_from("bob", "b1", 2));
		history.push(message_from("alice", "a2", 3));
		let notice = MessageKind::Private(PrivateNotice::WatchStreak { streams: 3 });
		let private = ChatMessage::new("private".to_owned(), Timestamp::UNIX_EPOCH, notice);
		history.push(private);

		let target = ModerationTarget::Message {
			id: "a1".to_owned(),
		};
		history.moderate(event(target, ModerationAction::Delete, 4));
		let timeout = ModerationAction::Timeout(Duration::from_secs(60));
		history.moderate(event(chatter("alice"), timeout, 5));
		assert_eq!(actions(&history), [
			Some(timeout),
			None,
			Some(timeout),
			None
		]);

		history.moderate(event(chatter("alice"), ModerationAction::Ban, 7));
		history.moderate(event(chatter("alice"), timeout, 6));
		let ban = Some(ModerationAction::Ban);
		assert_eq!(actions(&history), [ban, None, ban, None]);

		let everyone = ModerationTarget::Everyone;
		history.moderate(event(everyone, ModerationAction::Clear, 8));
		let clear = Some(ModerationAction::Clear);
		assert_eq!(actions(&history), [ban, clear, ban, None, None]);
		let last = history.iter().last().unwrap();
		assert!(matches!(last.kind, MessageKind::Moderation(_)));
	}

	#[test]
	fn moderation_of_unseen_chatters_is_one_notice_that_is_kept_up_to_date() {
		let mut history = ChatHistory::new(10);
		let timeout = ModerationAction::Timeout(Duration::from_secs(60));
		history.moderate(event(chatter("alice"), timeout, 1));
		history.moderate(event(chatter("alice"), ModerationAction::Ban, 3));
		history.moderate(event(chatter("alice"), timeout, 2));
		history.moderate(event(chatter("bob"), timeout, 4));
		let notices = history.iter().map(|message| &message.kind);
		let expected = [
			event(chatter("alice"), ModerationAction::Ban, 3),
			event(chatter("bob"), timeout, 4),
		];
		assert_eq!(
			notices.collect::<Vec<_>>(),
			expected
				.map(MessageKind::Moderation)
				.iter()
				.collect::<Vec<_>>()
		);
	}

	#[test]
	fn moderation_applies_to_earlier_messages_that_are_loaded_later() {
		let mut history = ChatHistory::new(10);
		let target = ModerationTarget::Message {
			id: "b1".to_owned(),
		};
		history.moderate(event(target, ModerationAction::Delete, 3));
		history.moderate(event(chatter("alice"), ModerationAction::Ban, 3));
		history.backfill(vec![
			message_from("alice", "a1", 1),
			message_from("bob", "b1", 2),
			message_from("alice", "after unban", 4),
		]);
		let (ban, deletion) = (ModerationAction::Ban, ModerationAction::Delete);
		let marked = history.iter().filter_map(|message| {
			let moderation = message.moderation?;
			Some((message.id.as_str(), moderation.action))
		});
		assert_eq!(marked.collect::<Vec<_>>(), [("a1", ban), ("b1", deletion)]);
	}

	/// An answer of Carol to what Alice wrote as the message `parent`.
	fn reply_to(parent: &str, id: &str, second: i64) -> ChatMessage {
		ChatMessage {
			reply: Some(Reply::to(&message_from("alice", parent, 0))),
			..message_from("carol", id, second)
		}
	}

	fn replies_to_moderated(history: &ChatHistory) -> Vec<&str> {
		let replies = history
			.iter()
			.filter(|message| has_moderated_parent(message));
		replies.map(|message| message.id.as_str()).collect()
	}

	#[test]
	fn replies_are_marked_if_their_parent_is_moderated() {
		let deletion = || {
			let id = "a1".to_owned();
			event(
				ModerationTarget::Message { id },
				ModerationAction::Delete,
				5,
			)
		};
		let ban = || event(chatter("alice"), ModerationAction::Ban, 5);
		let clear = || event(ModerationTarget::Everyone, ModerationAction::Clear, 5);
		for (event, marked) in [
			(deletion(), vec!["to a1"]),
			(ban(), vec!["to a1", "to a2"]),
			(clear(), vec!["to a1", "to a2"]),
		] {
			let replies = || vec![reply_to("a1", "to a1", 2), reply_to("a2", "to a2", 3)];
			let mut history = ChatHistory::new(10);
			for reply in replies() {
				history.push(reply);
			}
			history.moderate(event.clone());
			assert_eq!(replies_to_moderated(&history), marked, "{event:?}");

			let mut history = ChatHistory::new(10);
			history.moderate(event.clone());
			history.backfill(replies());
			assert_eq!(replies_to_moderated(&history), marked, "{event:?}");
		}

		let mut history = ChatHistory::new(10);
		history.push(message_from("alice", "a1", 1));
		history.moderate(deletion());
		history.push(reply_to("a1", "late", 6));
		assert_eq!(replies_to_moderated(&history), ["late"]);
	}

	#[test]
	fn backfill_tells_about_moderated_parents_that_were_missed() {
		let mut history = ChatHistory::new(10);
		history.push(reply_to("a1", "seen", 2));
		let mut replies = vec![reply_to("a1", "seen", 2), reply_to("a1", "missed", 3)];
		for reply in &mut replies {
			reply.reply.as_mut().unwrap().is_parent_moderated = true;
		}
		replies.push(reply_to("a2", "kept", 4));
		history.backfill(replies);
		assert_eq!(replies_to_moderated(&history), ["seen", "missed"]);
	}

	#[test]
	fn backfill_tells_about_moderation_that_was_missed() {
		let mut history = ChatHistory::new(10);
		history.push(message_from("alice", "a1", 1));
		history.push(message_from("bob", "b1", 2));
		history.push(message_from("bob", "b2", 3));
		history.moderate(event(chatter("alice"), ModerationAction::Ban, 4));
		let deleted = |message| ChatMessage {
			moderation: Some(Moderation {
				action: ModerationAction::Delete,
				at: Timestamp::from_second(5).unwrap(),
			}),
			..message
		};
		history.backfill(vec![
			deleted(message_from("alice", "a1", 1)),
			deleted(message_from("bob", "b1", 2)),
			message_from("bob", "b2", 3),
		]);
		let (ban, deletion) = (ModerationAction::Ban, ModerationAction::Delete);
		assert_eq!(actions(&history), [Some(ban), Some(deletion), None]);
	}
}
