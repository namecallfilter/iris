//! 7TV's emotes, the badges of its users and its events.
// https://github.com/SevenTV/EventAPI

use std::time::Duration;

use reqwest::Url;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::json;

use super::super::channel::{BadgeImage, EmoteSet};
use super::super::emote::{ChatEmote, PictureSize, Provider};
use super::client::Origins;
use super::paint::Paint;
use super::source::{Source, SourceEmotes};
use super::step::{Closing, Step};
use super::{ProviderError, at, https_url};

// https://github.com/SevenTV/SevenTV/blob/main/apps/website/schema.graphql
const STYLE_QUERY: &str = "query($id: String!) { users { userByConnection(platform: TWITCH, \
	platformId: $id) { style { activeBadge { id name images { url mime scale frameCount } } \
	activePaint { data { layers { ty { __typename \
	... on PaintLayerTypeSingleColor { color { r g b a } } \
	... on PaintLayerTypeLinearGradient { angle repeating stops { at color { r g b a } } } \
	... on PaintLayerTypeRadialGradient { shape repeating stops { at color { r g b a } } } \
	... on PaintLayerTypeImage { images { url mime scale frameCount } } } } \
	shadows { color { r g b a } offsetX offsetY blur } } } } } } }";
/// The flag of an emote of a set that is drawn over the emote before it.
// https://github.com/SevenTV/API/blob/HEAD/data/model/emote-set.model.go
const ACTIVE_ZERO_WIDTH: u64 = 1;
/// The flag of an emote that is drawn over the emote before it in every set.
// https://github.com/SevenTV/Extension/blob/HEAD/src/types/app.d.ts
const ZERO_WIDTH: u64 = 1 << 8;
/// What [`Closing`] the codes of a closed connection call for, which 7TV gives with its last
/// message. Those that are not here call for another as soon as usual.
const CLOSINGS: [(u32, Closing); 10] = [
	(1008, Closing::ForGood),
	(4001, Closing::ForGood),
	(4002, Closing::ForGood),
	(4003, Closing::ForGood),
	(4004, Closing::ForGood),
	(4005, Closing::ForGood),
	// 7TV is in maintenance.
	(4007, Closing::After(Duration::from_mins(5))),
	(4009, Closing::ForGood),
	(4010, Closing::ForGood),
	(4011, Closing::ForGood),
];
/// At most how much later than its delay a client that 7TV turned away for maintenance connects
/// again, so that those that were turned away together do not come back together.
const MAX_JITTER_SECONDS: u32 = 60;

/// An object of 7TV whose changes change emotes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Topic {
	EmoteSet(String),
	/// The user, who may take another set of emotes for their channel.
	User(String),
}

/// A topic of the emotes of a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
	pub topic: Topic,
	pub source: Source,
}

#[derive(Deserialize)]
struct EmoteSetJson {
	id: Option<String>,
	emotes: Option<Vec<ActiveEmote>>,
}

#[derive(Deserialize)]
struct ActiveEmote {
	name: Option<String>,
	#[serde(default)]
	flags: u64,
	data: Option<EmoteData>,
}

#[derive(Deserialize)]
struct EmoteData {
	/// What its author named it.
	name: Option<String>,
	owner: Option<Owner>,
	host: Option<Host>,
	#[serde(default)]
	flags: u64,
}

#[derive(Deserialize)]
struct Owner {
	username: Option<String>,
	display_name: Option<String>,
}

#[derive(Deserialize)]
struct Host {
	url: Option<String>,
	#[serde(default)]
	files: Vec<File>,
}

#[derive(Deserialize)]
struct File {
	name: String,
	width: Option<u64>,
	height: Option<u64>,
}

#[derive(Deserialize)]
struct UserJson {
	emote_set: Option<EmoteSetJson>,
	user: Option<Account>,
}

#[derive(Deserialize)]
struct Account {
	id: String,
}

pub fn read_global(body: &str) -> Result<SourceEmotes, ProviderError> {
	let set: EmoteSetJson = serde_json::from_str(body)?;
	Ok(emotes(set, None))
}

