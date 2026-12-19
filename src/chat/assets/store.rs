use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::{self, Debug, Formatter};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use tokio::sync::{mpsc, watch};
use tokio_util::task::AbortOnDropHandle;

use super::super::account::Channel;
use super::cache::BoundedCache;
use super::channel::{ChannelAssets, EmoteSet};
use super::emote::ChatEmote;
use super::providers::{
	BadgeList, Cosmetics, LiveServer, ProviderClient, ProviderError, Providers, Source,
	SourceEmotes, UserBadges,
};
use crate::api::{self, ApiError, TwitchClient, UnlockedChatEmotes};

/// How many badges and emotes are kept, of all channels together, for Twitch and for the other
/// providers each.
const CAPACITY: usize = 20_000;
const TTL: Duration = Duration::from_mins(10);
/// How long what users wear is kept.
const BADGE_TTL: Duration = Duration::from_mins(30);
/// Of how many users what 7TV has them wear is kept.
const SEVEN_TV_USERS: usize = 5_000;

/// Loads the badges and emotes of chats, and keeps those of the latest channels for a while.
///
/// Clones share what they keep.
#[derive(Clone)]
pub struct ChatAssetStore(Rc<Inner>);

struct Inner {
	client: TwitchClient,
	providers: ProviderClient,
	/// By the login of the channel.
	channels: RefCell<BoundedCache<String, Kept<Rc<ChannelAssets>>>>,
	sources: RefCell<BoundedCache<SourceKey, Kept<Rc<SourceEmotes>>>>,
	badge_lists: RefCell<HashMap<BadgeList, Kept<Rc<UserBadges>>>>,
	/// By the ID of the Twitch user.
	seven_tv_cosmetics: RefCell<BoundedCache<String, Kept<Cosmetics>>>,
	refreshes: watch::Sender<()>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct SourceKey {
	source: Source,
	/// Empty for a source of every channel.
	channel_id: String,
}

struct Kept<T> {
	value: T,
	// An `Instant` stands still on Android while the device sleeps.
	loaded_at: SystemTime,
}

impl Debug for ChatAssetStore {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("ChatAssetStore").finish_non_exhaustive()
	}
}

impl ChatAssetStore {
	/// Loads what Twitch has with `client`, and what the other providers have from `providers`.
	///
	/// # Panics
	///
	/// Panics if the system cannot start the thread that loads from the other providers.
	#[must_use]
	pub fn new(client: TwitchClient, providers: Providers) -> Self {
		let providers = ProviderClient::new(providers).expect("the system can start a thread");
		Self(Rc::new(Inner {
			client,
			providers,
			channels: RefCell::new(BoundedCache::new(CAPACITY)),
			sources: RefCell::new(BoundedCache::new(CAPACITY)),
			badge_lists: RefCell::default(),
			seven_tv_cosmetics: RefCell::new(BoundedCache::new(SEVEN_TV_USERS)),
			refreshes: watch::Sender::new(()),
		}))
	}

	/// Forgets every badge and emote that is kept, and has the chats that are open load theirs
	/// again.
	pub fn refresh(&self) {
		self.0.channels.borrow_mut().clear();
		self.0.sources.borrow_mut().clear();
		self.0.badge_lists.borrow_mut().clear();
		self.0.seven_tv_cosmetics.borrow_mut().clear();
		self.0.refreshes.send_replace(());
	}

	/// Changes each time that the store is refreshed.
	pub(super) fn refreshes(&self) -> watch::Receiver<()> {
		self.0.refreshes.subscribe()
	}

	pub(in crate::chat) async fn channel(
		&self, login: &str,
	) -> Result<Rc<ChannelAssets>, ApiError> {
		if let Some(assets) = self.kept(login, SystemTime::now()) {
			return Ok(assets);
		}
		let login = login.to_owned();
		let operation = api::ChatAssets {
			login: login.clone(),
		};
		let assets = Rc::new(ChannelAssets::from(self.0.client.send(operation).await?));
		self.keep(login, &assets, SystemTime::now());
		Ok(assets)
	}

	/// Loads the emotes that the signed-in user can send in a channel. They aren't kept, so that
	/// nothing of one account is left for the next.
	pub(in crate::chat) async fn unlocked_emotes(
		&self, channel_id: &str,
	) -> Result<EmoteSet, ApiError> {
		let operation = UnlockedChatEmotes {
			channel_id: channel_id.to_owned(),
			cursor: None,
		};
		let emotes = self.0.client.all_pages(operation).await?;
		Ok(EmoteSet::new(
			emotes.into_iter().map(ChatEmote::twitch).collect(),
		))
	}

