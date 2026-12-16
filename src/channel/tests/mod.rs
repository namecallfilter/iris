#[expect(
	dead_code,
	clippy::duplicate_mod,
	reason = "the tests of the API client have it, and use more of it"
)]
#[path = "../../api/client/tests/server.rs"]
mod server;
#[expect(
	dead_code,
	clippy::duplicate_mod,
	reason = "the tests of the widgets have it, and use more of it"
)]
#[path = "../../ui/tests/screen.rs"]
mod view;

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use gpui::native::{DragEnded, NodeId};
use gpui::prelude::*;
use gpui::{Entity, WindowAppearance, div};
use gpui_native_wire::{NodeKind, PropId};
use serde_json::{Value, json};

use self::server::{Reply, Request, Server};
use self::view::Screen;
use super::ChannelScreen;
use crate::api::{Session, TwitchClient};

const FOLLOW: &str = "Follow";
const FOLLOWING: &str = "Following";
const SIGN_IN: &str = "Sign in to follow";

/// A channel as Twitch describes it, which a test changes to what it is about.
fn channel(login: &str, videos: &[&str]) -> Value {
	json!({
		"id": format!("id-{login}"),
		"login": login,
		"displayName": login.to_uppercase(),
		"isPartner": true,
		"profileImageURL": null,
		"description": "Cooks with fire",
		"broadcastSettings": {"title": "Dinner"},
		"followers": {"totalCount": 12_345},
		"stream": null,
		"videos": page(videos, None),
	})
}

fn page(videos: &[&str], next: Option<&str>) -> Value {
	let edges = videos.iter().map(|id| {
		let video = json!({
			"id": id,
			"title": format!("Video {id}"),
			"game": {"id": "9", "displayName": "Food"},
			"lengthSeconds": 3_723,
			"previewThumbnailURL": "https://images.test/video.jpg",
			"publishedAt": "2020-01-01T00:00:00Z",
			"createdAt": null,
			"viewCount": 2_000,
		});
		json!({"cursor": next, "node": video})
	});
	json!({"edges": edges.collect::<Vec<_>>(), "pageInfo": {"hasNextPage": next.is_some()}})
}

fn live(mut channel: Value) -> Value {
	let broadcaster = json!({
		"id": channel["id"],
		"login": channel["login"],
		"displayName": channel["displayName"],
		"isPartner": true,
		"profileImageURL": null,
		"broadcastSettings": {"title": "Grilling now"},
	});
	channel["stream"] = json!({
		"id": "stream",
		"createdAt": "2026-01-01T00:00:00Z",
		"viewersCount": 7_000,
		"previewImageURL": null,
		"freeformTags": [],
		"game": {"id": "9", "displayName": "Food"},
		"broadcaster": broadcaster,
	});
	channel
}

fn details(channel: &Value) -> Reply {
	Reply::data(&json!({"user": channel}))
}

fn follow_answer(error: &Value) -> Reply {
	let follow = error
		.is_null()
		.then(|| json!({"followedAt": "2026-01-01T00:00:00Z"}));
	Reply::data(&json!({"followUser": {"follow": follow, "error": error}}))
}

/// What the user is to a channel.
#[derive(PartialEq)]
enum Fan {
	No,
	Follower,
	Subscriber,
}

/// The answer to what the user is to a channel, if `request` asks for that.
fn standing(request: &Request, fan: &Fan) -> Option<Reply> {
	let own = match operation(request) {
		"ChannelSubscription" => {
			let benefit = (*fan == Fan::Subscriber).then(|| json!({"id": "1"}));
			json!({"subscriptionBenefit": benefit})
		}
		"ChatAccess" => json!({
			"follower": (*fan != Fan::No).then(|| json!({"followedAt": null})),
			"isModerator": false,
			"isVIP": false,
			"chatRestrictedReasons": null,
			"lastRecentChatMessageAt": null,
			"banStatus": null,
		}),
		_ => return None,
	};
	Some(Reply::data(&json!({"user": {
		"id": "1",
		"displayName": "Ann",
		"chatSettings": {"rules": []},
		"self": own,
	}})))
}

fn operation(request: &Request) -> &str {
	request.body["operationName"].as_str().unwrap()
}

fn cursor(request: &Request) -> Option<&str> {
	request.body["variables"]["videosAfter"].as_str()
}

/// The page of a channel in a window, and what it told the app to open.
struct Page {
	screen: Screen,
	twitch: TwitchClient,
	shown: Entity<Option<Entity<ChannelScreen>>>,
	opened: Rc<RefCell<Vec<String>>>,
}

