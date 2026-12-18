use std::collections::HashSet;

use gpui::{Context, Entity, Task};
use tokio::sync::oneshot;
use tokio::try_join;

use crate::api::{
	self, ApiError, FollowedChannel, FollowedLiveUsers, FollowedUsers, Operation, Page, Stream,
	TopStreams, TwitchClient, User,
};
use crate::settings::PreferencesStore;
use crate::ui::{LoadState, StreamChannel, StreamSort};

/// What the Following tab shows: the channels that the signed-in user follows, or the channels that
/// are live on Twitch while nobody is signed in.
#[derive(Debug)]
pub struct FollowingStore {
	client: TwitchClient,
	preferences: Entity<PreferencesStore>,
	/// The order of the live channels.
	sort: StreamSort,
	state: LoadState,
	/// The load of the first page. Dropping it cancels it.
	loading: Option<Task<()>>,
	/// Dropping it cancels the pages that load for it.
	shown: Shown,
}

/// Whose channels the store has, and those that have loaded.
#[derive(Debug)]
pub(super) enum Shown {
	/// Nobody is signed in, so the store has the channels that are live on Twitch.
	LiveChannels(Option<Paged<TopStreams>>),
	/// The channels that `user` follows.
	Following { user: User, feed: Option<Followed> },
}

/// The channels that a user follows, as far as they are loaded.
#[derive(Debug)]
pub(super) struct Followed {
	/// Those that are live, in the order that Twitch finds the most relevant.
	relevant: Vec<StreamChannel>,
	/// Those that are live, in the store's order.
	pub live: Vec<StreamChannel>,
	/// Those that are not live, in the order in which the user followed them.
	pub offline: Paged<FollowedUsers>,
}

/// A list on Twitch that comes in pages, as far as it is loaded.
#[derive(Debug)]
pub(super) struct Paged<O: PageOf> {
	pub items: Vec<O::Item>,
	pub rest: Rest<O>,
	/// The keys of the items, and of those that the list leaves out.
	listed: HashSet<String>,
	/// The cursors that Twitch gave. One that comes up again would lead around in circles.
	cursors: HashSet<String>,
}

/// The items of a [`Paged`] list that are not loaded yet, from the next page on.
#[derive(Debug)]
pub(super) enum Rest<O> {
	Nothing,
	Waiting(O),
	Loading { _page: Task<()> },
	Failed(O),
}

/// The request for a page of a [`Paged`] list.
pub(super) trait PageOf: Operation<Output = Page<Self::Entry>> + Clone {
	/// What Twitch lists.
	type Entry;
	/// What the store keeps of an entry.
	type Item;

	fn item(entry: Self::Entry) -> Self::Item;

	/// What tells `item` apart from the others.
	fn key(item: &Self::Item) -> &str;

	/// The request for the page that `cursor` leads to.
	fn after(&self, cursor: String) -> Self;

	/// The list in `shown` that the request is for, if it is there.
	fn paged(shown: &mut Shown) -> Option<&mut Paged<Self>>;
}

impl FollowingStore {
	/// The store of `account`, or of nobody, who the client is signed in as, which starts to load
	/// the live channels in the order that `preferences` has and keeps the one that the user
	/// chooses there.
	pub fn new(
		client: TwitchClient, account: Option<User>, preferences: Entity<PreferencesStore>,
		cx: &mut Context<Self>,
	) -> Self {
		let mut store = Self {
			client,
			sort: preferences.read(cx).preferences().following_sort,
			preferences,
			state: LoadState::Loading,
			loading: None,
			shown: Shown::LiveChannels(None),
		};
		store.set_account(account, cx);
		store
	}

	/// Loads the channels that `account`, who the client has just been
	/// [signed in](TwitchClient::sign_in) as, follows, or the live channels if nobody is signed in,
	/// and forgets those before and cancels what loads for them.
	pub fn set_account(&mut self, account: Option<User>, cx: &mut Context<Self>) {
		self.shown = match account {
			Some(user) => Shown::Following { user, feed: None },
			None => Shown::LiveChannels(None),
		};
		self.refresh(cx).detach();
	}

