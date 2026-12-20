//! FrankerFaceZ's emotes, the badges of its users and its events.

use std::collections::HashMap;

use serde::Deserialize;

use super::super::channel::{BadgeImage, EmoteSet};
use super::super::emote::{ChatEmote, PictureSize, Provider};
use super::source::{Source, SourceEmotes};
use super::step::Step;
use super::user_badges::UserBadges;
use super::{ProviderError, https_url};
use crate::chat::parse_color;

const COMMANDS: [&str; 3] = ["add_emote", "remove_emote", "follow_sets"];
/// The flag of a modifier emote that FrankerFaceZ draws nothing of, as it only changes the emote
/// before it.
// https://github.com/FrankerFaceZ/FrankerFaceZ/blob/HEAD/src/modules/chat/emotes.js
const HIDDEN: u64 = 1;

/// The addresses of a picture at each scale that FrankerFaceZ has it at.
type Scales = HashMap<String, Option<String>>;

#[derive(Deserialize)]
struct Sets {
	/// Those of the sets that every chat has, if these are global sets.
	default_sets: Option<Vec<u64>>,
	sets: HashMap<String, Set>,
}

#[derive(Deserialize)]
struct Set {
	#[serde(default)]
	emoticons: Vec<Emote>,
}

#[derive(Deserialize)]
struct Emote {
	name: Option<String>,
	width: Option<u64>,
	height: Option<u64>,
	urls: Option<Scales>,
	animated: Option<Scales>,
	/// Whether it is drawn over the emote before it.
	#[serde(default)]
	modifier: bool,
	#[serde(default)]
	modifier_flags: u64,
}

/// Reads emote sets: those that every chat has if `is_global`, or else all of those of a room.
pub fn read_sets(body: &str, is_global: bool) -> Result<SourceEmotes, ProviderError> {
	let sets: Sets = serde_json::from_str(body)?;
	let defaults: Vec<String> = sets
		.default_sets
		.iter()
		.flatten()
		.map(u64::to_string)
		.collect();
	let mut emotes = Vec::new();
	for (id, set) in sets.sets {
		if is_global && !defaults.contains(&id) {
			continue;
		}
		for emote in set.emoticons {
			let Some(token) = emote.name.filter(|name| !name.is_empty()) else {
				continue;
			};
			let Some(url) = emote.animated.or(emote.urls).as_ref().and_then(double) else {
				continue;
			};
			let size = emote.width.zip(emote.height);
			let size = size.and_then(|(width, height)| PictureSize::new(width, height));
			let is_zero_width = emote.modifier && emote.modifier_flags & HIDDEN == 0;
			let emote = ChatEmote::hosted(Provider::Ffz, token, url, size);
			emotes.push(emote.zero_width(is_zero_width));
		}
	}
	Ok(SourceEmotes::new(EmoteSet::new(emotes)))
}

/// The address of the picture at twice the size, or else at the nearest other.
fn double(scales: &Scales) -> Option<String> {
	let url = ["2", "1", "4"]
		.iter()
		.find_map(|scale| scales.get(*scale)?.as_deref());
	https_url(url?)
}

#[derive(Deserialize)]
struct Badges {
	badges: Vec<Badge>,
	/// The logins of the users who wear each badge, by its ID.
	users: HashMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct Badge {
	id: u64,
	title: Option<String>,
	image: Option<String>,
	urls: Option<Scales>,
	color: Option<String>,
}

pub fn read_badges(body: &str) -> Result<UserBadges, ProviderError> {
	let Badges { badges, mut users } = serde_json::from_str(body)?;
	let mut worn = UserBadges::default();
	for badge in badges {
		let url = badge.urls.as_ref().and_then(double);
		let Some(url) = url.or_else(|| https_url(badge.image.as_deref()?)) else {
			continue;
		};
		let Some(logins) = users.remove(&badge.id.to_string()) else {
			continue;
		};
		let title = badge
			.title
			.unwrap_or_else(|| "FrankerFaceZ badge".to_owned());
		let background = badge.color.as_deref().and_then(parse_color);
		let place = worn.add(BadgeImage {
			title,
			url,
			provider: Provider::Ffz,
			background,
		});
		for login in logins {
			worn.give(&login, place);
		}
	}
	Ok(worn)
}

#[derive(Deserialize)]
struct Message {
	topic: String,
	data: MessageData,
}

#[derive(Deserialize)]
struct MessageData {
	cmd: Option<String>,
}

/// What `text`, which FrankerFaceZ sent to a client that follows the global emotes and those of
/// the channel `channel_id`, asks of it.
pub fn received(text: &str, channel_id: &str) -> Step {
	let Ok(message) = serde_json::from_str::<Message>(text) else {
		return Step::Ignore;
	};
	let source = if message.topic == "global" {
		Source::FfzGlobal
	} else if message.topic == format!("twitch/{channel_id}") {
		Source::FfzChannel
	} else {
		return Step::Ignore;
	};
	if message
		.data
		.cmd
		.is_some_and(|command| COMMANDS.contains(&command.as_str()))
	{
		Step::Reload(vec![source])
	} else {
		Step::Ignore
	}
}

#[cfg(test)]
mod tests {
	use gpui::android::InlineImage;
	use gpui::{SharedUri, px, size};
	use serde_json::{Value, json};

	use super::*;

	fn emote(name: &str, width: u32, height: u32) -> Value {
		json!({
			"id": 1, "name": name, "width": width, "height": height, "modifier": false,
			"urls": {"1": format!("https://cdn.frankerfacez.com/emote/{name}/1"), "2": format!("https://cdn.frankerfacez.com/emote/{name}/2")},
		})
	}

