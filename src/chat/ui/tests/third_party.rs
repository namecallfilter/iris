//! The emotes and badges of 7TV, BetterTTV and FrankerFaceZ.

use serde_json::{Value, json};

use super::room::{Room, wait};
use super::screen::{Screen, View};
use crate::api::test_server::{Reply, Request};

const WIDE: &str = "https://cdn.7tv.app/emote/w1/2x.webp";
const CAT: &str = "https://cdn.betterttv.net/emote/b1/2x";
const LIL_Z: &str = "https://cdn.frankerfacez.com/emote/1/2";
const KAPPA: &str = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/light/2.0";

fn seven_tv_emote(name: &str, id: &str, width: u32, height: u32) -> Value {
	let file = json!({"name": "2x.webp", "width": width, "height": height});
	let host = json!({"url": format!("//cdn.7tv.app/emote/{id}"), "files": [file]});
	json!({"id": id, "name": name, "data": {"id": id, "host": host}})
}

fn ffz_emote(name: &str, id: u32, width: u32, height: u32) -> Value {
	let url = format!("https://cdn.frankerfacez.com/emote/{id}/2");
	json!({"id": id, "name": name, "width": width, "height": height, "urls": {"2": url}})
}

/// The badge of 7TV that the Twitch user `id` wears, if any.
fn seven_tv_badge(id: &Value) -> Value {
	let badge = (id == "5").then(|| {
		let image = json!({
			"url": "https://cdn.7tv.app/badge/s/2x.webp", "mime": "image/webp", "scale": 2,
			"frameCount": 1,
		});
		json!({"activeBadge": {"id": "s", "name": "7TV Subscriber", "images": [image]}})
	});
	let user = badge.map(|style| json!({"style": style}));
	json!({"data": {"users": {"userByConnection": user}}})
}

/// What 7TV, BetterTTV and FrankerFaceZ have for `#channel`, where Bob wears a badge of each.
fn providers(request: &Request) -> Option<Reply> {
	let body = match request.path.as_str() {
		"/7tv/v3/users/twitch/1" => json!({
			"user": {"id": "seven-user"},
			"emote_set": {"id": "seven-set", "emotes": [
				seven_tv_emote("wideEmote", "w1", 112, 32),
				seven_tv_emote("dup", "d7", 32, 32),
			]},
		}),
		"/7tv/v3/emote-sets/global" => {
			json!({"id": "global", "emotes": [seven_tv_emote("globalSeven", "g7", 32, 32)]})
		}
		"/bttv/3/cached/emotes/global" => {
			json!([{"id": "b1", "code": "catJAM"}, {"id": "b2", "code": "dup"}])
		}
		"/ffz/v1/set/global" => json!({
			"default_sets": [3],
			"sets": {"3": {"emoticons": [ffz_emote("LilZ", 1, 64, 32)]}},
		}),
		"/ffz/v1/room/channel" => {
			json!({"sets": {"9": {"emoticons": [ffz_emote("dup", 9, 32, 32)]}}})
		}
		"/bttv/3/cached/badges" => json!([{
			"name": "bob",
			"badge": {"description": "BetterTTV Pro", "svg": "https://cdn.betterttv.net/badges/pro.svg"},
		}]),
		"/ffz/v1/badges" => json!({
			"badges": [{"id": 2, "title": "FFZ Supporter", "image": "https://cdn.frankerfacez.com/badge/2/1"}],
			"users": {"2": ["bob"]},
		}),
		"/7tv/v4/gql" => {
			let queries = request.body.as_array()?.iter();
			queries
				.map(|query| seven_tv_badge(&query["variables"]["id"]))
				.collect()
		}
		_ => return None,
	};
	Some(Reply::Body(body.to_string()))
}

/// The line of the message of Bob that says `text`, after his badges.
fn line<'a>(screen: &'a Screen, text: &str) -> Option<&'a View> {
	let line = format!("Bob: {text}");
	screen
		.views()
		.into_iter()
		.find(|view| view.text.ends_with(&line))
}

fn opened() -> Room {
	Room::open(/* is_signed_in= */ true, providers)
}

/// Has Bob write `text`, with Kappa where `tags` say, and waits until its `count` images are
/// drawn.
fn receive(room: &mut Room, tags: &str, text: &str, count: usize) {
	room.send_line("1", &format!("display-name=Bob;{tags}"), text);
	room.screen.until(|screen| {
		let images = line(screen, text).map(|line| line.images().len());
		images == Some(count + 2)
	});
}

#[test]
fn emotes_of_every_provider_keep_their_shape_beside_those_of_twitch() {
	let mut room = opened();
	let text = "wideEmote catJAM LilZ Kappa";
	receive(&mut room, "emotes=25:22-26", text, 4);
	let line = line(&room.screen, text).unwrap();
	assert_eq!(line.images()[2..], [
		("wideEmote".to_owned(), WIDE),
		("catJAM".to_owned(), CAT),
		("LilZ".to_owned(), LIL_Z),
		("Kappa".to_owned(), KAPPA),
	]);
	let sizes = line.image_sizes().into_iter().skip(2);
	let ratios: Vec<f32> = sizes.map(|[width, height]| width / height).collect();
	assert_eq!(ratios, [3.5, 1., 2., 1.]);
}