impl Page {
	fn signed_out(server: &Server) -> Self {
		Self::open(TwitchClient::with_endpoint(&server.endpoint).unwrap())
	}

	fn signed_in(server: &Server) -> Self {
		let twitch = TwitchClient::with_endpoint(&server.endpoint).unwrap();
		sign_in(&twitch);
		Self::open(twitch)
	}

	fn open(twitch: TwitchClient) -> Self {
		let opened = Rc::new(RefCell::new(Vec::new()));
		let open = |what: String| {
			let opened = Rc::clone(&opened);
			move || opened.borrow_mut().push(what.clone())
		};
		let (back, login) = (open("back".into()), open("login".into()));
		let (streams, videos) = (Rc::clone(&opened), Rc::clone(&opened));
		let client = twitch.clone();
		let shown = Rc::new(RefCell::new(None));
		let screen = Screen::with_state(
			WindowAppearance::Dark,
			{
				let shown = Rc::clone(&shown);
				move |cx| {
					let channel = cx.new(|cx| {
						ChannelScreen::new(client, "ann", cx)
							.on_back(move |_, _| back())
							.on_open_login(move |_, _| login())
							.on_open_live_player(move |channel, _, _| {
								streams.borrow_mut().push(format!("live {}", channel.login));
							})
							.on_open_vod_player(move |user, video, _, _| {
								videos
									.borrow_mut()
									.push(format!("{} of {}", video.id, user.login));
							})
					});
					let entity = cx.new(|_| Some(channel));
					shown.replace(Some(entity.clone()));
					entity
				}
			},
			|shown, _, cx| div().size_full().children(shown.read(cx).clone()),
		);
		let mut page = Self {
			screen,
			twitch,
			shown: shown.take().unwrap(),
			opened,
		};
		// The host asks for the rows that it has room for.
		page.ask_for(1, 0..2);
		page
	}

	/// Runs the app until what it shows `is_so`.
	fn until(&mut self, is_so: impl Fn(&Screen) -> bool) {
		let started = Instant::now();
		loop {
			self.screen.app.run_until_parked();
			self.screen.sync();
			if is_so(&self.screen) {
				return;
			}
			assert!(
				started.elapsed() < Duration::from_secs(10),
				"the page still shows {:?}",
				self.screen.texts()
			);
			thread::sleep(Duration::from_millis(1));
		}
	}

	fn until_says(&mut self, text: &str) {
		self.until(|screen| screen.texts().contains(&text));
	}

	/// Runs the app until it has sent `count` requests that the test has not looked at.
	fn until_asked(&mut self, server: &Server, count: usize) {
		let asked = Cell::new(0);
		self.until(|_| {
			asked.set(asked.get() + server.unseen());
			asked.get() == count
		});
	}

	fn says(&self, text: &str) -> bool {
		self.screen.texts().contains(&text)
	}

	/// The titles of the videos that are listed.
	fn videos(&self) -> Vec<&str> {
		let mut texts = self.screen.texts();
		texts.retain(|text| text.starts_with("Video "));
		texts
	}

	/// Has the host ask for `rows` of the list, whose rows have changed `version - 1` times.
	fn ask_for(&mut self, version: u32, rows: Range<u32>) {
		let list = self.list();
		self.screen.app.list_range(list, version, rows);
		self.screen.sync();
	}

	/// Scrolls the list, whose rows have changed `version - 1` times, to its `rows`.
	fn scroll(&mut self, version: u32, rows: Range<u32>) {
		self.ask_for(version, rows.clone());
		let list = self.list();
		self.screen.app.list_scroll(list, version, rows, 0.);
		self.screen.sync();
	}

	fn list(&self) -> NodeId {
		self.screen.only(|view| view.kind == Some(NodeKind::List))
	}

	/// Pulls the list all the way down.
	fn pull(&mut self) {
		let area = self.screen.only(|view| view.drags.is_some());
		let value = self.screen.view(area).drags.unwrap();
		let ended = DragEnded::Settled {
			snap: None,
			number: 1.,
		};
		self.screen.app.drag_ended(value, ended);
		self.screen.sync();
	}

	/// Has the page load again, as the app does once the user has signed in or out.
	fn refresh(&mut self) {
		let shown = self.shown.clone();
		self.screen.app.update(|cx| {
			let channel = shown.read(cx).clone().unwrap();
			channel.update(cx, ChannelScreen::refresh).detach();
		});
		self.screen.sync();
	}

