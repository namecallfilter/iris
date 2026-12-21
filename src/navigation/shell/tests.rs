use std::sync::Arc;

use gpui::WindowOptions;
use gpui::android::{
	DragEnded, Environment, HostEvent, HostRequest, NodeId, RequestId, Role, TestApp,
};
use gpui::components::Theme;
use gpui_android_wire::{NodeKind, ValueSource};
use serde_json::json;

use super::*;
use crate::api::Session;
use crate::api::test_server::{Reply, Request, Server};
use crate::browse::tests as browse;
use crate::channel::tests::{self as channel_page, Fan, operation};
use crate::chat::ChatConnector;
use crate::chat::mock_twitch::MockTwitch;
use crate::chat::test_room::quiet_channel;
use crate::following::tests as following;
use crate::ui::tests::screen::{Screen, phone_screen};
use crate::ui::theme;

/// The shell on a phone that has room for every row of a list, whose client sends its requests to
/// a [`Server`].
struct Launched {
	screen: Screen,
	environment: Environment,
	shell: Entity<Shell>,
	intents: RequestId,
	twitch: TwitchClient,
	server: Server,
	/// Takes no connection to a chat, which the app tries again to make.
	_chat: MockTwitch,
}

impl Launched {
	fn new() -> Self {
		Self::answering(answer)
	}

	/// The shell, whose requests `reply` answers.
	fn answering(reply: impl FnMut(&Request) -> Reply + Send + 'static) -> Self {
		let server = Server::start(reply);
		let twitch = TwitchClient::with_endpoint(&server.endpoint).unwrap();
		let (chat, dial) = MockTwitch::new();
		let connector = ChatConnector::with_dial(twitch.clone(), dial);
		let mut app = TestApp::new();
		let environment = phone_screen(412., 915., 1.);
		app.environment_changed(environment.clone());
		let shell = app.update(|cx| {
			Theme::set(theme(), cx);
			let preferences = cx.new(|_| PreferencesStore::default());
			let auth = cx.new(|cx| AuthStore::new(twitch.clone(), None, cx));
			let mut shell = None;
			cx.open_window(WindowOptions::default(), |window, cx| {
				let shown = cx
					.new(|cx| Shell::new(twitch.clone(), auth, preferences, connector, window, cx));
				shell = Some(shown.clone());
				shown
			})
			.expect("the app has no window yet");
			shell.unwrap()
		});
		let requests = app.take_host_requests();
		let intents = requests.iter().find_map(|request| match request {
			HostRequest::OpenStream {
				request,
				name: "gpui.intents",
				..
			} => Some(*request),
			_ => None,
		});
		let intents = intents.expect("the shell opens the intents");
		Self {
			screen: Screen::of(app),
			environment,
			shell,
			intents,
			twitch,
			server,
			_chat: chat,
		}
	}

	/// Whether the view with the tag `tag` is shown.
	fn shows(&self, tag: &str) -> bool {
		let title = self.screen.app.find_tag(tag);
		title.is_some_and(|title| self.screen.all(|_| true).contains(&title))
	}

	fn selected(&mut self) -> Tab {
		let shell = self.shell.clone();
		let selected = (self.screen.app).update(|cx| shell.read(cx).tabs.read(cx).selected());
		Tab::ALL[selected]
	}

	/// The stack of `tab`, which is made the first time that the user goes to it.
	fn routes(&mut self, tab: Tab) -> Vec<Route> {
		let shell = self.shell.clone();
		self.screen.app.update(|cx| {
			let tabs = shell.read(cx).tabs.read(cx);
			let navigator = tabs.tabs().nth(tab as usize).flatten();
			let navigator = navigator.expect("the user went to the tab").read(cx);
			navigator.routes().cloned().collect()
		})
	}

	/// The route of the screen shown.
	fn route(&mut self) -> Route {
		let tab = self.selected();
		self.routes(tab)
			.pop()
			.expect("a tab always has its first screen")
	}

	fn push(&mut self, route: Route) {
		let shell = self.shell.clone();
		(self.screen.app).update(|cx| shell.update(cx, |shell, cx| shell.open(route, cx)));
		self.settle();
	}

