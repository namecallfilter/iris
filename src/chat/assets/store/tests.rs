use std::sync::Arc;
use std::time::UNIX_EPOCH;

use serde_json::{Value, json};
use tokio::runtime::Builder;

use super::super::super::message::Badge;
use super::super::super::mock_twitch::MockTwitch;
use super::super::{BadgeImage, Provider};
use super::*;
use crate::api::test_server::{Reply, Server};
use crate::api::{Emote, Session};

fn wait<T>(future: impl Future<Output = T>) -> T {
	let runtime = Builder::new_current_thread().build().unwrap();
	runtime.block_on(future)
}

fn store(server: &Server) -> ChatAssetStore {
	let client = TwitchClient::with_endpoint(&server.endpoint).unwrap();
	let session = Session::new("token", None, Arc::new(|| Box::pin(async { None })));
	client.sign_in(session.unwrap());
	let (_twitch, dial) = MockTwitch::new();
	ChatAssetStore::new(client, Providers::local(&server.origin, dial))
}

fn idle_store() -> (Server, ChatAssetStore) {
	let server = Server::script([]);
	let store = store(&server);
	(server, store)
}

fn emote_json(token: &str) -> Value {
	json!({"id": format!("id-{token}"), "token": token})
}

fn badge_json(title: &str) -> Value {
	json!({
		"setID": "subscriber", "version": "1", "title": title,
		"imageURL": format!("https://images.test/{title}.png"),
	})
}

fn assets_json() -> Value {
	json!({
		"badges": [badge_json("Global")],
		"emoteSet": {"emotes": [emote_json("Kappa")]},
		"user": {
			"id": "1", "login": "channel", "displayName": "Channel", "isPartner": true,
			"profileImageURL": null, "chatColor": null,
			"broadcastBadges": [badge_json("Own")],
			"subscriptionProducts": [{"emotes": [emote_json("chanWave")]}],
			"channel": null,
		},
	})
}

/// Assets with this many emotes.
fn assets(emotes: usize) -> Rc<ChannelAssets> {
	let emotes = (0..emotes).map(|id| Emote {
		id: id.to_string(),
		token: format!("emote{id}"),
	});
	let nobody = serde_json::from_value(json!({
		"id": "1", "login": "channel", "displayName": "Channel", "isPartner": null,
		"profileImageURL": null,
	}));
	Rc::new(ChannelAssets::from(api::ChannelChatAssets {
		broadcaster: nobody.unwrap(),
		broadcaster_color: None,
		global_badges: Vec::new(),
		channel_badges: Vec::new(),
		global_emotes: Vec::new(),
		channel_emotes: emotes.collect(),
	}))
}

#[test]
fn a_channel_is_loaded_once_while_it_is_fresh() {
	let server = Server::script([Reply::data(&assets_json())]);
	let store = store(&server);
	let loaded = wait(store.channel("channel")).unwrap();
	let again = wait(store.channel("channel")).unwrap();
	assert!(Rc::ptr_eq(&loaded, &again));
	assert_eq!(server.received().body["variables"]["login"], "channel");
	assert_eq!(server.unseen(), 0);

	let url = |emote: Option<&ChatEmote>| emote.unwrap().url(/* is_dark= */ true);
	assert!(url(loaded.global_emotes.find("Kappa")).contains("/id-Kappa/"));
	assert!(url(loaded.channel_emotes.find("chanWave")).contains("/id-chanWave/"));
	let badge = Badge {
		set_id: "subscriber".to_owned(),
		version: "1".to_owned(),
	};
	assert_eq!(loaded.badge(&badge).unwrap().title, "Own");
}

#[test]
fn a_failure_is_not_kept() {
	let server = Server::script([Reply::Status(500), Reply::data(&assets_json())]);
	let store = store(&server);
	assert!(wait(store.channel("channel")).is_err());
	assert!(wait(store.channel("channel")).is_ok());
}

