use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::settings::{AcceptedChatRules, ProxyUrl, RecentEmotes, SearchHistory};
use crate::ui::{StreamSort, ThemeMode};

/// Everything the user can set. Each section falls back to its defaults on its own, so one that
/// cannot be read leaves the others as the user set them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
	#[serde(deserialize_with = "section")]
	pub theme: ThemeMode,
	#[serde(deserialize_with = "section")]
	pub playback: PlaybackPreferences,
	/// Kept apart from the others, as a secret.
	#[serde(skip)]
	pub ad_proxy: AdProxyPreferences,
	#[serde(deserialize_with = "section")]
	pub chat: ChatPreferences,
	#[serde(deserialize_with = "section")]
	pub browse: BrowsePreferences,
	/// The order that the user last chose for the live channels of the Following tab.
	#[serde(deserialize_with = "section")]
	pub following_sort: StreamSort,
	#[serde(deserialize_with = "section")]
	pub recent_searches: SearchHistory,
	#[serde(deserialize_with = "section")]
	pub accepted_chat_rules: AcceptedChatRules,
	#[serde(deserialize_with = "section")]
	pub recent_emotes: RecentEmotes,
}

fn section<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
	deserializer: D,
) -> Result<T, D::Error> {
	let value = Value::deserialize(deserializer)?;
	Ok(serde_json::from_value(value).unwrap_or_default())
}

impl Preferences {
	/// These preferences with each number moved into the range that the app can show.
	#[must_use]
	pub(super) fn clamped(mut self) -> Self {
		let width = &mut self.playback.landscape_chat_width;
		*width = width.filter(|width| *width > 0. && *width < 1.);
		let chat = &mut self.chat;
		chat.font_size = chat.font_size.clamp(10., 24.);
		for scale in [
			&mut chat.emote_scale,
			&mut chat.badge_scale,
			&mut chat.message_scale,
		] {
			*scale = scale.clamp(0.5, 2.);
		}
		chat.message_spacing = chat.message_spacing.clamp(0., 16.);
		chat.manual_delay_seconds = chat.manual_delay_seconds.clamp(0., 30.);
		self
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackPreferences {
	pub picture_in_picture: bool,
	pub mini_player: bool,
	pub low_latency: bool,
	/// The part of a landscape player's width that chat takes, between 0 and 1, or `None` until the
	/// user resizes it.
	pub landscape_chat_width: Option<f32>,
}

impl Default for PlaybackPreferences {
	fn default() -> Self {
		Self {
			picture_in_picture: true,
			mini_player: true,
			low_latency: true,
			landscape_chat_width: None,
		}
	}
}

/// Its `Debug` leaves out the proxies' addresses, which can have a password.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdProxyPreferences {
	pub enabled: bool,
	/// In the order in which they are tried.
	pub urls: Vec<ProxyUrl>,
}

impl fmt::Debug for AdProxyPreferences {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("AdProxyPreferences")
			.field("enabled", &self.enabled)
			.finish_non_exhaustive()
	}
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimestampFormat {
	#[default]
	TwentyFourHour,
	TwelveHour,
}

/// The order that the user last chose for each list of Browse.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowsePreferences {
	/// One of the two that categories can be in.
	pub category_sort: StreamSort,
	/// The order of the live channels of all categories.
	pub live_channel_sort: StreamSort,
	/// The order of the live channels of one category, whichever it is.
	pub category_stream_sort: StreamSort,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
	clippy::struct_excessive_bools,
	reason = "each is a switch of its own in Settings, and every combination is valid"
)]
pub struct ChatPreferences {
	pub font_size: f32,
	pub emote_scale: f32,
	pub badge_scale: f32,
	pub message_scale: f32,
	pub message_spacing: f32,
	pub emote_autocomplete: bool,
	pub show_timestamps: bool,
	pub timestamp_format: TimestampFormat,
	pub show_deleted_messages: bool,
	/// Whether chat waits for the player's latency, in place of
	/// [`manual_delay_seconds`](Self::manual_delay_seconds).
	pub auto_sync: bool,
	pub manual_delay_seconds: f32,
	pub auto_claim_channel_points: bool,
	pub show_watch_streak_popups: bool,
	pub highlight_first_messages: bool,
	pub highlight_mentions: bool,
	pub mention_sounds: bool,
	pub show_subscription_notices: bool,
	pub show_announcements: bool,
	pub show_raid_notices: bool,
	pub show_moderation_notices: bool,
	pub show_badges: bool,
	pub twitch_badges: bool,
	pub seven_tv_badges: bool,
	pub bttv_badges: bool,
	pub ffz_badges: bool,
	pub show_emotes: bool,
	pub twitch_emotes: bool,
	pub seven_tv_emotes: bool,
	pub bttv_emotes: bool,
	pub ffz_emotes: bool,
	pub seven_tv_paints: bool,
	pub animated_paints: bool,
}

impl Default for ChatPreferences {
	fn default() -> Self {
		Self {
			font_size: 14.,
			emote_scale: 1.,
			badge_scale: 1.,
			message_scale: 1.,
			message_spacing: 6.,
			emote_autocomplete: true,
			show_timestamps: false,
			timestamp_format: TimestampFormat::default(),
			show_deleted_messages: false,
			auto_sync: true,
			manual_delay_seconds: 0.,
			auto_claim_channel_points: true,
			show_watch_streak_popups: true,
			highlight_first_messages: true,
			highlight_mentions: true,
			mention_sounds: true,
			show_subscription_notices: true,
			show_announcements: true,
			show_raid_notices: true,
			show_moderation_notices: true,
			show_badges: true,
			twitch_badges: true,
			seven_tv_badges: true,
			bttv_badges: true,
			ffz_badges: true,
			show_emotes: true,
			twitch_emotes: true,
			seven_tv_emotes: true,
			bttv_emotes: true,
			ffz_emotes: true,
			seven_tv_paints: true,
			animated_paints: true,
		}
	}
}
