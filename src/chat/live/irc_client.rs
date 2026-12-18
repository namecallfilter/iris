//! The connection to a channel's chat, and what is sent over it.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, OptionFuture};
use jiff::Timestamp;
use thiserror::Error;
use tokio::select;
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::{Instant, sleep, sleep_until, timeout};
use uuid::Uuid;

use super::super::ChatStatus;
use super::super::account::{Channel, ChatAccount};
use super::super::backoff::Backoff;
use super::super::message::{
	ChatMessage, Chatter, MessageBody, MessageKind, PrivateNotice, Reply, Sender,
};
use super::super::socket::{ConnectionLost, Dial, Endpoint, Socket};
use super::super::source::LiveChatSource;
use super::irc_event::{IrcEvent, UserState};
use super::irc_line::IrcLine;
use super::state::{AccountStatus, LiveChatState, Standing};

const JOIN_LIMIT: Duration = Duration::from_secs(15);
const CONFIRM_LIMIT: Duration = Duration::from_secs(10);
const BACKFILL_LIMIT: Duration = Duration::from_secs(20);
/// How long the server can be silent before it has to show that it is still there.
const SILENCE_LIMIT: Duration = Duration::from_secs(30);
const PONG_LIMIT: Duration = Duration::from_secs(10);

/// Why a message wasn't sent.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SendError {
	#[error("sign in to Twitch to send messages")]
	SignedOut,
	#[error("the chat is not connected")]
	NotConnected,
	#[error("a message is a single line of 1 to 500 characters")]
	InvalidText,
	#[error("this can't be replied to")]
	InvalidReply,
	/// `id` is Twitch's name for the reason, such as `msg_slowmode`.
	#[error("Twitch refused the message: {text}")]
	Refused { id: String, text: String },
	#[error("Twitch didn't confirm that it received the message")]
	Unconfirmed,
}

pub struct Outgoing {
	pub text: String,
	pub reply_to: Option<Arc<ChatMessage>>,
	pub result: oneshot::Sender<Result<(), SendError>>,
}

impl Outgoing {
	fn finish(self, result: Result<(), SendError>) {
		// Nobody has to wait for the result.
		let _ = self.result.send(result);
	}
}

pub struct IrcClient<'a> {
	pub dial: &'a Dial,
	pub channel: &'a Channel,
	/// Is `None` once Twitch has refused the token.
	pub account: Option<&'a ChatAccount>,
	pub source: &'a dyn LiveChatSource,
	pub state: &'a watch::Sender<LiveChatState>,
	pub outbox: mpsc::Receiver<Outgoing>,
	/// Has the client connect anew at once.
	pub reconnect: &'a Notify,
}

/// Why the client is no longer connected.
enum Ending {
	Lost,
	LoginRefused,
	Suspended,
	/// The user asked to connect anew.
	Asked,
}

impl From<ConnectionLost> for Ending {
	fn from(_: ConnectionLost) -> Self {
		Self::Lost
	}
}

impl IrcClient<'_> {
	/// Stays connected for as long as it is polled, unless Twitch has closed the chat for good.
	pub async fn run(mut self) {
		let mut backoff = Backoff::default();
		loop {
			let opening = Socket::open(self.dial, Endpoint::Irc);
			let ending = match refusing(&mut self.outbox, opening).await {
				Ok(socket) => {
					let connection = Connection::new(&mut self, socket, &mut backoff);
					let Err(ending) = connection.run().await;
					ending
				}
				Err(lost) => lost.into(),
			};
			match ending {
				Ending::LoginRefused if self.account.take().is_some() => {
					self.state.send_modify(|state| {
						state.status = ChatStatus::Reconnecting;
						state.account = AccountStatus::Refused;
					});
				}
				Ending::LoginRefused | Ending::Lost => {
					set_status(self.state, ChatStatus::Reconnecting);
					let (delay, asked) = (sleep(backoff.next_delay()), self.reconnect.notified());
					let waiting = async {
						select! {
							() = delay => {}
							() = asked => {}
						}
					};
					refusing(&mut self.outbox, waiting).await;
				}
				Ending::Asked => set_status(self.state, ChatStatus::Reconnecting),
				Ending::Suspended => {
					self.state.send_modify(|state| {
						state.status = ChatStatus::Unavailable;
						state.pin = None;
						state.raid = None;
					});
					return;
				}
			}
		}
	}
}

