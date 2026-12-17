use std::collections::HashMap;
use std::fmt;

use gpui::{Context, EventEmitter, Task};

use crate::api::{ApiError, BlockUser, TwitchClient, User};
use crate::chat::{ChatMessage, Reply};

/// The users that the signed-in user has blocked since the app started.
///
/// A user is in it as soon as [`Self::block`] is called, and no longer once it emits a
/// [`BlockFailed`] for them. It doesn't know whom the user blocked before.
pub struct BlockedUsersSet {
	client: TwitchClient,
	/// What blocks each user on Twitch, by the user's ID, which stays once it is done.
	requests: HashMap<String, Task<()>>,
}

/// Twitch did not block a user, so their messages are to be shown again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockFailed {
	pub user: User,
	/// Whether it failed because the user of the app is not signed in.
	pub needs_login: bool,
}

impl EventEmitter<BlockFailed> for BlockedUsersSet {}

impl fmt::Debug for BlockedUsersSet {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("BlockedUsersSet").finish_non_exhaustive()
	}
}

impl BlockedUsersSet {
	/// A set without users, which blocks them with `client`.
	#[must_use]
	pub fn new(client: TwitchClient) -> Self {
		Self {
			client,
			requests: HashMap::new(),
		}
	}

	#[must_use]
	pub fn is_blocked(&self, user_id: &str) -> bool {
		self.requests.contains_key(user_id)
	}

	/// Whether a blocked user sent `message`.
	#[must_use]
	pub fn hides(&self, message: &ChatMessage) -> bool {
		let sender = message.sender.as_ref();
		sender.is_some_and(|sender| self.is_blocked(&sender.chatter.id))
	}

	/// Whether a blocked user sent the message that `reply` quotes, so that the quote is not to be
	/// shown although the reply is.
	#[must_use]
	pub fn hides_parent(&self, reply: &Reply) -> bool {
		let parent = reply.parent_sender.as_ref();
		parent.is_some_and(|parent| self.is_blocked(&parent.id))
	}

	/// Blocks `user` here at once and on Twitch as soon as it answers.
	pub fn block(&mut self, user: User, cx: &mut Context<Self>) {
		if self.is_blocked(&user.id) {
			return;
		}
		let client = self.client.clone();
		let user_id = user.id.clone();
		let request = cx.spawn(async move |this, cx| {
			let user_id = user.id.clone();
			if let Err(error) = client.send(BlockUser { user_id }).await {
				// A set that is gone hides nobody.
				let _ = this.update(cx, |this, cx| this.failed(user, &error, cx));
			}
		});
		self.requests.insert(user_id, request);
		cx.notify();
	}

	/// Empties the set and aborts its requests, as another user signs in or the user signs out.
	pub fn forget(&mut self, cx: &mut Context<Self>) {
		self.requests.clear();
		cx.notify();
	}

	fn failed(&mut self, user: User, error: &ApiError, cx: &mut Context<Self>) {
		let needs_login = matches!(error, ApiError::SignedOut(_) | ApiError::SessionEnded);
		if !needs_login {
			log::warn!("blocking a user failed: {error}");
		}
		self.requests.remove(&user.id);
		cx.emit(BlockFailed { user, needs_login });
		cx.notify();
	}
}
