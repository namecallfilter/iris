//! Twitch's chat: live over IRC, and recorded along with a video.
//!
//! [`LiveChat`] and [`VodChat`] each run on a thread of their own and publish their state through a
//! [`watch`](tokio::sync::watch) channel, which any executor can await. Dropping one closes its
//! connections and cancels what it loads, so switching channels or signing out is dropping the old
//! chat and starting another.
//!
//! What only Twitch's GraphQL API knows comes from a [`LiveChatSource`] or [`VodChatSource`], which
//! [`TwitchChatSource`] is both of. A [`ChatPanel`] shows either chat.

mod account;
mod assets;
mod backoff;
mod gql_source;
mod history;
mod live;
mod message;
mod socket;
mod source;
mod ui;
mod vod;
mod worker;

#[cfg(test)]
mod mock_twitch;

pub use account::{AccessToken, Channel, ChatAccount, InvalidAccount, InvalidChannel};
pub use assets::ChatAssetStore;
pub use gql_source::TwitchChatSource;
pub use history::ChatHistory;
pub use live::{AccountStatus, LiveChat, LiveChatState, Raid, RaidPhase, RoomModes, SendError};
pub use message::{
	Badge, CalloutLink, ChatMessage, Chatter, InlineMedia, Media, MessageBody, MessageKind,
	Moderation, ModerationAction, ModerationEvent, ModerationTarget, NoticeKind, PrivateNotice,
	Reply, Sender, UserNotice, parse_color,
};
pub use source::{
	FetchError, LiveChatSource, PinnedMessage, VodChatSource, VodComment, VodCommentPage,
	VodPageStart,
};
pub use ui::ChatPanel;
pub use vod::{VodChat, VodChatState};

/// How a chat gets on with Twitch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChatStatus {
	#[default]
	Connecting,
	Connected,
	/// The chat was interrupted, and tries again on its own.
	Reconnecting,
	/// Twitch has no chat here, so there are no further attempts.
	Unavailable,
}