	/// Loads the emotes of `source` for the chat of `channel`.
	pub(super) async fn emotes(
		&self, source: Source, channel: &Channel,
	) -> Result<Rc<SourceEmotes>, ProviderError> {
		let key = source_key(source, channel);
		let kept = self
			.0
			.sources
			.borrow_mut()
			.get(&key)
			.and_then(|kept| kept.fresh(TTL));
		if let Some(emotes) = kept {
			return Ok(emotes);
		}
		let emotes = Rc::new(self.0.providers.emotes(source, channel).await?);
		// A source weighs something even if it has nothing.
		let weight = emotes.emotes.as_slice().len() + 1;
		let kept = Kept::new(Rc::clone(&emotes));
		self.0.sources.borrow_mut().insert(key, kept, weight);
		Ok(emotes)
	}

	/// Forgets the emotes of `source` for the chat of `channel`, which changed.
	pub(super) fn forget(&self, source: Source, channel: &Channel) {
		self.0
			.sources
			.borrow_mut()
			.remove(&source_key(source, channel));
	}

	pub(super) async fn user_badges(
		&self, list: BadgeList,
	) -> Result<Rc<UserBadges>, ProviderError> {
		let kept = self
			.0
			.badge_lists
			.borrow()
			.get(&list)
			.and_then(|kept| kept.fresh(BADGE_TTL));
		if let Some(badges) = kept {
			return Ok(badges);
		}
		let badges = Rc::new(self.0.providers.user_badges(list).await?);
		let kept = Kept::new(Rc::clone(&badges));
		self.0.badge_lists.borrow_mut().insert(list, kept);
		Ok(badges)
	}

	/// Loads what 7TV has the Twitch users `user_ids` wear, of those for whom it isn't kept, and
	/// returns that of all in their order.
	pub(super) async fn seven_tv_cosmetics(
		&self, user_ids: &[String],
	) -> Result<Vec<Cosmetics>, ProviderError> {
		let mut cosmetics: Vec<Option<Cosmetics>> = {
			let mut kept = self.0.seven_tv_cosmetics.borrow_mut();
			let kept = user_ids
				.iter()
				.map(|user_id| kept.get(user_id)?.fresh(BADGE_TTL));
			kept.collect()
		};
		let missing = user_ids
			.iter()
			.zip(&cosmetics)
			.filter(|(_, worn)| worn.is_none());
		let missing: Vec<String> = missing.map(|(user_id, _)| user_id.clone()).collect();
		if !missing.is_empty() {
			let loaded = self.0.providers.seven_tv_cosmetics(&missing).await?;
			let mut kept = self.0.seven_tv_cosmetics.borrow_mut();
			let unknown = cosmetics.iter_mut().filter(|worn| worn.is_none());
			for ((unknown, user_id), worn) in unknown.zip(missing).zip(loaded) {
				kept.insert(user_id, Kept::new(worn.clone()), 1);
				*unknown = Some(worn);
			}
		}
		Ok(cosmetics
			.into_iter()
			.map(Option::unwrap_or_default)
			.collect())
	}

	/// Follows `server` until the returned handle is dropped, and sends the sources that it says
	/// changed to `changed`.
	pub(super) fn follow(
		&self, server: LiveServer, changed: mpsc::UnboundedSender<Source>,
	) -> AbortOnDropHandle<()> {
		self.0.providers.follow(server, changed)
	}

	fn kept(&self, login: &str, now: SystemTime) -> Option<Rc<ChannelAssets>> {
		let mut channels = self.0.channels.borrow_mut();
		channels.get(login).and_then(|kept| kept.fresh_at(now, TTL))
	}

	fn keep(&self, login: String, assets: &Rc<ChannelAssets>, now: SystemTime) {
		let kept = Kept {
			value: Rc::clone(assets),
			loaded_at: now,
		};
		// A channel weighs something even if it has nothing.
		let weight = assets.len() + 1;
		self.0.channels.borrow_mut().insert(login, kept, weight);
	}
}

fn source_key(source: Source, channel: &Channel) -> SourceKey {
	let channel_id = if source.is_global() {
		String::new()
	} else {
		channel.id.clone()
	};
	SourceKey { source, channel_id }
}

impl<T: Clone> Kept<T> {
	fn new(value: T) -> Self {
		Self {
			value,
			loaded_at: SystemTime::now(),
		}
	}

	/// The value, if it is younger than `ttl`.
	fn fresh(&self, ttl: Duration) -> Option<T> {
		self.fresh_at(SystemTime::now(), ttl)
	}

	fn fresh_at(&self, now: SystemTime, ttl: Duration) -> Option<T> {
		let age = now.duration_since(self.loaded_at);
		age.is_ok_and(|age| age < ttl).then(|| self.value.clone())
	}
}

#[cfg(test)]
mod tests;
