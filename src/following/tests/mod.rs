use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant, SystemTime};
use std::{iter, thread};

use gpui::prelude::*;
use gpui::{App, Entity, WindowAppearance};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::store::Shown;
use super::{FollowingScreen, FollowingStore};
use crate::api::test_server::{Reply, Server};
use crate::api::{Session, TwitchClient, User};
use crate::browse::tests as browse;
use crate::settings::{Preferences, PreferencesStore};
use crate::ui::StreamSort;
use crate::ui::tests::screen::{Screen, View};

/// What the tab of a user who is signed out shows while the live channels load.
const OFFER: [&str; 5] = [
	"Welcome to Iris",
	"Log in with Twitch to see the channels you follow.",
	"Log in with Twitch",
	"Recommended For You",
	"Live",
];
const NOT_LOADED: &str = "Couldn't load the channels you follow.";
const NO_MORE_LOADED: &str = "Couldn't load more of the channels you follow.";

/// The Following tab on a phone that has room for all of it, whose client sends its requests to a
/// [`Server`].
struct Tab {
	screen: Screen,
	client: TwitchClient,
	store: Entity<FollowingStore>,
	preferences: Entity<PreferencesStore>,
	/// What the tab asked the app to open.
	opened: Rc<RefCell<Vec<String>>>,
}

impl Tab {
	fn signed_out(server: &Server) -> Self {
		Self::of(server, None, Preferences::default())
	}

	/// The tab of [`me`], who the client is signed in as.
	fn signed_in(server: &Server) -> Self {
		Self::of(server, Some(me()), Preferences::default())
	}

	/// The tab of a user who follows somebody, with their channels.
	fn loaded(server: &Server) -> Self {
		let mut tab = Self::signed_in(server);
		let store = tab.store.clone();
		tab.screen
			.until(|screen| (screen.app).update(|cx| store.read(cx).shown().has_loaded()));
		tab.sync();
		tab
	}

