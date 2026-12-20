use std::collections::HashMap;
use std::fmt::Display;
use std::mem;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Context, Entity, Subscription, Task};
use tokio::sync::{mpsc, watch};
use tokio_util::task::AbortOnDropHandle;

use super::super::account::Channel;
use super::super::backoff::Backoff;
use super::super::message::{Badge, ChatMessage, Chatter, KnownChatter};
use super::emote::{ChatEmote, Provider};
use super::providers::{
	BadgeList, LiveServer, Paint, ProviderError, Source, SourceEmotes, Subscription as Interest,
	UserBadges,
};
use super::room_chatters::RoomChatters;
use super::worn_cosmetics::WornCosmetics;
use super::{BadgeImage, ChannelAssets, ChatAssetStore, EmoteSet};
use crate::api::ApiError;
use crate::settings::{ChatPreferences, PreferencesStore};
use crate::ui::LoadState;

/// How long what 7TV has the users who write wear waits for that of others, so that 7TV is asked
/// about several at once.
const BADGE_BATCH_DELAY: Duration = Duration::from_millis(400);
const BADGE_RETRY_DELAY: Duration = Duration::from_secs(30);

/// The badges and emotes of one chat, as they load.
pub struct ChatAssets {
	store: ChatAssetStore,
	channel: Channel,
	preferences: Entity<PreferencesStore>,
	shared: Load<Rc<ChannelAssets>>,
	unlocked: Load<EmoteSet>,
	sources: HashMap<Source, Load<Rc<SourceEmotes>>>,
	badge_lists: HashMap<BadgeList, Load<Rc<UserBadges>>>,
	seven_tv: WornCosmetics,
	chatters: RoomChatters,
	/// Loads the missing ones of `seven_tv`, a few at a time.
	badge_batches: Option<Task<()>>,
	live: Live,
	backoff: Backoff,
	retry: Option<Task<()>>,
	/// Load again what changed or was refreshed.
	_reloads: [Task<()>; 2],
	_preferences: Subscription,
}

/// Something that loads, which keeps what it loaded last while it loads again.
struct Load<T> {
	value: Option<T>,
	loading: Option<Task<()>>,
	/// Whether the last attempt failed, which is still shown while another is made on its own.
	failed: bool,
}

/// The connections that tell of changes to the emotes.
struct Live {
	changed: mpsc::UnboundedSender<Source>,
	/// BetterTTV's and FrankerFaceZ's.
	_others: [AbortOnDropHandle<()>; 2],
	/// 7TV's, which is about the emotes of 7TV that loaded.
	seven_tv: Option<SevenTvConnection>,
}

struct SevenTvConnection {
	interests: Vec<Interest>,
	_connection: AbortOnDropHandle<()>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmoteCategory {
	/// The Twitch emotes of the channel that the signed-in user can send.
	Channel,
	Global,
	/// All Twitch emotes that the signed-in user can send.
	Unlocked,
	/// Those of 7TV for the channel, then for every chat.
	SevenTv,
	Bttv,
	Ffz,
}

impl EmoteCategory {
	pub const fn provider(self) -> Provider {
		match self {
			Self::Channel | Self::Global | Self::Unlocked => Provider::Twitch,
			Self::SevenTv => Provider::SevenTv,
			Self::Bttv => Provider::Bttv,
			Self::Ffz => Provider::Ffz,
		}
	}
}

/// The emotes of a category that are there so far.
pub struct EmoteList<'a> {
	/// The emotes, in parts that follow one another.
	parts: [&'a [ChatEmote]; 2],
	/// The set that has each of the emotes that the list has, if the list has only those of its
	/// parts that are in it.
	within: Option<&'a EmoteSet>,
	pub state: LoadState,
}

impl<'a> EmoteList<'a> {
	fn twitch(set: Option<&'a EmoteSet>, state: LoadState) -> Self {
		Self {
			parts: [set.map_or(&[], EmoteSet::as_slice), &[]],
			within: None,
			state,
		}
	}

