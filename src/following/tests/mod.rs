mod phone;
#[expect(dead_code, reason = "the tests of the client use the rest")]
#[expect(
	clippy::duplicate_mod,
	reason = "the tests of the client keep it private"
)]
#[path = "../../api/client/tests/server.rs"]
mod server;

use std::cell::RefCell;
use std::iter;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, SystemTime};

use gpui::prelude::*;
use gpui::{App, Entity};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use self::phone::Phone;
use self::server::{Reply, Server};
use super::{FollowingScreen, FollowingStore};
use crate::api::{Session, TwitchClient};

const OFFER: [&str; 3] = [
	"Welcome to Iris",
	"Log in with Twitch to see the channels you follow.",
	"Log in with Twitch",
];
const NOT_LOADED: &str = "Couldn't load the channels you follow.";
const NO_MORE_LOADED: &str = "Couldn't load more of the channels you follow.";

/// The Following tab on a phone, whose client sends its requests to a [`Server`].
struct Tab {
	phone: Phone,
	client: TwitchClient,
	store: Entity<FollowingStore>,
	/// What the tab asked the app to open.
	opened: Rc<RefCell<Vec<String>>>,
}

impl Tab {
	fn signed_out(server: &Server) -> Self {
		let client = TwitchClient::with_endpoint(&server.endpoint).unwrap();
		let opened = Rc::<RefCell<Vec<String>>>::default();
		let mut store = None;
		let phone = Phone::new(|cx| {
			let store = store.insert(cx.new(|_| FollowingStore::new(client.clone())));
			let log = |what: &'static str| {
				let opened = Rc::clone(&opened);
				move |login: &str| opened.borrow_mut().push(format!("{what} {login}"))
			};
			let (login, player, channel) = (log("login"), log("player"), log("channel"));
			cx.new(|cx| {
				FollowingScreen::new(store, cx)
					.on_open_login(move |_, _| login(""))
					.on_open_live_player(move |live, _, _| player(&live.login))
					.on_open_channel(move |offline, _, _| channel(&offline.user.login))
			})
		});
		Self {
			phone,
			client,
			store: store.unwrap(),
			opened,
		}
	}

	fn signed_in(server: &Server) -> Self {
		let mut tab = Self::signed_out(server);
		tab.sign_in();
		tab
	}

	/// The tab of a user who follows somebody, with their channels.
	fn loaded(server: &Server) -> Self {
		let mut tab = Self::signed_in(server);
		tab.wait_for_text("Live");
		tab
	}

	fn sign_in(&mut self) {
		let load_integrity = Arc::new(|| Box::pin(async { None }) as _);
		let session = Session::new("token", None, load_integrity).unwrap();
		self.client.sign_in(session);
		self.update_store(FollowingStore::signed_in);
	}

	fn update_store(
		&mut self, update: impl FnOnce(&mut FollowingStore, &mut Context<FollowingStore>),
	) {
		let store = self.store.clone();
		self.phone
			.app
			.update(|cx: &mut App| store.update(cx, update));
		self.phone.sync();
	}

	/// Waits until the store changes to where `shown` holds for what the phone shows.
	fn wait_for(&mut self, shown: impl Fn(&Phone) -> bool) {
		while !shown(&self.phone) {
			let (change, changed) = oneshot::channel();
			let mut change = Some(change);
			let store = self.store.clone();
			let _observer = self.phone.app.update(|cx| {
				cx.observe(&store, move |_, _| {
					if let Some(change) = change.take() {
						change.send(()).unwrap();
					}
				})
			});
			self.phone.app.block_on(changed).unwrap();
			self.phone.sync();
		}
	}

	fn wait_for_text(&mut self, text: &str) {
		self.wait_for(|phone| phone.has_text(text));
	}

	/// The ids of the channels that the store has as not live.
	fn offline(&mut self) -> Vec<String> {
		let store = self.store.clone();
		self.phone.app.update(|cx| {
			let feed = store.read(cx).account().unwrap().feed.as_ref().unwrap();
			let channels = feed.offline.iter();
			channels.map(|channel| channel.user.id.clone()).collect()
		})
	}
}