	/// The tab of `account`, or of nobody, on a phone that has `kept` the user's preferences.
	fn of(server: &Server, account: Option<User>, kept: Preferences) -> Self {
		let client = TwitchClient::with_endpoint(&server.endpoint).unwrap();
		if account.is_some() {
			sign_in(&client);
		}
		let opened = Rc::<RefCell<Vec<String>>>::default();
		let (mut store, mut preferences) = (None, None);
		let log = |what: &'static str| {
			let opened = Rc::clone(&opened);
			move |login: &str| opened.borrow_mut().push(format!("{what} {login}"))
		};
		let (login, offer) = (log("login"), log("offer"));
		let (player, channel, category) = (log("player"), log("channel"), log("category"));
		let screen = Screen::with_state(
			WindowAppearance::Dark,
			|cx| {
				let kept = cx.new(|cx| {
					let mut preferences = PreferencesStore::default();
					preferences.update(|changed| *changed = kept, cx);
					preferences
				});
				let kept = preferences.insert(kept).clone();
				let store = store
					.insert(cx.new(|cx| FollowingStore::new(client.clone(), account, kept, cx)));
				cx.new(|cx| {
					FollowingScreen::new(store, cx)
						.on_open_login(move |_, _| login(""))
						.on_open_login_offer(move |_, _| offer(""))
						.on_open_live_player(move |live, _, _| player(&live.login))
						.on_open_channel(move |login, _, _| channel(login))
						.on_open_category(move |live, _, _| category(&live.category_id))
				})
			},
			|tab, _, _| tab.clone(),
		);
		let mut tab = Self {
			screen,
			client,
			store: store.unwrap(),
			preferences: preferences.unwrap(),
			opened,
		};
		tab.sync();
		tab
	}

	/// Shows what the app has sent, with every row of the list.
	fn sync(&mut self) {
		self.screen.sync();
		self.screen.fill_lists();
	}

	fn sign_in(&mut self) {
		sign_in(&self.client);
		self.update_store(|store, cx| store.set_account(Some(me()), cx));
	}

	fn sign_out(&mut self) {
		self.update_store(|store, cx| store.set_account(None, cx));
	}

	/// Has Android resume the app's Activity, as the user comes back to it, or pause it if not
	/// `resumed`.
	fn resume(&mut self, resumed: bool) {
		self.screen.app.activity_resumed(resumed);
		self.sync();
	}

	/// The address of the one picture whose address starts with `start`.
	fn picture(&self, start: &str) -> String {
		let picture = self.screen.only(|view| view.image.starts_with(start));
		self.screen.view(picture).image.clone()
	}

	fn update_store(
		&mut self, update: impl FnOnce(&mut FollowingStore, &mut Context<FollowingStore>),
	) {
		let store = self.store.clone();
		self.screen
			.app
			.update(|cx: &mut App| store.update(cx, update));
		self.sync();
	}

	/// Shows or hides the followed channels that are not live.
	fn fold_offline(&mut self) {
		self.screen.tap("Offline");
		self.sync();
	}

	/// Runs the app until `shown` holds for what the tab shows.
	fn wait_for(&mut self, shown: impl Fn(&Screen) -> bool) {
		self.screen.until(|screen| {
			screen.fill_lists();
			shown(screen)
		});
	}

	fn wait_for_text(&mut self, text: &str) {
		self.wait_for(|screen| screen.says(text));
	}

	/// The ids of the live channels of Twitch that the store has.
	fn live_channels(&mut self) -> Vec<String> {
		let store = self.store.clone();
		self.screen.app.update(|cx| {
			let Shown::LiveChannels(Some(channels)) = store.read(cx).shown() else {
				panic!("the live channels have loaded");
			};
			let channels = channels.items.iter();
			channels.map(|channel| channel.id.to_string()).collect()
		})
	}

	/// The ids of the channels that the store has as not live.
	fn offline(&mut self) -> Vec<String> {
		let store = self.store.clone();
		self.screen.app.update(|cx| {
			let Shown::Following {
				feed: Some(feed), ..
			} = store.read(cx).shown()
			else {
				panic!("the channels that the user follows have loaded");
			};
			let channels = feed.offline.items.iter();
			channels.map(|channel| channel.user.id.clone()).collect()
		})
	}
}

fn sign_in(client: &TwitchClient) {
	let load_integrity = Arc::new(|| Box::pin(async { None }) as _);
	client.sign_in(Session::new("token", None, load_integrity).unwrap());
}

/// The user who signs in.
fn me() -> User {
	User {
		id: "me".to_owned(),
		login: "me".to_owned(),
		display_name: "Me".to_owned(),
		is_partner: false,
		profile_image_url: Some("https://images.test/me.png".to_owned()),
	}
}

/// A server that gives each list of the followed channels its replies in order, and keeps the
/// live channels of Twitch loading.
fn serve<L, F>(live: L, followed: F) -> Server
where
	L: IntoIterator<Item = Reply, IntoIter: Send + 'static>,
	F: IntoIterator<Item = Reply, IntoIter: Send + 'static>,
{
	serve_all(iter::repeat_with(|| Reply::Never), live, followed)
}