	pub fn iter(&self) -> impl Iterator<Item = &'a ChatEmote> + use<'a> {
		let [first, second] = self.parts;
		let within = self.within;
		first
			.iter()
			.chain(second)
			.filter(move |emote| within.is_none_or(|set| set.find(&emote.token) == Some(*emote)))
	}
}

impl ChatAssets {
	/// Starts to load what anybody can see in the chat of `channel`, of which `preferences` say
	/// what is shown.
	pub fn new(
		store: ChatAssetStore, channel: Channel, preferences: Entity<PreferencesStore>,
		cx: &mut Context<Self>,
	) -> Self {
		let (changed, to_reload) = mpsc::unbounded_channel();
		let others = [
			LiveServer::Bttv {
				channel_id: channel.id.clone(),
			},
			LiveServer::Ffz {
				channel_id: channel.id.clone(),
			},
		];
		let mut assets = Self {
			live: Live {
				_others: others.map(|server| store.follow(server, changed.clone())),
				changed,
				seven_tv: None,
			},
			_reloads: [
				reload_changes(to_reload, cx),
				reload_on_refresh(store.refreshes(), cx),
			],
			_preferences: cx.observe(&preferences, |_, _, cx| cx.notify()),
			store,
			channel,
			preferences,
			shared: Load::new(),
			unlocked: Load::new(),
			sources: HashMap::new(),
			badge_lists: HashMap::new(),
			seven_tv: WornCosmetics::default(),
			chatters: RoomChatters::default(),
			badge_batches: None,
			backoff: Backoff::default(),
			retry: None,
		};
		assets.load_needed(cx);
		assets
	}

	/// What the user wants to see of chats.
	pub fn preferences(&self, cx: &App) -> ChatPreferences {
		self.preferences.read(cx).preferences().chat
	}

	/// Loads `category`, unless it is there or on its way.
	pub fn load(&mut self, category: EmoteCategory, cx: &mut Context<Self>) {
		match category {
			EmoteCategory::Channel | EmoteCategory::Global | EmoteCategory::Unlocked => {
				if category != EmoteCategory::Unlocked && self.shared.is_needed() {
					self.shared.failed = false;
					self.load_shared(cx);
				}
				if category != EmoteCategory::Global && self.unlocked.is_needed() {
					self.unlocked.failed = false;
					self.load_unlocked(cx);
				}
			}
			EmoteCategory::SevenTv | EmoteCategory::Bttv | EmoteCategory::Ffz => {
				let sources = Source::ALL.into_iter();
				for source in sources.filter(|source| source.provider() == category.provider()) {
					let load = self.sources.entry(source).or_insert_with(Load::new);
					if load.is_needed() {
						load.failed = false;
						self.load_source(source, cx);
					}
				}
			}
		}
		cx.notify();
	}

	/// Knows the senders of `messages`, which the chat shows, by name, and loads what 7TV has them,
	/// those whom they answer and the broadcaster wear, and forgets that of others. Those whom the
	/// messages mention are among them if the chat knows them.
	pub fn observe(&mut self, messages: &[Arc<ChatMessage>], cx: &mut Context<Self>) {
		let senders = messages
			.iter()
			.filter_map(|message| message.sender.as_ref());
		if self.chatters.remember(senders) {
			cx.notify();
		}
		let parents = messages.iter().filter_map(|message| {
			let parent = message.reply.as_ref()?.parent_sender.as_ref()?;
			Some(parent.id.as_str())
		});
		let known = self.chatters.iter().map(|known| known.chatter.id.as_str());
		let user_ids = known.chain(parents).chain([self.channel.id.as_str()]);
		self.seven_tv.observe(user_ids);
		self.load_badge_batches(cx);
	}

	/// The broadcaster of the channel, once Twitch has said.
	pub fn broadcaster(&self) -> Option<&KnownChatter> {
		let shared = self.shared.value.as_deref()?;
		Some(&shared.broadcaster)
	}

	/// The chatter whose login or display name is `name`, in any case: one whose messages the chat
	/// shows, or its broadcaster.
	pub fn chatter(&self, name: &str) -> Option<&KnownChatter> {
		let broadcaster = || {
			self.broadcaster()
				.filter(|known| known.chatter.is_named(name))
		};
		self.chatters.find(name).or_else(broadcaster)
	}

	/// Those whom the chat knows by name: the chatters whose messages it shows, then its
	/// broadcaster, who may be one of them.
	pub fn chatters(&self) -> impl Iterator<Item = &KnownChatter> {
		self.chatters.iter().chain(self.broadcaster())
	}

	pub fn badge(&self, badge: &Badge) -> Option<&BadgeImage> {
		self.shared.value.as_ref()?.badge(badge)
	}

	/// The badges that 7TV, BetterTTV and FrankerFaceZ give `chatter`, of those providers whose
	/// badges `preferences` show.
	pub fn third_party_badges<'a>(
		&'a self, chatter: &'a Chatter, preferences: &ChatPreferences,
	) -> impl Iterator<Item = &'a BadgeImage> + use<'a> {
		let seven_tv = Provider::SevenTv.shows_badges(preferences);
		let seven_tv = seven_tv.then(|| self.seven_tv.badge(&chatter.id)).flatten();
		let lists = BadgeList::ALL.map(|list| {
			let is_shown = list.provider().shows_badges(preferences);
			is_shown
				.then(|| self.badge_lists.get(&list)?.value.as_deref())
				.flatten()
		});
		let listed = lists.into_iter().flatten();
		seven_tv
			.into_iter()
			.chain(listed.flat_map(|badges| badges.of(&chatter.login)))
	}