/// Reads the emotes of a channel, of which a channel that has no 7TV account has none.
pub fn read_channel(body: &str) -> Result<SourceEmotes, ProviderError> {
	let user: UserJson = serde_json::from_str(body)?;
	let set = user.emote_set.unwrap_or(EmoteSetJson {
		id: None,
		emotes: None,
	});
	Ok(emotes(set, user.user))
}

fn emotes(set: EmoteSetJson, owner: Option<Account>) -> SourceEmotes {
	let emotes = set.emotes.unwrap_or_default().into_iter();
	let emotes = emotes.filter_map(|emote| {
		let token = emote.name.filter(|name| !name.is_empty())?;
		let data = emote.data?;
		let is_zero_width = emote.flags & ACTIVE_ZERO_WIDTH != 0 || data.flags & ZERO_WIDTH != 0;
		let host = data.host?;
		let base = https_url(host.url.as_deref()?)?;
		let is_drawable = |file: &&File| {
			let name = file.name.to_ascii_lowercase();
			[".webp", ".gif", ".png"]
				.iter()
				.any(|kind| name.ends_with(kind))
		};
		let file = (host.files.iter().find(|file| file.name == "2x.webp"))
			.or_else(|| host.files.iter().find(is_drawable))?;
		let size = PictureSize::new(file.width?, file.height?);
		let url = format!("{base}/{}", file.name);
		let author = data
			.owner
			.and_then(|owner| owner.display_name.or(owner.username));
		let emote = ChatEmote::hosted(Provider::SevenTv, token, url, size);
		Some(emote.zero_width(is_zero_width).credited(data.name, author))
	});
	let topics = set.id.map(Topic::EmoteSet).into_iter();
	let topics = topics.chain(owner.map(|owner| Topic::User(owner.id)));
	SourceEmotes {
		emotes: EmoteSet::new(emotes.collect()),
		topics: topics.collect(),
	}
}

/// What 7TV has a user wear.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cosmetics {
	pub badge: Option<BadgeImage>,
	pub paint: Option<Paint>,
}

pub fn cosmetics_url(origins: &Origins) -> Url {
	at(&origins.seven_tv, &["v4", "gql"])
}

/// Asks for the cosmetics of the Twitch users `user_ids` in one request.
pub fn cosmetics_request(user_ids: &[String]) -> String {
	let queries = user_ids
		.iter()
		.map(|id| json!({"query": STYLE_QUERY, "variables": {"id": id}}));
	serde_json::Value::from_iter(queries).to_string()
}

