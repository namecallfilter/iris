//! The event by which Twitch's website reports the time that a user watches.

use base64::prelude::{BASE64_STANDARD, Engine as _};
use serde::Serialize;

use super::{ChannelSummary, User};

pub(super) const ENDPOINT: &str = "https://spade.twitch.tv/track";
pub(super) const EVENT: &str = "minute-watched";

/// The form that the event is posted as.
#[derive(Serialize)]
pub(super) struct Report {
	data: String,
}

#[derive(Serialize)]
struct Event<'a> {
	event: &'static str,
	properties: MinuteWatched<'a>,
}

#[derive(Serialize)]
struct MinuteWatched<'a> {
	channel_id: &'a str,
	broadcast_id: &'a str,
	player: &'static str,
	user_id: u64,
	live: bool,
	channel: &'a str,
	game: &'a str,
	game_id: &'a str,
}

impl Report {
	/// Reports a minute that `viewer` watched of the live stream of `channel`. Returns `None` if the
	/// channel is offline, or if the ID of `viewer` is not the number that the event needs.
	pub(super) fn new(viewer: &User, channel: &ChannelSummary) -> Option<Self> {
		let stream = channel.stream.as_ref()?;
		let game = stream.game.as_ref();
		let event = Event {
			event: EVENT,
			properties: MinuteWatched {
				channel_id: &channel.user.id,
				broadcast_id: &stream.id,
				player: "site",
				user_id: viewer.id.parse().ok()?,
				live: true,
				channel: &channel.user.login,
				game: game.map_or("", |game| &game.name),
				game_id: game.map_or("", |game| &game.id),
			},
		};
		let events =
			serde_json::to_vec(&[event]).expect("strings, numbers and booleans can be serialized");
		Some(Self {
			data: BASE64_STANDARD.encode(events),
		})
	}
}