	fn buttons(&self) -> usize {
		self.screen.all(|view| view.is(PropId::Clickable)).len()
	}
}

fn sign_in(twitch: &TwitchClient) {
	let no_grant = Arc::new(|| Box::pin(async { None }) as _);
	twitch.sign_in(Session::new("token", None, no_grant).unwrap());
}

fn refreshes(screen: &Screen) -> bool {
	screen.has(|view| view.label == "Refreshing")
}

#[test]
fn a_live_channel_opens_its_stream_and_its_videos() {
	let server = Server::start(|request| {
		standing(request, &Fan::Subscriber)
			.unwrap_or_else(|| details(&live(channel("ann", &["v1", "v2"]))))
	});
	let mut page = Page::signed_in(&server);
	page.until(|screen| screen.texts().contains(&"ANN") && screen.texts().contains(&FOLLOWING));

	for text in [
		"Live now",
		"Cooks with fire",
		"12.3K followers",
		"Subscribed",
		"Grilling now",
		"7K",
		"Past broadcasts",
		"1:02:03",
		"2K views",
	] {
		assert!(page.says(text), "{text:?} in {:?}", page.screen.texts());
	}
	assert!(page.screen.has(|view| view.label == "Verified"));
	assert!(!page.says("Dinner"), "the title is the stream's");
	assert_eq!(page.videos(), ["Video v1", "Video v2"]);
	let age = page.screen.texts();
	assert!(age.iter().any(|text| text.ends_with("years ago · Food")));

	page.screen.tap("Grilling now");
	page.screen.tap("Video v2");
	page.screen.tap("Back");
	assert_eq!(*page.opened.borrow(), ["live ann", "v2 of ann", "back"]);
}

#[test]
fn an_offline_channel_has_no_stream_to_open() {
	let server = Server::start(|request| {
		standing(request, &Fan::No).unwrap_or_else(|| {
			let mut channel = channel("ann", &[]);
			channel["isPartner"] = json!(false);
			channel["description"] = json!(" ");
			details(&channel)
		})
	});
	let mut page = Page::signed_in(&server);
	page.until(|screen| screen.texts().contains(&"ANN") && screen.texts().contains(&FOLLOW));

	assert!(!page.screen.has(|view| view.label == "Verified"));
	let unspoken = (page.screen).all(|view| view.is(PropId::AccessibilityHidden));
	assert_eq!(
		unspoken.len(),
		1,
		"the picture has no more to say than the name"
	);
	assert_eq!(page.screen.texts(), [
		"A",
		"ANN",
		"Offline",
		"Dinner",
		"12.3K followers",
		"Not subscribed",
		FOLLOW,
		"Past broadcasts",
		"No past broadcasts.",
		"Channel",
	]);
}

#[test]
fn a_channel_shows_placeholders_while_it_loads() {
	let server = Server::script([Reply::Never]);
	let mut page = Page::signed_out(&server);
	server.received();
	page.until(|screen| screen.has(|view| view.label == "Loading"));
	assert_eq!(page.screen.texts(), ["Channel"]);
}

#[test]
fn a_user_who_is_signed_out_is_sent_to_sign_in_first() {
	let server = Server::start(|request| match operation(request) {
		"ChannelDetails" => details(&channel("ann", &["v1"])),
		_ => standing(request, &Fan::Subscriber).unwrap(),
	});
	let mut page = Page::signed_out(&server);
	page.until_says(SIGN_IN);
	assert!(!page.says("Subscribed") && !page.says("Not subscribed"));
	assert_eq!(operation(&server.received()), "ChannelDetails");
	assert_eq!(server.unseen(), 0, "nothing else can be asked for");

	page.screen.tap(SIGN_IN);
	assert_eq!(*page.opened.borrow(), ["login"]);

	sign_in(&page.twitch);
	page.refresh();
	assert!(!page.says(SIGN_IN), "they are signed in now");
	page.until_says(FOLLOWING);
	assert!(page.says("Subscribed"));
}

#[test]
fn what_one_user_is_to_the_channel_is_not_shown_to_the_next() {
	let mut viewer_requests = 0;
	let server = Server::start(move |request| {
		if operation(request) == "ChannelDetails" {
			return details(&channel("ann", &[]));
		}
		viewer_requests += 1;
		let fan = if viewer_requests <= 2 {
			Fan::Subscriber
		} else {
			Fan::No
		};
		standing(request, &fan).unwrap()
	});
	let mut page = Page::signed_in(&server);
	page.until_says(FOLLOWING);

	sign_in(&page.twitch);
	page.refresh();
	assert!(!page.says(FOLLOWING) && !page.says("Subscribed"));
	page.until_says(FOLLOW);
	assert!(page.says("Not subscribed"));
}