#[derive(Deserialize)]
struct BadgeAnswer {
	data: Option<BadgeData>,
	errors: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct BadgeData {
	users: BadgeUsers,
}

#[derive(Deserialize)]
struct BadgeUsers {
	#[serde(rename = "userByConnection")]
	user: Option<StyledUser>,
}

#[derive(Deserialize)]
struct StyledUser {
	style: Option<Style>,
}

#[derive(Deserialize)]
struct Style {
	#[serde(rename = "activeBadge")]
	active_badge: Option<Badge>,
	#[serde(rename = "activePaint")]
	active_paint: Option<Paint>,
}

#[derive(Deserialize)]
struct Badge {
	name: Option<String>,
	#[serde(default)]
	images: Vec<BadgeFile>,
}

#[derive(Deserialize)]
struct BadgeFile {
	url: String,
	mime: String,
	scale: Option<u32>,
	#[serde(rename = "frameCount")]
	frame_count: Option<u32>,
}

/// Reads the answer to [`cosmetics_request`] for `count` users: the cosmetics of each, in the order
/// that they were asked for.
pub fn read_cosmetics(body: &str, count: usize) -> Result<Vec<Cosmetics>, ProviderError> {
	let answers: Vec<BadgeAnswer> = serde_json::from_str(body)?;
	if answers.len() != count {
		return Err(ProviderError::Incomplete);
	}
	answers
		.into_iter()
		.map(|answer| {
			let data = answer.data.filter(|_| answer.errors.is_none());
			let user = data.ok_or(ProviderError::Incomplete)?.users.user;
			let style = user.and_then(|user| user.style);
			Ok(style.map_or_else(Cosmetics::default, |style| Cosmetics {
				badge: style.active_badge.and_then(badge_image),
				paint: style.active_paint,
			}))
		})
		.collect()
}

/// The picture of `badge` that is drawn: an animated one at twice the size if there is one.
fn badge_image(badge: Badge) -> Option<BadgeImage> {
	let images = &badge.images;
	let is_animated = |file: &&BadgeFile| {
		file.frame_count.is_some_and(|frames| frames > 1)
			&& matches!(file.mime.as_str(), "image/webp" | "image/gif")
	};
	let is_double = |file: &&BadgeFile| file.scale == Some(2);
	let is_double_webp = |file: &&BadgeFile| is_double(file) && file.mime == "image/webp";
	let animated = || images.iter().filter(is_animated);
	let file = (animated().find(is_double_webp))
		.or_else(|| animated().find(is_double))
		.or_else(|| animated().next())
		.or_else(|| images.iter().find(is_double_webp))
		.or_else(|| images.first())?;
	Some(BadgeImage {
		title: badge.name.unwrap_or_else(|| "7TV badge".to_owned()),
		url: https_url(&file.url)?,
		provider: Provider::SevenTv,
		background: None,
	})
}

#[derive(Deserialize)]
struct Message {
	op: u32,
	#[serde(default)]
	d: MessageData,
}

#[derive(Deserialize, Default)]
struct MessageData {
	#[serde(rename = "type")]
	kind: Option<String>,
	body: Option<MessageBody>,
	code: Option<u32>,
}

#[derive(Deserialize)]
struct MessageBody {
	id: Option<String>,
}

/// What `text`, which 7TV sent to a client that is subscribed to `subscriptions`, asks of it.
pub fn received(text: &str, subscriptions: &[Subscription]) -> Step {
	let Ok(message) = serde_json::from_str::<Message>(text) else {
		return Step::Ignore;
	};
	match message.op {
		// Hello.
		1 => Step::Send(subscriptions.iter().map(subscribe).collect()),
		// Dispatch.
		0 => {
			let id = message.d.body.and_then(|body| body.id);
			let changed = subscriptions.iter().filter(|subscription| {
				let (kind, topic_id) = describe(&subscription.topic);
				message.d.kind.as_deref() == Some(kind) && id.as_deref() == Some(topic_id)
			});
			let sources = sources(changed);
			if sources.is_empty() {
				Step::Ignore
			} else {
				Step::Reload(sources)
			}
		}
		// Reconnect.
		4 => Step::Close(Closing::Soon),
		// End of stream.
		7 => {
			let closing = CLOSINGS
				.iter()
				.find(|(code, _)| message.d.code == Some(*code));
			Step::Close(
				match closing.map_or(Closing::Soon, |(_, closing)| *closing) {
					Closing::After(delay) => Closing::After(delay + jitter()),
					closing => closing,
				},
			)
		}
		_ => Step::Ignore,
	}
}

/// The sources of `subscriptions`, each once.
pub fn sources<'a>(subscriptions: impl IntoIterator<Item = &'a Subscription>) -> Vec<Source> {
	let mut sources = Vec::new();
	for subscription in subscriptions {
		if !sources.contains(&subscription.source) {
			sources.push(subscription.source);
		}
	}
	sources
}

/// The type of the events of `topic`, and the ID of its object.
fn describe(topic: &Topic) -> (&'static str, &str) {
	match topic {
		Topic::EmoteSet(id) => ("emote_set.update", id),
		Topic::User(id) => ("user.update", id),
	}
}

fn subscribe(subscription: &Subscription) -> String {
	let (kind, id) = describe(&subscription.topic);
	json!({"op": 35, "d": {"type": kind, "condition": {"object_id": id}}}).to_string()
}

fn jitter() -> Duration {
	// Without randomness, a client connects again after the delay itself.
	let seconds = getrandom::u32().map_or(0, |random| random % MAX_JITTER_SECONDS);
	Duration::from_secs(u64::from(seconds))
}