	fn tokens(emotes: &SourceEmotes) -> Vec<(&str, String)> {
		let emotes = emotes.emotes.as_slice().iter();
		emotes
			.map(|emote| (emote.token.as_str(), emote.url(true)))
			.collect()
	}

	#[test]
	fn global_emotes_are_those_of_the_default_sets() {
		let body = json!({
			"default_sets": [3],
			"sets": {
				"3": {"id": 3, "emoticons": [emote("ZrehplaR", 32, 32), emote("LilZ", 64, 32)]},
				"4": {"id": 4, "emoticons": [emote("notGlobal", 32, 32)]},
			},
			"users": {"4": ["someone"]},
		});
		let read = read_sets(&body.to_string(), /* is_global= */ true).unwrap();
		assert_eq!(tokens(&read), [
			(
				"LilZ",
				"https://cdn.frankerfacez.com/emote/LilZ/2".to_owned()
			),
			(
				"ZrehplaR",
				"https://cdn.frankerfacez.com/emote/ZrehplaR/2".to_owned()
			),
		]);
		let wide = read.emotes.find("LilZ").unwrap();
		assert_eq!(wide.provider, Provider::Ffz);
		let url = SharedUri::from("https://cdn.frankerfacez.com/emote/LilZ/2");
		let image = InlineImage::new(url, size(px(40.), px(20.)));
		assert_eq!(wide.image(px(20.), true), image);
		assert!(
			read_sets("{\"default_sets\": [3]}", true).is_err(),
			"sets are needed"
		);
	}

	#[test]
	fn a_room_has_all_of_its_sets_and_animated_pictures_where_there_are() {
		let mut animated = emote("dance", 32, 32);
		animated["animated"] = json!({"1": "https://cdn.frankerfacez.com/emote/dance/animated/1"});
		let mut old = emote("old", 32, 32);
		old["urls"] = json!({"1": null, "4": "//cdn.frankerfacez.com/emote/old/4"});
		let body = json!({
			"room": {"id": "channel", "set": 9},
			"sets": {"9": {"emoticons": [animated, old, {"name": "nowhere", "urls": {}}]}, "10": {"emoticons": []}},
		});
		let read = read_sets(&body.to_string(), /* is_global= */ false).unwrap();
		assert_eq!(tokens(&read), [
			(
				"dance",
				"https://cdn.frankerfacez.com/emote/dance/animated/1".to_owned()
			),
			("old", "https://cdn.frankerfacez.com/emote/old/4".to_owned()),
		]);
	}

	#[test]
	fn modifiers_are_drawn_over_the_emote_before_them_unless_they_are_hidden() {
		let modifier = |name: &str, flags: u64| {
			let mut emote = emote(name, 32, 32);
			emote["modifier"] = json!(true);
			emote["modifier_flags"] = json!(flags);
			emote
		};
		let body = json!({"sets": {"9": {"emoticons": [
			emote("face", 32, 32), modifier("hat", 0), modifier("ffzHyper", 12_289),
		]}}});
		let read = read_sets(&body.to_string(), /* is_global= */ false).unwrap();
		let is_zero_width = |token| read.emotes.find(token).unwrap().is_zero_width;
		assert!(!is_zero_width("face"));
		assert!(is_zero_width("hat"));
		assert!(
			!is_zero_width("ffzHyper"),
			"a hidden one only changes the emote"
		);
	}

	#[test]
	fn badges_are_kept_by_the_login_of_their_users() {
		let body = json!({
			"badges": [
				{"id": 1, "name": "developer", "title": "Developer", "color": "#FAAF19", "image": "https://cdn.frankerfacez.com/badge/1/1", "urls": {"1": "https://cdn.frankerfacez.com/badge/1/1", "2": "https://cdn.frankerfacez.com/badge/1/2"}},
				{"id": 2, "name": "bot", "title": "Bot", "image": "https://cdn.frankerfacez.com/badge/2/1"},
				{"id": 3, "name": "nobody", "title": "Nobody", "image": "https://cdn.frankerfacez.com/badge/3/1"},
			],
			"users": {"1": ["SirStendec"], "2": ["sirstendec", "nightbot"]},
		});
		let badges = read_badges(&body.to_string()).unwrap();
		let worn = |login| {
			badges
				.of(login)
				.map(|badge| badge.url.as_str())
				.collect::<Vec<_>>()
		};
		assert_eq!(worn("sirstendec"), [
			"https://cdn.frankerfacez.com/badge/1/2",
			"https://cdn.frankerfacez.com/badge/2/1"
		]);
		let backgrounds = badges.of("sirstendec").map(|badge| badge.background);
		assert_eq!(backgrounds.collect::<Vec<_>>(), [Some(0xfa_af19), None]);
		assert_eq!(badges.of("nightbot").next().unwrap().title, "Bot");
		assert!(
			read_badges("{\"badges\": []}").is_err(),
			"the users are needed"
		);
	}

	#[test]
	fn a_client_hears_of_the_changes_of_its_topics() {
		let event = |topic: &str, command: &str| {
			json!({"topic": topic, "data": {"cmd": command, "data": {}}}).to_string()
		};
		assert_eq!(
			received(&event("global", "add_emote"), "12"),
			Step::Reload(vec![Source::FfzGlobal])
		);
		for command in COMMANDS {
			assert_eq!(
				received(&event("twitch/12", command), "12"),
				Step::Reload(vec![Source::FfzChannel])
			);
		}
		assert_eq!(
			received(&event("twitch/13", "add_emote"), "12"),
			Step::Ignore
		);
		assert_eq!(
			received(&event("twitch/12", "chat_message"), "12"),
			Step::Ignore
		);
		assert_eq!(received("[]", "12"), Step::Ignore);
	}
}