fn set_status(state: &watch::Sender<LiveChatState>, status: ChatStatus) {
	state.send_if_modified(|state| {
		let is_new = state.status != status;
		state.status = status;
		is_new
	});
}

/// Runs `work`, and refuses all messages until it is done.
async fn refusing<T>(outbox: &mut mpsc::Receiver<Outgoing>, work: impl Future<Output = T>) -> T {
	tokio::pin!(work);
	loop {
		select! {
			output = &mut work => return output,
			Some(message) = outbox.recv() => message.finish(Err(SendError::NotConnected)),
		}
	}
}

struct Connection<'a> {
	socket: Socket,
	channel: &'a Channel,
	account: Option<&'a ChatAccount>,
	source: &'a dyn LiveChatSource,
	state: &'a watch::Sender<LiveChatState>,
	outbox: &'a mut mpsc::Receiver<Outgoing>,
	reconnect: &'a Notify,
	backoff: &'a mut Backoff,
	is_joined: bool,
	user: UserState,
	/// The message that Twitch has yet to confirm. The others wait in the outbox.
	unconfirmed: Option<Outgoing>,
	confirm_deadline: Instant,
	backfill: Option<BoxFuture<'static, Option<Vec<ChatMessage>>>>,
	is_pinged: bool,
	silence_deadline: Instant,
}

impl<'a> Connection<'a> {
	fn new<'c: 'a>(
		client: &'a mut IrcClient<'c>, socket: Socket, backoff: &'a mut Backoff,
	) -> Self {
		let now = Instant::now();
		Self {
			socket,
			channel: client.channel,
			account: client.account,
			source: client.source,
			state: client.state,
			outbox: &mut client.outbox,
			reconnect: client.reconnect,
			backoff,
			is_joined: false,
			user: UserState::default(),
			unconfirmed: None,
			confirm_deadline: now,
			backfill: None,
			is_pinged: false,
			silence_deadline: now + SILENCE_LIMIT,
		}
	}

	/// Joins the channel and stays until something goes wrong.
	///
	/// Dropping what is unconfirmed then tells its sender so.
	async fn run(mut self) -> Result<Infallible, Ending> {
		self.log_in().await?;
		let join_deadline = Instant::now() + JOIN_LIMIT;
		loop {
			select! {
				text = self.socket.next() => {
					self.is_pinged = false;
					self.silence_deadline = Instant::now() + SILENCE_LIMIT;
					let text = text?;
					for line in text.split("\r\n").filter_map(IrcLine::parse) {
						let login = &self.channel.login;
						if let Some(event) = IrcEvent::decode(line, login, Timestamp::now()) {
							self.handle(event).await?;
						}
					}
				}
				Some(message) = self.outbox.recv(), if self.unconfirmed.is_none() => {
					self.send(message).await?;
				}
				Some(messages) = OptionFuture::from(self.backfill.as_mut()) => {
					self.backfill = None;
					if let Some(messages) = messages {
						self.state.send_modify(|state| state.history.backfill(messages));
					}
				}
				() = sleep_until(self.silence_deadline) => {
					if self.is_pinged {
						return Err(Ending::Lost);
					}
					self.is_pinged = true;
					self.silence_deadline = Instant::now() + PONG_LIMIT;
					self.send_line("PING :iris".to_owned()).await?;
				}
				() = sleep_until(join_deadline), if !self.is_joined => return Err(Ending::Lost),
				() = self.reconnect.notified() => return Err(Ending::Asked),
				() = sleep_until(self.confirm_deadline), if self.unconfirmed.is_some() => {
					return Err(Ending::Lost);
				}
			}
		}
	}

	async fn send_line(&mut self, line: String) -> Result<(), ConnectionLost> {
		self.socket.send(line + "\r\n").await
	}

	async fn log_in(&mut self) -> Result<(), ConnectionLost> {
		let capabilities = "CAP REQ :twitch.tv/tags twitch.tv/commands twitch.tv/membership";
		self.send_line(capabilities.to_owned()).await?;
		let nick = match self.account {
			Some(account) => {
				let password = format!("PASS oauth:{}", account.token.expose());
				self.send_line(password).await?;
				account.login.clone()
			}
			None => format!("justinfan{}", Uuid::new_v4().as_u128() % 900_000 + 100_000),
		};
		self.send_line(format!("NICK {nick}")).await?;
		self.send_line(format!("JOIN #{}", self.channel.login))
			.await
	}

