use std::fmt::{self, Debug, Formatter};
use std::ops::Range;
use std::time::Duration;

use jiff::Timestamp;

/// An entry of a chat: what somebody wrote, or something that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
	pub id: String,
	pub sent_at: Timestamp,
	pub kind: MessageKind,
	/// Is `None` if the account no longer exists, or if nobody in particular is behind a notice.
	pub sender: Option<Sender>,
	/// What the sender wrote, which can be empty in a notice.
	pub body: MessageBody,
	pub reply: Option<Reply>,
	/// The channel that a message in a shared chat was sent in.
	pub source_channel_id: Option<String>,
	/// Whether this is the first message that the sender ever wrote in the channel.
	pub is_first: bool,
	/// Whether the sender paid channel points to highlight the message.
	pub is_highlighted: bool,
	/// Why the message should no longer be read.
	pub moderation: Option<Moderation>,
}

impl ChatMessage {
	/// Creates a message of `kind` without anything optional.
	#[must_use]
	pub fn new(id: String, sent_at: Timestamp, kind: MessageKind) -> Self {
		Self {
			id,
			sent_at,
			kind,
			sender: None,
			body: MessageBody::default(),
			reply: None,
			source_channel_id: None,
			is_first: false,
			is_highlighted: false,
			moderation: None,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageKind {
	Text,
	/// What the sender does, as written with `/me`.
	Action,
	Notice(UserNotice),
	/// Only the signed-in user sees this.
	Private(PrivateNotice),
	/// What a moderator did to a chatter or message that isn't in the history, or to all of them.
	Moderation(ModerationEvent),
}

/// Something that everybody in the chat is told about, such as a subscription.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserNotice {
	pub kind: NoticeKind,
	/// Twitch's English description, such as "ronni subscribed at Tier 1.", which can be empty.
	pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeKind {
	Subscription {
		is_prime: bool,
		/// How many months a new subscription was paid for at once, if more than one.
		/// [`UserNotice::text`] doesn't always tell.
		prepaid_months: Option<u32>,
	},
	Gift {
		is_anonymous: bool,
	},
	/// The viewers of another channel arrive.
	Raid {
		viewer_count: u64,
	},
	Announcement,
	WatchStreak,
	ModeratorAnniversary {
		months: Option<u32>,
	},
	/// Anything else, with the ID that Twitch gives it.
	Other(String),
}

/// What only the signed-in user sees: what Twitch tells them, or the app itself. Its `Debug` output
/// doesn't say what.
#[derive(Clone, PartialEq, Eq)]
pub enum PrivateNotice {
	/// An answer of the chat server, such as why a message was refused.
	Server { text: String },
	/// What the app says of the chat, such as when it catches up with the video.
	System { text: String },
	Callout {
		text: String,
		link: Option<CalloutLink>,
	},
	/// The user watched this many streams of the channel in a row.
	WatchStreak { streams: u64 },
}

impl Debug for PrivateNotice {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.write_str("PrivateNotice(<redacted>)")
	}
}

#[derive(Clone, PartialEq, Eq)]
pub struct CalloutLink {
	pub label: String,
	/// An HTTP or HTTPS address.
	pub url: String,
}

impl Debug for CalloutLink {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.write_str("CalloutLink(<redacted>)")
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chatter {
	pub id: String,
	pub login: String,
	pub display_name: String,
}

impl Chatter {
	/// Whether `name`, in any case, is the login or the display name of the chatter.
	#[must_use]
	pub fn is_named(&self, name: &str) -> bool {
		fn lowercase(text: &str) -> impl Iterator<Item = char> + '_ {
			text.chars().flat_map(char::to_lowercase)
		}
		name.eq_ignore_ascii_case(&self.login) || lowercase(name).eq(lowercase(&self.display_name))
	}
}

/// A chatter, and the color of their name as far as a chat knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownChatter {
	pub chatter: Chatter,
	/// The color of the name as `0xRRGGBB`, if the chatter chose one.
	pub color: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sender {
	pub chatter: Chatter,
	/// The color of the name as `0xRRGGBB`, if the sender chose one.
	pub color: Option<u32>,
	pub badges: Vec<Badge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Badge {
	pub set_id: String,
	pub version: String,
}

/// Reads a color that Twitch spells as `#RRGGBB`.
#[must_use]
pub fn parse_color(color: &str) -> Option<u32> {
	let digits = color.strip_prefix('#').filter(|digits| digits.len() == 6)?;
	u32::from_str_radix(digits, 16).ok()
}

/// A text, and what to show in place of some of its parts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageBody {
	text: String,
	media: Vec<InlineMedia>,
}

impl MessageBody {
	/// Leaves out media that aren't within `text` or overlap earlier ones.
	#[must_use]
	pub fn new(text: String, mut media: Vec<InlineMedia>) -> Self {
		media.sort_by_key(|media| media.range.start);
		let mut end = 0;
		media.retain(|media| {
			let range = media.range.clone();
			let fits = range.start >= end && text.get(range).is_some_and(|part| !part.is_empty());
			if fits {
				end = media.range.end;
			}
			fits
		});
		Self { text, media }
	}

	/// Joins the parts that Twitch's APIs split a message into.
	#[must_use]
	pub fn from_fragments<'a>(
		fragments: impl IntoIterator<Item = (&'a str, Option<Media>)>,
	) -> Self {
		let mut text = String::new();
		let mut media = Vec::new();
		for (fragment, content) in fragments {
			let start = text.len();
			text.push_str(fragment);
			if let Some(content) = content {
				let range = start..text.len();
				media.push(InlineMedia { range, content });
			}
		}
		Self::new(text, media)
	}

	#[must_use]
	pub fn text(&self) -> &str {
		&self.text
	}

	/// Returns the media in the order of their ranges, which are within the text and don't overlap.
	#[must_use]
	pub fn media(&self) -> &[InlineMedia] {
		&self.media
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineMedia {
	/// The bytes of the text that the content replaces.
	pub range: Range<usize>,
	pub content: Media,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Media {
	Emote {
		id: String,
	},
	/// A GIF, whose whole address has to be requested.
	// https://dev.twitch.tv/docs/chat/irc/#privmsg-tags
	Gif {
		id: String,
		url: String,
	},
}

/// The message that another one answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
	pub parent_id: String,
	pub parent_sender: Option<Chatter>,
	pub parent_body: MessageBody,
	/// Whether the parent should no longer be read.
	pub is_parent_moderated: bool,
	/// The first message of the thread.
	pub thread_id: String,
	pub thread_login: Option<String>,
}

impl Reply {
	pub(super) fn to(parent: &ChatMessage) -> Self {
		let parent_sender = parent.sender.as_ref().map(|sender| sender.chatter.clone());
		let (thread_id, thread_login) = match &parent.reply {
			Some(reply) => (reply.thread_id.clone(), reply.thread_login.clone()),
			None => (
				parent.id.clone(),
				parent_sender.as_ref().map(|chatter| chatter.login.clone()),
			),
		};
		Self {
			parent_id: parent.id.clone(),
			parent_sender,
			parent_body: parent.body.clone(),
			is_parent_moderated: parent.moderation.is_some(),
			thread_id,
			thread_login,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moderation {
	pub action: ModerationAction,
	pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModerationAction {
	/// A single message was deleted.
	Delete,
	/// The sender can't chat for a while.
	Timeout(Duration),
	/// The sender can't chat anymore.
	Ban,
	/// The whole chat was cleared.
	Clear,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModerationEvent {
	pub target: ModerationTarget,
	/// The login of the chatter that this is about.
	pub login: Option<String>,
	pub moderation: Moderation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModerationTarget {
	Message { id: String },
	Chatter { id: String },
	Everyone,
}

#[cfg(test)]
mod tests {
	use super::*;

	fn emote(range: Range<usize>) -> InlineMedia {
		let content = Media::Emote {
			id: "25".to_owned(),
		};
		InlineMedia { range, content }
	}

	#[test]
	fn media_are_sorted_and_stay_within_the_text() {
		let text = "😀 ab Kappa";
		let media = [8..13, 0..4, 1..4, 10..13, 13..13, 13..20].map(emote);
		let body = MessageBody::new(text.to_owned(), media.to_vec());
		assert_eq!(body.media(), [emote(0..4), emote(8..13)]);
	}

	#[test]
	fn fragments_are_joined_with_their_media() {
		let kappa = || Media::Emote {
			id: "25".to_owned(),
		};
		let fragments = [("😀 ", None), ("Kappa", Some(kappa())), (" hi", None)];
		let body = MessageBody::from_fragments(fragments);
		assert_eq!(body.text(), "😀 Kappa hi");
		assert_eq!(body.media(), [emote(5..10)]);
	}

	#[test]
	fn colors_have_six_hexadecimal_digits() {
		assert_eq!(parse_color("#1E90ff"), Some(0x1e_90ff));
		for color in ["", "#", "1E90FF", "#1E90F", "#1E90FF0", "#GGGGGG"] {
			assert_eq!(parse_color(color), None, "{color:?}");
		}
	}
}