/// A server that gives each list its replies in order.
fn serve<L, F>(live: L, followed: F) -> Server
where
	L: IntoIterator<Item = Reply, IntoIter: Send + 'static>,
	F: IntoIterator<Item = Reply, IntoIter: Send + 'static>,
{
	let (mut live, mut followed) = (live.into_iter(), followed.into_iter());
	Server::start(move |request| {
		let reply = match request.body["operationName"].as_str() {
			Some("FollowedLiveUsers") => live.next(),
			Some("FollowedUsers") => followed.next(),
			_ => None,
		};
		reply.unwrap_or_else(|| panic!("the test expects no request like {request:?}"))
	})
}

/// `reply`, which the server gives only once it is released.
fn held(reply: Reply) -> (Sender<()>, impl Iterator<Item = Reply> + Send + 'static) {
	let (release, released) = mpsc::channel();
	let reply = iter::once_with(move || {
		released.recv().unwrap();
		reply
	});
	(release, reply)
}

fn user(id: &str) -> Value {
	json!({
		"id": id,
		"login": format!("login{id}"),
		"displayName": format!("Name{id}"),
		"isPartner": false,
		"profileImageURL": format!("https://images.test/{id}.png"),
	})
}

fn connection(edges: &[Value], has_next_page: bool) -> Value {
	json!({"edges": edges, "pageInfo": {"hasNextPage": has_next_page}})
}

/// The channels `ids`, live for two hours and five minutes.
fn live(ids: &[&str]) -> Reply {
	let started = SystemTime::now() - Duration::from_secs(2 * 60 * 60 + 5 * 60 + 20);
	let edges = ids.iter().map(|id| {
		let mut broadcaster = user(id);
		broadcaster["broadcastSettings"] = json!({"title": format!("Title{id}")});
		json!({"cursor": id, "node": {"stream": {
			"id": format!("stream{id}"),
			"createdAt": Timestamp::try_from(started).unwrap(),
			"viewersCount": 1_234,
			"previewImageURL": format!("https://images.test/{id}-{{width}}x{{height}}.jpg"),
			"freeformTags": null,
			"game": {"id": "9", "displayName": "Chess"},
			"broadcaster": broadcaster,
		}}})
	});
	let edges = edges.collect::<Vec<_>>();
	let streams = connection(&edges, /* has_next_page= */ false);
	Reply::data(&json!({"currentUser": {"followedLiveUsers": streams}}))
}

/// A page of the followed channels `ids`, after which `next` is the cursor of another page.
fn followed<S: AsRef<str>>(ids: impl IntoIterator<Item = S>, next: Option<&str>) -> Reply {
	let edges = ids.into_iter().map(|id| {
		let node = user(id.as_ref());
		json!({"cursor": next, "followedAt": "2026-01-01T00:00:00Z", "node": node})
	});
	let edges = edges.collect::<Vec<_>>();
	Reply::data(&json!({"currentUser": {"follows": connection(&edges, next.is_some())}}))
}

fn numbers(range: Range<u32>) -> Vec<String> {
	range.map(|number| number.to_string()).collect()
}

#[test]
fn a_signed_out_user_is_offered_to_log_in() {
	let server = serve([], []);
	let mut tab = Tab::signed_out(&server);
	assert_eq!(tab.phone.texts(), OFFER);

	tab.phone.tap("Log in with Twitch");
	assert_eq!(*tab.opened.borrow(), ["login "]);
	assert_eq!(server.unseen(), 0);
}

#[test]
fn placeholders_show_until_the_channels_load() {
	let server = serve([Reply::Never], [Reply::Never]);
	let tab = Tab::signed_in(&server);
	assert_eq!(tab.phone.texts(), ["Following"]);
	assert!(tab.phone.has_label("Loading"));
}

#[test]
fn live_channels_come_before_the_others_and_each_opens_its_screen() {
	let server = serve([live(&["2"])], [followed(["1", "2", "3"], None)]);
	let mut tab = Tab::loaded(&server);
	assert_eq!(tab.phone.texts(), [
		"Live",
		"1.2K",
		"Name2",
		"Title2",
		"Chess",
		"2h 5m",
		"Offline",
		"Name1",
		"login1",
		"Name3",
		"login3",
		"Following",
	]);
	for image in ["2-320x180.jpg", "2.png", "1.png", "3.png"] {
		let image = format!("https://images.test/{image}");
		assert_eq!(tab.phone.count(|view| view.image == image), 1, "{image}");
	}

	for text in ["Title2", "Name2", "Name1", "login3"] {
		tab.phone.tap(text);
	}
	assert_eq!(*tab.opened.borrow(), [
		"player login2",
		"player login2",
		"channel login1",
		"channel login3",
	]);
}