#[test]
fn a_channel_that_does_not_load_can_be_tried_again() {
	let replies = [Reply::Status(500), details(&channel("ann", &["v1"]))];
	let server = Server::script(replies);
	let mut page = Page::signed_out(&server);
	page.until_says("Could not load the channel. Twitch answered with an error.");
	assert!(!page.says("Past broadcasts"));

	page.screen.tap("Try again");
	page.until_says("ANN");
	assert!(!page.says("Try again"));
	assert_eq!(page.videos(), ["Video v1"]);
}

#[test]
fn a_channel_that_does_not_exist_is_said_not_to() {
	let server = Server::script([details(&json!(null))]);
	let mut page = Page::signed_out(&server);
	page.until_says("There is no channel ann.");
}

const FIRST_PAGE: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];

#[test]
fn videos_load_page_by_page_without_repetitions() {
	let server = Server::start(|request| {
		let mut channel = channel("ann", &[]);
		channel["videos"] = match cursor(request) {
			None => page(&FIRST_PAGE, Some("1")),
			Some("1") => page(&["h", "i", "i"], Some("2")),
			// A cursor that was used already would have the pages go round forever.
			Some("2") => page(&["j"], Some("1")),
			cursor => panic!("there is no page {cursor:?}"),
		};
		details(&channel)
	});
	let mut page = Page::signed_out(&server);
	page.until_says("Video a");
	assert_eq!(cursor(&server.received()), None);
	page.scroll(2, 0..3);
	assert_eq!(server.unseen(), 0, "the end is far");

	page.scroll(2, 3..10);
	page.until_says("Video j");
	assert_eq!(cursor(&server.received()), Some("1"));
	assert_eq!(cursor(&server.received()), Some("2"));

	page.scroll(4, 0..12);
	let ids: String = (page.videos().iter())
		.map(|title| title.trim_start_matches("Video "))
		.collect();
	assert_eq!(ids, "abcdefghij");
	assert_eq!(server.unseen(), 0);
}

#[test]
fn a_refresh_starts_again_from_the_first_page_of_videos() {
	let mut is_refreshed = false;
	let server = Server::start(move |request| {
		let mut channel = channel("ann", &[]);
		channel["videos"] = match cursor(request) {
			None => page(&FIRST_PAGE, Some("1")),
			Some("1") => page(&["i"], Some("2")),
			Some("2") => page(&["j"], Some("3")),
			Some(_) if is_refreshed => page(&["k"], None),
			Some(_) => {
				is_refreshed = true;
				return Reply::Never;
			}
		};
		details(&channel)
	});
	let mut page = Page::signed_out(&server);
	page.until_says("Video a");
	page.scroll(2, 3..10);
	page.until_asked(&server, 4);

	page.refresh();
	server.aborted();
	page.until_asked(&server, 4);
}

#[test]
fn a_page_of_videos_that_does_not_load_waits_for_the_user() {
	let mut attempts = 0;
	let server = Server::start(move |request| {
		let mut channel = channel("ann", &[]);
		channel["videos"] = page(&FIRST_PAGE, Some("1"));
		if cursor(request).is_some() {
			attempts += 1;
			if attempts == 1 {
				return Reply::error("service timeout");
			}
			channel["videos"] = page(&["i"], None);
		}
		details(&channel)
	});
	let mut page = Page::signed_out(&server);
	page.until_says("Video a");
	page.scroll(2, 3..10);
	page.until_says("Could not load more broadcasts. Twitch answered with an error.");
	assert!(page.says("Video h"), "the videos before it stay");

	page.scroll(2, 2..9);
	page.scroll(2, 3..10);
	assert!(page.says("Try again"));
	page.screen.tap("Try again");
	page.until_says("Video i");
	assert!(!page.says("Try again"));
	assert_eq!(server.unseen(), 3);
}