	/// Loads the channels again. The task ends once they are loaded, failed to load or are not
	/// wanted anymore, and dropping it cancels nothing.
	pub fn refresh(&mut self, cx: &mut Context<Self>) -> Task<()> {
		let client = self.client.clone();
		let (loading, ended) = oneshot::channel::<()>();
		self.state = LoadState::Loading;
		self.loading = Some(match &self.shown {
			Shown::LiveChannels(_) => {
				let first = TopStreams {
					sort: api_sort(self.sort),
					include_sub_only: false,
					cursor: None,
				};
				cx.spawn(async move |this, cx| {
					let _loading = loading;
					let loaded = client.send(first.clone()).await;
					// A store that is gone has no use for the channels.
					let _ =
						this.update(cx, |this, cx| this.loaded_live_channels(first, loaded, cx));
				})
			}
			Shown::Following { .. } => cx.spawn(async move |this, cx| {
				let _loading = loading;
				let loaded = try_join!(
					client.all_pages(FollowedLiveUsers::default()),
					client.send(FollowedUsers::default()),
				);
				// A store that is gone has no use for the channels.
				let _ = this.update(cx, |this, cx| this.loaded_followed(loaded, cx));
			}),
		});
		cx.notify();
		cx.spawn(async move |_, _| {
			// The sender is only ever dropped, at the end of the load or with its task.
			let _ = ended.await;
		})
	}

	/// Puts the live channels in the order `sort`. The live channels of Twitch load again in it.
	pub(super) fn sort_by(&mut self, sort: StreamSort, cx: &mut Context<Self>) {
		self.sort = sort;
		self.preferences.update(cx, |preferences, cx| {
			preferences.update(|kept| kept.following_sort = sort, cx);
		});
		match &mut self.shown {
			Shown::LiveChannels(channels) => {
				*channels = None;
				self.refresh(cx).detach();
			}
			Shown::Following { feed, .. } => {
				if let Some(feed) = feed {
					feed.sort(sort);
				}
				cx.notify();
			}
		}
	}

	/// Loads the next page of the list, if one waits or failed to load.
	pub(super) fn load_more(&mut self, cx: &mut Context<Self>) {
		let Self { client, shown, .. } = self;
		match shown {
			Shown::LiveChannels(Some(channels)) => channels.load_more(client, cx),
			Shown::Following {
				feed: Some(feed), ..
			} => feed.offline.load_more(client, cx),
			Shown::LiveChannels(None) | Shown::Following { feed: None, .. } => {}
		}
	}

	/// Whether the next page of the list waits to be loaded.
	pub(super) fn waits_for_more(&self) -> bool {
		match &self.shown {
			Shown::LiveChannels(Some(channels)) => matches!(channels.rest, Rest::Waiting(_)),
			Shown::Following {
				feed: Some(feed), ..
			} => matches!(feed.offline.rest, Rest::Waiting(_)),
			Shown::LiveChannels(None) | Shown::Following { feed: None, .. } => false,
		}
	}

	pub(super) fn shown(&self) -> &Shown {
		&self.shown
	}

	/// How the last load of the first page went.
	pub(super) fn state(&self) -> &LoadState {
		&self.state
	}

	pub(super) fn sort(&self) -> StreamSort {
		self.sort
	}

	fn loaded_live_channels(
		&mut self, first: TopStreams, loaded: Result<Page<Stream>, ApiError>,
		cx: &mut Context<Self>,
	) {
		match loaded {
			Ok(page) => {
				self.state = LoadState::Loaded;
				if let Shown::LiveChannels(channels) = &mut self.shown {
					let mut paged = Paged::new([]);
					paged.append(first, page);
					*channels = Some(paged);
				}
				self.arrange();
			}
			Err(error) => self.failed(&error, cx, |this| {
				this.state = LoadState::Failed("Couldn't load the live channels.".into());
			}),
		}
		cx.notify();
	}

	fn loaded_followed(
		&mut self, loaded: Result<(Vec<Stream>, Page<FollowedChannel>), ApiError>,
		cx: &mut Context<Self>,
	) {
		match loaded {
			Ok((live, followed)) => {
				self.state = LoadState::Loaded;
				if let Shown::Following { feed, .. } = &mut self.shown {
					*feed = Some(Followed::new(&live, followed, self.sort));
				}
			}
			Err(error) => self.failed(&error, cx, |this| {
				let message = "Couldn't load the channels you follow.";
				this.state = LoadState::Failed(message.into());
			}),
		}
		cx.notify();
	}

	fn loaded_more<O: PageOf>(
		&mut self, asked: O, loaded: Result<Page<O::Entry>, ApiError>, cx: &mut Context<Self>,
	) {
		match loaded {
			Ok(page) => {
				if let Some(paged) = O::paged(&mut self.shown) {
					paged.append(asked, page);
				}
				self.arrange();
			}
			Err(error) => self.failed(&error, cx, |this| {
				if let Some(paged) = O::paged(&mut this.shown) {
					paged.rest = Rest::Failed(asked);
				}
			}),
		}
		cx.notify();
	}

	/// Puts the live channels of Twitch in the store's order, which Twitch's can lag behind.
	fn arrange(&mut self) {
		if let Shown::LiveChannels(Some(channels)) = &mut self.shown {
			self.sort.sort(&mut channels.items);
		}
	}

