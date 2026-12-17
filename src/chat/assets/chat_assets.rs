use std::rc::Rc;

use gpui::{Context, Task};

use super::super::account::Channel;
use super::super::backoff::Backoff;
use super::super::message::Badge;
use super::{BadgeImage, ChannelAssets, ChatAssetStore, EmoteSet};
use crate::api::{ApiError, Emote};
use crate::ui::LoadState;

/// The badges and emotes of one chat, as they load.
pub struct ChatAssets {
	store: ChatAssetStore,
	channel: Channel,
	shared: Load<Rc<ChannelAssets>>,
	unlocked: Load<EmoteSet>,
	backoff: Backoff,
	retry: Option<Task<()>>,
}

enum Load<T> {
	Idle,
	Loading(#[expect(dead_code, reason = "held only to be dropped")] Task<()>),
	Loaded(T),
	Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmoteCategory {
	/// The emotes of the channel, whether or not the user can send them.
	Channel,
	Global,
	/// All that the signed-in user can send.
	Unlocked,
}

/// The emotes of a category that are there so far.
pub struct EmoteList<'a> {
	pub emotes: &'a [Emote],
	pub state: LoadState,
}

impl ChatAssets {
	/// Starts to load what anybody can see in the chat of `channel`.
	pub fn new(store: ChatAssetStore, channel: Channel, cx: &mut Context<Self>) -> Self {
		let mut assets = Self {
			store,
			channel,
			shared: Load::Idle,
			unlocked: Load::Idle,
			backoff: Backoff::default(),
			retry: None,
		};
		assets.load(EmoteCategory::Channel, cx);
		assets
	}

	/// Loads `category`, unless it is there or on its way.
	pub fn load(&mut self, category: EmoteCategory, cx: &mut Context<Self>) {
		let store = self.store.clone();
		match category {
			EmoteCategory::Channel | EmoteCategory::Global => {
				if self.shared.is_needed() {
					let login = self.channel.login.clone();
					self.shared = Load::Loading(cx.spawn(async move |assets, cx| {
						let loaded = store.channel(&login).await;
						let _ = assets.update(cx, |assets, cx| {
							if loaded.as_ref().is_err_and(ApiError::is_transient) {
								assets.retry_later(cx);
							}
							assets.shared = loaded.into();
							cx.notify();
						});
					}));
				}
			}
			EmoteCategory::Unlocked => {
				if self.unlocked.is_needed() {
					let channel_id = self.channel.id.clone();
					self.unlocked = Load::Loading(cx.spawn(async move |assets, cx| {
						let loaded = store.unlocked_emotes(&channel_id).await;
						let _ = assets.update(cx, |assets, cx| {
							assets.unlocked = loaded.into();
							cx.notify();
						});
					}));
				}
			}
		}
		cx.notify();
	}

	/// Loads what anybody can see again after a while. Messages need their badges even if the user
	/// never opens the emotes, where they could ask for another attempt.
	fn retry_later(&mut self, cx: &Context<Self>) {
		let delay = self.backoff.next_delay();
		self.retry = Some(cx.spawn(async move |assets, cx| {
			cx.background_executor().timer(delay).await;
			let _ = assets.update(cx, |assets, cx| assets.load(EmoteCategory::Channel, cx));
		}));
	}

	pub fn badge(&self, badge: &Badge) -> Option<&BadgeImage> {
		self.shared.loaded()?.badge(badge)
	}

	/// The emote that `token` stands for in a message of the user.
	pub fn emote(&self, token: &str) -> Option<&Emote> {
		let unlocked = self.unlocked.loaded().and_then(|set| set.find(token));
		unlocked.or_else(|| {
			let shared = self.shared.loaded()?;
			let channel_emote = shared.channel_emotes.find(token);
			channel_emote.or_else(|| shared.global_emotes.find(token))
		})
	}

	pub fn emotes(&self, category: EmoteCategory) -> EmoteList<'_> {
		let (set, state) = match category {
			EmoteCategory::Channel => (
				self.shared.loaded().map(|shared| &shared.channel_emotes),
				self.shared.state(),
			),
			EmoteCategory::Global => (
				self.shared.loaded().map(|shared| &shared.global_emotes),
				self.shared.state(),
			),
			EmoteCategory::Unlocked => (self.unlocked.loaded(), self.unlocked.state()),
		};
		EmoteList {
			emotes: set.map_or(&[], EmoteSet::as_slice),
			state,
		}
	}
}

impl<T> Load<T> {
	const fn is_needed(&self) -> bool {
		matches!(self, Self::Idle | Self::Failed)
	}

	const fn loaded(&self) -> Option<&T> {
		match self {
			Self::Loaded(value) => Some(value),
			Self::Idle | Self::Loading(_) | Self::Failed => None,
		}
	}

	fn state(&self) -> LoadState {
		match self {
			Self::Idle | Self::Loading(_) => LoadState::Loading,
			Self::Loaded(_) => LoadState::Loaded,
			Self::Failed => LoadState::Failed("Emotes did not load.".into()),
		}
	}
}

impl<T> From<Result<T, ApiError>> for Load<T> {
	fn from(result: Result<T, ApiError>) -> Self {
		match result {
			Ok(value) => Self::Loaded(value),
			Err(error) => {
				log::warn!("emotes did not load: {error}");
				Self::Failed
			}
		}
	}
}
