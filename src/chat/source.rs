//! What chats need from Twitch's GraphQL API.

use std::time::Duration;

use futures_util::future::BoxFuture;
use jiff::Timestamp;
use thiserror::Error;

use super::message::{ChatMessage, Chatter};

/// Loads what IRC doesn't tell about a live chat.
///
/// Its futures run on the thread of the chat, and are dropped when the chat is.
pub trait LiveChatSource: Send + Sync + 'static {
	/// Loads the latest messages of a channel's chat, in any order.
	fn recent_messages(
		&self, channel_id: &str,
	) -> BoxFuture<'static, Result<Vec<ChatMessage>, FetchError>>;

	/// Loads the message that is pinned in a channel's chat.
	fn pinned_message(
		&self, channel_id: &str,
	) -> BoxFuture<'static, Result<Option<PinnedMessage>, FetchError>>;
}

/// Loads the chat that was recorded along with a video.
///
/// Its futures run on the thread of the chat, and are dropped when the viewer seeks or the chat is
/// dropped.
pub trait VodChatSource: Send + Sync + 'static {
	fn comment_page(
		&self, video_id: &str, start: VodPageStart,
	) -> BoxFuture<'static, Result<VodCommentPage, FetchError>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FetchError {
	#[error("Twitch could not be reached")]
	Transient,
	/// Another attempt would fail as well.
	#[error("Twitch doesn't have this")]
	Permanent,
}

/// A message that a moderator pinned above the chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedMessage {
	/// The ID of the pin, not of the message.
	pub id: String,
	pub message: ChatMessage,
	pub pinned_by: Option<Chatter>,
	pub starts_at: Timestamp,
	/// Is `None` if the message stays until a moderator unpins it.
	pub ends_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VodPageStart {
	/// The page with what was written at this position of the video.
	Offset(Duration),
	/// The page after the one that had this [`VodCommentPage::next_cursor`].
	Cursor(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VodCommentPage {
	pub comments: Vec<VodComment>,
	/// Is `None` on the last page.
	pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VodComment {
	/// The position of the video when the message was written.
	pub offset: Duration,
	pub message: ChatMessage,
}
