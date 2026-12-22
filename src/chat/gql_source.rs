//! Chats' view of Twitch's GraphQL API.

use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use jiff::Timestamp;

use super::message::{
	Badge, ChatMessage, Chatter, Media, MessageBody, MessageKind, Moderation, ModerationAction,
	Reply, Sender, parse_color,
};
use super::source::{
	FetchError, LiveChatSource, PinnedMessage, VodChatSource, VodComment, VodCommentPage,
	VodPageStart,
};
use crate::api::{self, ApiError, TwitchClient};

/// Loads what chats need with the session of a [`TwitchClient`].
#[derive(Debug, Clone)]
pub struct TwitchChatSource(TwitchClient);

impl TwitchChatSource {
	#[must_use]
	pub const fn new(client: TwitchClient) -> Self {
		Self(client)
	}
}

impl LiveChatSource for TwitchChatSource {
	fn recent_messages(
		&self, channel_id: &str,
	) -> BoxFuture<'static, Result<Vec<ChatMessage>, FetchError>> {
		let client = self.0.clone();
		let channel_id = channel_id.to_owned();
		async move {
			let messages = client.send(api::RecentChat { channel_id }).await?;
			Ok(messages.into_iter().map(ChatMessage::from).collect())
		}
		.boxed()
	}

	fn pinned_message(
		&self, channel_id: &str,
	) -> BoxFuture<'static, Result<Option<PinnedMessage>, FetchError>> {
		let client = self.0.clone();
		let channel_id = channel_id.to_owned();
		async move {
			let pin = client.send(api::PinnedChat { channel_id }).await?;
			Ok(pin.map(PinnedMessage::from))
		}
		.boxed()
	}
}

impl VodChatSource for TwitchChatSource {
	fn comment_page(
		&self, video_id: &str, start: VodPageStart,
	) -> BoxFuture<'static, Result<VodCommentPage, FetchError>> {
		let client = self.0.clone();
		let video_id = video_id.to_owned();
		let position = match start {
			VodPageStart::Offset(offset) => api::VodPosition::Seconds(offset.as_secs()),
			VodPageStart::Cursor(cursor) => api::VodPosition::Cursor(cursor),
		};
		async move {
			let page = client.send(api::VodChat { video_id, position }).await?;
			Ok(VodCommentPage {
				comments: page.items.into_iter().map(VodComment::from).collect(),
				next_cursor: page.next_cursor,
			})
		}
		.boxed()
	}
}

impl From<ApiError> for FetchError {
	fn from(error: ApiError) -> Self {
		if error.is_transient() {
			Self::Transient
		} else {
			Self::Permanent
		}
	}
}

impl From<api::ChatMessage> for ChatMessage {
	fn from(message: api::ChatMessage) -> Self {
		let thread_root = message.thread_root;
		Self {
			sender: message.sender.map(|sender| {
				into_sender(
					sender,
					message.sender_color.as_deref(),
					message.sender_badges,
				)
			}),
			body: (&message.content).into(),
			reply: message
				.parent
				.map(|parent| into_reply(parent, thread_root.as_ref())),
			source_channel_id: message.source_channel_id,
			moderation: message.deleted_at.map(|at| Moderation {
				action: ModerationAction::Delete,
				at,
			}),
			..Self::new(message.id, message.sent_at, MessageKind::Text)
		}
	}
}

impl From<api::PinnedMessage> for PinnedMessage {
	fn from(pin: api::PinnedMessage) -> Self {
		Self {
			id: pin.id,
			message: pin.message.into(),
			pinned_by: pin.pinned_by.map(Chatter::from),
			starts_at: pin.starts_at,
			ends_at: pin.ends_at,
		}
	}
}

impl From<api::VodComment> for VodComment {
	fn from(comment: api::VodComment) -> Self {
		let fragments = comment.fragments.iter().map(|fragment| {
			let emote = fragment.emote_id.clone().map(|id| Media::Emote { id });
			(fragment.text.as_str(), emote)
		});
		let sent_at = comment.sent_at.unwrap_or_else(Timestamp::now);
		Self {
			offset: Duration::from_secs(comment.offset_seconds),
			message: ChatMessage {
				sender: comment.sender.map(|sender| {
					into_sender(
						sender,
						comment.sender_color.as_deref(),
						comment.sender_badges,
					)
				}),
				body: MessageBody::from_fragments(fragments),
				..ChatMessage::new(comment.id, sent_at, MessageKind::Text)
			},
		}
	}
}

impl From<api::ChatSender> for Chatter {
	fn from(sender: api::ChatSender) -> Self {
		Self {
			id: sender.id,
			login: sender.login,
			display_name: sender.display_name,
		}
	}
}

impl From<api::BadgeKey> for Badge {
	fn from(key: api::BadgeKey) -> Self {
		Self {
			set_id: key.set_id,
			version: key.version,
		}
	}
}

impl From<&api::MessageContent> for MessageBody {
	fn from(content: &api::MessageContent) -> Self {
		let fragments = content.fragments.iter().map(|fragment| {
			let media = match &fragment.media {
				Some(api::ChatMedia::Emote { id }) => Some(Media::Emote { id: id.clone() }),
				Some(api::ChatMedia::Gif { id, url }) if url.starts_with("https://") => {
					let (id, url) = (id.clone(), url.clone());
					Some(Media::Gif { id, url })
				}
				Some(api::ChatMedia::Gif { .. } | api::ChatMedia::Other) | None => None,
			};
			(fragment.text.as_str(), media)
		});
		let body = Self::from_fragments(fragments);
		if body.text() == content.text {
			body
		} else {
			Self::new(content.text.clone(), Vec::new())
		}
	}
}

fn into_sender(sender: api::ChatSender, color: Option<&str>, badges: Vec<api::BadgeKey>) -> Sender {
	Sender {
		chatter: sender.into(),
		color: color.and_then(parse_color),
		badges: badges.into_iter().map(Badge::from).collect(),
	}
}

/// Takes `parent` for the start of the thread if Twitch doesn't name another message.
fn into_reply(parent: api::ParentMessage, thread_root: Option<&api::ThreadRoot>) -> Reply {
	let (thread_id, thread_sender) = match thread_root {
		Some(root) => (&root.id, &root.sender),
		None => (&parent.id, &parent.sender),
	};
	let thread_id = thread_id.clone();
	let thread_login = thread_sender.as_ref().map(|sender| sender.login.clone());
	Reply {
		parent_id: parent.id,
		parent_sender: parent.sender.map(Chatter::from),
		parent_body: (&parent.content).into(),
		is_parent_moderated: parent.deleted_at.is_some(),
		thread_id,
		thread_login,
	}
}

#[cfg(test)]
mod tests;