/// A server that gives each list its replies in order: the `top` live channels of Twitch, and the
/// `live` and other channels that the user follows.
fn serve_all<T, L, F>(top: T, live: L, followed: F) -> Server
where
	T: IntoIterator<Item = Reply, IntoIter: Send + 'static>,
	L: IntoIterator<Item = Reply, IntoIter: Send + 'static>,
	F: IntoIterator<Item = Reply, IntoIter: Send + 'static>,
{
	let mut top = top.into_iter();
	let (mut live, mut followed) = (live.into_iter(), followed.into_iter());
	Server::start(move |request| {
		let reply = match request.body["operationName"].as_str() {
			Some("TopStreams") => top.next(),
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

/// A page of the live channels of Twitch, those of `names`.
fn top<S: AsRef<str>>(names: impl IntoIterator<Item = S>, has_next_page: bool) -> Reply {
	let names: Vec<S> = names.into_iter().collect();
	watched(names.iter().map(|name| (name.as_ref(), 1)), has_next_page)
}

/// A page of the live channels of Twitch, each with how many watch it.
fn watched<'a>(channels: impl IntoIterator<Item = (&'a str, u32)>, has_next_page: bool) -> Reply {
	let streams = channels.into_iter();
	let streams = streams.map(|(name, viewers)| browse::stream(name, viewers));
	let streams = streams.collect::<Vec<_>>();
	Reply::data(&json!({"streams": browse::page(&streams, has_next_page)}))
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

/// The channels `ids`, live for two hours and five minutes, each watched by 1,234 times its id.
pub fn live(ids: &[&str]) -> Reply {
	let started = SystemTime::now() - Duration::from_secs(2 * 60 * 60 + 5 * 60 + 20);
	let edges = ids.iter().map(|id| {
		let mut broadcaster = user(id);
		broadcaster["broadcastSettings"] = json!({"title": format!("Title{id}")});
		json!({"cursor": id, "node": {"stream": {
			"id": format!("stream{id}"),
			"createdAt": Timestamp::try_from(started).unwrap(),
			"viewersCount": 1_234 * id.parse::<u32>().unwrap(),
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
pub fn followed<S: AsRef<str>>(ids: impl IntoIterator<Item = S>, next: Option<&str>) -> Reply {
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
fn a_signed_out_user_sees_the_live_channels_under_an_offer_to_log_in() {
	let (release, first) = held(top(["Ann"], false));
	let server = serve_all(first, [], []);
	let mut tab = Tab::signed_out(&server);
	assert_eq!(tab.screen.texts(), OFFER);
	assert!(tab.screen.has_label("Loading"));
	let first = server.received();
	assert_eq!(first.body["variables"]["options"]["sort"], "RELEVANCE");
	assert_eq!(first.header("authorization"), None);

	release.send(()).unwrap();
	tab.wait_for_text("Ann plays");
	assert_eq!(tab.screen.texts(), [
		"Welcome to Iris",
		"Log in with Twitch to see the channels you follow.",
		"Log in with Twitch",
		"Recommended For You",
		"1",
		"A",
		"Ann",
		"Ann plays",
		"Chess",
		"Live",
	]);
	for text in [
		"Log in with Twitch",
		"Account",
		"Ann, 1 viewers",
		"Ann",
		"Chess",
	] {
		tab.screen.tap(text);
	}
	assert_eq!(
		tab.screen.taps("Ann plays"),
		None,
		"the title opens nothing"
	);
	assert_eq!(*tab.opened.borrow(), [
		"login ",
		"offer ",
		"player ann",
		"channel ann",
		"category chess",
	]);
}

#[test]
fn the_live_channels_load_again_in_the_order_chosen() {
	let server = serve_all([top(["Ann"], false), top(["Bob"], false)], [], []);
	let mut tab = Tab::signed_out(&server);
	tab.wait_for_text("Ann plays");
	server.received();

	tab.screen.tap("Recommended For You");
	tab.screen.tap("Viewers: High to Low");
	let sorted = server.received();
	assert_eq!(sorted.body["variables"]["options"]["sort"], "VIEWER_COUNT");
	tab.wait_for_text("Bob plays");
	assert!(!tab.screen.says("Ann plays"));
}

#[test]
fn the_live_channels_load_in_the_order_last_chosen_once_the_app_starts_again() {
	let server = serve_all([top(["Ann"], false), top(["Bob"], false)], [], []);
	let mut tab = Tab::signed_out(&server);
	tab.wait_for_text("Ann plays");
	tab.screen.tap("Recommended For You");
	tab.screen.tap("Recently Started");
	tab.wait_for_text("Bob plays");
	let preferences = tab.preferences.clone();
	let kept = (tab.screen.app).update(|cx| preferences.read(cx).preferences().clone());
	assert_eq!(kept.following_sort, StreamSort::RecentlyStarted);

	let server = serve_all([top(["Ann"], false)], [], []);
	let tab = Tab::of(&server, None, kept);
	assert!(tab.screen.says("Recently Started"));
	let first = server.received();
	assert_eq!(first.body["variables"]["options"]["sort"], "RECENT");
}

#[test]
fn the_live_channels_keep_the_order_chosen_where_twitch_lags_behind_it() {
	let pages = [
		top(["Cat"], false),
		watched([("Eve", 7), ("Bob", 9)], true),
		watched([("Ann", 5), ("Dan", 12)], false),
	];
	let server = serve_all(pages, [], []);
	let mut tab = Tab::signed_out(&server);
	tab.wait_for_text("Cat plays");
	tab.screen.tap("Recommended For You");
	tab.screen.tap("Viewers: High to Low");
	tab.wait_for_text("Dan plays");
	assert_eq!(tab.live_channels(), ["dan", "bob", "eve", "ann"]);
}

#[test]
fn more_live_channels_load_near_the_end_without_repetitions() {
	let names = |range: Range<u32>| range.map(|number| format!("Ann{number}"));
	let ids = |range: Range<u32>| names(range).map(|name| name.to_lowercase());
	let pages = [top(names(0..8), true), top(names(4..30), false)];
	let server = serve_all(pages, [], []);
	let mut tab = Tab::signed_out(&server);
	tab.wait_for_text("Ann29 plays");
	assert!(server.received().body["variables"]["after"].is_null());
	assert_eq!(server.received().body["variables"]["after"], "ann3");
	assert_eq!(tab.live_channels(), ids(0..30).collect::<Vec<_>>());
	assert!(!tab.screen.has_label("Loading"));
	assert_eq!(server.unseen(), 0, "there are no more");
}

#[test]
fn placeholders_show_until_the_channels_load() {
	let server = serve([Reply::Never], [Reply::Never]);
	let tab = Tab::signed_in(&server);
	assert_eq!(tab.screen.texts(), ["Following"]);
	assert!(tab.screen.has_label("Loading"));
	assert!(tab.screen.has_label("Your channel"));
}

#[test]
fn live_channels_come_before_the_others_and_each_opens_its_screen() {
	let server = serve([live(&["2"])], [followed(["1", "2", "3"], None)]);
	let mut tab = Tab::loaded(&server);
	tab.fold_offline();
	assert_eq!(tab.screen.texts(), [
		"Recommended For You",
		"2.5K",
		"Name2",
		"Title2",
		"Chess",
		"2h 5m",
		"Offline",
		"2",
		"Name1",
		"login1",
		"Name3",
		"login3",
		"Following",
	]);
	let stream = |view: &View| {
		view.image
			.starts_with("https://images.test/2-320x180.jpg?t=")
	};
	assert_eq!(tab.screen.all(stream).len(), 1, "the stream's picture");
	for image in ["2.png", "1.png", "3.png"] {
		let image = format!("https://images.test/{image}");
		assert_eq!(
			tab.screen.all(|view| view.image == image).len(),
			1,
			"{image}"
		);
	}

	for text in [
		"Name2, 2468 viewers",
		"Name2",
		"Chess",
		"Name1",
		"login3",
		"Your channel",
	] {
		tab.screen.tap(text);
	}
	assert_eq!(tab.screen.taps("Title2"), None, "the title opens nothing");
	assert_eq!(*tab.opened.borrow(), [
		"player login2",
		"channel login2",
		"category 9",
		"channel login1",
		"channel login3",
		"channel me",
	]);

	tab.screen.long_press("Title2");
	assert_eq!(tab.screen.all(|view| view.text == "Title2").len(), 2);
}

#[test]
fn the_offline_channels_show_once_they_are_unfolded() {
	let pages = [followed(["1", "2", "3"], Some("a")), followed(["4"], None)];
	let server = serve([live(&["1"])], pages);
	let mut tab = Tab::loaded(&server);
	assert!(tab.screen.says("2+"));
	assert!(!tab.screen.says("Name2"));
	server.received();
	server.received();
	assert_eq!(server.unseen(), 0, "the folded channels wait");

	tab.fold_offline();
	tab.wait_for_text("Name4");
	assert!(tab.screen.says("3"));
	tab.fold_offline();
	assert!(!tab.screen.says("Name2"));
	assert!(tab.screen.says("Offline"));
}

#[test]
fn the_live_channels_that_the_user_follows_are_sorted_without_loading_again() {
	let server = serve([live(&["1", "2"])], [followed([""; 0], None)]);
	let mut tab = Tab::loaded(&server);
	let titles = |tab: &Tab| -> Vec<String> {
		let texts = tab.screen.texts().into_iter();
		let titles = texts.filter(|text| text.starts_with("Title"));
		titles.map(str::to_owned).collect()
	};
	assert_eq!(titles(&tab), ["Title1", "Title2"]);

	tab.screen.tap("Recommended For You");
	tab.screen.tap("Viewers: High to Low");
	assert_eq!(titles(&tab), ["Title2", "Title1"]);
	server.received();
	server.received();
	assert_eq!(server.unseen(), 0);
}

#[test]
fn a_user_who_follows_nobody_is_told_so() {
	let server = serve([live(&[])], [followed([""; 0], None)]);
	let mut tab = Tab::signed_in(&server);
	tab.wait_for(|screen| !screen.has_label("Loading"));
	assert_eq!(tab.screen.texts(), [
		"You don't follow any channels yet.",
		"Following"
	]);
}

#[test]
fn the_offline_channels_show_while_nobody_is_live() {
	let server = serve([live(&[])], [followed(["1"], None)]);
	let mut tab = Tab::loaded(&server);
	tab.fold_offline();
	assert_eq!(tab.screen.texts(), [
		"None of the channels you follow are live.",
		"Offline",
		"1",
		"Name1",
		"login1",
		"Following",
	]);
}

#[test]
fn channels_that_are_all_live_have_no_offline_section() {
	let server = serve([live(&["1"])], [followed(["1"], None)]);
	let tab = Tab::loaded(&server);
	assert!(!tab.screen.says("Offline"));
}

#[test]
fn more_channels_load_near_the_end_of_the_list_without_repetitions() {
	let pages = [
		followed(numbers(1..41), Some("next")),
		followed(["40", "2", "41", "41"], None),
	];
	let server = serve([live(&["2"])], pages);
	let mut tab = Tab::loaded(&server);
	tab.fold_offline();
	let first_page: Vec<String> = (numbers(1..41).into_iter())
		.filter(|id| id != "2")
		.collect();
	assert_eq!(tab.offline(), first_page);
	for _ in 0..2 {
		assert!(server.received().body["variables"]["after"].is_null());
	}

	tab.screen.scroll(5..15);
	assert_eq!(server.unseen(), 0, "the end is far");
	tab.screen.scroll(25..35);
	assert_eq!(server.received().body["variables"]["after"], "next");
	tab.wait_for(|screen| !screen.has_label("Loading"));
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
	tab.fold_offline();
	tab.wait_for_text("Name2");
	assert_eq!(tab.offline(), ["1", "2"]);
	assert!(!tab.screen.has_label("Loading"));
}

#[test]
fn a_page_that_does_not_load_can_be_asked_for_again() {
	let (release, next) = held(followed(["2"], None));
	let pages = [followed(["1"], Some("a")), Reply::Status(503)];
	let server = serve([live(&[])], pages.into_iter().chain(next));
	let mut tab = Tab::loaded(&server);
	tab.fold_offline();
	tab.wait_for_text(NO_MORE_LOADED);
	assert!(tab.screen.says("Name1"));

	tab.screen.tap("Try again");
	assert!(tab.screen.has_label("Loading"));
	release.send(()).unwrap();
	tab.wait_for_text("Name2");
	assert!(!tab.screen.says(NO_MORE_LOADED));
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
	tab.fold_offline();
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
	tab.fold_offline();

	tab.screen.pull();
	assert!(tab.screen.refreshes());
	assert!(!tab.screen.has_label("Loading"));
	assert!(tab.screen.says("Name1"));

	release.send(()).unwrap();
	tab.wait_for_text("Title1");
	assert_eq!(tab.offline(), ["2"]);
	assert!(tab.screen.says("Name2"), "the channels stay unfolded");
	assert!(!tab.screen.has_label("Loading"));
}

#[test]
fn channels_that_do_not_load_can_be_asked_for_again() {
	let (release, again) = held(followed(["1"], None));
	let followed = iter::once(Reply::Status(503)).chain(again);
	let server = serve([live(&[]), live(&[])], followed);
	let mut tab = Tab::signed_in(&server);
	tab.wait_for_text(NOT_LOADED);
	assert_eq!(tab.screen.texts(), [NOT_LOADED, "Try again", "Following"]);

	tab.screen.tap("Try again");
	assert!(tab.screen.has_label("Loading"));
	release.send(()).unwrap();
	tab.wait_for_text("Offline");
	assert!(!tab.screen.says(NOT_LOADED));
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
	tab.fold_offline();
	tab.screen.pull();
	tab.wait_for_text(NOT_LOADED);
	assert!(tab.screen.says("Name1"));
	assert!(!tab.screen.has_label("Loading"));

	tab.screen.tap("Try again");
	assert!(tab.screen.has_label("Loading"));
	release.send(()).unwrap();
	tab.wait_for_text("Name2");
	assert_eq!(tab.offline(), ["2"]);
}

#[test]
fn signing_out_cancels_the_first_load() {
	let server = serve([Reply::Never], [Reply::Never]);
	let mut tab = Tab::signed_in(&server);
	server.received();
	tab.sign_out();
	server.aborted();
	assert_eq!(tab.screen.texts(), OFFER);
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
	tab.fold_offline();
	for _ in 0..3 {
		server.received();
	}
	tab.sign_out();
	server.aborted();
	assert_eq!(tab.screen.texts(), OFFER);

	tab.sign_in();
	assert!(!tab.screen.says("Name1"));
	tab.wait_for_text("Offline");
	assert!(
		!tab.screen.says("Name2"),
		"the channels of the next user start folded"
	);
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
		tab.fold_offline();
		tab.screen.scroll(20..30);
		assert_eq!(tab.screen.view(tab.screen.list()).first_row, 20);

		if signs_out_first {
			tab.sign_out();
		}
		tab.sign_in();
		tab.wait_for_text("Offline");
		assert_eq!(
			tab.screen.view(tab.screen.list()).first_row,
			0,
			"signs out first: {signs_out_first}"
		);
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
	tab.screen.pull();
	tab.sign_out();
	assert_eq!(tab.screen.texts(), OFFER);
	tab.sign_in();
	assert!(!tab.screen.refreshes());
}

#[test]
fn a_session_that_ends_in_the_client_signs_the_user_out() {
	let server = serve([Reply::Never], [Reply::Never]);
	let mut tab = Tab::signed_in(&server);
	server.received();
	tab.client.sign_out();
	tab.wait_for_text(OFFER[0]);
	assert_eq!(tab.screen.texts(), OFFER);
}

/// Longer than the channels stay fresh in tests.
const STALE: Duration = Duration::from_secs(1);

#[test]
fn the_channels_load_again_quietly_while_the_app_is_in_sight() {
	let lives = iter::once(live(&["1"])).chain(iter::repeat_with(|| live(&["1", "2"])));
	let server = serve(lives, iter::repeat_with(|| followed(["3"], None)));
	let mut tab = Tab::loaded(&server);
	let thumbnail = "https://images.test/1-320x180.jpg?t=";
	let first = tab.picture(thumbnail);
	thread::sleep(STALE);
	tab.screen.app.run_until_parked();
	assert_eq!(server.unseen(), 2, "nothing loads again in the background");

	tab.resume(true);
	tab.wait_for(|screen| {
		assert!(!screen.has_label("Loading"), "{:?}", screen.texts());
		screen.says("Title2")
	});
	assert!(tab.screen.says("2h 5m"));
	assert_ne!(
		tab.picture(thumbnail),
		first,
		"the stream's picture loads afresh"
	);

	tab.resume(false);
	thread::sleep(Duration::from_millis(200));
	tab.screen.app.run_until_parked();
	server.unseen();
	thread::sleep(STALE);
	tab.screen.app.run_until_parked();
	assert_eq!(server.unseen(), 0, "nothing loads while the app is paused");

	tab.resume(true);
	let asked = server.received();
	assert_eq!(asked.body["operationName"], "FollowedLiveUsers");
}

#[test]
fn a_quiet_load_that_fails_leaves_the_channels_as_they_are() {
	let lives = iter::once(live(&["1"])).chain(iter::repeat_with(|| Reply::Status(503)));
	let server = serve(lives, iter::repeat_with(|| followed(["3"], None)));
	let mut tab = Tab::loaded(&server);
	tab.fold_offline();
	let shown: Vec<String> = tab.screen.texts().into_iter().map(str::to_owned).collect();
	assert!(shown.iter().any(|text| text == "Title1"), "{shown:?}");

	server.unseen();
	tab.resume(true);
	let resumed = Instant::now();
	tab.wait_for(|screen| {
		assert_eq!(screen.texts(), shown);
		resumed.elapsed() > 3 * STALE
	});
	assert!(server.unseen() >= 4, "the channels were loaded again");
}

#[test]
fn a_quiet_load_keeps_the_pages_after_the_first() {
	let names = |range: Range<u32>| range.map(|number| format!("Ann{number}"));
	let first = [top(names(0..8), true), top(names(8..30), false)];
	let again = iter::repeat_with(move || {
		let names = iter::once("Bob".to_owned()).chain(names(0..8));
		top(names, true)
	});
	let server = serve_all(first.into_iter().chain(again), [], []);
	let mut tab = Tab::signed_out(&server);
	tab.wait_for_text("Ann29 plays");

	tab.resume(true);
	tab.wait_for_text("Bob plays");
	let ids = names(0..30).map(|name| name.to_lowercase());
	let ids: Vec<String> = iter::once("bob".to_owned()).chain(ids).collect();
	assert_eq!(tab.live_channels(), ids);
}

#[test]
fn a_quiet_load_keeps_the_pages_after_the_first_in_the_order_chosen() {
	let first = [
		watched([("Ann", 5), ("Bob", 1)], true),
		watched([("Cat", 9)], false),
	];
	let again = iter::repeat_with(|| watched([("Ann", 5), ("Dan", 3)], true));
	let server = serve_all(first.into_iter().chain(again), [], []);
	let kept = Preferences {
		following_sort: StreamSort::ViewersHighToLow,
		..Preferences::default()
	};
	let mut tab = Tab::of(&server, None, kept);
	tab.wait_for_text("Cat plays");

	tab.resume(true);
	tab.wait_for_text("Dan plays");
	assert_eq!(tab.live_channels(), ["cat", "ann", "dan"]);
}

#[test]
fn a_followed_channel_that_goes_offline_is_not_lost_between_the_pages_kept() {
	let mut lives = iter::once(live(&["1"])).chain(iter::repeat_with(|| live(&[])));
	let server = Server::start(move |request| {
		let variables = &request.body["variables"];
		match request.body["operationName"].as_str() {
			Some("FollowedLiveUsers") => lives.next().unwrap(),
			_ if variables["after"] == "a" => followed(["1", "4"], None),
			_ => followed(["2", "3"], Some("a")),
		}
	});
	let mut tab = Tab::loaded(&server);
	tab.fold_offline();
	tab.wait_for_text("Name4");
	assert_eq!(tab.offline(), ["2", "3", "4"]);

	tab.resume(true);
	tab.wait_for(|screen| !screen.says("Title1") && screen.says("Name1"));
	assert_eq!(tab.offline(), ["2", "3", "1", "4"]);
}