#[test]
fn a_follow_shows_at_once_and_stays_once_twitch_confirms_it() {
	let (confirm, confirmed) = mpsc::channel();
	let server = Server::start(move |request| match operation(request) {
		"ChannelDetails" => details(&channel("ann", &[])),
		"FollowUser" => {
			confirmed.recv().unwrap();
			follow_answer(&json!(null))
		}
		_ => standing(request, &Fan::No).unwrap(),
	});
	let mut page = Page::signed_in(&server);
	page.until_says(FOLLOW);
	let buttons = page.buttons();

	page.screen.tap(FOLLOW);
	assert!(page.says(FOLLOWING));
	assert_eq!(page.buttons(), buttons - 1, "it is not tapped again yet");
	page.refresh();
	assert!(page.says(FOLLOWING));

	confirm.send(()).unwrap();
	page.until(|screen| screen.all(|view| view.is(PropId::Clickable)).len() == buttons);
	assert!(page.says(FOLLOWING));
	for _ in 0..3 {
		server.received();
	}
	let asked = server.received();
	assert_eq!(operation(&asked), "FollowUser");
	assert_eq!(asked.body["variables"]["targetID"], "id-ann");
}

#[test]
fn a_refresh_does_not_undo_a_follow() {
	let (confirm, confirmed) = mpsc::channel();
	let mut viewer_requests = 0;
	let server = Server::start(move |request| match operation(request) {
		"ChannelDetails" => details(&channel("ann", &[])),
		"FollowUser" => {
			confirmed.recv().unwrap();
			follow_answer(&json!(null))
		}
		_ => {
			viewer_requests += 1;
			if viewer_requests == 4 {
				return Reply::Never;
			}
			standing(request, &Fan::No).unwrap()
		}
	});
	let mut page = Page::signed_in(&server);
	page.until_says(FOLLOW);
	let buttons = page.buttons();
	for _ in 0..3 {
		server.received();
	}

	page.pull();
	let mut viewer_requests = 0;
	while viewer_requests < 2 {
		if operation(&server.received()) != "ChannelDetails" {
			viewer_requests += 1;
		}
	}
	page.screen.tap(FOLLOW);
	server.aborted();
	page.until(|screen| !refreshes(screen));
	assert!(page.says(FOLLOWING));

	page.pull();
	confirm.send(()).unwrap();
	page.until(|screen| {
		let tappable = screen.all(|view| view.is(PropId::Clickable)).len();
		!refreshes(screen) && tappable == buttons
	});
	assert!(page.says(FOLLOWING));
}

#[test]
fn a_follow_that_fails_is_taken_back_with_a_message() {
	let (refuse, refused) = mpsc::channel();
	let server = Server::start(move |request| match operation(request) {
		"ChannelDetails" => details(&channel("ann", &[])),
		"FollowUser" => {
			refused.recv().unwrap();
			follow_answer(&json!({"code": "FOLLOW_LIMIT"}))
		}
		_ => standing(request, &Fan::No).unwrap(),
	});
	let mut page = Page::signed_in(&server);
	page.until_says(FOLLOW);
	page.screen.tap(FOLLOW);
	assert!(page.says(FOLLOWING));

	refuse.send(()).unwrap();
	page.until_says("Could not follow the channel. Twitch answered with an error.");
	assert!(page.says(FOLLOW) && !page.says(FOLLOWING));
}

#[test]
fn an_unfollow_is_confirmed_first_and_taken_back_if_it_fails() {
	let (answer, answers) = mpsc::channel();
	let server = Server::start(move |request| match operation(request) {
		"ChannelDetails" => details(&channel("ann", &[])),
		"UnfollowUser" => answers.recv().unwrap(),
		_ => standing(request, &Fan::Follower).unwrap(),
	});
	let mut page = Page::signed_in(&server);
	page.until_says(FOLLOWING);

	page.screen.tap(FOLLOWING);
	assert!(page.says("Unfollow ANN?"));
	page.screen.tap("Cancel");
	assert!(!page.says("Unfollow ANN?") && page.says(FOLLOWING));

	page.screen.tap(FOLLOWING);
	page.screen.tap("Unfollow");
	assert!(!page.says("Unfollow ANN?"));
	assert!(page.says(FOLLOW) && !page.says(FOLLOWING));

	answer.send(Reply::Status(503)).unwrap();
	page.until_says("Could not unfollow the channel. Twitch answered with an error.");
	assert!(page.says(FOLLOWING) && page.says("Not subscribed"));
	assert!(!page.says(FOLLOW));

	let buttons = page.buttons();
	page.screen.tap(FOLLOWING);
	page.screen.tap("Unfollow");
	assert_eq!(page.buttons(), buttons - 1, "it is not tapped again yet");
	let unfollowed = json!({"unfollowUser": {"follow": {"user": {"id": "id-ann"}}}});
	answer.send(Reply::data(&unfollowed)).unwrap();
	page.until(|screen| screen.all(|view| view.is(PropId::Clickable)).len() == buttons);
	assert!(page.says(FOLLOW) && !page.says(FOLLOWING));
}

