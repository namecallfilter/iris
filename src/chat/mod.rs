//! Twitch's chat: live over IRC, and recorded along with a video.
//!
//! [`LiveChat`] and [`VodChat`] each run on a thread of their own and publish their state through a
//! [`watch`](tokio::sync::watch) channel, which any executor can await. Dropping one closes its
//! connections and cancels what it loads, so switching channels or signing out is dropping the old
//! chat and starting another.
//!
//! What only Twitch's GraphQL API knows comes from a [`LiveChatSource`] or [`VodChatSource`], which
//! [`TwitchChatSource`] is both of. A [`ChatConnector`] opens the chats, and a [`ChatPanel`] shows
//! either.

mod account;
mod assets;
mod backoff;
mod connector;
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
pub(crate) mod mock_twitch;

pub use account::{AccessToken, Channel, ChatAccount, InvalidAccount, InvalidChannel};
pub use assets::{AssetInfo, AssetKind, ChatAssetStore, Providers};
pub use connector::ChatConnector;
pub use gql_source::TwitchChatSource;
pub use history::ChatHistory;
pub use live::{AccountStatus, LiveChat, LiveChatState, Raid, RaidPhase, RoomModes, SendError};
pub use message::{
	Badge, CalloutLink, ChatMessage, Chatter, InlineMedia, KnownChatter, Media, MessageBody,
	MessageKind, Moderation, ModerationAction, ModerationEvent, ModerationTarget, NoticeKind,
	PrivateNotice, Reply, Sender, UserNotice, parse_color,
};
pub use source::{
	FetchError, LiveChatSource, PinnedMessage, VodChatSource, VodComment, VodCommentPage,
	VodPageStart,
};
#[cfg(test)]
pub(crate) use ui::tests::room as test_room;
pub use ui::{AssetSheet, ChatLook, ChatPanel, ChatVideo, StatusChip, Timeline, lone_name};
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
