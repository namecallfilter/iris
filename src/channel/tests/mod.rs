use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{Entity, WindowAppearance, div};
use gpui_android_wire::PropId;
use serde_json::{Value, json};

use super::ChannelScreen;
use crate::api::test_server::{Reply, Request, Server};
use crate::api::{Session, TwitchClient, User};
use crate::ui::tests::screen::{Screen, View, phone_screen};
use crate::ui::{StreamChannel, TITLE_TOOLTIP_STAYS};

const FOLLOW: &str = "Follow";
const FOLLOWING: &str = "Following";
const SIGN_IN: &str = "Sign in to follow";

/// A channel as Twitch describes it, which a test changes to what it is about.
pub fn channel(login: &str, videos: &[&str]) -> Value {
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
			"game": {"id": "10", "displayName": "Baking"},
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

pub fn details(channel: &Value) -> Reply {
	Reply::data(&json!({"user": channel}))
}

pub fn follow_answer(error: &Value) -> Reply {
	let follow = error
		.is_null()
		.then(|| json!({"followedAt": "2026-01-01T00:00:00Z"}));
	Reply::data(&json!({"followUser": {"follow": follow, "error": error}}))
}

/// What the user is to a channel.
#[derive(PartialEq)]
pub enum Fan {
	No,
	Follower,
	Subscriber,
}

/// The answer to what the user is to a channel, if `request` asks for that.
pub fn standing(request: &Request, fan: &Fan) -> Option<Reply> {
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

pub fn operation(request: &Request) -> &str {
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
		Self::open(TwitchClient::with_endpoint(&server.endpoint).unwrap(), None)
	}

	fn signed_in(server: &Server) -> Self {
		Self::signed_in_as(server, viewer("cat"))
	}

	fn signed_in_as(server: &Server, account: User) -> Self {
		let twitch = TwitchClient::with_endpoint(&server.endpoint).unwrap();
		sign_in(&twitch);
		Self::open(twitch, Some(account))
	}

	fn open(twitch: TwitchClient, account: Option<User>) -> Self {
		let opened = Rc::new(RefCell::new(Vec::new()));
		let open = |what: String| {
			let opened = Rc::clone(&opened);
			move || opened.borrow_mut().push(what.clone())
		};
		let (back, login) = (open("back".into()), open("login".into()));
		let (streams, videos) = (Rc::clone(&opened), Rc::clone(&opened));
		let categories = Rc::clone(&opened);
		let client = twitch.clone();
		let shown = Rc::new(RefCell::new(None));
		let screen = Screen::with_state(
			WindowAppearance::Dark,
			{
				let shown = Rc::clone(&shown);
				move |cx| {
					let channel = cx.new(|cx| {
						ChannelScreen::new(client, "ann", account, cx)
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
							.on_open_category(move |channel, _, _| {
								let StreamChannel {
									category_id, login, ..
								} = channel;
								let opened = format!("category {category_id} of {login}");
								categories.borrow_mut().push(opened);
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

	fn until_says(&mut self, text: &str) {
		self.screen.until(|screen| screen.says(text));
	}

	/// Runs the app until it has sent `count` requests that the test has not looked at.
	fn until_asked(&mut self, server: &Server, count: usize) {
		let asked = Cell::new(0);
		self.screen.until(|_| {
			asked.set(asked.get() + server.unseen());
			asked.get() == count
		});
	}

	/// The titles of the videos that are listed.
	fn videos(&self) -> Vec<&str> {
		let mut texts = self.screen.texts();
		texts.retain(|text| text.starts_with("Video "));
		texts
	}

	/// Has the host ask for `rows` of the list, whose rows have changed `version - 1` times.
	fn ask_for(&mut self, version: u32, rows: Range<u32>) {
		let list = self.screen.list();
		self.screen.app.list_range(list, version, rows);
		self.screen.sync();
	}

	/// Scrolls the list, whose rows have changed `version - 1` times, to its `rows`.
	fn scroll(&mut self, version: u32, rows: Range<u32>) {
		self.ask_for(version, rows.clone());
		let list = self.screen.list();
		self.screen.app.list_scroll(list, version, rows, 0.);
		self.screen.sync();
	}

	/// Has the page load again for `account`, as the app does once the user has signed in or out.
	fn set_account(&mut self, account: Option<User>) {
		let shown = self.shown.clone();
		self.screen.app.update(|cx| {
			let channel = shown.read(cx).clone().unwrap();
			channel
				.update(cx, |channel, cx| channel.set_account(account, cx))
				.detach();
		});
		self.screen.sync();
	}

	fn buttons(&self) -> usize {
		self.screen.all(|view| view.is(PropId::Clickable)).len()
	}

	/// Taps each view that says `text`, where the innermost view around it that takes taps does.
	fn tap_each(&mut self, text: &str) {
		for shown in self.screen.all(|view| view.text == text) {
			let mut tapped = shown;
			while !self.screen.view(tapped).is(PropId::Clickable) {
				tapped = self.screen.parent(tapped);
			}
			self.screen.app.click(tapped);
			self.screen.sync();
		}
	}

	/// The lengths of the videos that are listed, as in `1:02:03`.
	fn lengths(&self) -> Vec<&str> {
		let mut texts = self.screen.texts();
		texts.retain(|text| text.matches(':').count() == 2);
		texts
	}
}

/// The user whose login is `login`, who is signed in.
fn viewer(login: &str) -> User {
	User {
		id: format!("id-{login}"),
		login: login.to_owned(),
		display_name: login.to_uppercase(),
		is_partner: false,
		profile_image_url: None,
	}
}

fn sign_in(twitch: &TwitchClient) {
	let no_grant = Arc::new(|| Box::pin(async { None }) as _);
	twitch.sign_in(Session::new("token", None, no_grant).unwrap());
}

#[test]
fn a_live_channel_opens_its_stream_and_its_videos() {
	let server = Server::start(|request| {
		standing(request, &Fan::Subscriber)
			.unwrap_or_else(|| details(&live(channel("ann", &["v1", "v2"]))))
	});
	let mut page = Page::signed_in(&server);
	page.screen
		.until(|screen| screen.texts().contains(&"ANN") && screen.texts().contains(&FOLLOWING));

	for text in [
		"Food",
		"with 7K viewers",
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
		assert!(
			page.screen.says(text),
			"{text:?} in {:?}",
			page.screen.texts()
		);
	}
	assert!(page.screen.has(|view| view.label == "Verified"));
	assert!(!page.screen.says("Dinner"), "the title is the stream's");
	assert_eq!(page.videos(), ["Video v1", "Video v2"]);
	let age = page.screen.texts();
	assert!(age.iter().any(|text| text.ends_with("years ago")));
	assert!(page.screen.says("Baking"), "each video says its category");

	page.screen.tap("7K");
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
	page.screen
		.until(|screen| screen.texts().contains(&"ANN") && screen.texts().contains(&FOLLOW));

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
fn the_user_has_nothing_to_follow_on_their_own_channel() {
	let server = Server::start(|request| {
		standing(request, &Fan::No).unwrap_or_else(|| details(&channel("ann", &[])))
	});
	let mut page = Page::signed_in_as(&server, viewer("ann"));
	page.until_says("ANN");
	assert_eq!(operation(&server.received()), "ChannelDetails");
	assert_eq!(
		server.unseen(),
		0,
		"what the user is to the channel is not asked for"
	);
	assert_eq!(page.screen.texts(), [
		"A",
		"ANN",
		"Offline",
		"Dinner",
		"Cooks with fire",
		"12.3K followers",
		"Past broadcasts",
		"No past broadcasts.",
		"Channel",
	]);

	page.set_account(Some(viewer("cat")));
	page.until_says(FOLLOW);
	assert!(page.screen.says("Not subscribed"));
}

#[test]
fn a_channel_shows_placeholders_while_it_loads() {
	let server = Server::script([Reply::Never]);
	let mut page = Page::signed_out(&server);
	server.received();
	page.screen
		.until(|screen| screen.has(|view| view.label == "Loading"));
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
	assert!(!page.screen.says("Subscribed") && !page.screen.says("Not subscribed"));
	assert_eq!(operation(&server.received()), "ChannelDetails");
	assert_eq!(server.unseen(), 0, "nothing else can be asked for");

	page.screen.tap(SIGN_IN);
	assert_eq!(*page.opened.borrow(), ["login"]);

	sign_in(&page.twitch);
	page.set_account(Some(viewer("cat")));
	assert!(!page.screen.says(SIGN_IN), "they are signed in now");
	page.until_says(FOLLOWING);
	assert!(page.screen.says("Subscribed"));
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
	page.set_account(Some(viewer("dan")));
	assert!(!page.screen.says(FOLLOWING) && !page.screen.says("Subscribed"));
	page.until_says(FOLLOW);
	assert!(page.screen.says("Not subscribed"));
}

#[test]
fn a_channel_that_does_not_load_can_be_tried_again() {
	let replies = [Reply::Status(500), details(&channel("ann", &["v1"]))];
	let server = Server::script(replies);
	let mut page = Page::signed_out(&server);
	page.until_says("Could not load the channel. Twitch answered with an error.");
	assert!(!page.screen.says("Past broadcasts"));

	page.screen.tap("Try again");
	page.until_says("ANN");
	assert!(!page.screen.says("Try again"));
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

	page.set_account(None);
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
	assert!(page.screen.says("Video h"), "the videos before it stay");

	page.scroll(2, 2..9);
	page.scroll(2, 3..10);
	assert!(page.screen.says("Try again"));
	page.screen.tap("Try again");
	page.until_says("Video i");
	assert!(!page.screen.says("Try again"));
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
	assert!(page.screen.says(FOLLOWING));
	assert_eq!(page.buttons(), buttons - 1, "it is not tapped again yet");
	page.set_account(Some(viewer("cat")));
	assert!(page.screen.says(FOLLOWING));

	confirm.send(()).unwrap();
	page.screen
		.until(|screen| screen.all(|view| view.is(PropId::Clickable)).len() == buttons);
	assert!(page.screen.says(FOLLOWING));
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

	page.screen.pull();
	let mut viewer_requests = 0;
	while viewer_requests < 2 {
		if operation(&server.received()) != "ChannelDetails" {
			viewer_requests += 1;
		}
	}
	page.screen.tap(FOLLOW);
	server.aborted();
	page.screen.until(|screen| !screen.refreshes());
	assert!(page.screen.says(FOLLOWING));

	page.screen.pull();
	confirm.send(()).unwrap();
	page.screen.until(|screen| {
		let tappable = screen.all(|view| view.is(PropId::Clickable)).len();
		!screen.refreshes() && tappable == buttons
	});
	assert!(page.screen.says(FOLLOWING));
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
	assert!(page.screen.says(FOLLOWING));

	refuse.send(()).unwrap();
	page.until_says("Could not follow the channel. Twitch answered with an error.");
	assert!(page.screen.says(FOLLOW) && !page.screen.says(FOLLOWING));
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
	assert!(page.screen.says("Unfollow ANN?"));
	page.screen.tap("Cancel");
	assert!(!page.screen.says("Unfollow ANN?") && page.screen.says(FOLLOWING));

	page.screen.tap(FOLLOWING);
	page.screen.tap("Unfollow");
	assert!(!page.screen.says("Unfollow ANN?"));
	assert!(page.screen.says(FOLLOW) && !page.screen.says(FOLLOWING));

	answer.send(Reply::Status(503)).unwrap();
	page.until_says("Could not unfollow the channel. Twitch answered with an error.");
	assert!(page.screen.says(FOLLOWING) && page.screen.says("Not subscribed"));
	assert!(!page.screen.says(FOLLOW));

	let buttons = page.buttons();
	page.screen.tap(FOLLOWING);
	page.screen.tap("Unfollow");
	assert_eq!(page.buttons(), buttons - 1, "it is not tapped again yet");
	let unfollowed = json!({"unfollowUser": {"follow": {"user": {"id": "id-ann"}}}});
	answer.send(Reply::data(&unfollowed)).unwrap();
	page.screen
		.until(|screen| screen.all(|view| view.is(PropId::Clickable)).len() == buttons);
	assert!(page.screen.says(FOLLOW) && !page.screen.says(FOLLOWING));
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
	assert!(page.screen.says("Video a"));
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

	page.screen.pull();
	assert!(page.screen.refreshes());
	assert_eq!(page.videos().len(), 3, "the videos stay meanwhile");
	let second = live(channel("ann", &["v4"]));
	answer.send(details(&second)).unwrap();
	page.screen.until(|screen| !screen.refreshes());
	assert!(page.screen.says("Live now"));
	assert_eq!(page.videos(), ["Video v4"]);

	page.screen.pull();
	answer.send(Reply::Status(500)).unwrap();
	page.until_says("Could not load the channel. Twitch answered with an error.");
	assert!(!page.screen.refreshes());
	assert!(page.screen.says("Live now"));
	assert_eq!(page.videos(), ["Video v4"]);
}

#[test]
fn a_live_channel_says_how_long_it_has_been_live_and_opens_its_category() {
	let server = Server::start(|request| {
		standing(request, &Fan::No).unwrap_or_else(|| details(&live(channel("ann", &["v1"]))))
	});
	let mut page = Page::signed_in(&server);
	page.until_says("Live now");
	let uptime = |view: &View| view.label.starts_with("Live for ") && view.label.ends_with('m');
	assert!(page.screen.has(uptime), "{:?}", page.screen.texts());

	page.tap_each("Food");
	assert_eq!(
		*page.opened.borrow(),
		["category 9 of ann", "category 9 of ann"],
		"the header and the card each open the category"
	);
}

#[test]
fn holding_the_title_of_an_offline_channel_shows_it_whole_for_a_moment() {
	let server = Server::start(|request| {
		standing(request, &Fan::No).unwrap_or_else(|| details(&channel("ann", &[])))
	});
	let mut page = Page::signed_in(&server);
	page.until_says("Dinner");
	let shown = |screen: &Screen| screen.all(|view| view.text == "Dinner").len();

	page.screen.long_press("Dinner");
	assert_eq!(shown(&page.screen), 2);
	page.screen.until(|screen| shown(screen) == 1);
}

#[test]
fn a_past_broadcast_opens_its_category_and_shows_its_title_whole_while_it_is_held() {
	let server = Server::start(|_| details(&channel("ann", &["v1", "v2"])));
	let mut page = Page::signed_out(&server);
	page.until_says("Video v2");
	let shown = |screen: &Screen, text: &str| screen.all(|view| view.text == text).len();

	page.tap_each("Baking");
	assert_eq!(page.opened.take(), [
		"category 10 of ann",
		"category 10 of ann"
	]);

	let held = Instant::now();
	page.screen.long_press("Video v1");
	assert_eq!(shown(&page.screen, "Video v1"), 2);
	assert_eq!(shown(&page.screen, "Video v2"), 1, "only the title held");
	page.screen.until(|screen| shown(screen, "Video v1") == 1);
	assert!(held.elapsed() >= TITLE_TOOLTIP_STAYS);

	page.tap_each("2K views");
	page.screen.tap("Video v1");
	assert_eq!(*page.opened.borrow(), [
		"v1 of ann",
		"v2 of ann",
		"v1 of ann"
	]);
}

#[test]
fn a_past_broadcast_s_category_takes_no_taps_on_the_lines_around_it() {
	let server = Server::start(|_| details(&channel("ann", &["v1"])));
	let mut page = Page::signed_out(&server);
	page.until_says("Video v1");
	let phone = phone_screen(412., 640., 1.);
	let category = page.screen.taps("Baking").expect("the category opens");
	let [title, views] =
		["Video v1", "2K views"].map(|text| page.screen.only(|view| view.text == text));
	let [title, views] = [title, views].map(|line| page.screen.area(&phone, line));
	let shown = page.screen.area(&phone, category);
	let touched = page.screen.touch_area(&phone, category);
	assert!(
		touched.top >= title.bottom && touched.bottom <= views.top,
		"{touched:?} between {title:?} and {views:?}"
	);
	assert!(touched.left >= shown.left && touched.right <= shown.right);
	assert!(
		shown.right - shown.left < 80.,
		"{shown:?} is wider than its name"
	);
}

#[test]
fn a_screen_reader_says_which_broadcast_a_card_plays() {
	let server = Server::start(|_| details(&channel("ann", &["v1"])));
	let mut page = Page::signed_out(&server);
	page.until_says("Video v1");
	let picture = page.screen.taps("Past broadcast: Video v1");
	let views = page.screen.taps("2K views");
	assert!(picture.is_some() && picture == views);
}

#[test]
fn the_broadcast_that_a_live_channel_records_grows_by_the_second_while_it_is_in_sight() {
	let mut ann = live(channel("ann", &["v1", "v2"]));
	ann["videos"]["edges"][0]["node"]["status"] = json!("RECORDING");
	ann["videos"]["edges"][1]["node"]["status"] = json!("RECORDED");
	let server =
		Server::start(move |request| standing(request, &Fan::No).unwrap_or_else(|| details(&ann)));
	let mut page = Page::signed_in(&server);
	page.until_says("Video v2");
	assert_eq!(
		page.lengths(),
		["1:02:03", "1:02:03"],
		"nothing ticks in the background"
	);

	page.screen.app.activity_started(true);
	page.screen.until(|screen| screen.says("1:02:05"));
	assert_eq!(
		page.lengths(),
		["1:02:05", "1:02:03"],
		"a recorded broadcast keeps its length"
	);
	let renders = page.screen.app.update(|cx| {
		use gpui::android::AppExt;
		let renders = cx.last_renders().iter();
		renders.map(|render| render.view_type).collect::<Vec<_>>()
	});
	assert!(
		renders.iter().all(|view| view.ends_with("RecordingLength")),
		"the length alone renders as it grows: {renders:?}"
	);

	page.screen.app.activity_started(false);
	page.screen.sync();
	let stopped = page.lengths()[0].to_owned();
	thread::sleep(Duration::from_millis(1_500));
	page.screen.app.run_until_parked();
	page.screen.sync();
	assert_eq!(
		page.lengths()[0],
		stopped,
		"the length stops while the app is out of sight"
	);

	page.screen.app.activity_started(true);
	page.screen.sync();
	assert_ne!(page.lengths()[0], stopped, "the length catches up at once");
}