#[cfg(test)]
mod tests {
	use gpui::android::InlineImage;
	use gpui::{SharedUri, px, size};
	use serde_json::Value;

	use super::*;

	fn file(name: &str, width: u32, height: u32) -> Value {
		json!({"name": name, "static_name": "x", "width": width, "height": height, "format": "WEBP"})
	}

	fn emote(name: &str, id: &str, files: &[Value]) -> Value {
		json!({
			"id": id, "name": name, "flags": 0,
			"data": {"id": id, "name": name, "host": {"url": format!("//cdn.7tv.app/emote/{id}"), "files": files}},
		})
	}

	fn tokens(emotes: &SourceEmotes) -> Vec<(&str, String)> {
		let emotes = emotes.emotes.as_slice().iter();
		emotes
			.map(|emote| (emote.token.as_str(), emote.url(true)))
			.collect()
	}

	#[test]
	fn a_set_takes_the_double_webp_of_each_emote_with_its_size() {
		let set = json!({
			"id": "global-set",
			"emotes": [
				emote("wideHi", "w", &[file("1x.webp", 112, 32), file("2x.webp", 224, 64)]),
				emote("gifOnly", "g", &[file("1x.avif", 32, 32), file("1x.gif", 32, 32)]),
				emote("avifOnly", "a", &[file("1x.avif", 32, 32)]),
				{"id": "x", "name": "deleted", "data": null},
				{"id": "y", "name": "", "data": {"host": {"url": "//cdn.7tv.app/emote/y", "files": [file("2x.webp", 1, 1)]}}},
			],
		});
		let read = read_global(&set.to_string()).unwrap();
		assert_eq!(tokens(&read), [
			("gifOnly", "https://cdn.7tv.app/emote/g/1x.gif".to_owned()),
			("wideHi", "https://cdn.7tv.app/emote/w/2x.webp".to_owned()),
		]);
		let wide = read.emotes.find("wideHi").unwrap();
		assert_eq!(wide.provider, Provider::SevenTv);
		let url = SharedUri::from("https://cdn.7tv.app/emote/w/2x.webp");
		let image = InlineImage::new(url, size(px(112.), px(32.)));
		assert_eq!(wide.image(px(32.), true), image);
		assert_eq!(read.topics, [Topic::EmoteSet("global-set".to_owned())]);
	}

	#[test]
	fn an_emote_that_7tv_flags_as_zero_width_is_drawn_over_the_one_before_it() {
		let files = [file("2x.webp", 32, 32)];
		let mut in_set = emote("inSet", "s", &files);
		in_set["flags"] = json!(ACTIVE_ZERO_WIDTH);
		let mut always = emote("always", "a", &files);
		always["data"]["flags"] = json!(ZERO_WIDTH);
		let set = json!({"id": "set", "emotes": [in_set, always, emote("face", "f", &files)]});
		let read = read_global(&set.to_string()).unwrap();
		let is_zero_width = |token| read.emotes.find(token).unwrap().is_zero_width;
		assert!(is_zero_width("inSet") && is_zero_width("always"));
		assert!(!is_zero_width("face"));
	}

	#[test]
	fn an_emote_tells_who_made_it_and_what_they_named_it() {
		let files = [file("2x.webp", 32, 32)];
		let mut renamed = emote("ourCat", "r", &files);
		renamed["data"]["name"] = json!("catJAM");
		renamed["data"]["owner"] = json!({"username": "maker", "display_name": "Maker"});
		let mut anonymous = emote("plain", "p", &files);
		anonymous["data"]["owner"] = json!({"username": "someone", "display_name": null});
		let set = json!({"id": "set", "emotes": [renamed, anonymous]});
		let read = read_global(&set.to_string()).unwrap();
		let renamed = read.emotes.find("ourCat").unwrap();
		assert_eq!(renamed.original_name.as_deref(), Some("catJAM"));
		assert_eq!(renamed.author.as_deref(), Some("Maker"));
		let plain = read.emotes.find("plain").unwrap();
		assert_eq!(plain.original_name, None, "its own name is no other");
		assert_eq!(plain.author.as_deref(), Some("someone"));
	}