	/// The 7TV paint that `chatter` wears, if `preferences` show paints.
	pub fn paint(&self, chatter: &Chatter, preferences: &ChatPreferences) -> Option<&Paint> {
		let shows = preferences.seven_tv_paints;
		shows.then(|| self.seven_tv.paint(&chatter.id)).flatten()
	}

	/// The emote of 7TV, BetterTTV or FrankerFaceZ that `token` stands for, of those providers whose
	/// emotes `preferences` show.
	pub fn third_party_emote(
		&self, token: &str, preferences: &ChatPreferences,
	) -> Option<&ChatEmote> {
		let sources = Source::ALL.into_iter().rev();
		let mut shown = sources.filter(|source| source.provider().shows_emotes(preferences));
		shown.find_map(|source| {
			self.sources
				.get(&source)?
				.value
				.as_ref()?
				.emotes
				.find(token)
		})
	}

	/// The emote that `token` stands for in what the user sends, of those that they can send and
	/// `preferences` show. One of 7TV, BetterTTV or FrankerFaceZ wins over Twitch's, as it does in a
	/// message.
	pub fn usable_emote(&self, token: &str, preferences: &ChatPreferences) -> Option<&ChatEmote> {
		let twitch = || {
			let shown = Provider::Twitch.shows_emotes(preferences);
			let unlocked = || self.unlocked.value.as_ref()?.find(token);
			let global = || self.shared.value.as_ref()?.global_emotes.find(token);
			shown.then(|| unlocked().or_else(global)).flatten()
		};
		self.third_party_emote(token, preferences).or_else(twitch)
	}

	/// The emotes that the user used lately in any chat, the latest first, of those that they can
	/// send here and want to see.
	pub fn recent_emotes<'a>(&'a self, cx: &'a App) -> Vec<&'a ChatEmote> {
		let preferences = self.preferences.read(cx).preferences();
		let tokens = preferences.recent_emotes.tokens().iter();
		tokens
			.filter_map(|token| self.usable_emote(token, &preferences.chat))
			.collect()
	}

