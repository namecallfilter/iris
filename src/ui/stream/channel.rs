//! What Iris shows of a channel that is live.

use std::time::{Duration, SystemTime};

use gpui::SharedString;

use crate::api::{Stream, User};

/// A channel that is live and its stream, as Twitch gives them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamChannel {
	/// The id of the channel's user.
	pub id: SharedString,
	/// The name in the channel's address.
	pub login: SharedString,
	/// The name that the channel goes by, which is empty if Twitch gives none.
	pub display_name: SharedString,
	/// The address of the channel's picture.
	pub avatar_url: Option<SharedString>,
	/// Whether the channel is a Twitch partner.
	pub is_partner: bool,
	/// The stream's title, which can be empty.
	pub title: SharedString,
	/// The id of the stream's category, which is empty if it has none.
	pub category_id: SharedString,
	/// The name of the stream's category, which is empty if it has none.
	pub category: SharedString,
	/// How many are watching the stream.
	pub viewer_count: u64,
	/// The address of a picture of the stream, as a template or at some size.
	pub thumbnail_url: Option<SharedString>,
	/// When the stream started.
	pub started_at: Option<SystemTime>,
}

impl StreamChannel {
	/// The name to show for the channel: its display name, or else its login.
	#[must_use]
	pub fn name(&self) -> &SharedString {
		if self.display_name.is_empty() {
			&self.login
		} else {
			&self.display_name
		}
	}

	/// How long the stream has been live at `now`, if Twitch says when it started. That is no time
	/// at all if the phone's clock is behind Twitch's.
	#[must_use]
	pub fn live_for(&self, now: SystemTime) -> Option<Duration> {
		Some(now.duration_since(self.started_at?).unwrap_or_default())
	}

	/// How long the stream has been live at `now`, as in `2h 5m`, as [`live_for`](Self::live_for)
	/// has it.
	#[must_use]
	pub fn uptime(&self, now: SystemTime) -> Option<String> {
		let minutes = self.live_for(now)?.as_secs() / 60;
		Some(match (minutes / 60, minutes % 60) {
			(0, minutes) => format!("{minutes}m"),
			(hours, minutes) => format!("{hours}h {minutes}m"),
		})
	}
}

/// The channel of a user, with nothing of a stream.
impl From<&User> for StreamChannel {
	fn from(user: &User) -> Self {
		Self {
			id: user.id.as_str().into(),
			login: user.login.as_str().into(),
			display_name: user.display_name.as_str().into(),
			avatar_url: user.profile_image_url.as_deref().map(SharedString::new),
			is_partner: user.is_partner,
			..Self::default()
		}
	}
}

impl From<&Stream> for StreamChannel {
	fn from(stream: &Stream) -> Self {
		let text = |text: Option<&str>| text.map_or_default(SharedString::new);
		let game = stream.game.as_ref();
		Self {
			title: text(stream.title.as_deref()),
			category_id: text(game.map(|game| game.id.as_str())),
			category: text(game.map(|game| game.name.as_str())),
			viewer_count: stream.viewers_count.unwrap_or(0),
			thumbnail_url: stream.preview_image_url.as_deref().map(SharedString::new),
			started_at: stream
				.started_at
				.and_then(|started_at| SystemTime::try_from(started_at).ok()),
			..Self::from(&stream.broadcaster)
		}
	}
}

#[cfg(test)]
mod tests {
	use std::time::{Duration, SystemTime};

	use super::*;
	use crate::api::Game;

	fn stream() -> Stream {
		Stream {
			id: "stream".to_owned(),
			broadcaster: User {
				id: "1".to_owned(),
				login: "ann_lee".to_owned(),
				display_name: "Ann Lee".to_owned(),
				is_partner: true,
				profile_image_url: Some("https://cdn/ann.png".to_owned()),
			},
			title: Some("Cooking with fire".to_owned()),
			game: Some(Game {
				id: "2".to_owned(),
				name: "Food".to_owned(),
			}),
			tags: Vec::new(),
			viewers_count: Some(12_345),
			started_at: Some("1970-01-01T00:01:00Z".parse().unwrap()),
			preview_image_url: Some("https://cdn/ann-{width}x{height}.jpg".to_owned()),
		}
	}

	#[test]
	fn a_stream_is_shown_with_its_channel() {
		assert_eq!(StreamChannel::from(&stream()), StreamChannel {
			id: "1".into(),
			login: "ann_lee".into(),
			display_name: "Ann Lee".into(),
			avatar_url: Some("https://cdn/ann.png".into()),
			is_partner: true,
			title: "Cooking with fire".into(),
			category_id: "2".into(),
			category: "Food".into(),
			viewer_count: 12_345,
			thumbnail_url: Some("https://cdn/ann-{width}x{height}.jpg".into()),
			started_at: Some(SystemTime::UNIX_EPOCH + Duration::from_mins(1)),
		});
	}

	#[test]
	fn what_twitch_leaves_out_of_a_stream_is_empty() {
		let bare = Stream {
			title: None,
			game: None,
			viewers_count: None,
			started_at: None,
			preview_image_url: None,
			..stream()
		};
		let channel = StreamChannel::from(&bare);
		assert_eq!(channel, StreamChannel::from(&bare.broadcaster));
	}

	#[test]
	fn uptime_is_in_hours_and_minutes() {
		let started = SystemTime::UNIX_EPOCH + Duration::from_hours(1);
		let channel = StreamChannel {
			started_at: Some(started),
			..StreamChannel::default()
		};
		for (seconds, shown) in [
			(0, "0m"),
			(59 * 60 + 59, "59m"),
			(60 * 60, "1h 0m"),
			(26 * 60 * 60 + 5 * 60, "26h 5m"),
		] {
			let now = started + Duration::from_secs(seconds);
			assert_eq!(channel.uptime(now).as_deref(), Some(shown));
		}
		let behind = channel.uptime(SystemTime::UNIX_EPOCH);
		assert_eq!(behind.as_deref(), Some("0m"));
	}
}