#[test]
fn a_user_who_follows_nobody_is_told_so() {
	let server = serve([live(&[])], [followed([""; 0], None)]);
	let mut tab = Tab::signed_in(&server);
	tab.wait_for(|phone| !phone.has_label("Loading"));
	assert_eq!(tab.phone.texts(), [
		"You don't follow any channels yet.",
		"Following"
	]);
}

#[test]
fn the_offline_channels_show_while_nobody_is_live() {
	let server = serve([live(&[])], [followed(["1"], None)]);
	let tab = Tab::loaded(&server);
	assert_eq!(tab.phone.texts(), [
		"Live",
		"None of the channels you follow are live.",
		"Offline",
		"Name1",
		"login1",
		"Following",
	]);
}

#[test]
fn channels_that_are_all_live_have_no_offline_section() {
	let server = serve([live(&["1"])], [followed(["1"], None)]);
	let tab = Tab::loaded(&server);
	assert!(!tab.phone.has_text("Offline"));
}

#[test]
fn more_channels_load_near_the_end_of_the_list_without_repetitions() {
	let pages = [
		followed(numbers(1..41), Some("next")),
		followed(["40", "2", "41", "41"], None),
	];
	let server = serve([live(&["2"])], pages);
	let mut tab = Tab::loaded(&server);
	let first_page: Vec<String> = (numbers(1..41).into_iter())
		.filter(|id| id != "2")
		.collect();
	assert_eq!(tab.offline(), first_page);
	for _ in 0..2 {
		assert!(server.received().body["variables"]["after"].is_null());
	}

	tab.phone.scroll(5..15);
	assert_eq!(server.unseen(), 0, "the end is far");
	tab.phone.scroll(25..35);
	assert_eq!(server.received().body["variables"]["after"], "next");
	tab.wait_for(|phone| !phone.has_label("Loading"));
	assert_eq!(
		tab.offline(),
		[&first_page[..], &["41".to_owned()]].concat()
	);
	assert_eq!(server.unseen(), 0, "there are no more");
}

#[test]
fn a_page_without_new_channels_is_followed_by_the_next() {
	let pages = [
		followed(["1"], Some("a")),
		followed(["1"], Some("b")),
		followed(["2"], None),
	];
	let server = serve([live(&[])], pages);
	let mut tab = Tab::loaded(&server);
	tab.wait_for_text("Name2");
	assert_eq!(tab.offline(), ["1", "2"]);
	assert!(!tab.phone.has_label("Loading"));
}

#[test]
fn a_page_that_does_not_load_can_be_asked_for_again() {
	let (release, next) = held(followed(["2"], None));
	let pages = [followed(["1"], Some("a")), Reply::Status(503)];
	let server = serve([live(&[])], pages.into_iter().chain(next));
	let mut tab = Tab::loaded(&server);
	tab.wait_for_text(NO_MORE_LOADED);
	assert!(tab.phone.has_text("Name1"));

	tab.phone.tap("Try again");
	assert!(tab.phone.has_label("Loading"));
	release.send(()).unwrap();
	tab.wait_for_text("Name2");
	assert!(!tab.phone.has_text(NO_MORE_LOADED));
	let asked = (0..4).map(|_| server.received().body["variables"]["after"].clone());
	let asked: Vec<Value> = asked.filter(|after| !after.is_null()).collect();
	assert_eq!(asked, ["a", "a"]);
}

#[test]
fn cursors_that_lead_in_circles_are_not_followed() {
	let pages = [
		followed(["1"], Some("a")),
		followed(["2"], Some("b")),
		followed(["1"], Some("a")),
	];
	let server = serve([live(&[])], pages);
	let mut tab = Tab::loaded(&server);
	tab.wait_for_text(NO_MORE_LOADED);
	assert_eq!(tab.offline(), ["1", "2"]);
	assert_eq!(server.unseen(), 4);
}

#[test]
fn a_pull_loads_the_channels_again_while_they_stay() {
	let (release, again) = held(followed(["1", "2"], None));
	let followed = iter::once(followed(["1"], None)).chain(again);
	let server = serve([live(&[]), live(&["1"])], followed);
	let mut tab = Tab::loaded(&server);
	let gradients = |tab: &Tab| tab.phone.count(|view| view.has_gradient);
	let without_ring = gradients(&tab);

	tab.phone.pull();
	assert!(tab.phone.has_label("Refreshing"));
	assert!(!tab.phone.has_label("Loading"));
	assert!(tab.phone.has_text("Name1"));

	release.send(()).unwrap();
	tab.wait_for_text("Title1");
	assert_eq!(tab.offline(), ["2"]);
	assert_eq!(
		gradients(&tab),
		without_ring + 1,
		"a live avatar has a ring"
	);
	assert!(!tab.phone.has_label("Loading"));
}