	/// Shows the live channels if `error` says that the client has signed out, and has `show` show
	/// it otherwise.
	fn failed(&mut self, error: &ApiError, cx: &mut Context<Self>, show: impl FnOnce(&mut Self)) {
		let signed_out = matches!(error, ApiError::SessionEnded | ApiError::SignedOut(_));
		if signed_out && matches!(self.shown, Shown::Following { .. }) {
			self.set_account(None, cx);
		} else {
			log::warn!("loading the Following tab failed: {error}");
			show(self);
		}
	}
}

impl Shown {
	/// Whether a list has loaded, which then stays while it loads again.
	pub(super) const fn has_loaded(&self) -> bool {
		matches!(
			self,
			Self::LiveChannels(Some(_)) | Self::Following { feed: Some(_), .. }
		)
	}
}

impl Followed {
	fn new(live: &[Stream], followed: Page<FollowedChannel>, sort: StreamSort) -> Self {
		let ids = live.iter().map(|stream| stream.broadcaster.id.clone());
		let mut offline = Paged::new(ids);
		offline.append(FollowedUsers::default(), followed);
		let mut feed = Self {
			relevant: live.iter().map(StreamChannel::from).collect(),
			live: Vec::new(),
			offline,
		};
		feed.sort(sort);
		feed
	}

	fn sort(&mut self, sort: StreamSort) {
		self.live.clone_from(&self.relevant);
		sort.sort(&mut self.live);
	}
}

impl<O: PageOf> Paged<O> {
	/// An empty list that leaves out the items with the keys `left_out`.
	fn new(left_out: impl IntoIterator<Item = String>) -> Self {
		Self {
			items: Vec::new(),
			rest: Rest::Nothing,
			listed: left_out.into_iter().collect(),
			cursors: HashSet::new(),
		}
	}

	/// Adds the items that `page`, the answer to `asked`, has and the list has not.
	fn append(&mut self, asked: O, page: Page<O::Entry>) {
		let listed = &mut self.listed;
		let items = page.items.into_iter().map(O::item);
		(self.items).extend(items.filter(|item| listed.insert(O::key(item).to_owned())));
		self.rest = if page.has_next_page {
			let cursor = page.next_cursor;
			match cursor.filter(|cursor| self.cursors.insert(cursor.clone())) {
				None => Rest::Failed(asked),
				Some(cursor) => Rest::Waiting(asked.after(cursor)),
			}
		} else {
			Rest::Nothing
		};
	}

	/// Loads the next page, if one waits or failed to load.
	fn load_more(&mut self, client: &TwitchClient, cx: &mut Context<FollowingStore>) {
		let (Rest::Waiting(page) | Rest::Failed(page)) = &self.rest else {
			return;
		};
		let page = page.clone();
		let client = client.clone();
		self.rest = Rest::Loading {
			_page: cx.spawn(async move |this, cx| {
				let loaded = client.send(page.clone()).await;
				// A store that is gone has no use for the items.
				let _ = this.update(cx, |this, cx| this.loaded_more(page, loaded, cx));
			}),
		};
		cx.notify();
	}
}

impl PageOf for TopStreams {
	type Entry = Stream;
	type Item = StreamChannel;

	fn item(stream: Stream) -> StreamChannel {
		StreamChannel::from(&stream)
	}

	fn key(channel: &StreamChannel) -> &str {
		&channel.id
	}

	fn after(&self, cursor: String) -> Self {
		Self {
			cursor: Some(cursor),
			..self.clone()
		}
	}

	fn paged(shown: &mut Shown) -> Option<&mut Paged<Self>> {
		match shown {
			Shown::LiveChannels(channels) => channels.as_mut(),
			Shown::Following { .. } => None,
		}
	}
}

impl PageOf for FollowedUsers {
	type Entry = FollowedChannel;
	type Item = FollowedChannel;

	fn item(channel: FollowedChannel) -> FollowedChannel {
		channel
	}

	fn key(channel: &FollowedChannel) -> &str {
		&channel.user.id
	}

	fn after(&self, cursor: String) -> Self {
		Self {
			cursor: Some(cursor),
		}
	}

	fn paged(shown: &mut Shown) -> Option<&mut Paged<Self>> {
		match shown {
			Shown::Following { feed, .. } => feed.as_mut().map(|feed| &mut feed.offline),
			Shown::LiveChannels(_) => None,
		}
	}
}

/// The order in which Twitch lists the live channels for `sort`.
const fn api_sort(sort: StreamSort) -> api::StreamSort {
	match sort {
		StreamSort::RecommendedForYou => api::StreamSort::Recommended,
		StreamSort::ViewersHighToLow => api::StreamSort::MostViewers,
		StreamSort::ViewersLowToHigh => api::StreamSort::FewestViewers,
		StreamSort::RecentlyStarted => api::StreamSort::RecentlyStarted,
	}
}
