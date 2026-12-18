use std::fmt::{self, Debug, Formatter};
use std::io;
use std::sync::Arc;
use std::time::Duration;

use super::account::{Channel, ChatAccount};
use super::assets::Providers;
use super::gql_source::TwitchChatSource;
use super::live::LiveChat;
use super::socket::{Dial, dial_tls};
use super::vod::VodChat;
use crate::api::TwitchClient;

/// Opens the app's chats, each of which is closed as it is dropped.
#[derive(Clone)]
pub struct ChatConnector {
	source: TwitchChatSource,
	dial: Dial,
	providers: Providers,
}

impl Debug for ChatConnector {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("ChatConnector").finish_non_exhaustive()
	}
}

impl ChatConnector {
	/// Connects to Twitch's chat and to the providers of other emotes, and loads what only Twitch's
	/// GraphQL API knows with `client`.
	#[must_use]
	pub fn new(client: TwitchClient) -> Self {
		Self {
			source: TwitchChatSource::new(client),
			dial: dial_tls(),
			providers: Providers::online(),
		}
	}

	/// Connects through `dial`, and to no provider of other emotes.
	#[cfg(test)]
	pub(crate) fn with_dial(client: TwitchClient, dial: Dial) -> Self {
		Self {
			source: TwitchChatSource::new(client),
			providers: Providers::local("http://127.0.0.1:0", Arc::clone(&dial)),
			dial,
		}
	}

	/// Where chats load the emotes and badges of providers other than Twitch from.
	#[must_use]
	pub const fn providers(&self) -> &Providers {
		&self.providers
	}

	/// Joins the chat of `channel`, only to read if there is no `account`.
	///
	/// # Errors
	///
	/// Returns an error if the system can't start a thread.
	pub fn join(&self, channel: Channel, account: Option<ChatAccount>) -> io::Result<LiveChat> {
		let source = Arc::new(self.source.clone());
		LiveChat::join(Arc::clone(&self.dial), channel, account, source)
	}

	/// Replays the chat of the video `video_id` from `position`.
	///
	/// # Errors
	///
	/// Returns an error if the system can't start a thread.
	pub fn replay(&self, video_id: String, position: Duration) -> io::Result<VodChat> {
		VodChat::start(video_id, position, Arc::new(self.source.clone()))
	}
}
