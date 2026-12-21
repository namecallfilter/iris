//! The emotes, badges and paints of 7TV, BetterTTV and FrankerFaceZ.

use gpui::AppContext;
use gpui_android_wire::TextPaintKind;
use serde_json::{Value, json};

use super::room::{Room, wait};
use super::screen::{Painted, Screen, Styled, View};
use crate::api::test_server::{Reply, Request};
use crate::api::{ChatUser, TwitchClient};
use crate::moderation::{BlockedUsersSet, ChatUserCard};

const WIDE: &str = "https://cdn.7tv.app/emote/w1/2x.webp";
const CAT: &str = "https://cdn.betterttv.net/emote/b1/2x";
const LIL_Z: &str = "https://cdn.frankerfacez.com/emote/1/2";
const KAPPA: &str = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/light/2.0";
const PAINT: &str = "https://cdn.7tv.app/paint/p/2x.webp";
const PLAYING_PAINT: &str = "https://cdn.7tv.app/paint/p/2x_animated.webp";

fn seven_tv_emote(name: &str, id: &str, width: u32, height: u32) -> Value {
	let file = json!({"name": "2x.webp", "width": width, "height": height});
	let host = json!({"url": format!("//cdn.7tv.app/emote/{id}"), "files": [file]});
	json!({"id": id, "name": name, "data": {"id": id, "host": host}})
}

fn ffz_emote(name: &str, id: u32, width: u32, height: u32) -> Value {
	let url = format!("https://cdn.frankerfacez.com/emote/{id}/2");
	json!({"id": id, "name": name, "width": width, "height": height, "urls": {"2": url}})
}

fn picture(url: &str, frames: u32) -> Value {
	json!({"url": url, "mime": "image/webp", "scale": 2, "frameCount": frames})
}

/// A layer of a 7TV paint that plays.
fn playing_paint() -> Value {
	json!({
		"__typename": "PaintLayerTypeImage",
		"images": [picture(PAINT, 1), picture(PLAYING_PAINT, 24)],
	})
}

/// What 7TV has the Twitch user `id` wear: Bob has a badge, and a paint of `layer` that casts a
/// shadow.
fn seven_tv_style(id: &Value, layer: &Value) -> Value {
	let style = (id == "5").then(|| {
		let badge = picture("https://cdn.7tv.app/badge/s/2x.webp", 1);
		let layer = json!({"ty": layer});
		let black = json!({"r": 0, "g": 0, "b": 0, "a": 255});
		let shadow = json!({"color": black, "offsetX": 0, "offsetY": 1, "blur": 2});
		json!({
			"activeBadge": {"id": "s", "name": "7TV Subscriber", "images": [badge]},
			"activePaint": {"data": {"layers": [layer], "shadows": [shadow]}},
		})
	});
	let user = style.map(|style| json!({"style": style}));
	json!({"data": {"users": {"userByConnection": user}}})
}

/// What 7TV, BetterTTV and FrankerFaceZ have for `#channel`, where Bob wears a badge of each and
/// a 7TV paint of `paint`.
fn providers(request: &Request, paint: &Value) -> Option<Reply> {
	let body = match request.path.as_str() {
		"/7tv/v3/users/twitch/1" => json!({
			"user": {"id": "seven-user"},
			"emote_set": {"id": "seven-set", "emotes": [
				seven_tv_emote("wideEmote", "w1", 112, 32),
				seven_tv_emote("dup", "d7", 32, 32),
				zero_width(seven_tv_emote("sevenHat", "h7", 32, 16), "flags", 1),
			]},
		}),
		"/7tv/v3/emote-sets/global" => {
			json!({"id": "global", "emotes": [seven_tv_emote("globalSeven", "g7", 32, 32)]})
		}
		"/bttv/3/cached/emotes/global" => json!([
			{"id": "b1", "code": "catJAM"},
			{"id": "b2", "code": "dup"},
			{"id": "b3", "code": "cvMask"},
		]),
		"/ffz/v1/set/global" => json!({
			"default_sets": [3],
			"sets": {"3": {"emoticons": [
				ffz_emote("LilZ", 1, 64, 32),
				zero_width(ffz_emote("ffzHat", 4, 32, 32), "modifier", true),
			]}},
		}),
		"/ffz/v1/room/channel" => {
			json!({"sets": {"9": {"emoticons": [ffz_emote("dup", 9, 32, 32)]}}})
		}
		"/bttv/3/cached/badges" => json!([{
			"name": "bob",
			"badge": {"description": "BetterTTV Pro", "svg": "https://cdn.betterttv.net/badges/pro.svg"},
		}]),
		"/ffz/v1/badges" => json!({
			"badges": [{"id": 2, "title": "FFZ Supporter", "color": "#755000", "image": "https://cdn.frankerfacez.com/badge/2/1"}],
			"users": {"2": ["bob"]},
		}),
		"/7tv/v4/gql" => {
			let queries = request.body.as_array()?.iter();
			queries
				.map(|query| seven_tv_style(&query["variables"]["id"], paint))
				.collect()
		}
		_ => return None,
	};
	Some(Reply::Body(body.to_string()))
}

