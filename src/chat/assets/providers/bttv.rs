//! BetterTTV's emotes, the badges of its users and its events.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::json;

use super::super::channel::{BadgeImage, EmoteSet};
use super::super::emote::{ChatEmote, Provider};
use super::source::{Source, SourceEmotes};
use super::step::Step;
use super::user_badges::UserBadges;
use super::{ProviderError, https_url};

const EVENTS: [&str; 3] = ["emote_create", "emote_update", "emote_delete"];
/// The emotes that are drawn over the emote before them. BetterTTV doesn't say which they are.
// https://github.com/Chatterino/chatterino2/blob/HEAD/src/providers/bttv/BttvEmotes.cpp
const ZERO_WIDTH: [&str; 8] = [
	"SoSnowy",
	"IceCold",
	"SantaHat",
	"TopHat",
	"ReinDeer",
	"CandyCane",
	"cvMask",
	"cvHazmat",
];

#[derive(Deserialize)]
struct Emote {
	id: String,
	code: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Channel {
	#[serde(default)]
	channel_emotes: Vec<Emote>,
	#[serde(default)]
	shared_emotes: Vec<Emote>,
}

pub fn read_global(body: &str) -> Result<SourceEmotes, ProviderError> {
	let emotes: Vec<Emote> = serde_json::from_str(body)?;
	Ok(emote_set(emotes))
}

/// Reads the emotes of a channel: its own, then those it shares with others.
pub fn read_channel(body: &str) -> Result<SourceEmotes, ProviderError> {
	let channel: Channel = serde_json::from_str(body)?;
	Ok(emote_set(
		channel
			.channel_emotes
			.into_iter()
			.chain(channel.shared_emotes),
	))
}

fn emote_set(emotes: impl IntoIterator<Item = Emote>) -> SourceEmotes {
	let emotes = emotes.into_iter().map(|emote| {
		// BetterTTV doesn't say how large its emotes are.
		let url = format!("https://cdn.betterttv.net/emote/{}/2x", emote.id);
		let is_zero_width = ZERO_WIDTH.contains(&emote.code.as_str());
		ChatEmote::hosted(Provider::Bttv, emote.code, url, None).zero_width(is_zero_width)
	});
	SourceEmotes::new(EmoteSet::new(emotes.collect()))
}

#[derive(Deserialize)]
struct User {
	name: String,
	badge: Option<Badge>,
}

#[derive(Deserialize)]
struct Badge {
	description: Option<String>,
	svg: Option<String>,
}

pub fn read_badges(body: &str) -> Result<UserBadges, ProviderError> {
	let users: Vec<User> = serde_json::from_str(body)?;
	let mut badges = UserBadges::default();
	let mut places = HashMap::new();
	for user in users {
		let Some(badge) = user.badge else {
			continue;
		};
		let Some(url) = badge.svg.as_deref().and_then(https_url) else {
			continue;
		};
		let title = badge.description;
		let title = title.unwrap_or_else(|| "BetterTTV badge".to_owned());
		let place = *places.entry(url.clone()).or_insert_with(|| {
			badges.add(BadgeImage {
				title,
				url,
				provider: Provider::Bttv,
				background: None,
			})
		});
		badges.give(&user.name, place);
	}
	Ok(badges)
}

/// What a client says to hear of the emotes of the channel `channel_id`.
pub fn join(channel_id: &str) -> String {
	json!({"name": "join_channel", "data": {"name": format!("twitch:{channel_id}")}}).to_string()
}

#[derive(Deserialize)]
struct Message {
	name: String,
	data: MessageData,
}

#[derive(Deserialize)]
struct MessageData {
	channel: Option<String>,
}

/// What `text`, which BetterTTV sent to a client that joined the channel `channel_id`, asks of it.
pub fn received(text: &str, channel_id: &str) -> Step {
	let Ok(message) = serde_json::from_str::<Message>(text) else {
		return Step::Ignore;
	};
	let channel = format!("twitch:{channel_id}");
	let is_change = EVENTS.contains(&message.name.as_str());
	if is_change && message.data.channel.as_deref() == Some(channel.as_str()) {
		Step::Reload(vec![Source::BttvChannel])
	} else {
		Step::Ignore
	}
}

#[cfg(test)]
mod tests {
	use serde_json::Value;