#[test]
fn channels_that_do_not_load_can_be_asked_for_again() {
	let (release, again) = held(followed(["1"], None));
	let followed = iter::once(Reply::Status(503)).chain(again);
	let server = serve([live(&[]), live(&[])], followed);
	let mut tab = Tab::signed_in(&server);
	tab.wait_for_text(NOT_LOADED);
	assert_eq!(tab.phone.texts(), [NOT_LOADED, "Try again", "Following"]);

	tab.phone.tap("Try again");
	assert!(tab.phone.has_label("Loading"));
	release.send(()).unwrap();
	tab.wait_for_text("Name1");
	assert!(!tab.phone.has_text(NOT_LOADED));
}

#[test]
fn channels_stay_if_they_do_not_load_again() {
	let (release, again) = held(followed(["2"], None));
	let followed = [followed(["1"], None), Reply::error("service unavailable")];
	let server = serve(
		[live(&[]), live(&[]), live(&[])],
		followed.into_iter().chain(again),
	);
	let mut tab = Tab::loaded(&server);
	tab.phone.pull();
	tab.wait_for_text(NOT_LOADED);
	assert!(tab.phone.has_text("Name1"));
	assert!(!tab.phone.has_label("Loading"));

	tab.phone.tap("Try again");
	assert!(tab.phone.has_label("Loading"));
	release.send(()).unwrap();
	tab.wait_for_text("Name2");
	assert_eq!(tab.offline(), ["2"]);
}

#[test]
fn signing_out_cancels_the_first_load() {
	let server = serve([Reply::Never], [Reply::Never]);
	let mut tab = Tab::signed_in(&server);
	server.received();
	tab.update_store(FollowingStore::signed_out);
	server.aborted();
	assert_eq!(tab.phone.texts(), OFFER);
}

#[test]
fn signing_out_cancels_the_next_page_and_forgets_the_channels() {
	let pages = [
		followed(["1"], Some("a")),
		Reply::Never,
		followed(["2"], None),
	];
	let server = serve([live(&[]), live(&[])], pages);
	let mut tab = Tab::loaded(&server);
	for _ in 0..3 {
		server.received();
	}
	tab.update_store(FollowingStore::signed_out);
	server.aborted();
	assert_eq!(tab.phone.texts(), OFFER);

	tab.sign_in();
	assert!(!tab.phone.has_text("Name1"));
	tab.wait_for_text("Name2");
	assert_eq!(tab.offline(), ["2"]);
}

#[test]
fn the_next_user_starts_at_the_top_of_the_list() {
	for signs_out_first in [true, false] {
		let pages = [
			followed(numbers(1..41), None),
			followed(numbers(1..41), None),
		];
		let server = serve([live(&[]), live(&[])], pages);
		let mut tab = Tab::loaded(&server);
		tab.phone.scroll(20..30);
		assert!(tab.phone.has_label("Scroll to top"));

		if signs_out_first {
			tab.update_store(FollowingStore::signed_out);
		}
		tab.sign_in();
		tab.wait_for_text("Live");
		assert!(
			!tab.phone.has_label("Scroll to top"),
			"signs out first: {signs_out_first}"
		);
		assert_eq!(tab.phone.first_row(), 0);
	}
}

#[test]
fn signing_out_ends_a_pull() {
	let server = serve([live(&[]), Reply::Never, live(&[])], [
		followed(["1"], None),
		Reply::Never,
		followed(["2"], None),
	]);
	let mut tab = Tab::loaded(&server);
	tab.phone.pull();
	tab.update_store(FollowingStore::signed_out);
	assert_eq!(tab.phone.texts(), OFFER);
	tab.sign_in();
	assert!(!tab.phone.has_label("Refreshing"));
}

#[test]
fn a_session_that_ends_in_the_client_signs_the_user_out() {
	let server = serve([Reply::Never], [Reply::Never]);
	let mut tab = Tab::signed_in(&server);
	server.received();
	tab.client.sign_out();
	tab.wait_for_text(OFFER[0]);
	assert_eq!(tab.phone.texts(), OFFER);
}