/// `emote` with `flag` set to `value`, which has its provider draw it over the emote before it.
fn zero_width(mut emote: Value, flag: &str, value: impl Into<Value>) -> Value {
	emote[flag] = value.into();
	emote
}

/// The whole text of the line of the message of Bob that says `text`, with his badges.
fn line_text(screen: &Screen, text: &str) -> String {
	line(screen, text).unwrap().text.clone()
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
	wearing(playing_paint())
}

/// The chat of `#channel`, where Bob wears a 7TV paint of `paint`.
fn wearing(paint: Value) -> Room {
	let answer = move |request: &Request| providers(request, &paint);
	Room::open(/* is_signed_in= */ true, answer)
}

/// Has Bob write `text`, with Kappa where `tags` say, and waits until its `count` images are
/// drawn after his three badges.
fn receive(room: &mut Room, tags: &str, text: &str, count: usize) {
	room.send_line("1", &format!("display-name=Bob;{tags}"), text);
	room.screen.until(|screen| {
		let images = line(screen, text).map(|line| line.images().len());
		images == Some(count + 3)
	});
}

#[test]
fn emotes_of_every_provider_keep_their_shape_beside_those_of_twitch() {
	let mut room = opened();
	let text = "wideEmote catJAM LilZ Kappa";
	receive(&mut room, "emotes=25:22-26", text, 4);
	let line = line(&room.screen, text).unwrap();
	assert_eq!(line.images()[3..], [
		("wideEmote".to_owned(), WIDE),
		("catJAM".to_owned(), CAT),
		("LilZ".to_owned(), LIL_Z),
		("Kappa".to_owned(), KAPPA),
	]);
	let images = line.text_images().into_iter().skip(3);
	let ratios: Vec<_> =
		(images.map(|(_, image)| image.width.map(|width| width / image.height))).collect();
	assert_eq!(
		ratios,
		[Some(3.5), None, Some(2.), Some(1.)],
		"BetterTTV doesn't say how wide its emotes are, so they are as wide as their pictures"
	);
}

#[test]
fn zero_width_emotes_of_each_provider_are_drawn_over_the_emote_before_them() {
	let mut room = opened();
	let text = "catJAM sevenHat  cvMask ffzHat LilZ hi cvMask";
	receive(&mut room, "", text, 6);
	let line = line(&room.screen, text).unwrap();
	let images = line.text_images().into_iter().skip(3);
	let drawn: Vec<_> = (images.map(|(part, image)| (part, image.overlay))).collect();
	assert_eq!(drawn, [
		("catJAM".to_owned(), false),
		(" sevenHat".to_owned(), true),
		("  cvMask".to_owned(), true),
		(" ffzHat".to_owned(), true),
		("LilZ".to_owned(), false),
		("cvMask".to_owned(), true),
	]);
	assert!(
		line.text.ends_with("LilZ hi cvMask"),
		"one that follows no emote keeps the space before it"
	);
}

