//! What Iris shows of the categories and channels that Twitch lists.

use gpui::SharedString;

use crate::api::{Category, ChannelMatch};
use crate::ui::{BrowseCategory, StreamChannel};

/// What Iris shows of `category`.
pub(super) fn browse_category(category: &Category) -> BrowseCategory {
	BrowseCategory {
		id: category.id.as_str().into(),
		name: category.name.as_str().into(),
		box_art_url: category.box_art_url.as_deref().map(SharedString::new),
		viewer_count: category.viewers_count.unwrap_or(0),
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
		Some(stream) => stream.into(),
		None => (&found.user).into(),
	};
	FoundChannel {
		channel,
		is_live: found.is_live,
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::api::{Stream, User};

	#[test]
	fn a_found_channel_has_its_stream_if_twitch_gives_it() {
		let user = User {
			id: "1".to_owned(),
			login: "ann_lee".to_owned(),
			display_name: "Ann Lee".to_owned(),
			is_partner: true,
			profile_image_url: None,
		};
		let stream = Stream {
			id: "stream".to_owned(),
			broadcaster: user.clone(),
			title: Some("Cooking with fire".to_owned()),
			game: None,
			tags: Vec::new(),
			viewers_count: Some(5),
			started_at: None,
			preview_image_url: None,
		};
		for (is_live, given, channel) in [
			(false, None, StreamChannel::from(&user)),
			(true, None, StreamChannel::from(&user)),
			(true, Some(stream.clone()), StreamChannel::from(&stream)),
		] {
			let found = found_channel(&ChannelMatch {
				user: user.clone(),
				is_live,
				stream: given,
			});
			assert_eq!(found, FoundChannel { channel, is_live });
		}
	}
}
