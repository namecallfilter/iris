use std::cell::RefCell;
use std::fmt::{self, Debug, Formatter};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use super::cache::BoundedCache;
use super::channel::{ChannelAssets, EmoteSet};
use crate::api::{self, ApiError, TwitchClient, UnlockedChatEmotes};

/// How many badges and emotes are kept, of all channels together.
const CAPACITY: usize = 20_000;
const TTL: Duration = Duration::from_mins(10);

/// Loads the badges and emotes of chats, and keeps those of the latest channels for a while.
///
/// Clones share what they keep.
#[derive(Clone)]
pub struct ChatAssetStore(Rc<Inner>);

struct Inner {
	client: TwitchClient,
	/// By the login of the channel.
	channels: RefCell<BoundedCache<String, Kept>>,
}

struct Kept {
	assets: Rc<ChannelAssets>,
	// An `Instant` stands still on Android while the device sleeps.
	loaded_at: SystemTime,
}

impl Debug for ChatAssetStore {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("ChatAssetStore").finish_non_exhaustive()
	}
}

impl ChatAssetStore {
	#[must_use]
	pub fn new(client: TwitchClient) -> Self {
		Self(Rc::new(Inner {
			client,
			channels: RefCell::new(BoundedCache::new(CAPACITY)),
		}))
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
		self.0.client.all_pages(operation).await.map(EmoteSet::new)
	}

	fn kept(&self, login: &str, now: SystemTime) -> Option<Rc<ChannelAssets>> {
		let mut channels = self.0.channels.borrow_mut();
		let kept = channels.get(login)?;
		let age = now.duration_since(kept.loaded_at);
		let is_fresh = age.is_ok_and(|age| age < TTL);
		is_fresh.then(|| Rc::clone(&kept.assets))
	}

	fn keep(&self, login: String, assets: &Rc<ChannelAssets>, now: SystemTime) {
		let kept = Kept {
			assets: Rc::clone(assets),
			loaded_at: now,
		};
		// A channel weighs something even if it has nothing.
		let weight = assets.len() + 1;
		self.0.channels.borrow_mut().insert(login, kept, weight);
	}
}

#[cfg(test)]
mod tests;