#[test]
fn a_session_that_ends_during_a_follow_leaves_the_user_signed_out() {
	let server = Server::start(|request| match operation(request) {
		"ChannelDetails" => details(&channel("ann", &[])),
		"FollowUser" => Reply::Never,
		_ => standing(request, &Fan::No).unwrap(),
	});
	let mut page = Page::signed_in(&server);
	page.until_says(FOLLOW);
	page.screen.tap(FOLLOW);
	page.twitch.sign_out();
	page.until_says(SIGN_IN);
}

#[test]
fn a_follow_status_that_does_not_load_can_be_tried_again() {
	let mut attempts = 0;
	let server = Server::start(move |request| match operation(request) {
		"ChannelDetails" => details(&channel("ann", &[])),
		"ChatAccess" if attempts == 0 => {
			attempts += 1;
			Reply::Status(500)
		}
		_ => standing(request, &Fan::Subscriber).unwrap(),
	});
	let mut page = Page::signed_in(&server);
	page.until_says("Retry follow status");
	page.screen.tap("Retry follow status");
	page.until_says(FOLLOWING);
}

#[test]
fn another_channel_takes_the_place_of_one_that_still_loads() {
	let server = Server::start(|request| match &request.body["variables"]["login"] {
		login if login == "ann" => Reply::Never,
		_ => details(&channel("bob", &["b1"])),
	});
	let mut page = Page::signed_out(&server);
	server.received();

	let shown = page.shown.clone();
	page.screen.app.update(|cx| {
		let channel = shown.read(cx).clone().unwrap();
		channel.update(cx, |channel, cx| channel.show_channel("bob", cx));
	});
	server.aborted();
	page.until_says("BOB");
	assert_eq!(page.videos(), ["Video b1"]);
}

#[test]
fn a_page_of_videos_is_dropped_with_its_channel() {
	let server = Server::start(|request| {
		let login = request.body["variables"]["login"].as_str().unwrap();
		if cursor(request).is_some() {
			return Reply::Never;
		}
		let mut channel = channel(login, &[]);
		channel["videos"] = page(&FIRST_PAGE, (login == "ann").then_some("1"));
		details(&channel)
	});
	let mut page = Page::signed_out(&server);
	page.until_says("ANN");
	server.received();
	page.scroll(2, 3..10);
	assert_eq!(cursor(&server.received()), Some("1"));

	let shown = page.shown.clone();
	page.screen.app.update(|cx| {
		let channel = shown.read(cx).clone().unwrap();
		channel.update(cx, |channel, cx| channel.show_channel("bob", cx));
	});
	server.aborted();
	page.until_says("BOB");
	assert!(page.says("Video a"));
}

#[test]
fn a_page_that_goes_aborts_its_requests() {
	let server = Server::script([Reply::Never]);
	let mut page = Page::signed_out(&server);
	server.received();

	let shown = page.shown.clone();
	page.screen.app.update(|cx| {
		shown.update(cx, |shown, cx| {
			*shown = None;
			cx.notify();
		});
	});
	server.aborted();
}

#[test]
fn a_pull_loads_the_channel_again() {
	let (answer, answers) = mpsc::channel();
	let server = Server::start(move |_| answers.recv().unwrap());
	let first = channel("ann", &["v1", "v2", "v3"]);
	answer.send(details(&first)).unwrap();
	let mut page = Page::signed_out(&server);
	page.until_says("Offline");
	page.ask_for(2, 0..5);

	page.pull();
	assert!(refreshes(&page.screen));
	assert_eq!(page.videos().len(), 3, "the videos stay meanwhile");
	let second = live(channel("ann", &["v4"]));
	answer.send(details(&second)).unwrap();
	page.until(|screen| !refreshes(screen));
	assert!(page.says("Live now"));
	assert_eq!(page.videos(), ["Video v4"]);

	page.pull();
	answer.send(Reply::Status(500)).unwrap();
	page.until_says("Could not load the channel. Twitch answered with an error.");
	assert!(!refreshes(&page.screen));
	assert!(page.says("Live now"));
	assert_eq!(page.videos(), ["Video v4"]);
}
