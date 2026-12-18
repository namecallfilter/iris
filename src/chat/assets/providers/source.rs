use reqwest::Url;

use super::super::super::account::Channel;
use super::super::channel::EmoteSet;
use super::super::emote::Provider;
use super::client::Origins;
use super::seven_tv::Topic;
use super::{ProviderError, at, bttv, ffz, seven_tv};

/// A list of emotes of a provider. Where several have an emote with the same token, the one that is
/// later in [`Source::ALL`] has its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
	FfzGlobal,
	BttvGlobal,
	SevenTvGlobal,
	FfzChannel,
	BttvChannel,
	SevenTvChannel,
}

impl Source {
	pub const ALL: [Self; 6] = [
		Self::FfzGlobal,
		Self::BttvGlobal,
		Self::SevenTvGlobal,
		Self::FfzChannel,
		Self::BttvChannel,
		Self::SevenTvChannel,
	];

	pub const fn provider(self) -> Provider {
		match self {
			Self::SevenTvGlobal | Self::SevenTvChannel => Provider::SevenTv,
			Self::BttvGlobal | Self::BttvChannel => Provider::Bttv,
			Self::FfzGlobal | Self::FfzChannel => Provider::Ffz,
		}
	}

	/// Whether every chat has it, rather than that of one channel.
	pub const fn is_global(self) -> bool {
		matches!(
			self,
			Self::SevenTvGlobal | Self::BttvGlobal | Self::FfzGlobal
		)
	}

	/// Where its emotes for the chat of `channel` are.
	pub(super) fn url(self, origins: &Origins, channel: &Channel) -> Url {
		match self {
			Self::SevenTvGlobal => at(&origins.seven_tv, &["v3", "emote-sets", "global"]),
			Self::SevenTvChannel => at(&origins.seven_tv, &["v3", "users", "twitch", &channel.id]),
			Self::BttvGlobal => at(&origins.bttv, &["3", "cached", "emotes", "global"]),
			Self::BttvChannel => at(&origins.bttv, &[
				"3",
				"cached",
				"users",
				"twitch",
				&channel.id,
			]),
			Self::FfzGlobal => at(&origins.ffz, &["v1", "set", "global"]),
			Self::FfzChannel => at(&origins.ffz, &["v1", "room", &channel.login]),
		}
	}

	/// Reads what its provider answered.
	pub(super) fn read(self, body: &str) -> Result<SourceEmotes, ProviderError> {
		match self {
			Self::SevenTvGlobal => seven_tv::read_global(body),
			Self::SevenTvChannel => seven_tv::read_channel(body),
			Self::BttvGlobal => bttv::read_global(body),
			Self::BttvChannel => bttv::read_channel(body),
			Self::FfzGlobal => ffz::read_sets(body, /* is_global= */ true),
			Self::FfzChannel => ffz::read_sets(body, /* is_global= */ false),
		}
	}
}

/// The emotes of a [`Source`].
#[derive(Debug, Default)]
pub struct SourceEmotes {
	pub emotes: EmoteSet,
	/// What 7TV's events about changes to these emotes are about.
	pub topics: Vec<Topic>,
}

impl SourceEmotes {
	pub(super) fn new(emotes: EmoteSet) -> Self {
		Self {
			emotes,
			topics: Vec::new(),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_addresses_of_a_channel_are_under_each_origin() {
		let origins = Origins::local("http://127.0.0.1:1");
		let channel = Channel::new("12", "Some_One").unwrap();
		let paths = Source::ALL.map(|source| source.url(&origins, &channel).path().to_owned());
		assert_eq!(paths, [
			"/ffz/v1/set/global",
			"/bttv/3/cached/emotes/global",
			"/7tv/v3/emote-sets/global",
			"/ffz/v1/room/some_one",
			"/bttv/3/cached/users/twitch/12",
			"/7tv/v3/users/twitch/12",
		]);
	}
}
