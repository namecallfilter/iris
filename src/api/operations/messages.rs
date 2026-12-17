use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::super::{ApiError, Auth, Operation};
use super::data::{ChannelData, Id, nullable_list};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
	pub id: String,
	pub sent_at: Timestamp,
	pub deleted_at: Option<Timestamp>,
	/// Is `None` if the account no longer exists.
	pub sender: Option<ChatSender>,
	pub sender_color: Option<String>,
	pub sender_badges: Vec<BadgeKey>,
	/// The channel that a message in a shared chat was sent in.
	pub source_channel_id: Option<String>,
	pub content: MessageContent,
	/// The message that this one replies to.
	pub parent: Option<ParentMessage>,
	/// The first message of the thread that a reply belongs to.
	pub thread_root: Option<ThreadRoot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSender {
	pub id: String,
	pub login: String,
	pub display_name: String,
}

/// What identifies a [`Badge`](super::Badge) within a channel.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct BadgeKey {
	#[serde(rename = "setID")]
	pub set_id: String,
	pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MessageContent {
	pub text: String,
	pub fragments: Vec<MessageFragment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MessageFragment {
	pub text: String,
	/// What to show in place of the text.
	#[serde(rename = "content")]
	pub media: Option<ChatMedia>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "__typename")]
pub enum ChatMedia {
	Emote {
		#[serde(rename = "emoteID")]
		id: String,
	},
	#[serde(rename = "GifContent")]
	Gif {
		#[serde(rename = "gifID")]
		id: String,
		#[serde(rename = "gifURL")]
		url: String,
	},
	/// Something that the text stands for on its own, such as a mention or a link.
	#[serde(other)]
	Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParentMessage {
	pub id: String,
	pub deleted_at: Option<Timestamp>,
	pub sender: Option<ChatSender>,
	pub content: MessageContent,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ThreadRoot {
	pub id: String,
	pub sender: Option<ChatSender>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageFields {
	id: String,
	sent_at: Timestamp,
	deleted_at: Option<Timestamp>,
	sender: Option<ChatSender>,
	sender_chat_color: Option<String>,
	#[serde(deserialize_with = "nullable_list")]
	sender_badges: Vec<BadgeKey>,
	source_channel: Option<Id>,
	content: MessageContent,
	parent_message: Option<ParentMessage>,
	thread_parent_message: Option<ThreadRoot>,
}

impl From<MessageFields> for ChatMessage {
	fn from(fields: MessageFields) -> Self {
		Self {
			id: fields.id,
			sent_at: fields.sent_at,
			deleted_at: fields.deleted_at,
			sender: fields.sender,
			sender_color: fields.sender_chat_color,
			sender_badges: fields.sender_badges,
			source_channel_id: fields.source_channel.map(|channel| channel.id),
			content: fields.content,
			parent: fields.parent_message,
			thread_root: fields.thread_parent_message,
		}
	}
}

/// The latest messages of a channel's chat, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentChat {
	pub channel_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentChatFields {
	recent_chat_messages: Vec<MessageFields>,
}

impl Operation for RecentChat {
	type Data = ChannelData<RecentChatFields>;
	type Output = Vec<ChatMessage>;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/RecentChat.graphql"),
		include_str!("graphql/MessageFields.graphql"),
	);
	const NAME: &'static str = "RecentChat";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"channelID": self.channel_id})
	}

	fn output(&self, data: Self::Data) -> Result<Vec<ChatMessage>, ApiError> {
		let channel = data.channel.ok_or(ApiError::NotFound(Self::NAME))?;
		let messages = channel.recent_chat_messages.into_iter();
		Ok(messages.map(ChatMessage::from).collect())
	}
}

/// The message that a moderator pinned in a channel's chat, or `None` if there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedChat {
	pub channel_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedMessage {
	/// The ID of the pin, not of the message.
	pub id: String,
	pub starts_at: Timestamp,
	/// Is `None` if the message stays until a moderator unpins it.
	pub ends_at: Option<Timestamp>,
	pub pinned_by: Option<ChatSender>,
	pub message: ChatMessage,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedChatFields {
	pinned_chat_messages: Option<Pins>,
}

#[derive(Debug, Deserialize)]
struct Pins {
	edges: Vec<PinEdge>,
}

#[derive(Debug, Deserialize)]
struct PinEdge {
	node: Option<PinFields>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PinFields {
	id: String,
	starts_at: Timestamp,
	ends_at: Option<Timestamp>,
	pinned_by: Option<ChatSender>,
	pinned_message: Option<MessageFields>,
}

impl Operation for PinnedChat {
	type Data = ChannelData<PinnedChatFields>;
	type Output = Option<PinnedMessage>;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/PinnedChat.graphql"),
		include_str!("graphql/MessageFields.graphql"),
	);
	const NAME: &'static str = "PinnedChat";

	fn auth(&self) -> Auth {
		Auth::Anonymous
	}

	fn variables(&self) -> Value {
		json!({"channelID": self.channel_id})
	}

	fn output(&self, data: Self::Data) -> Result<Option<PinnedMessage>, ApiError> {
		let incomplete = ApiError::Incomplete(Self::NAME);
		let channel = data.channel.ok_or(ApiError::NotFound(Self::NAME))?;
		let Some(pins) = channel.pinned_chat_messages else {
			return Err(incomplete);
		};
		let Some(edge) = pins.edges.into_iter().next() else {
			return Ok(None);
		};
		let Some(pin) = edge.node else {
			return Err(incomplete);
		};
		let message = pin.pinned_message.ok_or(incomplete)?;
		Ok(Some(PinnedMessage {
			id: pin.id,
			starts_at: pin.starts_at,
			ends_at: pin.ends_at,
			pinned_by: pin.pinned_by,
			message: message.into(),
		}))
	}
}

/// A message and the replies to it, or `None` if Twitch no longer has the message.
///
/// A reply has no replies of its own. Ask for its [`ChatMessage::thread_root`] instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatReplies {
	pub message_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyThread {
	pub root: ChatMessage,
	pub replies: Vec<ChatMessage>,
	/// How many replies there are. `replies` can have fewer.
	pub replies_count: u64,
}

#[derive(Debug, Deserialize)]
pub struct ChatRepliesData {
	message: Option<ThreadFields>,
}

#[derive(Debug, Deserialize)]
struct ThreadFields {
	#[serde(flatten)]
	root: MessageFields,
	replies: Option<ReplyFields>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplyFields {
	nodes: Vec<MessageFields>,
	total_count: u64,
}

impl Operation for ChatReplies {
	type Data = ChatRepliesData;
	type Output = Option<ReplyThread>;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/ChatReplies.graphql"),
		include_str!("graphql/MessageFields.graphql"),
	);
	const NAME: &'static str = "ChatReplies";

	fn auth(&self) -> Auth {
		Auth::Anonymous
	}

	fn variables(&self) -> Value {
		json!({"messageID": self.message_id})
	}

	fn output(&self, data: ChatRepliesData) -> Result<Option<ReplyThread>, ApiError> {
		Ok(data.message.map(|thread| {
			let replies = thread.replies.unwrap_or_default();
			ReplyThread {
				root: thread.root.into(),
				replies: replies.nodes.into_iter().map(ChatMessage::from).collect(),
				replies_count: replies.total_count,
			}
		}))
	}
}