#[test]
fn the_emote_of_the_closest_provider_wins_and_each_can_be_turned_off() {
	let mut room = opened();
	receive(&mut room, "", "dup", 1);
	let url = |room: &Room| {
		let images = line(&room.screen, "dup").unwrap().images();
		let emote = images.iter().find(|(label, _)| label == "dup");
		emote.map(|(_, url)| (*url).to_owned())
	};
	assert_eq!(
		url(&room).as_deref(),
		Some("https://cdn.7tv.app/emote/d7/2x.webp")
	);
	room.prefer(|chat| chat.seven_tv_emotes = false);
	assert_eq!(
		url(&room).as_deref(),
		Some("https://cdn.frankerfacez.com/emote/9/2")
	);
	room.prefer(|chat| chat.ffz_emotes = false);
	assert_eq!(
		url(&room).as_deref(),
		Some("https://cdn.betterttv.net/emote/b2/2x")
	);
	room.prefer(|chat| chat.bttv_emotes = false);
	assert_eq!(url(&room), None);
	room.prefer(|chat| {
		chat.bttv_emotes = true;
		chat.show_emotes = false;
	});
	assert_eq!(url(&room), None, "no emote is shown at all");
}

#[test]
fn badges_of_other_providers_follow_those_of_twitch_unless_they_are_svg() {
	let mut room = opened();
	room.send_line("1", "display-name=Bob;badges=vip/1", "hi");
	let text = "VIP 7TV Subscriber FFZ Supporter Bob: hi";
	room.screen.until(|screen| screen.says(text));
	let row = room.screen.view_that_says(text).unwrap();
	assert_eq!(row.images(), [
		("VIP".to_owned(), "https://images.test/vip.png"),
		(
			"7TV Subscriber".to_owned(),
			"https://cdn.7tv.app/badge/s/2x.webp"
		),
		(
			"FFZ Supporter".to_owned(),
			"https://cdn.frankerfacez.com/badge/2/1"
		),
	]);

	room.prefer(|chat| chat.seven_tv_badges = false);
	assert!(room.screen.says("VIP FFZ Supporter Bob: hi"));
	room.prefer(|chat| {
		chat.seven_tv_badges = true;
		chat.ffz_badges = false;
		chat.twitch_badges = false;
	});
	assert!(room.screen.says("7TV Subscriber Bob: hi"));
}

#[test]
fn the_picker_has_a_page_for_each_provider_that_is_shown() {
	let mut room = opened();
	room.screen.tap("Show emotes");
	room.screen.tap("7TV");
	room.screen
		.until(|screen| screen.says("wideEmote") && screen.says("globalSeven"));
	let shown = room.screen.texts_in("emote-picker");
	let channel = shown.iter().position(|text| *text == "wideEmote");
	let global = shown.iter().position(|text| *text == "globalSeven");
	assert!(channel < global, "the channel's own come first");
	room.screen.tap("FFZ");
	room.screen.until(|screen| screen.says("LilZ"));
	room.screen.tap("BTTV");
	room.screen.until(|screen| screen.says("catJAM"));
	room.screen.tap("catJAM");
	assert_eq!(room.screen.composer().text, "catJAM ");

	room.prefer(|chat| chat.bttv_emotes = false);
	assert!(!room.screen.says("BTTV"));
	assert!(
		room.screen.says("Emotes you use will appear here."),
		"the recent ones are shown instead, without those of BetterTTV"
	);
	room.prefer(|chat| chat.bttv_emotes = true);
	assert!(
		room.screen.says("catJAM"),
		"the page that the user chose is back"
	);
}

#[test]
fn emotes_that_change_are_loaded_again_until_they_load() {
	let mut loads = 0;
	let mut room = Room::open(/* is_signed_in= */ true, move |request| {
		(request.path == "/bttv/3/cached/users/twitch/1").then(|| {
			loads += 1;
			match loads {
				1 => Reply::Status(404),
				2 => Reply::Status(503),
				_ => {
					let emote = json!({"id": "n1", "code": "newEmote"});
					let emotes = json!({"channelEmotes": [emote], "sharedEmotes": []});
					Reply::Body(emotes.to_string())
				}
			}
		})
	});
	room.receive("1", "newEmote");
	let mut bttv = room.accept_emotes("sockets.betterttv.net");
	let joined = json!({"name": "join_channel", "data": {"name": "twitch:1"}});
	assert_eq!(wait(bttv.receive_json()), joined);

	let created = json!({"name": "emote_create", "data": {"channel": "twitch:1", "emote": {}}});
	wait(bttv.send(&created.to_string()));
	room.screen.until(|screen| {
		let row = screen.view_that_says("Bob: newEmote");
		row.is_some_and(|row| row.images().len() == 1)
	});
}