	async fn handle(&mut self, event: IrcEvent<'_>) -> Result<(), Ending> {
		match event {
			IrcEvent::Ping(text) => self.send_line(format!("PONG :{text}")).await?,
			IrcEvent::Reconnect => return Err(Ending::Lost),
			IrcEvent::LoginRefused => return Err(Ending::LoginRefused),
			IrcEvent::Joined => self.joined(),
			IrcEvent::RoomState(line) => {
				self.state.send_modify(|state| state.modes.update(&line));
				self.joined();
			}
			IrcEvent::UserState(user) => {
				let standing = Standing::of(&user.badges);
				self.state.send_if_modified(|state| {
					let is_new = state.standing != standing;
					state.standing = standing;
					is_new
				});
				self.user = user;
				self.confirm();
			}
			IrcEvent::Message(message) => {
				self.state.send_if_modified(|state| state.receive(*message));
			}
			IrcEvent::Moderation(event) => {
				self.state
					.send_modify(|state| state.history.moderate(event));
			}
			IrcEvent::Notice { id, text } => self.notice(id.unwrap_or_default(), text)?,
		}
		Ok(())
	}

	fn joined(&mut self) {
		if self.is_joined {
			return;
		}
		self.is_joined = true;
		self.backoff.reset();
		set_status(self.state, ChatStatus::Connected);
		// Also brings what was written while the chat was interrupted.
		let loading = self.source.recent_messages(&self.channel.id);
		let loading = timeout(BACKFILL_LIMIT, loading).map(|loaded| loaded.ok()?.ok());
		self.backfill = Some(loading.boxed());
	}

	async fn send(&mut self, message: Outgoing) -> Result<(), ConnectionLost> {
		if self.account.is_none() {
			message.finish(Err(SendError::SignedOut));
			return Ok(());
		}
		if !self.is_joined {
			message.finish(Err(SendError::NotConnected));
			return Ok(());
		}
		let reply = match &message.reply_to {
			Some(parent) => format!("@reply-parent-msg-id={} ", parent.id),
			None => String::new(),
		};
		let line = format!("{reply}PRIVMSG #{} :{}", self.channel.login, message.text);
		self.unconfirmed = Some(message);
		self.confirm_deadline = Instant::now() + CONFIRM_LIMIT;
		self.send_line(line).await
	}

	/// Shows the message that was sent, because Twitch doesn't send it back.
	fn confirm(&mut self) {
		let Some(account) = self.account else {
			return;
		};
		let Some(id) = self.user.message_id.take() else {
			return;
		};
		let Some(sent) = self.unconfirmed.take() else {
			return;
		};
		let (kind, text) = match sent.text.strip_prefix("/me ") {
			Some(action) => (MessageKind::Action, action),
			None => (MessageKind::Text, sent.text.as_str()),
		};
		let message = ChatMessage {
			sender: Some(Sender {
				chatter: Chatter {
					id: account.user_id.clone(),
					login: account.login.clone(),
					display_name: account.display_name.clone(),
				},
				color: self.user.color,
				badges: self.user.badges.clone(),
			}),
			body: MessageBody::new(text.to_owned(), Vec::new()),
			reply: sent.reply_to.as_deref().map(Reply::to),
			..ChatMessage::new(id, Timestamp::now(), kind)
		};
		self.state.send_if_modified(|state| state.receive(message));
		sent.finish(Ok(()));
	}

	fn notice(&mut self, id: String, text: &str) -> Result<(), Ending> {
		let is_refusal = id.starts_with("msg_") || id == "unrecognized_cmd";
		let is_suspended = id == "msg_channel_suspended";
		let text = text.to_owned();
		if let Some(refused) = self.unconfirmed.take_if(|_| is_refusal) {
			refused.finish(Err(SendError::Refused { id, text }));
		} else {
			// The reason why the channel can't be joined comes again with every attempt.
			let id = if self.is_joined {
				format!("notice-{}", Uuid::new_v4())
			} else {
				format!("notice-{id}")
			};
			let kind = MessageKind::Private(PrivateNotice::Server { text });
			let message = ChatMessage::new(id, Timestamp::now(), kind);
			self.state.send_if_modified(|state| state.receive(message));
		}
		if is_suspended {
			Err(Ending::Suspended)
		} else {
			Ok(())
		}
	}
}
