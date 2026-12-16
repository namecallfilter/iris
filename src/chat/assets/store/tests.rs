use std::sync::Arc;
use std::time::UNIX_EPOCH;

use serde_json::{Value, json};
use tokio::runtime::Builder;

use super::super::super::message::Badge;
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
	ChatAssetStore::new(client)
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

	assert_eq!(loaded.global_emotes.find("Kappa").unwrap().id, "id-Kappa");
	assert_eq!(
		loaded.channel_emotes.find("chanWave").unwrap().id,
		"id-chanWave"
	);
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