	#[test]
	fn a_channel_has_the_set_of_its_user() {
		let user = json!({
			"id": "1", "platform": "TWITCH",
			"emote_set": {"id": "set", "emotes": [emote("chanHi", "c", &[file("2x.webp", 64, 64)])]},
			"user": {"id": "seven-user"},
		});
		let read = read_channel(&user.to_string()).unwrap();
		assert_eq!(tokens(&read), [(
			"chanHi",
			"https://cdn.7tv.app/emote/c/2x.webp".to_owned()
		)]);
		assert_eq!(read.topics, [
			Topic::EmoteSet("set".to_owned()),
			Topic::User("seven-user".to_owned())
		]);

		let without_set = json!({"id": "1", "emote_set": null, "user": {"id": "seven-user"}});
		let read = read_channel(&without_set.to_string()).unwrap();
		assert_eq!(read.emotes.as_slice(), []);
		assert_eq!(read.topics, [Topic::User("seven-user".to_owned())]);
		assert!(read_channel("{\"emote_set\": 5}").is_err());
	}

	fn image(mime: &str, scale: u32, frames: u32) -> Value {
		json!({"url": format!("//cdn.7tv.app/badge/{mime}/{scale}/{frames}"), "mime": mime, "scale": scale, "frameCount": frames})
	}

	fn style_answer(style: &Value) -> Value {
		json!({"data": {"users": {"userByConnection": {"style": style}}}})
	}

	fn badge_answer(images: &[Value]) -> Value {
		let badge = json!({"id": "b", "name": "Subscriber", "images": images});
		style_answer(&json!({"activeBadge": badge, "activePaint": null}))
	}

	#[test]
	fn a_badge_is_animated_and_twice_as_large_where_it_can_be() {
		let url = |images: &[Value]| {
			let body = Value::from(vec![badge_answer(images)]).to_string();
			let cosmetics = read_cosmetics(&body, 1).unwrap().remove(0);
			cosmetics.badge.unwrap().url
		};
		let webp = |scale, frames| image("image/webp", scale, frames);
		let gif = |scale, frames| image("image/gif", scale, frames);
		let avif = |scale, frames| image("image/avif", scale, frames);
		let badge = |path: &str| format!("https://cdn.7tv.app/badge/{path}");
		assert_eq!(
			url(&[webp(1, 5), gif(2, 5), webp(2, 5), webp(2, 1)]),
			badge("image/webp/2/5")
		);
		assert_eq!(url(&[webp(1, 5), gif(2, 5)]), badge("image/gif/2/5"));
		assert_eq!(url(&[avif(2, 5), gif(3, 5)]), badge("image/gif/3/5"));
		assert_eq!(
			url(&[avif(2, 1), webp(1, 1), webp(2, 1)]),
			badge("image/webp/2/1")
		);
		assert_eq!(url(&[avif(2, 1), webp(1, 1)]), badge("image/avif/2/1"));
	}

