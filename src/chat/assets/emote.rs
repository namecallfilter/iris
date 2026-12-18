use gpui::{Pixels, Size, size};

use super::channel::emote_url;
use crate::api;
use crate::settings::ChatPreferences;

/// Who an emote or a badge comes from. The user can turn each off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
	Twitch,
	SevenTv,
	Bttv,
	Ffz,
}

impl Provider {
	pub const fn shows_emotes(self, preferences: &ChatPreferences) -> bool {
		preferences.show_emotes
			&& match self {
				Self::Twitch => preferences.twitch_emotes,
				Self::SevenTv => preferences.seven_tv_emotes,
				Self::Bttv => preferences.bttv_emotes,
				Self::Ffz => preferences.ffz_emotes,
			}
	}

	pub const fn shows_badges(self, preferences: &ChatPreferences) -> bool {
		preferences.show_badges
			&& match self {
				Self::Twitch => preferences.twitch_badges,
				Self::SevenTv => preferences.seven_tv_badges,
				Self::Bttv => preferences.bttv_badges,
				Self::Ffz => preferences.ffz_badges,
			}
	}
}

/// An emote, which a word stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatEmote {
	pub token: String,
	pub provider: Provider,
	picture: Picture,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Picture {
	/// Twitch draws its emotes for a light or a dark background.
	Twitch { id: String },
	Hosted {
		url: String,
		size: Option<PictureSize>,
	},
}

/// How large a picture is, in its own pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureSize {
	width: u16,
	height: u16,
}

impl PictureSize {
	/// The size of a picture that its provider says is `width` by `height`, if that is a size.
	pub fn new(width: u64, height: u64) -> Option<Self> {
		let width = u16::try_from(width).ok().filter(|&width| width > 0)?;
		let height = u16::try_from(height).ok().filter(|&height| height > 0)?;
		Some(Self { width, height })
	}
}

impl ChatEmote {
	pub fn twitch(emote: api::Emote) -> Self {
		Self {
			token: emote.token,
			provider: Provider::Twitch,
			picture: Picture::Twitch { id: emote.id },
		}
	}

	/// An emote of a provider other than Twitch, whose picture at `url` has `size` if the provider
	/// says.
	pub fn hosted(
		provider: Provider, token: String, url: String, size: Option<PictureSize>,
	) -> Self {
		Self {
			token,
			provider,
			picture: Picture::Hosted { url, size },
		}
	}

	/// The address of its picture, for a dark background if `is_dark`.
	pub fn url(&self, is_dark: bool) -> String {
		match &self.picture {
			Picture::Twitch { id } => emote_url(id, is_dark),
			Picture::Hosted { url, .. } => url.clone(),
		}
	}

	/// How large it is drawn at `height`, which keeps the ratio of its picture. One whose size is
	/// not known is square.
	pub fn size_at(&self, height: Pixels) -> Size<Pixels> {
		let ratio = match &self.picture {
			Picture::Hosted {
				size: Some(picture),
				..
			} => f32::from(picture.width) / f32::from(picture.height),
			Picture::Hosted { size: None, .. } | Picture::Twitch { .. } => 1.,
		};
		size(height * ratio, height)
	}
}

#[cfg(test)]
mod tests {
	use gpui::px;

	use super::*;

	fn hosted(size: Option<PictureSize>) -> ChatEmote {
		let url = "https://cdn.test/wide.webp".to_owned();
		ChatEmote::hosted(Provider::SevenTv, "wide".to_owned(), url, size)
	}

	#[test]
	fn a_wide_emote_keeps_its_ratio_at_the_height_of_the_line() {
		let wide = hosted(PictureSize::new(112, 32));
		assert_eq!(wide.size_at(px(24.)), size(px(84.), px(24.)));
		assert_eq!(hosted(None).size_at(px(24.)), size(px(24.), px(24.)));
		let twitch = ChatEmote::twitch(api::Emote {
			id: "25".to_owned(),
			token: "Kappa".to_owned(),
		});
		assert_eq!(twitch.size_at(px(24.)), size(px(24.), px(24.)));
	}

	#[test]
	fn a_size_without_an_area_is_no_size() {
		for (width, height) in [(0, 32), (32, 0), (70_000, 32)] {
			assert_eq!(PictureSize::new(width, height), None, "{width}x{height}");
		}
		assert!(PictureSize::new(1, 1).is_some());
	}

	#[test]
	fn twitch_draws_its_emotes_for_the_theme_and_others_have_one_picture() {
		let twitch = ChatEmote::twitch(api::Emote {
			id: "25".to_owned(),
			token: "Kappa".to_owned(),
		});
		assert!(twitch.url(true).contains("/dark/"));
		assert!(twitch.url(false).contains("/light/"));
		assert_eq!(hosted(None).url(true), "https://cdn.test/wide.webp");
		assert_eq!(hosted(None).url(false), "https://cdn.test/wide.webp");
	}

	#[test]
	fn each_provider_has_its_own_switches_under_the_main_ones() {
		let mut preferences = ChatPreferences {
			seven_tv_emotes: false,
			ffz_badges: false,
			..ChatPreferences::default()
		};
		assert!(!Provider::SevenTv.shows_emotes(&preferences));
		assert!(Provider::Bttv.shows_emotes(&preferences));
		assert!(Provider::SevenTv.shows_badges(&preferences));
		assert!(!Provider::Ffz.shows_badges(&preferences));
		preferences.show_emotes = false;
		preferences.show_badges = false;
		assert!(!Provider::Twitch.shows_emotes(&preferences));
		assert!(!Provider::Twitch.shows_badges(&preferences));
	}
}
