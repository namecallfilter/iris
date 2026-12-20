use gpui::android::InlineImage;
use gpui::{Pixels, SharedUri, size};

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
	/// What the user knows it by.
	pub const fn name(self) -> &'static str {
		match self {
			Self::Twitch => "Twitch",
			Self::SevenTv => "7TV",
			Self::Bttv => "BTTV",
			Self::Ffz => "FFZ",
		}
	}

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
	/// Whether it is drawn over the emote before it, as a hat on a face, and takes no room.
	pub is_zero_width: bool,
	/// What its author named it, where the channel calls it otherwise.
	pub original_name: Option<String>,
	pub author: Option<String>,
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
			is_zero_width: false,
			original_name: None,
			author: None,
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
			is_zero_width: false,
			original_name: None,
			author: None,
			picture: Picture::Hosted { url, size },
		}
	}

	/// The emote, which `author` made and named `original_name`.
	#[must_use]
	pub fn credited(mut self, original_name: Option<String>, author: Option<String>) -> Self {
		self.original_name = original_name.filter(|name| *name != self.token);
		self.author = author.filter(|author| !author.is_empty());
		self
	}

	/// The emote, drawn over the one before it if `is_zero_width`.
	#[must_use]
	pub const fn zero_width(mut self, is_zero_width: bool) -> Self {
		self.is_zero_width = is_zero_width;
		self
	}

	/// The address of its picture, for a dark background if `is_dark`.
	pub fn url(&self, is_dark: bool) -> String {
		match &self.picture {
			Picture::Twitch { id } => emote_url(id, is_dark),
			Picture::Hosted { url, .. } => url.clone(),
		}
	}

	/// Its picture on a line where it is `height` high, which keeps the ratio of the picture, and
	/// is for a dark background if `is_dark`. One whose size its provider doesn't say is as wide as
	/// its picture makes it once that loads.
	pub fn image(&self, height: Pixels, is_dark: bool) -> InlineImage {
		let source = SharedUri::from(self.url(is_dark));
		let image = match &self.picture {
			Picture::Hosted {
				size: Some(picture),
				..
			} => {
				let ratio = f32::from(picture.width) / f32::from(picture.height);
				InlineImage::new(source, size(height * ratio, height))
			}
			Picture::Hosted { size: None, .. } => InlineImage::with_height(source, height),
			Picture::Twitch { .. } => InlineImage::new(source, size(height, height)),
		};
		if self.is_zero_width {
			image.overlay()
		} else {
			image
		}
	}
}

#[cfg(test)]
mod tests {
	use gpui::px;

	use super::*;

	const WIDE: &str = "https://cdn.test/wide.webp";

	fn hosted(size: Option<PictureSize>) -> ChatEmote {
		ChatEmote::hosted(Provider::SevenTv, "wide".to_owned(), WIDE.to_owned(), size)
	}

	#[test]
	fn an_emote_keeps_the_ratio_of_its_picture_at_the_height_of_the_line() {
		let image = |emote: &ChatEmote| emote.image(px(24.), true);
		let wide = hosted(PictureSize::new(112, 32));
		assert_eq!(
			image(&wide),
			InlineImage::new(SharedUri::from(WIDE), size(px(84.), px(24.)))
		);
		assert_eq!(
			image(&hosted(None)),
			InlineImage::with_height(SharedUri::from(WIDE), px(24.)),
			"one of unknown size is as wide as its picture"
		);
		let twitch = ChatEmote::twitch(api::Emote {
			id: "25".to_owned(),
			token: "Kappa".to_owned(),
		});
		let square = size(px(24.), px(24.));
		let kappa = SharedUri::from(twitch.url(true));
		assert_eq!(image(&twitch), InlineImage::new(kappa, square));
	}

	#[test]
	fn a_zero_width_emote_is_drawn_over_the_one_before_it() {
		let hat = hosted(None).zero_width(true);
		let over = InlineImage::with_height(SharedUri::from(WIDE), px(24.)).overlay();
		assert_eq!(hat.image(px(24.), true), over);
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
		assert_eq!(hosted(None).url(true), WIDE);
		assert_eq!(hosted(None).url(false), WIDE);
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