	/// Makes the emotes among `words`, which the user used in this order, the latest of their
	/// recent emotes.
	pub fn remember_used<'w>(
		&self, words: impl IntoIterator<Item = &'w str>, cx: &mut Context<Self>,
	) {
		let preferences = self.preferences(cx);
		let words = words.into_iter();
		let used: Vec<&str> = words
			.filter(|word| self.usable_emote(word, &preferences).is_some())
			.collect();
		if used.is_empty() {
			return;
		}
		self.preferences.update(cx, |store, cx| {
			store.update(
				|preferences| {
					for token in used {
						preferences.recent_emotes.add(token);
					}
				},
				cx,
			);
		});
	}

	/// The Twitch emote that `token` stands for in a message of the user.
	pub fn twitch_emote(&self, token: &str) -> Option<&ChatEmote> {
		let unlocked = self.unlocked.value.as_ref().and_then(|set| set.find(token));
		unlocked.or_else(|| {
			let shared = self.shared.value.as_ref()?;
			let channel_emote = shared.channel_emotes.find(token);
			channel_emote.or_else(|| shared.global_emotes.find(token))
		})
	}

	pub fn emotes(&self, category: EmoteCategory) -> EmoteList<'_> {
		let shared = self.shared.value.as_ref();
		match category {
			EmoteCategory::Channel => {
				let usable = self.unlocked.value.as_ref();
				let channel = usable.and(shared).map(|shared| &shared.channel_emotes);
				let state = combined([self.shared.state(), self.unlocked.state()]);
				EmoteList {
					within: usable,
					..EmoteList::twitch(channel, state)
				}
			}
			EmoteCategory::Global => EmoteList::twitch(
				shared.map(|shared| &shared.global_emotes),
				self.shared.state(),
			),
			EmoteCategory::Unlocked => {
				EmoteList::twitch(self.unlocked.value.as_ref(), self.unlocked.state())
			}
			EmoteCategory::SevenTv => {
				self.provider_emotes([Source::SevenTvChannel, Source::SevenTvGlobal])
			}
			EmoteCategory::Bttv => self.provider_emotes([Source::BttvChannel, Source::BttvGlobal]),
			EmoteCategory::Ffz => self.provider_emotes([Source::FfzChannel, Source::FfzGlobal]),
		}
	}

	fn provider_emotes(&self, sources: [Source; 2]) -> EmoteList<'_> {
		let loads = sources.map(|source| self.sources.get(&source));
		let parts = loads.map(|load| {
			let emotes = load.and_then(|load| load.value.as_ref());
			emotes.map_or(&[][..], |emotes| emotes.emotes.as_slice())
		});
		let states = loads.map(|load| load.map_or(LoadState::Loading, Load::state));
		EmoteList {
			parts,
			within: None,
			state: combined(states),
		}
	}

	/// Loads what neither loaded nor is loading, apart from what only the signed-in user can send.
	fn load_needed(&mut self, cx: &mut Context<Self>) {
		if self.shared.is_needed() {
			self.load_shared(cx);
		}
		for source in Source::ALL {
			if self.sources.get(&source).is_none_or(Load::is_needed) {
				self.load_source(source, cx);
			}
		}
		for list in BadgeList::ALL {
			if self.badge_lists.get(&list).is_none_or(Load::is_needed) {
				self.load_badge_list(list, cx);
			}
		}
	}

	/// Loads again everything that anybody can see, which the store forgot.
	fn reload(&mut self, cx: &mut Context<Self>) {
		self.load_shared(cx);
		for source in Source::ALL {
			self.load_source(source, cx);
		}
		for list in BadgeList::ALL {
			self.load_badge_list(list, cx);
		}
		self.seven_tv.forget();
		self.load_badge_batches(cx);
	}

	fn load_shared(&mut self, cx: &mut Context<Self>) {
		let store = self.store.clone();
		let login = self.channel.login.clone();
		self.shared.start(cx.spawn(async move |assets, cx| {
			let loaded = store.channel(&login).await;
			let _ = assets.update(cx, |assets, cx| {
				if loaded.as_ref().is_err_and(ApiError::is_transient) {
					assets.retry_later(cx);
				}
				if assets.shared.finish(loaded) {
					cx.notify();
				}
			});
		}));
	}

	fn load_unlocked(&mut self, cx: &mut Context<Self>) {
		let store = self.store.clone();
		let channel_id = self.channel.id.clone();
		self.unlocked.start(cx.spawn(async move |assets, cx| {
			let loaded = store.unlocked_emotes(&channel_id).await;
			let _ = assets.update(cx, |assets, cx| {
				if assets.unlocked.finish(loaded) {
					cx.notify();
				}
			});
		}));
	}

	fn load_source(&mut self, source: Source, cx: &mut Context<Self>) {
		let store = self.store.clone();
		let channel = self.channel.clone();
		let task = cx.spawn(async move |assets, cx| {
			let loaded = store.emotes(source, &channel).await;
			let _ = assets.update(cx, |assets, cx| {
				if loaded.as_ref().is_err_and(ProviderError::is_transient) {
					assets.retry_later(cx);
				}
				let load = assets.sources.entry(source).or_insert_with(Load::new);
				if load.finish(loaded) {
					cx.notify();
				}
				if source.provider() == Provider::SevenTv {
					assets.follow_seven_tv();
				}
			});
		});
		self.sources
			.entry(source)
			.or_insert_with(Load::new)
			.start(task);
	}

	fn load_badge_list(&mut self, list: BadgeList, cx: &mut Context<Self>) {
		let store = self.store.clone();
		let task = cx.spawn(async move |assets, cx| {
			let loaded = store.user_badges(list).await;
			let _ = assets.update(cx, |assets, cx| {
				if loaded.as_ref().is_err_and(ProviderError::is_transient) {
					assets.retry_later(cx);
				}
				let load = assets.badge_lists.entry(list).or_insert_with(Load::new);
				if load.finish(loaded) {
					cx.notify();
				}
			});
		});
		self.badge_lists
			.entry(list)
			.or_insert_with(Load::new)
			.start(task);
	}

	/// Loads what 7TV has the users wear where that is missing, a batch at a time, unless it
	/// already does.
	fn load_badge_batches(&mut self, cx: &mut Context<Self>) {
		if self.badge_batches.is_some() || !self.seven_tv.has_missing() {
			return;
		}
		self.badge_batches = Some(cx.spawn(async move |assets, cx| {
			let mut delay = BADGE_BATCH_DELAY;
			loop {
				cx.background_executor().timer(delay).await;
				let batch = assets.update(cx, |assets, _| {
					let user_ids = assets.seven_tv.batch();
					if user_ids.is_empty() {
						assets.badge_batches = None;
						return None;
					}
					Some((assets.store.clone(), user_ids))
				});
				let Ok(Some((store, user_ids))) = batch else {
					return;
				};
				delay = match store.seven_tv_cosmetics(&user_ids).await {
					Ok(cosmetics) => {
						let _ = assets.update(cx, |assets, cx| {
							if assets.seven_tv.loaded(user_ids, cosmetics) {
								cx.notify();
							}
						});
						BADGE_BATCH_DELAY
					}
					Err(error) => {
						log::warn!("7TV badges and paints did not load: {error}");
						BADGE_RETRY_DELAY
					}
				};
			}
		}));
	}

	/// Follows 7TV's events about the emotes of 7TV that loaded, unless it already does.
	fn follow_seven_tv(&mut self) {
		let interests = [Source::SevenTvGlobal, Source::SevenTvChannel].into_iter();
		let interests: Vec<Interest> = interests
			.flat_map(|source| {
				let emotes = self
					.sources
					.get(&source)
					.and_then(|load| load.value.as_ref());
				let topics = emotes.into_iter().flat_map(|emotes| &emotes.topics);
				topics.map(move |topic| Interest {
					topic: topic.clone(),
					source,
				})
			})
			.collect();
		let live = &mut self.live;
		let followed = live.seven_tv.as_ref();
		let followed = followed.map_or(&[][..], |connection| connection.interests.as_slice());
		if followed == interests.as_slice() {
			return;
		}
		live.seven_tv = (!interests.is_empty()).then(|| {
			let server = LiveServer::SevenTv(interests.clone());
			SevenTvConnection {
				interests,
				_connection: self.store.follow(server, live.changed.clone()),
			}
		});
	}

	/// Loads what anybody can see again after a while. Messages need their badges even if the user
	/// never opens the emotes, where they could ask for another attempt.
	fn retry_later(&mut self, cx: &Context<Self>) {
		if self.retry.is_some() {
			return;
		}
		let delay = self.backoff.next_delay();
		self.retry = Some(cx.spawn(async move |assets, cx| {
			cx.background_executor().timer(delay).await;
			let _ = assets.update(cx, |assets, cx| {
				assets.retry = None;
				assets.load_needed(cx);
			});
		}));
	}
}

