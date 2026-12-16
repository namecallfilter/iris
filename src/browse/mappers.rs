//! What Iris shows of the streams, categories and channels that Twitch lists.

use std::time::SystemTime;

use gpui::SharedString;

use crate::api::{Category, ChannelMatch, Stream, User};
use crate::ui::{BrowseCategory, StreamChannel};

/// What Iris shows of `stream` and the channel that it is on.
#[must_use]
pub fn stream_channel(stream: &Stream) -> StreamChannel {
	let game = stream.game.as_ref();
	StreamChannel {
		title: text(stream.title.as_deref()),
		category_id: text(game.map(|game| game.id.as_str())),
		category: text(game.map(|game| game.name.as_str())),
		viewer_count: viewer_count(stream.viewers_count),
		thumbnail_url: stream.preview_image_url.as_deref().map(SharedString::new),
		started_at: stream
			.started_at
			.and_then(|started_at| SystemTime::try_from(started_at).ok()),
		..channel(&stream.broadcaster)
	}
}

/// What Iris shows of `category`.
#[must_use]
pub fn browse_category(category: &Category) -> BrowseCategory {
	BrowseCategory {
		id: category.id.as_str().into(),
		name: category.name.as_str().into(),
		box_art_url: category.box_art_url.as_deref().map(SharedString::new),
		viewer_count: viewer_count(category.viewers_count),
	}
}

/// A channel that a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FoundChannel {
	/// The channel, with nothing of a stream unless Twitch gives the one that is live.
	pub channel: StreamChannel,
	pub is_live: bool,
}

pub(super) fn found_channel(found: &ChannelMatch) -> FoundChannel {
	let channel = match &found.stream {
		Some(stream) => stream_channel(stream),
		None => channel(&found.user),
	};
	FoundChannel {
		channel,
		is_live: found.is_live,
	}
}

fn channel(user: &User) -> StreamChannel {
	StreamChannel {
		id: user.id.as_str().into(),
		login: user.login.as_str().into(),
		display_name: user.display_name.as_str().into(),
		avatar_url: user.profile_image_url.as_deref().map(SharedString::new),
		is_partner: user.is_partner,
		..StreamChannel::default()
	}
}

fn text(text: Option<&str>) -> SharedString {
	text.map_or_default(SharedString::new)
}

fn viewer_count(count: Option<u64>) -> u32 {
	u32::try_from(count.unwrap_or(0)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
	use std::time::{Duration, SystemTime};

	use super::*;
	use crate::api::Game;

	fn user() -> User {
		User {
			id: "1".to_owned(),
			login: "ann_lee".to_owned(),
			display_name: "Ann Lee".to_owned(),
			is_partner: true,
			profile_image_url: Some("https://cdn/ann.png".to_owned()),
		}
	}

	fn stream() -> Stream {
		Stream {
			id: "stream".to_owned(),
			broadcaster: user(),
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
		assert_eq!(stream_channel(&stream()), StreamChannel {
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
		assert_eq!(stream_channel(&bare), channel(&user()));
	}

	#[test]
	fn a_category_is_shown_with_as_many_viewers_as_can_be_counted() {
		let category = |viewers_count| Category {
			id: "2".to_owned(),
			name: "Food".to_owned(),
			box_art_url: None,
			viewers_count,
		};
		for (given, shown) in [(None, 0), (Some(7), 7), (Some(u64::MAX), u32::MAX)] {
			assert_eq!(browse_category(&category(given)), BrowseCategory {
				id: "2".into(),
				name: "Food".into(),
				box_art_url: None,
				viewer_count: shown,
			});
		}
	}

	#[test]
	fn a_found_channel_has_its_stream_if_twitch_gives_it() {
		let found = |is_live, stream| {
			found_channel(&ChannelMatch {
				user: user(),
				is_live,
				stream,
			})
		};
		for (is_live, given, channel) in [
			(false, None, channel(&user())),
			(true, None, channel(&user())),
			(true, Some(stream()), stream_channel(&stream())),
		] {
			assert_eq!(found(is_live, given), FoundChannel { channel, is_live });
		}
	}
}