#[test]
fn the_channels_kept_are_bounded_by_what_they_hold() {
	let (_server, store) = idle_store();
	let half = assets(CAPACITY / 2 - 1);
	let held = |names: [&str; 3]| names.map(|name| store.kept(name, UNIX_EPOCH).is_some());
	for name in ["first", "second", "third"] {
		store.keep(name.to_owned(), &half, UNIX_EPOCH);
	}
	assert_eq!(held(["first", "second", "third"]), [false, true, true]);
	assert_eq!(Rc::strong_count(&half), 3, "what makes room is freed");

	for number in 0..=CAPACITY {
		store.keep(format!("empty{number}"), &assets(0), UNIX_EPOCH);
	}
	assert_eq!(Rc::strong_count(&half), 1);
	assert!(store.kept("empty0", UNIX_EPOCH).is_none());
	assert!(store.kept("empty1", UNIX_EPOCH).is_some());
}

#[test]
fn what_is_kept_grows_stale() {
	let (_server, store) = idle_store();
	let loaded_at = UNIX_EPOCH + TTL;
	store.keep("channel".to_owned(), &assets(1), loaded_at);
	let is_kept = |now| store.kept("channel", now).is_some();
	assert!(is_kept(loaded_at + TTL - Duration::from_secs(1)));
	assert!(!is_kept(loaded_at + TTL));
	assert!(
		!is_kept(loaded_at - Duration::from_secs(1)),
		"the clock was set back"
	);
}

#[test]
fn unlocked_emotes_come_from_every_page_and_are_not_kept() {
	let page = |token: &str, cursor: &str, has_next: bool| {
		let set = json!({"cursor": cursor, "node": {"emotes": [emote_json(token)]}});
		let sets = json!({"edges": [set], "pageInfo": {"hasNextPage": has_next}});
		Reply::data(&json!({"channel": {"self": {"availableEmoteSetsPaginated": sets}}}))
	};
	let server = Server::script([
		page("subWave", "next", true),
		page("bitsHype", "", false),
		page("other", "", false),
	]);
	let store = store(&server);
	let tokens = |set: &EmoteSet| {
		let emotes = set.as_slice().iter();
		emotes.map(|emote| emote.token.clone()).collect::<Vec<_>>()
	};
	let emotes = wait(store.unlocked_emotes("1")).unwrap();
	assert_eq!(tokens(&emotes), ["bitsHype", "subWave"]);
	let emotes = wait(store.unlocked_emotes("1")).unwrap();
	assert_eq!(tokens(&emotes), ["other"]);
}

fn channel() -> Channel {
	Channel::new("1", "channel").unwrap()
}

fn bttv_global(token: &str) -> Reply {
	Reply::Body(json!([{"id": "b", "code": token}]).to_string())
}

fn tokens_of(emotes: &SourceEmotes) -> Vec<&str> {
	let emotes = emotes.emotes.as_slice().iter();
	emotes.map(|emote| emote.token.as_str()).collect()
}

#[test]
fn emotes_of_every_chat_are_kept_for_all_until_they_change() {
	let server = Server::script([bttv_global("catJAM"), bttv_global("newJAM")]);
	let store = store(&server);
	let other = Channel::new("2", "other").unwrap();
	let loaded = wait(store.emotes(Source::BttvGlobal, &channel())).unwrap();
	assert_eq!(tokens_of(&loaded), ["catJAM"]);
	let again = wait(store.emotes(Source::BttvGlobal, &other)).unwrap();
	assert!(Rc::ptr_eq(&loaded, &again));
	assert_eq!(server.received().path, "/bttv/3/cached/emotes/global");
	assert_eq!(server.unseen(), 0);

	store.forget(Source::BttvGlobal, &other);
	let changed = wait(store.emotes(Source::BttvGlobal, &channel())).unwrap();
	assert_eq!(tokens_of(&changed), ["newJAM"]);
}

