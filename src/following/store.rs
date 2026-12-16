use std::collections::HashSet;

use gpui::{Context, Task};
use tokio::sync::oneshot;
use tokio::try_join;

use crate::api::{
	ApiError, FollowedChannel, FollowedLiveUsers, FollowedUsers, Page, Stream, TwitchClient,
};
use crate::ui::{LoadState, StreamChannel};

/// The channels that the signed-in user follows.
#[derive(Debug)]
pub struct FollowingStore {
	client: TwitchClient,
	/// Is `None` while the user is signed out. Dropping it cancels everything that loads for it.
	account: Option<Account>,
}

#[derive(Debug)]
pub(super) struct Account {
	pub state: LoadState,
	/// What loaded last, which stays while it loads again or if that fails.
	pub feed: Option<Feed>,
	loading: Option<Task<()>>,
}

/// The channels that a user follows, as far as they are loaded.
#[derive(Debug)]
pub(super) struct Feed {
	pub live: Vec<StreamChannel>,
	/// Those that are not live, in the order in which the user followed them.
	pub offline: Vec<FollowedChannel>,
	pub rest: Rest,
	/// The ids of the channels in both lists.
	listed: HashSet<String>,
	/// The cursors that Twitch gave. One that comes up again would lead around in circles.
	cursors: HashSet<String>,
}

/// The followed channels that are not loaded yet, from the next page on.
#[derive(Debug)]
pub(super) enum Rest {
	Nothing,
	Waiting(FollowedUsers),
	Loading { _page: Task<()> },
	Failed(FollowedUsers),
}

impl FollowingStore {
	/// The store of a user who is signed out, which loads with `client`.
	#[must_use]
	pub fn new(client: TwitchClient) -> Self {
		Self {
			client,
			account: None,
		}
	}

	#[must_use]
	pub fn is_signed_in(&self) -> bool {
		self.account.is_some()
	}

	/// Loads the channels of the user that the client has just been
	/// [signed in](TwitchClient::sign_in) as, and forgets those of the user before.
	pub fn signed_in(&mut self, cx: &mut Context<Self>) {
		self.account = Some(Account {
			state: LoadState::Loading,
			feed: None,
			loading: None,
		});
		self.refresh(cx).detach();
	}

	/// Forgets the user's channels and cancels what is loading, as the user signs out.
	pub fn signed_out(&mut self, cx: &mut Context<Self>) {
		self.account = None;
		cx.notify();
	}

	/// Loads the channels again. The task ends once they are loaded, failed to load or are not
	/// wanted anymore, and dropping it cancels nothing.
	pub fn refresh(&mut self, cx: &mut Context<Self>) -> Task<()> {
		let Some(account) = &mut self.account else {
			return Task::ready(());
		};
		let client = self.client.clone();
		let (loading, ended) = oneshot::channel::<()>();
		account.state = LoadState::Loading;
		account.loading = Some(cx.spawn(async move |this, cx| {
			let _loading = loading;
			let loaded = try_join!(
				client.all_pages(FollowedLiveUsers::default()),
				client.send(FollowedUsers::default()),
			);
			// A store that is gone has no use for the channels.
			let _ = this.update(cx, |this, cx| this.refreshed(loaded, cx));
		}));
		cx.notify();
		cx.spawn(async move |_, _| {
			// The sender is only ever dropped, at the end of the load or with its task.
			let _ = ended.await;
		})
	}

	/// Loads the next page of the channels that are not live, if one waits or failed to load.
	pub(super) fn load_more(&mut self, cx: &mut Context<Self>) {
		let Self { client, account } = self;
		let Some(feed) = account.as_mut().and_then(|account| account.feed.as_mut()) else {
			return;
		};
		let (Rest::Waiting(page) | Rest::Failed(page)) = &feed.rest else {
			return;
		};
		let page = page.clone();
		let client = client.clone();
		feed.rest = Rest::Loading {
			_page: cx.spawn(async move |this, cx| {
				let loaded = client.send(page.clone()).await;
				// A store that is gone has no use for the channels.
				let _ = this.update(cx, |this, cx| this.loaded_more(page, loaded, cx));
			}),
		};
		cx.notify();
	}

	pub(super) fn account(&self) -> Option<&Account> {
		self.account.as_ref()
	}

	fn refreshed(
		&mut self, loaded: Result<(Vec<Stream>, Page<FollowedChannel>), ApiError>,
		cx: &mut Context<Self>,
	) {
		match loaded {
			Ok((live, followed)) => {
				if let Some(account) = &mut self.account {
					account.state = LoadState::Loaded;
					account.feed = Some(Feed::new(&live, followed));
				}
			}
			Err(error) => self.failed(&error, |account| {
				let message = "Couldn't load the channels you follow.";
				account.state = LoadState::Failed(message.into());
			}),
		}
		cx.notify();
	}

	fn loaded_more(
		&mut self, asked: FollowedUsers, loaded: Result<Page<FollowedChannel>, ApiError>,
		cx: &mut Context<Self>,
	) {
		match loaded {
			Ok(page) => {
				let account = self.account.as_mut();
				if let Some(feed) = account.and_then(|account| account.feed.as_mut()) {
					feed.append(asked, page);
				}
			}
			Err(error) => self.failed(&error, |account| {
				if let Some(feed) = &mut account.feed {
					feed.rest = Rest::Failed(asked);
				}
			}),
		}
		cx.notify();
	}

	/// Signs the user out if `error` says that the client has, and has `show` show it otherwise.
	fn failed(&mut self, error: &ApiError, show: impl FnOnce(&mut Account)) {
		if let ApiError::SessionEnded | ApiError::SignedOut(_) = error {
			self.account = None;
		} else if let Some(account) = &mut self.account {
			log::warn!("loading the followed channels failed: {error}");
			show(account);
		}
	}
}

impl Feed {
	fn new(live: &[Stream], followed: Page<FollowedChannel>) -> Self {
		let mut feed = Self {
			listed: (live.iter())
				.map(|stream| stream.broadcaster.id.clone())
				.collect(),
			live: live.iter().map(StreamChannel::from).collect(),
			offline: Vec::new(),
			rest: Rest::Nothing,
			cursors: HashSet::new(),
		};
		feed.append(FollowedUsers::default(), followed);
		feed
	}

	/// Adds the channels that `page`, the answer to `asked`, has and the feed has not.
	fn append(&mut self, asked: FollowedUsers, page: Page<FollowedChannel>) {
		let listed = &mut self.listed;
		let channels = page.items.into_iter();
		(self.offline).extend(channels.filter(|channel| listed.insert(channel.user.id.clone())));
		self.rest = if page.has_next_page {
			let cursor = page.next_cursor;
			match cursor.filter(|cursor| self.cursors.insert(cursor.clone())) {
				None => Rest::Failed(asked),
				cursor => Rest::Waiting(FollowedUsers { cursor }),
			}
		} else {
			Rest::Nothing
		};
	}
}