/// The state of a list of what is in parts that load as `states` say.
fn combined(states: [LoadState; 2]) -> LoadState {
	if states.contains(&LoadState::Loading) {
		return LoadState::Loading;
	}
	let failed = states
		.into_iter()
		.find(|state| matches!(state, LoadState::Failed(_)));
	failed.unwrap_or(LoadState::Loaded)
}

/// Loads again the sources that `changes` says changed.
fn reload_changes(
	mut changes: mpsc::UnboundedReceiver<Source>, cx: &Context<ChatAssets>,
) -> Task<()> {
	cx.spawn(async move |assets, cx| {
		while let Some(source) = changes.recv().await {
			let reloaded = assets.update(cx, |assets, cx| {
				assets.store.forget(source, &assets.channel);
				assets.load_source(source, cx);
			});
			if reloaded.is_err() {
				return;
			}
		}
	})
}

/// Loads everything again each time that the store is refreshed.
fn reload_on_refresh(mut refreshes: watch::Receiver<()>, cx: &Context<ChatAssets>) -> Task<()> {
	cx.spawn(async move |assets, cx| {
		while refreshes.changed().await.is_ok() {
			if assets.update(cx, ChatAssets::reload).is_err() {
				return;
			}
		}
	})
}

impl<T> Load<T> {
	const fn new() -> Self {
		Self {
			value: None,
			loading: None,
			failed: false,
		}
	}

	/// Whether it is not loading, and either never loaded or failed to load again.
	const fn is_needed(&self) -> bool {
		self.loading.is_none() && (self.value.is_none() || self.failed)
	}

	/// Loads it with `task`, instead of with any other.
	fn start(&mut self, task: Task<()>) {
		self.loading = Some(task);
	}

	/// Takes in what loaded, and returns whether that changes what is shown.
	fn finish(&mut self, loaded: Result<T, impl Display>) -> bool {
		self.loading = None;
		match loaded {
			Ok(value) => {
				self.value = Some(value);
				self.failed = false;
				true
			}
			Err(error) => {
				log::warn!("chat assets did not load: {error}");
				let had_failed = mem::replace(&mut self.failed, true);
				!had_failed && self.value.is_none()
			}
		}
	}

	fn state(&self) -> LoadState {
		if self.value.is_some() {
			LoadState::Loaded
		} else if self.failed {
			LoadState::Failed("Emotes did not load.".into())
		} else {
			LoadState::Loading
		}
	}
}