	use super::*;

	fn emote(id: &str, code: &str) -> Value {
		json!({"id": id, "code": code, "imageType": "webp", "animated": false})
	}

	fn tokens(emotes: &SourceEmotes) -> Vec<(&str, String)> {
		let emotes = emotes.emotes.as_slice().iter();
		emotes
			.map(|emote| (emote.token.as_str(), emote.url(true)))
			.collect()
	}

	#[test]
	fn global_emotes_are_a_list() {
		let body = json!([emote("a1", "catJAM"), emote("b2", "AYAYA")]).to_string();
		let read = read_global(&body).unwrap();
		assert_eq!(tokens(&read), [
			("AYAYA", "https://cdn.betterttv.net/emote/b2/2x".to_owned()),
			("catJAM", "https://cdn.betterttv.net/emote/a1/2x".to_owned()),
		]);
		assert_eq!(read.topics, []);
		assert_eq!(read.emotes.as_slice()[0].provider, Provider::Bttv);
	}

	#[test]
	fn the_masks_and_hats_are_drawn_over_the_emote_before_them() {
		let body = json!([
			emote("m", "cvMask"),
			emote("k", "KEKW"),
			emote("h", "TopHat")
		]);
		let read = read_global(&body.to_string()).unwrap();
		let is_zero_width = |token| read.emotes.find(token).unwrap().is_zero_width;
		assert!(is_zero_width("cvMask") && is_zero_width("TopHat"));
		assert!(!is_zero_width("KEKW"));
	}

	#[test]
	fn a_channel_has_its_own_emotes_and_those_it_shares() {
		let body = json!({
			"id": "x", "bots": [],
			"channelEmotes": [emote("own", "same"), emote("c", "chanBttv")],
			"sharedEmotes": [emote("shared", "same"), emote("d", "sharedBttv")],
		});
		let read = read_channel(&body.to_string()).unwrap();
		assert_eq!(tokens(&read), [
			(
				"chanBttv",
				"https://cdn.betterttv.net/emote/c/2x".to_owned()
			),
			("same", "https://cdn.betterttv.net/emote/own/2x".to_owned()),
			(
				"sharedBttv",
				"https://cdn.betterttv.net/emote/d/2x".to_owned()
			),
		]);
		assert!(read_channel("null").is_err());
	}

	#[test]
	fn badges_are_kept_by_the_login_of_their_user() {
		let user = |name: &str, svg: Value| json!({"id": "x", "name": name, "displayName": name, "providerId": "1", "badge": {"type": 1, "description": "BetterTTV Developer", "svg": svg}});
		let body = json!([
			user("Night", json!("https://cdn.betterttv.net/badges/developer.svg")),
			user("day", json!("https://cdn.betterttv.net/badges/developer.svg")),
			user("noon", json!("http://cdn.betterttv.net/badges/x.svg")),
			{"name": "nobadge", "badge": null},
		]);
		let badges = read_badges(&body.to_string()).unwrap();
		let night: Vec<_> = badges.of("night").collect();
		assert_eq!(night, [&BadgeImage {
			title: "BetterTTV Developer".to_owned(),
			url: "https://cdn.betterttv.net/badges/developer.svg".to_owned(),
			provider: Provider::Bttv,
			background: None,
		}]);
		assert_eq!(badges.of("day").count(), 1);
		assert_eq!(badges.of("noon").count(), 0);
	}

	#[test]
	fn a_client_joins_its_channel_and_hears_of_its_changes() {
		let joined: Value = serde_json::from_str(&join("12")).unwrap();
		assert_eq!(
			joined,
			json!({"name": "join_channel", "data": {"name": "twitch:12"}})
		);
		let event = |name: &str, channel: &str| {
			json!({"name": name, "data": {"channel": channel, "emote": {}}}).to_string()
		};
		for name in EVENTS {
			assert_eq!(
				received(&event(name, "twitch:12"), "12"),
				Step::Reload(vec![Source::BttvChannel])
			);
		}
		assert_eq!(
			received(&event("emote_create", "twitch:13"), "12"),
			Step::Ignore
		);
		assert_eq!(
			received(&event("lookup_user", "twitch:12"), "12"),
			Step::Ignore
		);
		assert_eq!(received("nonsense", "12"), Step::Ignore);
	}
}