#[test]
fn a_channel_that_a_provider_does_not_know_has_none_of_its_emotes() {
	let server = Server::script([Reply::Status(404), Reply::Status(404), Reply::Status(500)]);
	let store = store(&server);
	let none = wait(store.emotes(Source::SevenTvChannel, &channel())).unwrap();
	assert_eq!(none.emotes.as_slice(), []);
	assert_eq!(server.received().path, "/7tv/v3/users/twitch/1");
	assert!(
		wait(store.emotes(Source::SevenTvGlobal, &channel())).is_err(),
		"every chat has global emotes"
	);
	let failed = wait(store.emotes(Source::FfzChannel, &channel()));
	assert!(failed.is_err_and(|error| error.is_transient()));
}

#[test]
fn a_refresh_forgets_what_is_kept_and_tells_the_chats() {
	let ffz_badges = || {
		let badge = json!({"id": 1, "title": "Bot", "image": "https://cdn.test/b"});
		let badges = json!({"badges": [badge], "users": {"1": ["nightbot"]}});
		Reply::Body(badges.to_string())
	};
	let server = Server::script([
		Reply::data(&assets_json()),
		ffz_badges(),
		Reply::data(&assets_json()),
		ffz_badges(),
	]);
	let store = store(&server);
	let mut refreshes = store.refreshes();
	for _ in 0..2 {
		let assets = wait(store.channel("channel")).unwrap();
		assert!(Rc::ptr_eq(
			&assets,
			&wait(store.channel("channel")).unwrap()
		));
		let badges = wait(store.user_badges(BadgeList::Ffz)).unwrap();
		assert_eq!(badges.of("nightbot").next().unwrap().title, "Bot");
		wait(store.user_badges(BadgeList::Ffz)).unwrap();
		assert!(!refreshes.has_changed().unwrap());
		store.refresh();
		assert!(refreshes.has_changed().unwrap());
		refreshes.mark_unchanged();
	}
	let paths: Vec<_> = (0..4).map(|_| server.received().path).collect();
	assert_eq!(paths, ["/gql", "/ffz/v1/badges", "/gql", "/ffz/v1/badges"]);
}

#[test]
fn seven_tv_cosmetics_are_asked_for_together_and_kept() {
	let image =
		json!({"url": "https://cdn.7tv.app/badge/s/2x.webp", "mime": "image/webp", "scale": 2});
	let style = json!({"style": {"activeBadge": {"name": "Subscriber", "images": [image]}}});
	let answers = json!([
		{"data": {"users": {"userByConnection": style}}},
		{"data": {"users": {"userByConnection": null}}},
	]);
	let another = json!([{"data": {"users": {"userByConnection": null}}}]);
	let server = Server::script([
		Reply::Body(answers.to_string()),
		Reply::Body(another.to_string()),
	]);
	let store = store(&server);
	let user_ids = ["5".to_owned(), "6".to_owned()];
	let badges = |cosmetics: Vec<Cosmetics>| cosmetics.into_iter().map(|worn| worn.badge);
	let worn = wait(store.seven_tv_cosmetics(&user_ids)).unwrap();
	let request = server.received();
	assert_eq!(request.path, "/7tv/v4/gql");
	let asked = request.body.as_array().unwrap().iter();
	let asked: Vec<_> = asked
		.map(|query| query["variables"]["id"].clone())
		.collect();
	assert_eq!(asked, ["5", "6"]);

	let subscriber = BadgeImage {
		title: "Subscriber".to_owned(),
		url: "https://cdn.7tv.app/badge/s/2x.webp".to_owned(),
		provider: Provider::SevenTv,
		background: None,
	};
	let worn: Vec<_> = badges(worn).collect();
	assert_eq!(worn, [Some(subscriber.clone()), None]);

	let user_ids = ["7".to_owned(), "5".to_owned(), "6".to_owned()];
	let worn = wait(store.seven_tv_cosmetics(&user_ids)).unwrap();
	assert_eq!(badges(worn).collect::<Vec<_>>(), [
		None,
		Some(subscriber),
		None
	]);
	let asked = server.received().body;
	assert_eq!(
		asked[0]["variables"]["id"], "7",
		"only those who aren't kept are asked for"
	);
	assert_eq!(asked.as_array().unwrap().len(), 1);
}
