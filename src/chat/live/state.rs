use std::time::Duration;

use tokio::time::Instant;

use super::super::ChatStatus;
use super::super::history::ChatHistory;
use super::super::message::{Badge, ChatMessage, Chatter};
use super::super::source::PinnedMessage;
use super::irc_line::IrcLine;

/// How many messages a live chat keeps, for reading back and for the cards of chatters.
pub const HISTORY_LIMIT: usize = 5_000;

/// What there is to show of a live chat.
#[derive(Debug, Clone)]
pub struct LiveChatState {
	pub status: ChatStatus,
	pub account: AccountStatus,
	pub modes: RoomModes,
	/// What the signed-in user is in the chat, as Twitch said when they joined.
	pub standing: Standing,
	pub history: ChatHistory,
	pub pin: Option<PinnedMessage>,
	/// The raid that the channel is about to start, or just started.
	pub raid: Option<Raid>,
}

impl LiveChatState {
	pub(super) fn new(account: AccountStatus) -> Self {
		Self {
			status: ChatStatus::default(),
			account,
			modes: RoomModes::default(),
			standing: Standing::default(),
			history: ChatHistory::new(HISTORY_LIMIT),
			pin: None,
			raid: None,
		}
	}

	/// Adds a message that just arrived, and returns `false` if it is there already.
	pub(super) fn receive(&mut self, mut message: ChatMessage) -> bool {
		// Twitch repeats only the text of the message that is answered, not its emotes.
		if let Some(reply) = &mut message.reply
			&& let Some(parent) = self.history.find(&reply.parent_id)
			&& parent.body.text() == reply.parent_body.text()
		{
			reply.parent_body.clone_from(&parent.body);
		}
		self.history.push(message)
	}
}

/// Whether the user can send messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountStatus {
	SignedOut,
	SignedIn,
	/// Twitch refused the token, so the chat went on without the account.
	Refused,
}

/// Who can write in a chat, and how often. Moderators and VIPs are exempt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoomModes {
	pub is_emote_only: bool,
	pub is_subscribers_only: bool,
	/// How long one must have followed the channel, which can be no time at all.
	pub followers_only: Option<Duration>,
	/// How long to wait between two messages.
	pub slow: Option<Duration>,
	/// Whether a message has to differ from those sent lately.
	pub is_unique: bool,
}

impl RoomModes {
	/// Changes the modes that a `ROOMSTATE` mentions.
	pub(super) fn update(&mut self, line: &IrcLine<'_>) {
		if line.tag("emote-only").is_some() {
			self.is_emote_only = line.flag("emote-only");
		}
		if line.tag("subs-only").is_some() {
			self.is_subscribers_only = line.flag("subs-only");
		}
		if let Some(minutes) = line.number::<i32>("followers-only") {
			// -1 turns the mode off.
			let minutes = u64::try_from(minutes).ok();
			self.followers_only = minutes.map(|minutes| Duration::from_secs(minutes * 60));
		}
		if let Some(seconds) = line.number::<u32>("slow") {
			self.slow = (seconds > 0).then(|| Duration::from_secs(seconds.into()));
		}
		if line.tag("r9k").is_some() {
			self.is_unique = line.flag("r9k");
		}
	}
}

/// What the signed-in user's badges in a chat let them do there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Standing {
	/// Whether the user is the broadcaster, a moderator or a VIP, whom no room mode holds back.
	pub is_exempt: bool,
	pub is_subscriber: bool,
}

impl Standing {
	pub(super) fn of(badges: &[Badge]) -> Self {
		let has = |sets: &[&str]| badges.iter().any(|badge| sets.contains(&&*badge.set_id));
		Self {
			is_exempt: has(&["broadcaster", "moderator", "vip"]),
			is_subscriber: has(&["subscriber", "founder"]),
		}
	}
}

/// A channel that the viewers of this one are sent to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raid {
	pub id: String,
	pub target: Chatter,
	pub target_image_url: Option<String>,
	pub viewer_count: u64,
	pub phase: RaidPhase,
	/// When the raid is over even if Twitch doesn't say so.
	pub(super) expires_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaidPhase {
	Gathering,
	/// Those who joined the raid leave now, each after a random part of `jitter`.
	Going {
		jitter: Duration,
	},
}