	#[test]
	fn the_cosmetics_of_users_come_in_the_order_they_were_asked_for() {
		let request = cosmetics_request(&["1".to_owned(), "2".to_owned()]);
		let request: Value = serde_json::from_str(&request).unwrap();
		assert_eq!(request[1]["variables"]["id"], "2");
		let query = request[0]["query"].as_str().unwrap();
		assert!(query.contains("activeBadge") && query.contains("activePaint"));
		assert!(query.contains("PaintLayerTypeRadialGradient { shape repeating stops"));

		let without_account = json!({"data": {"users": {"userByConnection": null}}});
		let stop = |at: f32| json!({"at": at, "color": {"r": 255, "g": 0, "b": 0, "a": 255}});
		let gradient = json!({
			"__typename": "PaintLayerTypeLinearGradient", "angle": 45, "repeating": false,
			"stops": [stop(0.), stop(1.)],
		});
		let paint = json!({"data": {"layers": [{"ty": gradient}], "shadows": []}});
		let painted = style_answer(&json!({"activeBadge": null, "activePaint": paint}));
		let body = json!([
			badge_answer(&[image("image/webp", 2, 1)]),
			without_account,
			painted
		]);
		let cosmetics = read_cosmetics(&body.to_string(), 3).unwrap();
		assert_eq!(cosmetics[0].badge.as_ref().unwrap().title, "Subscriber");
		assert_eq!(cosmetics[0].paint, None);
		assert_eq!(cosmetics[1], Cosmetics::default());
		assert_eq!(cosmetics[2].badge, None);
		assert!(cosmetics[2].paint.is_some());

		assert!(matches!(
			read_cosmetics(&body.to_string(), 4),
			Err(ProviderError::Incomplete)
		));
		let failed = json!([{"data": null, "errors": [{"message": "rate limited"}]}]);
		assert!(read_cosmetics(&failed.to_string(), 1).is_err());
	}

	fn subscriptions() -> Vec<Subscription> {
		vec![
			Subscription {
				topic: Topic::EmoteSet("global-set".to_owned()),
				source: Source::SevenTvGlobal,
			},
			Subscription {
				topic: Topic::EmoteSet("set".to_owned()),
				source: Source::SevenTvChannel,
			},
			Subscription {
				topic: Topic::User("seven-user".to_owned()),
				source: Source::SevenTvChannel,
			},
		]
	}

	#[test]
	fn a_client_subscribes_once_7tv_greets_it() {
		let Step::Send(sent) = received(
			r#"{"op": 1, "d": {"heartbeat_interval": 25000}}"#,
			&subscriptions(),
		) else {
			panic!("a hello is answered");
		};
		let sent: Vec<Value> = sent
			.iter()
			.map(|text| serde_json::from_str(text).unwrap())
			.collect();
		assert_eq!(sent, [
			json!({"op": 35, "d": {"type": "emote_set.update", "condition": {"object_id": "global-set"}}}),
			json!({"op": 35, "d": {"type": "emote_set.update", "condition": {"object_id": "set"}}}),
			json!({"op": 35, "d": {"type": "user.update", "condition": {"object_id": "seven-user"}}}),
		]);
	}

	#[test]
	fn the_sources_whose_objects_changed_are_loaded_again() {
		let dispatch = |kind: &str, id: &str| {
			json!({"op": 0, "d": {"type": kind, "body": {"id": id, "pushed": []}}}).to_string()
		};
		let subscriptions = subscriptions();
		assert_eq!(
			received(&dispatch("emote_set.update", "set"), &subscriptions),
			Step::Reload(vec![Source::SevenTvChannel])
		);
		assert_eq!(
			received(&dispatch("emote_set.update", "global-set"), &subscriptions),
			Step::Reload(vec![Source::SevenTvGlobal])
		);
		assert_eq!(
			received(&dispatch("user.update", "seven-user"), &subscriptions),
			Step::Reload(vec![Source::SevenTvChannel])
		);
		for ignored in [
			dispatch("emote_set.update", "seven-user"),
			dispatch("emote_set.update", "other"),
			r#"{"op": 2, "d": {}}"#.to_owned(),
			"not json".to_owned(),
		] {
			assert_eq!(
				received(&ignored, &subscriptions),
				Step::Ignore,
				"{ignored}"
			);
		}
	}

	#[test]
	fn a_client_goes_on_unless_7tv_wants_it_gone() {
		let end = |code: u32| received(&json!({"op": 7, "d": {"code": code}}).to_string(), &[]);
		assert_eq!(end(4000), Step::Close(Closing::Soon));
		assert_eq!(end(4005), Step::Close(Closing::ForGood));
		let Step::Close(Closing::After(delay)) = end(4007) else {
			panic!("maintenance is waited out");
		};
		assert!((300..360).contains(&delay.as_secs()), "{delay:?}");
		assert_eq!(
			received(r#"{"op": 4, "d": {}}"#, &[]),
			Step::Close(Closing::Soon)
		);
	}
}