	fn follow(&mut self, url: &str) {
		self.screen.app.send(HostEvent::StreamItem {
			request: self.intents,
			value: format!(r#"{{"action":"android.intent.action.VIEW","data":"{url}"}}"#),
		});
		self.settle();
	}

	/// The items of the navigation bar: the tabs beside the last tab shown, which is the bar's, as
	/// the bar comes after Browse's lists, whose buttons are tabs too.
	fn bar(&self) -> Vec<NodeId> {
		let tabs = self.screen.all(|view| view.role == Some(Role::Tab));
		let Some(&last) = tabs.last() else {
			return tabs;
		};
		let bar = self.screen.parent(last);
		tabs.into_iter()
			.filter(|&tab| self.screen.parent(tab) == bar)
			.collect()
	}

	fn select(&mut self, tab: Tab) {
		let item = self.bar()[tab as usize];
		self.screen.app.click(item);
		self.settle();
	}

	/// The node that the host gives back to: the shown one whose handler was set last. Without
	/// one, Android leaves the app.
	fn back_handler(&self) -> Option<NodeId> {
		let handlers = self.screen.all(|view| view.back.is_some()).into_iter();
		handlers.max_by_key(|&node| self.screen.view(node).back)
	}

	fn back(&mut self) {
		let handler = self.back_handler().expect("a screen takes back");
		self.screen.app.back(handler, false);
		self.settle();
	}

	/// Takes back with a predictive gesture that has moved the screen out.
	fn swipe_back(&mut self) {
		let handler = self.back_handler().expect("a screen takes back");
		self.screen.app.settled_back(handler);
		self.settle();
	}

	/// Has the screens stop moving, with every row of their lists.
	fn settle(&mut self) {
		settle(&mut self.screen, &self.environment);
	}

	/// Runs the app until it says `text`.
	fn until_says(&mut self, text: &str) {
		self.screen.until(|screen| {
			settle(screen, &self.environment);
			screen.says(text)
		});
	}

	/// Taps the view that says `text` or is labelled so, once the app shows it.
	fn open(&mut self, text: &str) {
		self.screen.until(|screen| {
			settle(screen, &self.environment);
			screen.says(text) || screen.has_label(text)
		});
		self.tap(text);
	}

	fn tap(&mut self, text: &str) {
		self.screen.tap(text);
		self.settle();
	}

	/// Waits for the next request for `name`.
	fn received(&self, name: &str) -> Request {
		loop {
			let request = self.server.received();
			if operation(&request) == name {
				return request;
			}
		}
	}

	/// Waits until each of `names` was requested with the header `authorization`.
	fn received_as(&self, authorization: Option<&str>, names: &[&str]) {
		let mut missing = names.to_vec();
		while !missing.is_empty() {
			let request = self.server.received();
			if request.header("authorization") == authorization {
				missing.retain(|name| *name != operation(&request));
			}
		}
	}

	/// Signs `login` in to the client and the app, in place of the user before if there is one.
	fn sign_in(&mut self, login: &str) {
		let no_grant = Arc::new(|| Box::pin(async { None }) as _);
		let session = Session::new(login, None, no_grant).unwrap();
		self.twitch.sign_in(session);
		let user = User {
			id: format!("id-{login}"),
			login: login.into(),
			display_name: login.to_uppercase(),
			is_partner: false,
			profile_image_url: None,
		};
		self.set_account(Some(user));
	}

	/// Has the phone be as `environment` is.
	fn turn(&mut self, environment: &Environment) {
		self.environment = environment.clone();
		self.screen.app.environment_changed(environment.clone());
		self.settle();
	}

	fn set_account(&mut self, account: Option<User>) {
		let shell = self.shell.clone();
		(self.screen.app).update(|cx| shell.update(cx, |shell, cx| shell.set_account(account, cx)));
		self.settle();
	}
}

fn settle(screen: &mut Screen, environment: &Environment) {
	screen.sync();
	screen.fill_lists();
	screen.finish_animations();
	screen.lay_out_tagged(environment, "room-for-bar");
}

/// What stands in for Twitch says: every channel has the past broadcast 7, the user follows the
/// live channel 1 and the channel 2, every channel but `stranger` says that the user follows it,
/// no other follow goes through, and Ann is live with Chess, with Bob among her chatters. It has no
/// streams or videos to play, and no chat but a quiet one.
fn answer(request: &Request) -> Reply {
	if let Some(chat) = quiet_channel(request) {
		return chat;
	}
	let login = request.body["variables"]["login"].as_str();
	let data = match operation(request) {
		"ChatAccess" | "ChannelSubscription" if login == Some("stranger") => {
			return channel_page::standing(request, &Fan::No).unwrap();
		}
		"FollowUser" => return channel_page::follow_answer(&json!({"code": "FOLLOW_LIMIT"})),
		"PlaybackAccessToken"
		| "Users"
		| "VideoDetails"
		| "VodSeekMetadata"
		| "VodChat"
		| "ViewablePoll"
		| "Predictions"
		| "AvailableChannelPoints"
		| "WatchStreak"
		| "SubscriptionAnniversary" => return Reply::error("there is nothing to play"),
		"TopGames" => json!({"games": browse::page(&[browse::category("Chess")], false)}),
		"TopStreams" => json!({"streams": browse::page(&[browse::stream("Ann", 1)], false)}),
		"GameStreams" => browse::streams_of_category(&[browse::stream("Ann", 1)], false),
		"SearchCategories" => browse::found_categories(&["Checkers"], false),
		"SearchChannels" => browse::channels(&[("Bob", None)]),
		"FollowedLiveUsers" => return following::live(&["1"]),
		"FollowedUsers" => return following::followed(["1", "2"], None),
		"Chatters" => json!({"user": {"channel": {"chatters": {
			"count": 1,
			"broadcasters": [],
			"moderators": [],
			"vips": [],
			"staff": [],
			"chatbots": [],
			"viewers": [{"login": "bob"}],
		}}}}),
		"ChatUser" => json!({
			"targetUser": {
				"id": "5",
				"login": "bob",
				"displayName": "Bob",
				"isPartner": false,
				"profileImageURL": null,
				"createdAt": "2019-03-05T10:30:00Z",
				"chatColor": null,
				"displayBadges": [],
				"relationship": null,
			},
			"channelViewer": null,
		}),
		"ChannelDetails" => {
			return channel_page::details(&channel_page::channel(login.unwrap(), &["7"]));
		}
		_ => {
			return channel_page::standing(request, &Fan::Follower)
				.unwrap_or_else(|| panic!("the test expects no request like {request:?}"));
		}
	};
	Reply::data(&data)
}

fn channel(login: &'static str) -> Route {
	Route::Channel {
		login: login.into(),
	}
}

fn category(name: &'static str) -> Route {
	Route::CategoryStreams {
		id: name.to_lowercase().into(),
		name: name.into(),
	}
}

#[test]
fn each_tab_keeps_its_screens_while_another_is_shown() {
	let mut launched = Launched::new();
	assert_eq!(launched.selected(), Tab::Following);
	launched.push(channel("shroud"));
	let screen = launched.screen.app.find_tag("channel-title");
	assert!(screen.is_some());

	launched.select(Tab::Browse);
	assert_eq!(launched.selected(), Tab::Browse);
	launched.push(category("Chess"));
	launched.select(Tab::Settings);
	assert_eq!(launched.selected(), Tab::Settings);

	launched.select(Tab::Following);
	assert_eq!(launched.selected(), Tab::Following);
	assert_eq!(launched.routes(Tab::Following), [
		Route::Tab(Tab::Following),
		channel("shroud")
	]);
	assert_eq!(launched.routes(Tab::Browse), [
		Route::Tab(Tab::Browse),
		category("Chess")
	]);
	assert_eq!(launched.screen.app.find_tag("channel-title"), screen);
}

#[test]
fn a_tab_is_made_when_the_user_first_goes_to_it_with_who_is_signed_in() {
	let mut launched = Launched::new();
	launched.until_says("Ann plays");
	launched.sign_in("ann");
	for tag in ["browse-title", "settings-title"] {
		assert_eq!(launched.screen.app.find_tag(tag), None, "{tag}");
	}

	launched.select(Tab::Browse);
	assert!(launched.shows("browse-title"));
	launched.received_as(Some("OAuth ann"), &["TopGames", "TopStreams"]);
	launched.select(Tab::Settings);
	assert!(launched.shows("settings-title"));
	launched.until_says("@ann");
}

#[test]
fn selecting_the_tab_shown_again_scrolls_its_first_screen_to_the_top() {
	let mut launched = Launched::new();
	for (tab, loaded) in [
		(Tab::Browse, "Chess"),
		(Tab::Settings, "About"),
		(Tab::Following, "Ann plays"),
	] {
		launched.select(tab);
		launched.until_says(loaded);
		let list = launched.screen.list();
		launched.screen.scroll(2..4);
		assert_eq!(launched.screen.view(list).animated_to, None, "{tab:?}");

		launched.select(tab);
		assert_eq!(launched.routes(tab), [Route::Tab(tab)]);
		assert_eq!(launched.screen.view(list).animated_to, Some(0), "{tab:?}");
	}
}

#[test]
fn selecting_the_tab_shown_again_goes_back_to_its_first_screen() {
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.push(category("Chess"));
	launched.push(channel("ann"));

	launched.select(Tab::Browse);
	assert_eq!(launched.routes(Tab::Browse), [Route::Tab(Tab::Browse)]);
	assert!(launched.shows("browse-title"));
	let list = launched.screen.list();
	assert_eq!(launched.screen.view(list).animated_to, None);
}

#[test]
fn back_pops_the_tabs_screens_then_shows_the_first_tab_then_leaves_the_app() {
	let mut launched = Launched::new();
	launched.push(channel("shroud"));
	launched.select(Tab::Browse);
	launched.push(channel("pokimane"));
	launched.push(Route::Report {
		login: "pokimane".into(),
	});

	launched.swipe_back();
	assert_eq!(launched.routes(Tab::Browse), [
		Route::Tab(Tab::Browse),
		channel("pokimane")
	]);
	assert!(launched.screen.app.find_tag("report-title").is_none());
	launched.back();
	assert_eq!(launched.routes(Tab::Browse), [Route::Tab(Tab::Browse)]);
	assert_eq!(launched.selected(), Tab::Browse);

	launched.back();
	assert_eq!(launched.selected(), Tab::Following);
	assert_eq!(
		launched.routes(Tab::Following).last(),
		Some(&channel("shroud"))
	);

	launched.back();
	assert_eq!(launched.routes(Tab::Following), [Route::Tab(
		Tab::Following
	)]);
	assert_eq!(launched.back_handler(), None);
}

#[test]
fn the_back_gesture_previews_following_under_browse_or_settings_and_leaves_following_to_android() {
	for (tab, title) in [
		(Tab::Browse, "browse-title"),
		(Tab::Settings, "settings-title"),
	] {
		let mut launched = Launched::new();
		assert_eq!(launched.back_handler(), None, "{tab:?}");
		launched.select(tab);
		let handler = launched.back_handler().expect("the tabs take back");
		let dismissed = launched.screen.view(handler).back_value;
		let dismissed = dismissed.expect("back moves the tab out");
		assert!(
			matches!(
				launched.screen.sources[&dismissed],
				ValueSource::Back { .. }
			),
			"{tab:?}"
		);
		assert!(!launched.shows("following-title"), "{tab:?}");

		launched.screen.move_value(dismissed, 0.4);
		assert!(launched.shows("following-title"), "{tab:?}");
		assert!(launched.shows(title), "{tab:?}");
		launched.screen.move_value(dismissed, 0.);
		assert!(!launched.shows("following-title"), "{tab:?}");
		assert_eq!(launched.selected(), tab);

		launched.screen.move_value(dismissed, 1.);
		launched.swipe_back();
		assert_eq!(launched.selected(), Tab::Following);
		assert!(launched.shows("following-title"), "{tab:?}");
		assert!(!launched.shows(title), "{tab:?}");
		assert_eq!(launched.back_handler(), None, "{tab:?}");
	}
}

#[test]
fn a_login_screen_that_is_closed_twice_leaves_the_screen_below_open() {
	let mut launched = Launched::new();
	launched.push(channel("shroud"));
	launched.push(Route::Login);
	let back = launched.screen.taps("Back").unwrap();
	launched.screen.app.click(back);
	launched.screen.app.click(back);
	launched.settle();
	assert_eq!(launched.route(), channel("shroud"));
}

#[test]
fn the_navigation_bar_shows_under_the_screens_that_do_not_fill_the_window() {
	let mut launched = Launched::new();
	assert_eq!(launched.bar().len(), Tab::ALL.len());
	for (route, has_bar) in [
		(channel("shroud"), true),
		(category("Chess"), true),
		(Route::Search, true),
		(Route::LoginOffer, false),
		(Route::Login, false),
		(
			Route::Report {
				login: "shroud".into(),
			},
			false,
		),
	] {
		launched.push(route.clone());
		assert_eq!(!launched.bar().is_empty(), has_bar, "{route:?}");
		launched.back();
		assert_eq!(launched.bar().len(), Tab::ALL.len(), "{route:?}");
	}
}

#[test]
fn the_account_button_offers_to_log_in_and_then_opens_the_users_channel() {
	let mut launched = Launched::new();
	for leave in ["Continue without an account", "Close"] {
		launched.tap("Account");
		assert_eq!(launched.route(), Route::LoginOffer);
		launched.tap(leave);
		assert_eq!(launched.route(), Route::Tab(Tab::Following), "{leave}");
	}
	launched.tap("Account");
	launched.tap("Log in with Twitch");
	assert_eq!(launched.route(), Route::Login);
	launched.back();
	assert_eq!(launched.route(), Route::Tab(Tab::Following));

	launched.sign_in("ann");
	launched.tap("Your channel");
	assert_eq!(launched.route(), channel("ann"));
}

#[test]
fn the_first_tab_is_named_for_whose_channels_it_shows() {
	let mut launched = Launched::new();
	launched.select(Tab::Settings);
	let name = |launched: &Launched| {
		let names = ["Live", "Following"].into_iter();
		names
			.filter(|name| launched.screen.says(name))
			.collect::<Vec<_>>()
	};
	assert_eq!(name(&launched), ["Live"]);
	launched.sign_in("ann");
	assert_eq!(name(&launched), ["Following"]);
	launched.set_account(None);
	assert_eq!(name(&launched), ["Live"]);
}

#[test]
fn a_link_opens_its_screen_over_the_following_tab() {
	let mut launched = Launched::new();
	launched.select(Tab::Settings);
	launched.follow("https://www.twitch.tv/Shroud");
	assert_eq!(launched.selected(), Tab::Following);
	assert_eq!(launched.routes(Tab::Following), [
		Route::Tab(Tab::Following),
		channel("shroud")
	]);
	launched.until_says("SHROUD");

	launched.follow("https://m.twitch.tv/videos/2345678901");
	assert_eq!(launched.routes(Tab::Following), [Route::Tab(
		Tab::Following
	)]);
	assert!(launched.shows("vod-title"));
	assert!(launched.screen.says("Video 2345678901"));
	assert_eq!(launched.bar().len(), 0);

	launched.follow("https://twitch.tv/pokimane");
	assert_eq!(launched.route(), channel("pokimane"));
	assert!(!launched.shows("vod-title"));
	assert!(launched.shows("mini-player"));
	assert_eq!(launched.bar().len(), Tab::ALL.len());
}

#[test]
fn the_player_makes_way_for_the_channel_and_is_covered_by_a_screen_that_fills_the_window() {
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.open("Chess");
	launched.open("Ann, 1 viewers");
	assert!(launched.shows("live-title"));
	assert_eq!(launched.bar().len(), 0);

	launched.tap("Ann");
	assert_eq!(launched.route(), channel("ann"));
	assert!(launched.shows("mini-player"));
	assert_eq!(launched.bar().len(), Tab::ALL.len());

	launched.tap("Ann plays");
	launched.push(Route::Login);
	assert!(!launched.shows("live-title"));
	assert_eq!(launched.bar().len(), 0);
	launched.back();
	assert!(launched.shows("live-title"));
	assert_eq!(launched.route(), channel("ann"));

	launched.back();
	assert!(launched.shows("mini-player"));
	assert_eq!(launched.bar().len(), Tab::ALL.len());
}

#[test]
fn a_malformed_link_leaves_the_app_where_it_is_and_the_next_link_opens() {
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.push(channel("shroud"));
	for url in [
		"",
		"https://",
		"https://twitch.tv/%FF",
		"https://twitch.tv/videos/x",
	] {
		launched.follow(url);
		assert_eq!(launched.selected(), Tab::Browse, "{url}");
		assert_eq!(
			launched.routes(Tab::Browse).last(),
			Some(&channel("shroud"))
		);
	}
	launched.follow("https://twitch.tv/pokimane");
	assert_eq!(
		launched.routes(Tab::Following).last(),
		Some(&channel("pokimane"))
	);
}

#[test]
fn browse_leads_to_the_streams_of_a_category_and_to_their_channels() {
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.open("Chess");
	assert_eq!(launched.route(), category("Chess"));

	launched.open("Ann, 1 viewers");
	assert!(launched.shows("live-title"));
	assert_eq!(launched.route(), category("Chess"));
	launched.back();
	launched.tap("Close player");
	launched.open("Ann");
	assert_eq!(launched.route(), channel("ann"));

	launched.open("Video 7");
	assert!(launched.shows("vod-title"));
	launched.back();
	launched.tap("Close player");
	launched.open("Sign in to follow");
	assert_eq!(launched.route(), Route::Login);
	launched.back();

	for before in [category("Chess"), Route::Tab(Tab::Browse)] {
		launched.tap("Back");
		assert_eq!(launched.route(), before);
	}
}

#[test]
fn search_opens_what_it_finds_and_remembers_what_was_searched_for() {
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.open("Search Twitch");
	assert_eq!(launched.route(), Route::Search);
	let input = (launched.screen).only(|view| view.kind == Some(NodeKind::TextInput));
	launched.screen.app.edit_text(input, 1, "b");
	launched.open("Bob");
	assert_eq!(launched.route(), channel("bob"));
	launched.back();
	launched.open("Checkers");
	assert_eq!(launched.route(), category("Checkers"));
	launched.back();
	launched.tap("Back");
	assert_eq!(launched.route(), Route::Tab(Tab::Browse));

	launched.open("Search Twitch");
	assert!(launched.screen.says("Recent searches"));
	launched.open("b");
	launched.until_says("Bob");
}

#[test]
fn the_order_chosen_for_the_streams_of_a_category_stays_for_the_next_one() {
	let mut launched = Launched::new();
	let order = |request: &Request| request.body["variables"]["options"]["sort"].clone();
	launched.push(category("Chess"));
	launched.until_says("Ann");
	assert_eq!(order(&launched.received("GameStreams")), "RELEVANCE");
	launched.tap("Recommended For You");
	launched.tap("Viewers: High to Low");
	assert_eq!(order(&launched.received("GameStreams")), "VIEWER_COUNT");

	launched.back();
	launched.push(category("Checkers"));
	launched.until_says("Ann");
	assert!(launched.screen.says("Viewers: High to Low"));
	assert_eq!(order(&launched.received("GameStreams")), "VIEWER_COUNT");

	launched.sign_in("ann");
	launched.push(category("Go"));
	let next = launched.received("GameStreams");
	assert_eq!(next.body["variables"]["id"], "go");
}

#[test]
fn the_following_tab_keeps_its_channels_while_another_is_shown() {
	let mut launched = Launched::new();
	launched.open("Log in with Twitch");
	assert_eq!(launched.route(), Route::Login);
	launched.back();

	launched.sign_in("ann");
	launched.open("Name1, 1234 viewers");
	assert!(launched.shows("live-title"));
	launched.back();
	launched.tap("Close player");
	launched.tap("Offline");
	launched.open("Name2");
	assert_eq!(launched.route(), channel("login2"));
	launched.back();

	launched.select(Tab::Settings);
	launched.select(Tab::Following);
	assert!(launched.screen.says("Title1"));
	assert!(launched.screen.says("Name2"));
}

#[test]
fn the_following_tab_s_streams_open_their_channels_and_categories() {
	let mut launched = Launched::new();
	launched.open("Ann");
	assert_eq!(launched.route(), channel("ann"));
	launched.back();
	launched.open("Chess");
	assert_eq!(launched.route(), category("Chess"));
	launched.back();

	launched.sign_in("ann");
	launched.open("Name1");
	assert_eq!(launched.route(), channel("login1"));
	launched.back();
	launched.open("Chess");
	assert_eq!(launched.route(), Route::CategoryStreams {
		id: "9".into(),
		name: "Chess".into(),
	});
}

#[test]
fn signing_in_and_out_reaches_every_screen() {
	let browse = ["TopGames", "TopStreams", "GameStreams"];
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.push(category("Chess"));
	launched.received_as(None, &browse);
	launched.select(Tab::Following);
	launched.push(channel("shroud"));
	launched.until_says("Sign in to follow");

	for login in ["ann", "bob"] {
		launched.sign_in(login);
		let mut personal = browse.to_vec();
		personal.push("ChatAccess");
		launched.received_as(Some(&format!("OAuth {login}")), &personal);
		launched.until_says("Following");
		launched.select(Tab::Settings);
		launched.until_says(&format!("@{login}"));
		launched.select(Tab::Following);
	}

	launched.select(Tab::Settings);
	launched.open("Sign out of Twitch");
	launched.until_says("Signed out");
	launched.received_as(None, &browse);
	launched.select(Tab::Following);
	launched.until_says("Sign in to follow");
	launched.back();
	assert!(launched.screen.says("Welcome to Iris"));
}

#[test]
fn a_channel_s_snackbar_shows_above_the_navigation_bar() {
	let phone = phone_screen(412., 915., 1.);
	let message = "Could not follow the channel. Twitch answered with an error.";
	let mut launched = Launched::new();
	launched.turn(&phone);
	launched.sign_in("ann");
	launched.push(channel("stranger"));
	launched.open("Follow");
	launched.until_says(message);

	let snackbar = launched.screen.only(|view| view.text == message);
	let snackbar = launched.screen.area(&phone, snackbar);
	for tab in launched.bar() {
		let tab = launched.screen.area(&phone, tab);
		assert!(snackbar.bottom <= tab.top, "{snackbar:?} covers {tab:?}");
	}
}

#[test]
fn each_screen_has_room_for_large_text() {
	// The largest font scale on a phone as wide as most, and a large one on a small phone.
	let phones = [phone_screen(412., 915., 2.), phone_screen(360., 640., 1.5)];
	let mut misfits = Vec::new();
	let mut check = |launched: &mut Launched, screen: &str| {
		for phone in &phones {
			launched.turn(phone);
			let shown = launched.screen.misfits(phone).into_iter();
			misfits.extend(shown.map(|misfit| {
				let (width, scale) = (phone.viewport_size.width, phone.font_scale);
				format!("{screen}, {width} wide at {scale}x: {misfit}")
			}));
		}
	};
	let mut launched = Launched::new();
	launched.until_says("Ann plays");
	check(&mut launched, "live channels");
	launched.tap("Account");
	check(&mut launched, "login offer");
	launched.open("Log in with Twitch");
	check(&mut launched, "login");
	launched.back();

	launched.sign_in("ann");
	launched.until_says("Title1");
	launched.tap("Offline");
	check(&mut launched, "following");
	launched.push(channel("ann"));
	launched.until_says("ANN");
	check(&mut launched, "channel");
	launched.back();

	launched.select(Tab::Browse);
	launched.until_says("Chess");
	check(&mut launched, "browse");
	launched.open("Chess");
	launched.until_says("Ann plays");
	check(&mut launched, "category");
	launched.open("Ann, 1 viewers");
	launched.until_says("Sign in to chat.");
	check(&mut launched, "player");
	launched.back();
	check(&mut launched, "mini-player");
	launched.tap("Close player");
	launched.tap("Back");
	launched.open("Search Twitch");
	let input = (launched.screen).only(|view| view.kind == Some(NodeKind::TextInput));
	launched.screen.app.edit_text(input, 1, "b");
	launched.until_says("Bob");
	check(&mut launched, "search");
	launched.tap("Back");

	launched.select(Tab::Settings);
	check(&mut launched, "settings");
	assert_eq!(misfits, Vec::<String>::new());
}

#[test]
fn the_settings_open_from_the_chat_under_the_player() {
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.open("Chess");
	launched.open("Ann, 1 viewers");
	launched.until_says("Sign in to chat.");
	launched.tap("Chat options");
	launched.tap("Settings");
	assert_eq!(launched.route(), Route::Tab(Tab::Settings));
	assert!(launched.shows("mini-player"));
}

#[test]
fn a_screen_opened_again_is_the_one_on_the_stack_rather_than_another() {
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.push(category("Chess"));
	launched.push(channel("ann"));
	launched.push(channel("ann"));
	let to_ann = [Route::Tab(Tab::Browse), category("Chess"), channel("ann")];
	assert_eq!(launched.routes(Tab::Browse), to_ann);

	launched.push(category("Chess"));
	assert_eq!(launched.routes(Tab::Browse), [
		Route::Tab(Tab::Browse),
		category("Chess")
	]);
	launched.push(channel("ann"));
	launched.push(channel("bob"));
	launched.push(channel("ann"));
	assert_eq!(launched.routes(Tab::Browse), to_ann);
}

#[test]
fn going_back_and_forth_between_a_channel_and_its_stream_leaves_one_screen_of_the_channel() {
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.open("Chess");
	let chess = launched.route();
	launched.open("Ann, 1 viewers");
	for _ in 0..3 {
		launched.tap("Ann");
		launched.tap("Ann plays");
	}
	launched.tap("Ann");
	assert_eq!(launched.routes(Tab::Browse), [
		Route::Tab(Tab::Browse),
		chess,
		channel("ann")
	]);
}

#[test]
fn back_from_the_channel_opened_from_the_player_shows_the_player_again() {
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.open("Chess");
	let chess = launched.route();
	launched.open("Ann, 1 viewers");
	launched.tap("Ann");
	assert_eq!(launched.route(), channel("ann"));
	assert!(launched.shows("mini-player"));

	launched.back();
	assert!(launched.shows("live-title"));
	assert_eq!(launched.route(), chess);
	assert_eq!(launched.bar().len(), 0);

	launched.tap("Ann");
	launched.swipe_back();
	assert!(launched.shows("live-title"), "a completed back gesture");
	assert_eq!(launched.route(), chess);

	launched.tap("Ann");
	launched.select(Tab::Following);
	launched.select(Tab::Browse);
	launched.back();
	assert!(
		launched.shows("mini-player"),
		"a channel that the user came back to from another tab leads to the screen under it"
	);
	assert_eq!(launched.route(), chess);

	launched.tap("Video");
	launched.tap("Ann");
	launched.tap("Close player");
	launched.back();
	assert!(!launched.shows("mini-player"));
	assert!(!launched.shows("live-title"));
	assert_eq!(launched.route(), chess);
}

#[test]
fn opening_a_screen_under_the_channel_from_the_player_leaves_the_player_in_its_bar() {
	let mut launched = Launched::answering(|request| {
		let login = request.body["variables"]["login"].as_str();
		if operation(request) != "ChannelDetails" || login != Some("ann") {
			return answer(request);
		}
		let mut ann = channel_page::channel("ann", &["7"]);
		ann["stream"] = browse::stream("Ann", 1);
		channel_page::details(&ann)
	});
	launched.select(Tab::Browse);
	launched.open("Chess");
	let chess = launched.route();
	launched.open("Ann, 1 viewers");
	launched.tap("Ann");
	launched.until_says("Live now");
	let mut live_category = launched.screen.all(|view| view.text == "Chess")[0];
	while launched.screen.view(live_category).role != Some(Role::Button) {
		live_category = launched.screen.parent(live_category);
	}
	launched.screen.app.click(live_category);
	launched.settle();
	assert_eq!(launched.routes(Tab::Browse), [
		Route::Tab(Tab::Browse),
		chess
	]);
	assert!(launched.shows("mini-player"));
	assert!(!launched.shows("live-title"));
}

#[test]
fn back_from_the_channel_of_a_chatter_shows_their_card_over_the_player_again() {
	let card = "Account created · March 5, 2019";
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.open("Chess");
	launched.open("Ann, 1 viewers");
	launched.until_says("Sign in to chat.");
	launched.tap("Chat options");
	launched.tap("Chatters");
	launched.open("bob");
	launched.until_says(card);
	launched.tap("@bob");
	assert_eq!(launched.route(), channel("bob"));
	assert!(launched.shows("mini-player"));

	launched.back();
	assert!(launched.shows("live-title"));
	assert!(launched.screen.says(card));
	launched.back();
	assert!(!launched.screen.says(card));
	assert!(launched.shows("live-title"));
}

#[test]
fn the_back_gesture_and_a_pull_show_the_tabs_and_their_bar_under_the_player() {
	let mut launched = Launched::new();
	launched.select(Tab::Browse);
	launched.open("Chess");
	launched.open("Ann, 1 viewers");
	let shows_under = |launched: &Launched| {
		let bar = launched.bar();
		let shows = launched.shows("category-title");
		assert_eq!(
			bar.len() == Tab::ALL.len(),
			shows,
			"the bar shows with the tabs"
		);
		shows
	};
	assert!(
		!shows_under(&launched),
		"the player has the window to itself"
	);
	let player = launched.back_handler().expect("the player takes back");
	let back = launched.screen.view(player).back_value;
	let back = back.expect("the back gesture moves the player");

	for (number, shows) in [(0.3, true), (0., false), (-0.3, true), (0., false)] {
		launched.screen.move_value(back, number);
		assert_eq!(shows_under(&launched), shows, "back at {number}");
	}
	launched.screen.move_value(back, 0.3);
	let shown = launched.screen.all(|_| true);
	let at = |node| {
		let at = shown.iter().position(|&shown| shown == node);
		at.expect("the bar and the player are shown")
	};
	let bar = launched.bar();
	assert!(
		bar.iter().all(|&item| at(item) < at(player)),
		"the player is drawn over the bar"
	);
	launched.screen.move_value(back, 0.);

	let video = launched.screen.app.find_tag("video").unwrap();
	let place = launched.screen.parent(video);
	let pull = launched.screen.view(place).drags;
	let pull = pull.expect("the video is pulled down");
	let title = |launched: &mut Launched| {
		let title = launched.screen.app.find_tag("category-title").unwrap();
		launched.screen.area(&launched.environment, title).top
	};
	let mut titles = Vec::new();
	for snap in [0, 1] {
		launched.screen.app.drag_started(pull);
		launched.settle();
		assert!(shows_under(&launched), "pulled");
		titles.push(title(&mut launched));
		let number = [0., 1.][snap];
		launched.screen.move_value(pull, number);
		let settled = DragEnded::Settled {
			snap: Some(snap),
			number,
		};
		launched.screen.app.drag_ended(pull, settled);
		launched.settle();
		assert_eq!(shows_under(&launched), snap == 1, "let go");
	}

	let bar = launched.screen.app.find_tag("mini-player").unwrap();
	let bar = launched.screen.area(&launched.environment, bar);
	for tab in launched.bar() {
		let tab = launched.screen.area(&launched.environment, tab);
		assert!(bar.bottom <= tab.top, "{bar:?} covers {tab:?}");
	}
	titles.push(title(&mut launched));
	assert!(
		titles
			.windows(2)
			.all(|titles| (titles[0] - titles[1]).abs() < 1.),
		"the tabs stay where they are: {titles:?}"
	);
}
