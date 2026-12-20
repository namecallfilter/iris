use std::collections::HashMap;
use std::collections::hash_map::Entry;

use gpui::android::InlineImage;
use gpui::{Pixels, SharedUri, rgb, size};

use super::super::message::{Badge, Chatter, KnownChatter, parse_color};
use super::emote::{ChatEmote, Provider};
use crate::api::ChannelChatAssets;

/// How many emotes a set keeps. Twitch lets a user unlock more than anybody could look through.
const MAX_EMOTES: usize = 20_000;

/// The badges and emotes that anybody can see in a channel's chat.
#[derive(Debug)]
pub struct ChannelAssets {
	badges: HashMap<Badge, BadgeImage>,
	/// Whose channel it is.
	pub broadcaster: KnownChatter,
	pub global_emotes: EmoteSet,
	pub channel_emotes: EmoteSet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadgeImage {
	pub title: String,
	pub url: String,
	pub provider: Provider,
	/// The color that it is drawn on, as `0xRRGGBB`, as FrankerFaceZ draws its badges.
	pub background: Option<u32>,
}

impl BadgeImage {
	/// Its picture on a line, `side` wide and high.
	pub fn image(&self, side: Pixels) -> InlineImage {
		let image = InlineImage::new(SharedUri::from(self.url.clone()), size(side, side));
		match self.background {
			Some(color) => image.background(rgb(color)),
			None => image,
		}
	}
}

impl ChannelAssets {
	pub fn badge(&self, badge: &Badge) -> Option<&BadgeImage> {
		self.badges.get(badge)
	}

	/// How many badges and emotes there are.
	pub fn len(&self) -> usize {
		self.badges.len()
			+ self.global_emotes.as_slice().len()
			+ self.channel_emotes.as_slice().len()
	}
}

impl From<ChannelChatAssets> for ChannelAssets {
	fn from(assets: ChannelChatAssets) -> Self {
		let badges = assets
			.global_badges
			.into_iter()
			.chain(assets.channel_badges);
		let badges = badges.map(|badge| {
			let image = BadgeImage {
				title: badge.title,
				url: badge.image_url,
				provider: Provider::Twitch,
				background: None,
			};
			(badge.key.into(), image)
		});
		let emotes =
			|emotes: Vec<_>| EmoteSet::new(emotes.into_iter().map(ChatEmote::twitch).collect());
		let broadcaster = assets.broadcaster;
		Self {
			badges: badges.collect(),
			broadcaster: KnownChatter {
				chatter: Chatter {
					id: broadcaster.id,
					login: broadcaster.login,
					display_name: broadcaster.display_name,
				},
				color: assets.broadcaster_color.as_deref().and_then(parse_color),
			},
			global_emotes: emotes(assets.global_emotes),
			channel_emotes: emotes(assets.channel_emotes),
		}
	}
}

/// Emotes in alphabetical order, each with a token of its own.
#[derive(Debug, Default)]
pub struct EmoteSet {
	emotes: Vec<ChatEmote>,
	/// Where the emote of each token is in `emotes`.
	by_token: HashMap<String, usize>,
}

impl EmoteSet {
	pub fn new(mut emotes: Vec<ChatEmote>) -> Self {
		// The tokens of Twitch's smileys are regular expressions, such as `\:-?\)`, which nobody
		// can send.
		emotes.retain(|emote| !emote.token.contains('\\'));
		emotes.truncate(MAX_EMOTES);
		emotes.sort_by_cached_key(|emote| emote.token.to_lowercase());
		let mut by_token = HashMap::new();
		emotes.retain(|emote| {
			let index = by_token.len();
			match by_token.entry(emote.token.clone()) {
				Entry::Vacant(entry) => {
					entry.insert(index);
					true
				}
				Entry::Occupied(_) => false,
			}
		});
		Self { emotes, by_token }
	}

	pub fn find(&self, token: &str) -> Option<&ChatEmote> {
		self.by_token.get(token).map(|&index| &self.emotes[index])
	}

	pub fn as_slice(&self) -> &[ChatEmote] {
		&self.emotes
	}
}

/// The address of the picture of the emote `id` for a light or dark background, which is animated if
/// the emote is.
// https://dev.twitch.tv/docs/api/reference/#get-channel-emotes
pub fn emote_url(id: &str, is_dark: bool) -> String {
	let theme = if is_dark { "dark" } else { "light" };
	format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/{theme}/2.0")
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::api::Emote;

	fn emote(id: &str, token: &str) -> ChatEmote {
		ChatEmote::twitch(Emote {
			id: id.to_owned(),
			token: token.to_owned(),
		})
	}

	#[test]
	fn a_set_is_in_alphabetical_order_and_finds_its_emotes() {
		let set = EmoteSet::new(vec![
			emote("1", "Kappa"),
			emote("2", "anele"),
			emote("3", "Kappa"),
			emote("4", r"\:-?\)"),
			emote("5", "BibleThump"),
		]);
		let tokens: Vec<_> = set.as_slice().iter().map(|emote| &emote.token).collect();
		assert_eq!(tokens, ["anele", "BibleThump", "Kappa"]);
		for (token, id) in [("anele", "2"), ("BibleThump", "5"), ("Kappa", "1")] {
			assert_eq!(set.find(token), Some(&emote(id, token)));
		}
		assert_eq!(set.find("kappa"), None);
	}

	#[test]
	fn a_set_is_bounded() {
		let emotes = (0..MAX_EMOTES + 10).map(|id| emote(&id.to_string(), &format!("emote{id}")));
		let set = EmoteSet::new(emotes.collect());
		assert_eq!(set.as_slice().len(), MAX_EMOTES);
		assert_eq!(set.by_token.len(), MAX_EMOTES);
	}
}
