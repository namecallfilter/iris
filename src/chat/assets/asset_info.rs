use super::channel::{BadgeImage, emote_url};
use super::emote::{ChatEmote, Provider};

/// A badge or an emote, as its sheet tells of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetInfo {
	pub kind: AssetKind,
	/// The title of a badge, or the token of an emote.
	pub name: String,
	pub provider: Provider,
	/// The address of its picture.
	pub url: String,
	/// What its author named an emote that the channel calls otherwise.
	pub original_name: Option<String>,
	pub author: Option<String>,
	/// The color that a badge is drawn on, as `0xRRGGBB`.
	pub background: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
	Badge,
	Emote,
}

impl AssetInfo {
	#[must_use]
	pub fn badge(badge: &BadgeImage) -> Self {
		Self {
			kind: AssetKind::Badge,
			name: badge.title.clone(),
			provider: badge.provider,
			url: badge.url.clone(),
			original_name: None,
			author: None,
			background: badge.background,
		}
	}

	/// The Twitch badge titled `title`, whose picture is at `url`.
	#[must_use]
	pub fn twitch_badge(title: &str, url: &str) -> Self {
		Self {
			kind: AssetKind::Badge,
			name: title.to_owned(),
			provider: Provider::Twitch,
			url: url.to_owned(),
			original_name: None,
			author: None,
			background: None,
		}
	}

	/// `emote`, with its picture for a dark background if `is_dark`.
	#[must_use]
	pub fn emote(emote: &ChatEmote, is_dark: bool) -> Self {
		Self {
			kind: AssetKind::Emote,
			name: emote.token.clone(),
			provider: emote.provider,
			url: emote.url(is_dark),
			original_name: emote.original_name.clone(),
			author: emote.author.clone(),
			background: None,
		}
	}

	/// The Twitch emote `id` that `token` stands for, with its picture for a dark background if
	/// `is_dark`.
	#[must_use]
	pub fn twitch_emote(token: &str, id: &str, is_dark: bool) -> Self {
		Self {
			kind: AssetKind::Emote,
			name: token.to_owned(),
			provider: Provider::Twitch,
			url: emote_url(id, is_dark),
			original_name: None,
			author: None,
			background: None,
		}
	}

	/// Who it comes from and what it is, as `7TV emote`.
	#[must_use]
	pub fn origin(&self) -> String {
		let kind = match self.kind {
			AssetKind::Badge => "badge",
			AssetKind::Emote => "emote",
		};
		format!("{} {kind}", self.provider.name())
	}
}