#[test]
fn a_tap_on_a_badge_or_an_emote_of_any_provider_opens_it() {
	let mut room = opened();
	let text = "catJAM sevenHat  cvMask ffzHat LilZ wideEmote";
	receive(&mut room, "", text, 6);
	let stack = "catJAM sevenHat  cvMask ffzHat";
	let links = [
		"7TV Subscriber",
		"BetterTTV Pro",
		"FFZ Supporter",
		"Bob",
		stack,
		"LilZ",
		"wideEmote",
	];
	assert_eq!(line(&room.screen, text).unwrap().links(), links);

	for link in links {
		room.screen.tap_link(link);
	}
	assert_eq!(*room.taps.borrow(), [
		"7TV badge 7TV Subscriber https://cdn.7tv.app/badge/s/2x.webp".to_owned(),
		"BTTV badge BetterTTV Pro https://cdn.betterttv.net/badges/pro.svg".to_owned(),
		"FFZ badge FFZ Supporter https://cdn.frankerfacez.com/badge/2/1".to_owned(),
		"user bob".to_owned(),
		"FFZ emote ffzHat https://cdn.frankerfacez.com/emote/4/2".to_owned(),
		format!("FFZ emote LilZ {LIL_Z}"),
		format!("7TV emote wideEmote {WIDE}"),
	]);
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
fn badges_of_other_providers_follow_those_of_twitch() {
	let mut room = opened();
	room.send_line("1", "display-name=Bob;badges=vip/1", "hi");
	let text = "VIP 7TV Subscriber BetterTTV Pro FFZ Supporter Bob: hi";
	room.screen.until(|screen| screen.says(text));
	let row = room.screen.view_that_says(text).unwrap();
	assert_eq!(row.images(), [
		("VIP".to_owned(), "https://images.test/vip.png"),
		(
			"7TV Subscriber".to_owned(),
			"https://cdn.7tv.app/badge/s/2x.webp"
		),
		(
			"BetterTTV Pro".to_owned(),
			"https://cdn.betterttv.net/badges/pro.svg"
		),
		(
			"FFZ Supporter".to_owned(),
			"https://cdn.frankerfacez.com/badge/2/1"
		),
	]);
	let backgrounds: Vec<_> = (row.text_images().into_iter())
		.map(|(_, image)| image.background)
		.collect();
	assert_eq!(
		backgrounds,
		[None, None, None, Some(0x7550_00ff)],
		"FrankerFaceZ draws its badges on their color"
	);

	room.prefer(|chat| chat.seven_tv_badges = false);
	assert!(room.screen.says("VIP BetterTTV Pro FFZ Supporter Bob: hi"));
	room.prefer(|chat| {
		chat.seven_tv_badges = true;
		chat.bttv_badges = false;
		chat.ffz_badges = false;
		chat.twitch_badges = false;
	});
	assert!(room.screen.says("7TV Subscriber Bob: hi"));
}

/// The parts of the line of Bob that says `text` that are painted.
fn painted(room: &Room, text: &str) -> Vec<(String, Painted)> {
	let line = line(&room.screen, text).unwrap();
	let painted = line.painted().into_iter();
	painted
		.map(|(part, painted)| (part, painted.clone()))
		.collect()
}

#[test]
fn the_name_of_a_user_who_wears_a_7tv_paint_is_filled_with_it() {
	let mut room = opened();
	receive(&mut room, "", "hi", 0);
	let name = |source: &str| {
		vec![("Bob".to_owned(), Painted {
			paint: Some(TextPaintKind::Image),
			source: source.to_owned(),
			shadows: 1,
		})]
	};
	assert_eq!(painted(&room, "hi"), name(PLAYING_PAINT));
	room.prefer(|chat| chat.animated_paints = false);
	assert_eq!(painted(&room, "hi"), name(PAINT), "the paint stands still");
	room.prefer(|chat| chat.seven_tv_paints = false);
	assert_eq!(painted(&room, "hi"), []);
}

#[test]
fn a_7tv_radial_gradient_fills_the_name_of_a_user_who_wears_it() {
	let red = json!({"r": 255, "g": 0, "b": 0, "a": 255});
	let blue = json!({"r": 0, "g": 0, "b": 255, "a": 255});
	let mut room = wearing(json!({
		"__typename": "PaintLayerTypeRadialGradient", "shape": "ELLIPSE", "repeating": false,
		"stops": [{"at": 0, "color": red}, {"at": 1, "color": blue}],
	}));
	receive(&mut room, "", "hi", 0);
	let name = vec![("Bob".to_owned(), Painted {
		paint: Some(TextPaintKind::Radial),
		source: String::new(),
		shadows: 1,
	})];
	assert_eq!(painted(&room, "hi"), name);
	room.prefer(|chat| chat.animated_paints = false);
	assert_eq!(painted(&room, "hi"), name, "a gradient doesn't play");
	room.prefer(|chat| chat.seven_tv_paints = false);
	assert_eq!(painted(&room, "hi"), []);
}

#[test]
fn the_card_of_a_user_writes_their_name_as_the_chat_does() {
	let mut room = opened();
	receive(&mut room, "", "hi", 0);
	room.show_over(|look, cx| {
		// The card can't load the user, so it knows them from the chat.
		let client = TwitchClient::with_endpoint("http://127.0.0.1:9").unwrap();
		let blocked = cx.new(|_| BlockedUsersSet::new(client.clone()));
		let target = ChatUser {
			login: "bob".to_owned(),
			channel_id: "1".to_owned(),
			channel_login: "channel".to_owned(),
		};
		ChatUserCard::new(client, &blocked, target, look, cx)
	});
	let painted = || {
		vec![("Bob".to_owned(), Painted {
			paint: Some(TextPaintKind::Image),
			source: PLAYING_PAINT.to_owned(),
			shadows: 1,
		})]
	};
	room.screen.until(|screen| {
		let name = screen.view_that_says("Bob");
		name.is_some_and(|name| painted_in(name) == painted())
	});
	let badges = ["7TV Subscriber", "BetterTTV Pro", "FFZ Supporter"];
	for badge in badges {
		room.screen.tap(badge);
	}
	let taps = room.taps.borrow();
	let tapped: Vec<_> = (taps.iter())
		.map(|tap| tap.split(" https").next().unwrap())
		.collect();
	assert_eq!(tapped, [
		"7TV badge 7TV Subscriber",
		"BTTV badge BetterTTV Pro",
		"FFZ badge FFZ Supporter",
	]);
}

/// The parts of `view` that are painted.
fn painted_in(view: &View) -> Vec<(String, Painted)> {
	let painted = view.painted().into_iter();
	painted
		.map(|(part, painted)| (part, painted.clone()))
		.collect()
}

#[test]
fn the_paint_of_a_user_fills_their_name_wherever_it_is() {
	let mut room = opened();
	let parent = "reply-parent-msg-id=gone;reply-parent-user-id=5;reply-parent-user-login=bob;\
		reply-parent-display-name=Bob;reply-parent-msg-body=wideEmote";
	room.send_from(
		"6",
		"cat",
		"c1",
		&format!("display-name=Cat;{parent}"),
		"@Bob yes",
	);
	let quote = "Replying to Bob: wideEmote";
	let paint = || Painted {
		paint: Some(TextPaintKind::Image),
		source: PLAYING_PAINT.to_owned(),
		shadows: 1,
	};
	room.screen.until(|screen| {
		let quote = screen.view_that_says(quote);
		quote.is_some_and(|quote| painted_in(quote) == [("Bob".to_owned(), paint())])
	});
	let quoted = room.screen.view_that_says(quote).unwrap();
	assert_eq!(
		quoted.images(),
		[("wideEmote".to_owned(), WIDE)],
		"the paint of whom it answers loads though they didn't write"
	);

	receive(&mut room, "", "hi", 0);
	let text = "hey bob and @Bob";
	room.send_from("6", "cat", "c2", "display-name=Cat", text);
	let line = format!("Cat: {text}");
	room.screen.until(|screen| screen.says(&line));
	assert_eq!(painted_in(room.screen.view_that_says(&line).unwrap()), [
		("bob".to_owned(), paint()),
		("@Bob".to_owned(), paint()),
	]);

	let input = room.screen.app.find_tag("composer").unwrap();
	room.screen.app.focus_changed(Some(input));
	room.screen.write("@bo");
	room.screen
		.until(|screen| screen.texts_in("suggestions") == ["Bob"]);
	let suggested = room.screen.views_in("suggestions");
	let suggested = suggested.iter().find(|view| view.text == "Bob").unwrap();
	assert_eq!(painted_in(suggested), [("Bob".to_owned(), paint())]);

	let row = line_text(&room.screen, "hi");
	room.screen.long_press(&row);
	let replied = room.screen.views_in("reply");
	let replied = replied.iter().find(|view| view.text == row).unwrap();
	assert_eq!(painted_in(replied), [("Bob".to_owned(), paint())]);
}

#[test]
fn a_name_that_the_user_writes_is_painted_and_in_the_first_color_of_a_gradient() {
	let red = json!({"r": 255, "g": 0, "b": 0, "a": 255});
	let blue = json!({"r": 0, "g": 0, "b": 255, "a": 255});
	let mut room = wearing(json!({
		"__typename": "PaintLayerTypeLinearGradient", "angle": 90, "repeating": false,
		"stops": [{"at": 0, "color": red}, {"at": 1, "color": blue}],
	}));
	receive(&mut room, "", "hi", 0);
	room.screen.write("hi @bob");
	let styled = room.screen.composer().styled();
	assert_eq!(styled, [("@bob".to_owned(), Styled {
		color: Some(0xff00_00ff),
		is_bold: true,
	})]);
	assert_eq!(painted_in(room.screen.composer()), [(
		"@bob".to_owned(),
		Painted {
			paint: Some(TextPaintKind::Linear),
			source: String::new(),
			shadows: 1,
		}
	)]);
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
		!room.screen.says("Recent"),
		"the user used none but that of BetterTTV"
	);
	assert!(
		room.screen.says("chanHi"),
		"the first of the others is shown instead"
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

/// The emotes that the picker shows on the page of those that the user used lately.
fn recent(room: &mut Room) -> Vec<String> {
	room.screen.tap("Recent");
	let shown = room.screen.texts_in("emote-picker").into_iter();
	let tabs = [
		"Recent", "Channel", "Global", "Unlocked", "7TV", "BTTV", "FFZ",
	];
	let emotes = shown.filter(|text| !tabs.contains(text));
	emotes.map(str::to_owned).collect()
}

#[test]
fn the_emotes_of_every_provider_that_the_user_completes_sends_or_picks_are_the_recent_ones() {
	let mut room = opened();
	let input = room.screen.app.find_tag("composer").unwrap();
	room.screen.app.focus_changed(Some(input));
	room.screen.write("so wide");
	room.screen
		.until(|screen| screen.texts_in("suggestions") == ["wideEmote"]);
	room.screen.tap("wideEmote");

	room.screen.write("LilZ Kappa hello");
	room.screen.submit();
	wait(room.irc.receive()).unwrap();
	wait(
		room.irc
			.send("@id=mine :tmi.twitch.tv USERSTATE #channel\r\n"),
	);
	room.screen
		.until(|screen| screen.says("Viewer: LilZ Kappa hello"));

	room.screen.tap("Show emotes");
	room.screen.tap("BTTV");
	room.screen.until(|screen| screen.says("catJAM"));
	room.screen.tap("catJAM");
	assert_eq!(recent(&mut room), ["catJAM", "Kappa", "LilZ", "wideEmote"]);
	room.screen.tap("LilZ");
	room.screen.submit();
	wait(room.irc.receive()).unwrap();
	wait(
		room.irc
			.send("@id=mine-2 :tmi.twitch.tv USERSTATE #channel\r\n"),
	);
	room.screen
		.until(|screen| screen.composer().text.is_empty());
	let latest = ["LilZ", "catJAM", "Kappa", "wideEmote"];
	assert_eq!(recent(&mut room), latest, "one sent again is the latest");
	assert_eq!(room.preferences().recent_emotes.tokens(), latest);

	room.prefer(|chat| chat.seven_tv_emotes = false);
	assert_eq!(recent(&mut room), ["LilZ", "catJAM", "Kappa"]);
}
