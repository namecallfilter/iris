//! The chat of a channel that is live, or could be.

mod hermes;
mod highlights;
mod irc_client;
mod irc_event;
mod irc_line;
mod private_notices;
mod state;

use std::fmt::{self, Debug, Formatter};
use std::io;
use std::sync::Arc;

pub use irc_client::SendError;
use irc_client::{IrcClient, Outgoing};
pub use state::{AccountStatus, LiveChatState, Raid, RaidPhase, RoomModes, Standing};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::{join, select};

use super::account::{Channel, ChatAccount};
use super::message::{ChatMessage, MessageKind};
use super::socket::Dial;
use super::source::LiveChatSource;
use super::worker::{self, StopOnDrop};

const MAX_MESSAGE_CHARACTERS: usize = 500;
/// How many messages can wait for the confirmation of an earlier one.
const OUTBOX_CAPACITY: usize = 8;

/// The chat of a channel, which reconnects by itself.
///
/// Dropping it closes its connections and cancels what it loads.
#[must_use = "dropping the chat leaves it"]
pub struct LiveChat {
	state: watch::Receiver<LiveChatState>,
	outbox: mpsc::Sender<Outgoing>,
	reconnect: Arc<Notify>,
	_worker: StopOnDrop,
}

impl Debug for LiveChat {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("LiveChat").finish_non_exhaustive()
	}
}

impl LiveChat {
	pub(super) fn join(
		dial: Dial, channel: Channel, account: Option<ChatAccount>, source: Arc<dyn LiveChatSource>,
	) -> io::Result<Self> {
		let (chat, work) = Self::prepare(dial, channel, account, source);
		worker::spawn("live-chat", work)?;
		Ok(chat)
	}

	/// Returns a chat that is up to date for as long as the returned future is polled.
	pub(super) fn prepare(
		dial: Dial, channel: Channel, account: Option<ChatAccount>, source: Arc<dyn LiveChatSource>,
	) -> (Self, impl Future<Output = ()> + Send + 'static) {
		let status = match account {
			Some(_) => AccountStatus::SignedIn,
			None => AccountStatus::SignedOut,
		};
		let (state_sender, state) = watch::channel(LiveChatState::new(status));
		let (outbox, outgoing) = mpsc::channel(OUTBOX_CAPACITY);
		let reconnect = Arc::new(Notify::new());
		let asked = Arc::clone(&reconnect);
		let (worker, work) = worker::stoppable(async move {
			let state = &state_sender;
			let client = IrcClient {
				dial: &dial,
				channel: &channel,
				account: account.as_ref(),
				source: &*source,
				state,
				outbox: outgoing,
				reconnect: &asked,
			};
			let private_notices = async {
				if let Some(account) = &account {
					private_notices::follow(&dial, &channel, account, state).await;
				}
			};
			let others = async {
				join!(
					highlights::follow(&dial, &channel, &*source, state),
					highlights::expire(state),
					private_notices,
				)
			};
			select! {
				() = client.run() => {}
				_ = others => {}
			}
		});
		let chat = Self {
			state,
			outbox,
			reconnect,
			_worker: worker,
		};
		(chat, work)
	}

	/// Returns the state as it changes, until the chat is dropped or [`ChatStatus::Unavailable`].
	/// The chat waits while the state is borrowed, so that should be brief.
	///
	/// [`ChatStatus::Unavailable`]: super::ChatStatus::Unavailable
	#[must_use]
	pub fn state(&self) -> watch::Receiver<LiveChatState> {
		self.state.clone()
	}

	/// Connects to the chat anew at once, also if it waits to try again after a failure. A chat
	/// that is [`ChatStatus::Unavailable`] stays so.
	///
	/// [`ChatStatus::Unavailable`]: super::ChatStatus::Unavailable
	pub fn reconnect(&self) {
		self.reconnect.notify_one();
	}

	/// Sends a message, and waits until Twitch confirms it. It is in the history then.
	///
	/// # Errors
	///
	/// Returns an error if the message can't be sent, or if Twitch refuses or doesn't confirm it.
	pub fn send(
		&self, text: &str, reply_to: Option<Arc<ChatMessage>>,
	) -> impl Future<Output = Result<(), SendError>> + Send + use<> {
		let outbox = self.outbox.clone();
		let text = text.trim().to_owned();
		async move {
			let is_line = !text.is_empty() && !text.chars().any(char::is_control);
			if !is_line || text.chars().count() > MAX_MESSAGE_CHARACTERS {
				return Err(SendError::InvalidText);
			}
			if !reply_to.as_deref().is_none_or(can_be_replied_to) {
				return Err(SendError::InvalidReply);
			}
			let (sender, result) = oneshot::channel();
			let message = Outgoing {
				text,
				reply_to,
				result: sender,
			};
			let queued = outbox.send(message).await;
			queued.map_err(|_| SendError::NotConnected)?;
			result.await.unwrap_or(Err(SendError::Unconfirmed))
		}
	}
}

pub(super) fn can_be_replied_to(message: &ChatMessage) -> bool {
	let is_local = matches!(
		message.kind,
		MessageKind::Private(_) | MessageKind::Moderation(_)
	);
	let is_id = |id: &str| {
		id.bytes()
			.all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
	};
	!is_local && message.moderation.is_none() && !message.id.is_empty() && is_id(&message.id)
}

#[cfg(test)]
mod tests;
