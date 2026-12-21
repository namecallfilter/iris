mod twitch;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::android::Role;
use gpui::prelude::*;
use gpui::{App, Entity, WindowAppearance};
use gpui_android_wire::{Batch, NodeKind, Op, PropId};
use serde_json::{Value, json};

use self::twitch::{Request, Twitch};
use super::feed_list::LANE_GAP;
use super::{BrowseCallbacks, BrowseScreen, CategoryStreamsScreen, SearchScreen};
use crate::api::TwitchClient;
use crate::settings::{BrowsePreferences, Preferences, PreferencesStore};
use crate::ui::tests::screen::{Screen, phone_screen};
use crate::ui::{BrowseCategory, StreamSort, spacing};

/// Stands for the version of a list after its last splice.
const LATEST: u32 = u32::MAX;

const RECOMMENDED: &str = "Recommended For You";
const MOST_VIEWERS: &str = "Viewers: High to Low";
const UNAVAILABLE: &str = "Twitch answered with HTTP status 503";

/// A phone that shows one screen of Browse, and the Twitch that it talks to.
struct Phone {
	screen: Screen,
	twitch: Twitch,
	/// The requests that no test has looked at.
	waiting: Vec<Request>,
	preferences: Entity<PreferencesStore>,
	/// Where the screen asked the app to go.
	opened: Rc<RefCell<Vec<String>>>,
	/// How often the user has edited the search field.
	edits: u32,
}

impl Phone {
	fn open<V: Render>(
		kept: Preferences,
		new: impl FnOnce(TwitchClient, Entity<PreferencesStore>, BrowseCallbacks, &mut App) -> Entity<V>,
	) -> Self {
		let twitch = Twitch::start();
		let client = TwitchClient::with_endpoint(&twitch.endpoint).unwrap();
		let opened = Rc::default();
		let callbacks = callbacks(&opened);
		let mut store = None;
		let screen = Screen::with_state(
			WindowAppearance::Dark,
			|cx| {
				let preferences = cx.new(|_| PreferencesStore::default());
				preferences.update(cx, |store, cx| store.update(|changed| *changed = kept, cx));
				store = Some(preferences.clone());
				new(client, preferences, callbacks, cx)
			},
			|view, _, _| view.clone(),
		);
		Self {
			screen,
			twitch,
			waiting: Vec::new(),
			preferences: store.unwrap(),
			opened,
			edits: 0,
		}
	}

	fn browse() -> Self {
		Self::browse_with(Preferences::default())
	}

	fn browse_with(kept: Preferences) -> Self {
		let mut phone = Self::open(kept, |client, preferences, callbacks, cx| {
			cx.new(|cx| BrowseScreen::new(client, preferences, callbacks, cx))
		});
		phone.look_at(0..2);
		phone
	}

	fn category() -> Self {
		let chess = BrowseCategory {
			id: "chess".into(),
			name: "Chess".into(),
			..BrowseCategory::default()
		};
		let mut phone = Self::open(
			Preferences::default(),
			|client, preferences, callbacks, cx| {
				cx.new(|cx| CategoryStreamsScreen::new(client, preferences, chess, callbacks, cx))
			},
		);
		phone.look_at(0..2);
		phone
	}

	fn search() -> Self {
		Self::open(
			Preferences::default(),
			|client, preferences, callbacks, cx| {
				cx.new(|cx| SearchScreen::new(client, preferences, callbacks, cx))
			},
		)
	}

	/// Has the host show the rows `rows` of the list.
	fn look_at(&mut self, rows: Range<u32>) {
		let list = self.screen.list();
		self.screen.app.list_range(list, LATEST, rows);
		self.screen.sync();
	}

	/// Runs the app for a moment.
	fn run(&mut self) {
		let moment = self.screen.app.update(|cx| {
			let executor = cx.background_executor();
			executor.timer(Duration::from_millis(5))
		});
		self.screen.app.block_on(moment);
		self.screen.sync();
		self.waiting.extend(self.twitch.take_requests());
	}

	/// Runs the app until it has asked Twitch for `operation`.
	fn request(&mut self, operation: &str) -> Request {
		let start = Instant::now();
		loop {
			let mut waiting = self.waiting.iter();
			if let Some(at) = waiting.position(|request| request.operation == operation) {
				return self.waiting.remove(at);
			}
			assert!(
				start.elapsed() < Duration::from_secs(10),
				"the app asks for {operation}"
			);
			self.run();
		}
	}

	/// Runs the app until it shows `text`.
	fn wait_for(&mut self, text: &str) {
		let start = Instant::now();
		while !self.shows(text) {
			let shown = self.screen.texts();
			assert!(
				start.elapsed() < Duration::from_secs(10),
				"{shown:?} has {text:?}"
			);
			self.run();
		}
	}

	/// Runs the app for long enough that it would have sent what it has to send.
	fn assert_sends_nothing(&mut self) {
		for _ in 0..20 {
			self.run();
		}
		let sent: Vec<_> = self.waiting.iter().map(|sent| &sent.operation).collect();
		assert!(sent.is_empty(), "the app asks for {sent:?}");
	}

	fn shows(&self, text: &str) -> bool {
		self.screen.has(|view| view.text == text)
	}

	fn is_loading(&self) -> bool {
		self.screen.has(|view| view.label == "Loading")
	}

	/// Those of the texts shown that `names` gives, in the order they are shown in.
	fn shown_of(&self, names: &[&str]) -> Vec<&str> {
		let mut shown = self.screen.texts();
		shown.retain(|text| names.contains(text));
		shown
	}

	fn type_text(&mut self, text: &str) {
		let field = self
			.screen
			.only(|view| view.kind == Some(NodeKind::TextInput));
		self.edits += 1;
		self.screen.app.edit_text(field, self.edits, text);
		self.screen.sync();
	}

	fn choose_sort(&mut self, from: &str, to: &str) {
		self.screen.tap(from);
		self.screen.tap(to);
	}

	/// The preferences as the app has them now.
	fn kept(&mut self) -> Preferences {
		let store = self.preferences.clone();
		(self.screen.app).update(|cx| store.read(cx).preferences().clone())
	}

	/// Presses the keyboard's search key in the search field, which says `text`. What the app makes
	/// of it is left for the next sync.
	fn submit(&mut self, text: &str) {
		let field = self
			.screen
			.only(|view| view.kind == Some(NodeKind::TextInput));
		self.screen.app.submit_text(field, self.edits, text);
	}

	/// Types `query` and waits until its channels are shown.
	fn search_for(&mut self, query: &str) {
		let found = format!("{query} channel");
		self.type_text(query);
		self.request("SearchChannels")
			.answer(&channels(&[(&found, None)]));
		self.look_at(0..2);
		self.wait_for(&found);
	}

	fn assert_remembers(&mut self, queries: &[&str]) {
		assert_eq!(self.kept().recent_searches.queries(), queries);
	}

	fn take_opened(&self) -> Vec<String> {
		self.opened.take()
	}
}

fn callbacks(opened: &Rc<RefCell<Vec<String>>>) -> BrowseCallbacks {
	let log = |what: &'static str| {
		let opened = Rc::clone(opened);
		move |name: &str| opened.borrow_mut().push(format!("{what} {name}"))
	};
	let (channel, stream, category) = (log("channel"), log("stream"), log("category"));
	let (search, back) = (log("search"), log("back"));
	BrowseCallbacks {
		on_open_channel: Rc::new(move |login, _, _| channel(login)),
		on_open_live_stream: Rc::new(move |stream_of, _, _| stream(&stream_of.login)),
		on_open_category: Rc::new(move |opened, _, _| {
			category(&format!("{} {}", opened.id, opened.name));
		}),
		on_open_search: Rc::new(move |_, _| search("")),
		on_back: Rc::new(move |_, _| back("")),
	}
}

/// A page of `nodes`, the cursor of each of which is its id.
pub fn page(nodes: &[Value], has_next_page: bool) -> Value {
	let edges = nodes
		.iter()
		.map(|node| json!({"cursor": node["id"], "node": node}));
	json!({
		"edges": edges.collect::<Vec<_>>(),
		"pageInfo": {"hasNextPage": has_next_page},
	})
}

fn categories(ids: Range<u32>) -> Vec<Value> {
	ids.map(|id| category(&id.to_string())).collect()
}

pub fn category(name: &str) -> Value {
	json!({
		"id": name.to_lowercase(),
		"displayName": name,
		"boxArtURL": "https://cdn/{width}x{height}.jpg",
		"viewersCount": 5000,
	})
}

fn user(name: &str) -> Value {
	json!({
		"id": name.to_lowercase(),
		"login": name.to_lowercase(),
		"displayName": name,
		"isPartner": true,
		"profileImageURL": null,
	})
}

pub fn stream(name: &str, viewers: u32) -> Value {
	let mut broadcaster = user(name);
	broadcaster["broadcastSettings"] = json!({"title": format!("{name} plays")});
	json!({
		"id": name.to_lowercase(),
		"createdAt": "2026-01-01T00:00:00Z",
		"viewersCount": viewers,
		"previewImageURL": null,
		"freeformTags": [],
		"game": {"id": "chess", "displayName": "Chess"},
		"broadcaster": broadcaster,
	})
}

pub fn streams_of_category(streams: &[Value], has_next_page: bool) -> Value {
	json!({"game": {"streams": page(streams, has_next_page)}})
}

/// The channels that a search finds, each with its stream if it is live.
pub fn channels(found: &[(&str, Option<u32>)]) -> Value {
	let edges = found.iter().map(|&(name, viewers)| {
		let mut user = user(name);
		user["stream"] = viewers.map_or(Value::Null, |viewers| stream(name, viewers));
		json!({"node": {"content": {
			"__typename": "SearchSuggestionChannel",
			"isLive": viewers.is_some(),
			"user": user,
		}}})
	});
	json!({"searchSuggestions": {"edges": edges.collect::<Vec<_>>()}})
}

pub fn found_categories(names: &[&str], has_next_page: bool) -> Value {
	let found: Vec<_> = names.iter().map(|name| category(name)).collect();
	json!({"searchCategories": page(&found, has_next_page)})
}

#[test]
fn pages_of_recommended_categories_that_overlap_show_each_category_once() {
	let mut phone = Phone::browse();
	assert!(phone.is_loading());
	let first = phone.request("TopGames");
	assert_eq!(first.variables["after"], Value::Null);
	first.answer(&json!({"games": page(&categories(1..13), true)}));
	phone.wait_for("1");
	phone.look_at(0..14);

	// Four lines of tiles end within the lines that the next page loads ahead of.
	let second = phone.request("TopGames");
	assert_eq!(second.variables["after"], "8");
	second.answer(&json!({"games": page(&categories(9..21), false)}));
	phone.wait_for("13");
	phone.look_at(0..22);

	let names: Vec<_> = (1..21).map(|id| id.to_string()).collect();
	let names: Vec<_> = names.iter().map(String::as_str).collect();
	assert_eq!(phone.shown_of(&names), names);
}

#[test]
fn the_categories_fill_three_lanes_under_what_spans_them() {
	let mut phone = Phone::browse();
	phone
		.request("TopGames")
		.answer(&json!({"games": page(&categories(1..6), false)}));
	phone.wait_for("1");
	phone.look_at(0..7);
	let names = ["1", "2", "3", "4", "5"];
	assert_eq!(phone.shown_of(&names), names);
	let grid = phone.screen.view(phone.screen.list());
	assert_eq!(grid.lanes, Some(3));
	assert_eq!(grid.full_span_rows, [0, 6]);
}

#[test]
fn the_tiles_of_a_grid_are_as_wide_as_each_other_and_line_up_with_what_spans_its_lanes() {
	let mut phone = Phone::browse();
	phone
		.request("TopGames")
		.answer(&json!({"games": page(&categories(1..4), false)}));
	phone.wait_for("1");
	phone.look_at(0..5);
	let width = 412.;
	let screen = phone_screen(width, 915., 1.);
	let tiles = ["1", "2", "3"].map(|name| {
		let tile = phone.screen.taps(name).unwrap();
		phone.screen.area(&screen, tile)
	});
	// A frame is rounded to whole dp.
	let near = |a: f32, b: f32| (a - b).abs() <= 1.;
	let widths = tiles.map(|tile| tile.right - tile.left);
	assert!(
		widths.iter().all(|&tile| near(tile, widths[0])),
		"{widths:?}"
	);
	let gaps = [
		tiles[1].left - tiles[0].right,
		tiles[2].left - tiles[1].right,
	];
	assert!(
		gaps.iter().all(|&gap| near(gap, f32::from(LANE_GAP))),
		"{gaps:?}"
	);
	let sides = [tiles[0].left, width - tiles[2].right];
	assert!(
		sides.iter().all(|&side| near(side, f32::from(spacing::LG))),
		"{sides:?}"
	);
	let [first, last] = ["Categories", "Live Channels"].map(|section| {
		let tab = phone.screen.taps(section).unwrap();
		phone.screen.area(&screen, tab)
	});
	let edges = [first.left, last.right];
	assert!(
		near(edges[0], tiles[0].left) && near(edges[1], tiles[2].right),
		"{edges:?}"
	);
}

#[test]
fn the_next_page_loads_once_the_user_nears_the_end() {
	let mut phone = Phone::category();
	let names: Vec<_> = (0..30).map(|at| format!("Ann{at}")).collect();
	let streams: Vec<_> = names.iter().map(|name| stream(name, 1)).collect();
	phone
		.request("GameStreams")
		.answer(&streams_of_category(&streams, true));
	phone.wait_for("Ann0");
	phone.look_at(0..32);
	phone.assert_sends_nothing();

	let list = phone.screen.list();
	phone.screen.app.list_scroll(list, LATEST, 20..28, 0.);
	phone.screen.sync();
	assert!(phone.is_loading());
	let next = phone.request("GameStreams");
	assert_eq!(next.variables["after"], "ann29");
	next.answer(&streams_of_category(
		&[stream("Ann29", 1), stream("Zoe", 1)],
		false,
	));
	phone.wait_for("Zoe");
	assert!(!phone.is_loading());
	assert_eq!(phone.shown_of(&["Ann29", "Zoe"]), ["Ann29", "Zoe"]);
	phone.assert_sends_nothing();
}

#[test]
fn a_cursor_that_leads_back_ends_the_list() {
	let mut phone = Phone::category();
	phone
		.request("GameStreams")
		.answer(&streams_of_category(&[stream("Ann", 1)], true));
	phone.request("GameStreams").answer(&streams_of_category(
		&[stream("Bob", 1), stream("Ann", 1)],
		true,
	));
	phone.wait_for("Bob");
	phone.assert_sends_nothing();
	assert_eq!(phone.shown_of(&["Ann", "Bob"]), ["Ann", "Bob"]);
}

#[test]
fn another_order_takes_the_place_of_the_one_that_loads() {
	let mut phone = Phone::category();
	let recommended = phone.request("GameStreams");
	assert_eq!(recommended.variables["id"], "chess");
	assert_eq!(recommended.variables["options"]["sort"], "RELEVANCE");

	phone.choose_sort(RECOMMENDED, MOST_VIEWERS);
	recommended.assert_aborted();
	assert!(phone.is_loading());
	let sorted = phone.request("GameStreams");
	assert_eq!(sorted.variables["options"]["sort"], "VIEWER_COUNT");
	sorted.answer(&streams_of_category(
		&[stream("Ann", 1), stream("Bob", 3), stream("Cat", 2)],
		false,
	));
	phone.wait_for("Bob");
	phone.look_at(0..5);
	assert_eq!(phone.shown_of(&["Ann", "Bob", "Cat"]), [
		"Bob", "Cat", "Ann"
	]);
	assert!(phone.shows(MOST_VIEWERS));
}

#[test]
fn every_order_of_a_category_is_one_that_twitch_has() {
	let mut phone = Phone::category();
	phone.request("GameStreams").assert_still_runs();
	let mut last = RECOMMENDED;
	for (sort, value) in [
		(MOST_VIEWERS, "VIEWER_COUNT"),
		("Viewers: Low to High", "VIEWER_COUNT_ASC"),
		("Recently Started", "RECENT"),
		(RECOMMENDED, "RELEVANCE"),
	] {
		phone.choose_sort(last, sort);
		last = sort;
		let sorted = phone.request("GameStreams");
		assert_eq!(sorted.variables["options"]["sort"], value);
	}
}

#[test]
fn a_pull_loads_again_and_keeps_what_is_shown_until_then() {
	let mut phone = Phone::category();
	phone
		.request("GameStreams")
		.answer(&streams_of_category(&[stream("Ann", 1)], true));
	let next = phone.request("GameStreams");
	phone.wait_for("Ann");

	phone.screen.pull();
	next.assert_aborted();
	let failing = phone.request("GameStreams");
	assert_eq!(failing.variables["after"], Value::Null);
	assert!(phone.shows("Ann"));
	failing.fail();
	phone.wait_for(UNAVAILABLE);

	let next = phone.request("GameStreams");
	assert_eq!(next.variables["after"], "ann");
	next.answer(&streams_of_category(&[stream("Bob", 1)], false));
	phone.look_at(0..3);
	phone.wait_for("Bob");
	assert!(phone.shows("Ann"));
	assert!(phone.shows(UNAVAILABLE));

	phone.screen.pull();
	phone
		.request("GameStreams")
		.answer(&streams_of_category(&[stream("Cat", 1)], false));
	phone.wait_for("Cat");
	assert_eq!(phone.shown_of(&["Ann", "Bob", "Cat"]), ["Cat"]);
	assert!(!phone.shows(UNAVAILABLE));
}

#[test]
fn a_page_that_does_not_load_waits_for_the_user_to_try_again() {
	let mut phone = Phone::category();
	phone.request("GameStreams").fail();
	phone.wait_for(UNAVAILABLE);
	assert!(!phone.is_loading());
	phone.assert_sends_nothing();

	phone.screen.tap("Try again");
	phone
		.request("GameStreams")
		.answer(&streams_of_category(&[stream("Ann", 1)], true));
	phone.wait_for("Ann");
	assert!(!phone.shows(UNAVAILABLE));

	let next = phone.request("GameStreams");
	assert_eq!(next.variables["after"], "ann");
	next.fail();
	phone.wait_for(UNAVAILABLE);
	phone.assert_sends_nothing();
	assert!(phone.shows("Ann"));

	phone.screen.tap("Try again");
	let next = phone.request("GameStreams");
	assert_eq!(next.variables["after"], "ann");
	next.answer(&streams_of_category(&[stream("Bob", 1)], false));
	phone.wait_for("Bob");
	assert_eq!(phone.shown_of(&["Ann", "Bob"]), ["Ann", "Bob"]);
	assert!(!phone.shows(UNAVAILABLE));
}

#[test]
fn a_list_without_items_says_so() {
	let mut phone = Phone::category();
	phone
		.request("GameStreams")
		.answer(&streams_of_category(&[], false));
	phone.wait_for("No live channels streaming Chess.");

	let mut phone = Phone::browse();
	phone
		.request("TopGames")
		.answer(&json!({"games": page(&[], false)}));
	phone.wait_for("No categories found.");
	phone
		.request("TopStreams")
		.answer(&json!({"streams": page(&[], false)}));
	phone.screen.tap("Live Channels");
	phone.look_at(0..2);
	phone.wait_for("No live channels found.");
}

#[test]
fn a_screen_reader_is_told_that_the_lists_of_browse_are_tabs() {
	let mut phone = Phone::browse();
	phone.wait_for("Categories");
	let is_selected = |phone: &Phone, name: &str| {
		let view = phone.screen.view(phone.screen.taps(name).unwrap());
		assert_eq!(view.role, Some(Role::Tab), "{name:?} is a tab");
		view.is(PropId::Selected)
	};
	assert!(is_selected(&phone, "Categories") && !is_selected(&phone, "Live Channels"));
	phone.screen.tap("Live Channels");
	phone.look_at(0..2);
	assert!(!is_selected(&phone, "Categories") && is_selected(&phone, "Live Channels"));
}

#[test]
fn browse_keeps_both_of_its_lists() {
	let mut phone = Phone::browse();
	phone
		.request("TopGames")
		.answer(&json!({"games": page(&[category("Chess")], false)}));
	phone
		.request("TopStreams")
		.answer(&json!({"streams": page(&[stream("Ann", 1)], false)}));
	phone.wait_for("Chess");
	assert!(!phone.shows("Ann"));

	phone.screen.tap("Live Channels");
	phone.look_at(0..2);
	phone.wait_for("Ann");
	phone.choose_sort(RECOMMENDED, MOST_VIEWERS);
	let sorted = phone.request("TopStreams");
	assert_eq!(sorted.variables["options"]["sort"], "VIEWER_COUNT");

	phone.screen.tap("Categories");
	phone.look_at(0..3);
	assert!(phone.shows(RECOMMENDED));
	assert!(phone.shows("Chess"));
	phone.assert_sends_nothing();
}

#[test]
fn each_list_of_browse_starts_in_the_order_that_the_user_chose_for_it() {
	let mut phone = Phone::browse();
	phone.choose_sort(RECOMMENDED, MOST_VIEWERS);
	phone.screen.tap("Live Channels");
	phone.look_at(0..2);
	phone.choose_sort(RECOMMENDED, "Recently Started");
	let kept = phone.kept();
	assert_eq!(kept.browse, BrowsePreferences {
		category_sort: StreamSort::ViewersHighToLow,
		live_channel_sort: StreamSort::RecentlyStarted,
		category_stream_sort: StreamSort::RecommendedForYou,
	});

	let mut phone = Phone::browse_with(kept);
	assert!(phone.shows(MOST_VIEWERS));
	let categories = phone.request("TopGames");
	assert_eq!(categories.variables["options"]["sort"], "VIEWER_COUNT");
	let streams = phone.request("TopStreams");
	assert_eq!(streams.variables["options"]["sort"], "RECENT");
}

#[test]
fn browse_opens_what_is_tapped() {
	let mut phone = Phone::browse();
	phone
		.request("TopGames")
		.answer(&json!({"games": page(&[category("Chess")], false)}));
	phone
		.request("TopStreams")
		.answer(&json!({"streams": page(&[stream("Ann", 1)], false)}));
	phone.wait_for("Chess");
	phone.screen.tap("Chess");
	phone.screen.tap("Search Twitch");
	assert_eq!(phone.take_opened(), ["category chess Chess", "search "]);

	phone.screen.tap("Live Channels");
	phone.look_at(0..2);
	phone.wait_for("Ann");
	phone.screen.tap("Ann");
	phone.screen.tap("Ann, 1 viewers");
	phone.screen.tap("Chess");
	assert_eq!(phone.take_opened(), [
		"channel ann",
		"stream ann",
		"category chess Chess"
	]);
}

#[test]
fn a_category_goes_back_and_opens_its_streams() {
	let mut phone = Phone::category();
	phone
		.request("GameStreams")
		.answer(&streams_of_category(&[stream("Ann", 1)], false));
	phone.wait_for("Ann");
	phone.screen.tap("Ann, 1 viewers");
	phone.screen.tap("Back");
	assert_eq!(phone.take_opened(), ["stream ann", "back "]);
}

#[test]
fn a_screen_that_goes_aborts_its_requests() {
	let mut phone = Phone::browse();
	let requests = [phone.request("TopGames"), phone.request("TopStreams")];
	drop(phone.screen);
	for request in requests {
		request.assert_aborted();
	}
}

#[test]
fn only_the_query_that_the_user_stops_at_is_sent() {
	let mut phone = Phone::search();
	for query in ["c", "ch", "che", "chess"] {
		phone.type_text(query);
	}
	phone.look_at(0..2);
	assert!(phone.is_loading());
	let categories = phone.request("SearchCategories");
	assert_eq!(categories.variables["query"], "chess");
	let channels = phone.request("SearchChannels");
	assert_eq!(channels.variables["queryFragment"], "chess");

	phone.type_text("chess ");
	phone.assert_sends_nothing();
	categories.assert_still_runs();
	channels.assert_still_runs();
}

#[test]
fn a_new_query_aborts_the_requests_of_the_one_before_it() {
	let mut phone = Phone::search();
	phone.type_text("chess");
	let old_categories = phone.request("SearchCategories");
	let old_channels = phone.request("SearchChannels");

	phone.type_text("go");
	old_categories.assert_aborted();
	old_channels.assert_aborted();
	let categories = phone.request("SearchCategories");
	assert_eq!(categories.variables["query"], "go");
	categories.answer(&found_categories(&["Go"], false));
	phone
		.request("SearchChannels")
		.answer(&channels(&[("Gopher", None)]));
	phone.look_at(0..2);
	phone.wait_for("Go");
	phone.wait_for("Gopher");
}

#[test]
fn results_of_the_query_before_are_gone_with_it() {
	let mut phone = Phone::search();
	phone.type_text("chess");
	phone
		.request("SearchCategories")
		.answer(&found_categories(&["Chess"], false));
	phone
		.request("SearchChannels")
		.answer(&channels(&[("Chesster", None)]));
	phone.look_at(0..2);
	phone.wait_for("Chess");
	phone.wait_for("Chesster");
	let box_art = "https://cdn/300x400.jpg";
	assert!(phone.screen.has(|view| view.image == box_art));

	phone.type_text("go");
	assert_eq!(phone.shown_of(&["Chess", "Chesster"]), [""; 0]);
	phone.look_at(0..2);
	assert!(phone.is_loading());

	phone.screen.tap("Clear");
	assert!(phone.shows("Recent searches"));
	phone.assert_sends_nothing();
}

#[test]
fn a_query_is_remembered_once_its_channels_have_loaded() {
	let mut phone = Phone::search();
	phone.type_text("chess");
	phone.look_at(0..2);
	phone
		.request("SearchCategories")
		.answer(&found_categories(&["Chess"], false));
	phone.wait_for("Chess");
	phone.request("SearchChannels").fail();
	phone.wait_for(UNAVAILABLE);
	phone.assert_remembers(&[]);

	phone.screen.tap("Try again");
	phone.request("SearchChannels").answer(&channels(&[]));
	phone.wait_for("No matching channels.");
	phone.assert_remembers(&["chess"]);

	phone.type_text("");
	assert_eq!(phone.shown_of(&["chess"]), ["chess"]);
}

#[test]
fn a_query_is_remembered_once_it_is_submitted_or_one_of_its_results_is_opened() {
	let mut phone = Phone::search();
	phone.type_text("chess");
	phone.submit("chess");
	phone.type_text("go");
	phone
		.request("SearchCategories")
		.answer(&found_categories(&["Go"], false));
	phone.look_at(0..2);
	phone.wait_for("Go");
	phone.assert_remembers(&["chess"]);
	phone.screen.tap("Go");
	phone.type_text("typed but not searched for");
	phone.type_text("");
	phone.assert_remembers(&["go", "chess"]);
	assert_eq!(phone.shown_of(&["go", "chess"]), ["go", "chess"]);
}

#[test]
fn a_search_that_is_typed_with_pauses_is_remembered_as_it_ends_up() {
	let mut phone = Phone::search();
	for query in ["che", "ches", "chses", "chess"] {
		phone.search_for(query);
		phone.assert_remembers(&[query]);
	}
	phone.search_for("go");
	phone.assert_remembers(&["go", "chess"]);

	phone.search_for("god");
	phone.type_text("god of war");
	phone.submit("god of war");
	phone.type_text("");
	phone.assert_remembers(&["god of war", "chess"]);
}

#[test]
fn a_search_that_the_user_goes_back_to_is_still_the_same_one() {
	let mut phone = Phone::search();
	phone.search_for("chess");
	phone.type_text("chessb");
	phone.type_text("chess");
	phone.look_at(0..2);
	phone.wait_for("chess channel");
	phone.assert_remembers(&["chess"]);
	phone.search_for("chessboxing");
	phone.assert_remembers(&["chessboxing"]);
}

#[test]
fn what_the_user_searched_for_before_stays_as_they_type_past_it() {
	let mut phone = Phone::search();
	for query in ["Che", "go"] {
		phone.type_text(query);
		phone.submit(query);
	}
	phone.type_text("");
	for query in ["ch", "che", "ches", "chess"] {
		phone.search_for(query);
	}
	phone.assert_remembers(&["chess", "che", "go"]);

	phone.submit("chess");
	phone.search_for("chessboxing");
	phone.assert_remembers(&["chessboxing", "chess", "che", "go"]);
}

#[test]
fn a_recent_search_is_searched_for_again_until_the_user_clears_them() {
	let mut phone = Phone::search();
	phone.type_text("chess");
	phone.submit("chess");
	phone.type_text("");
	phone.screen.tap("chess");
	assert!(!phone.shows("Recent searches"));
	let searched = phone.request("SearchCategories");
	assert_eq!(searched.variables["query"], "chess");

	phone.screen.tap("Clear");
	assert!(phone.shows("Recent searches"));
	phone.screen.tap("Clear");
	assert!(phone.shows("Find channels and categories on Twitch."));
	assert_eq!(phone.kept().recent_searches.queries(), [""; 0]);
}

#[test]
fn what_is_under_the_search_bar_starts_as_far_below_it_as_its_text_makes_it_tall() {
	let mut phone = Phone::search();
	let header = phone.screen.only(|view| view.is(PropId::TrackedFrame));
	let hint = (phone.screen).only(|view| view.text == "Find channels and categories on Twitch.");
	let gaps = [1., 2.].map(|font_scale| {
		let screen = phone_screen(412., 915., font_scale);
		let header = phone.screen.area(&screen, header);
		phone.screen.area(&screen, hint).top - header.bottom
	});
	assert_eq!(gaps[0], gaps[1]);
}

#[test]
fn a_recent_search_can_be_removed_without_searching_for_it() {
	let mut phone = Phone::search();
	for query in ["chess", "go"] {
		phone.type_text(query);
		phone.submit(query);
	}
	phone.type_text("");
	phone.screen.tap("Remove chess");
	assert_eq!(phone.kept().recent_searches.queries(), ["go"]);
	assert_eq!(phone.shown_of(&["go", "chess"]), ["go"]);
}

#[test]
fn the_search_bar_is_back_once_the_query_is_empty() {
	let mut phone = Phone::search();
	let slid_by = |phone: &Phone| {
		let header = phone.screen.only(|view| view.slides.is_some());
		phone.screen.view(header).slides.map(|(offset, _)| offset)
	};
	phone.type_text("chess");
	let offset_of_results = slid_by(&phone);

	phone.type_text("");
	assert!(phone.shows("Find channels and categories on Twitch."));
	assert_ne!(
		slid_by(&phone),
		offset_of_results,
		"the offset of a list that is gone stays where it was"
	);
}

#[test]
fn live_channels_are_found_before_those_that_are_offline() {
	let mut phone = Phone::search();
	phone.type_text("a");
	phone.look_at(0..2);
	phone
		.request("SearchCategories")
		.answer(&found_categories(&[], false));
	phone.request("SearchChannels").answer(&channels(&[
		("Ann", None),
		("Abe", Some(2)),
		("Amy", Some(3)),
		("Ada", None),
	]));
	phone.wait_for("Ann");
	assert_eq!(phone.shown_of(&["Ann", "Abe", "Amy", "Ada", "Offline"]), [
		"Amy", "Abe", "Ann", "Offline", "Ada", "Offline"
	]);
	phone.wait_for("No matching categories.");
	let screen = phone_screen(412., 915., 1.);
	let initials = phone.screen.all(|view| view.text == "A");
	let widths = initials.iter().map(|&initials| {
		let picture = phone.screen.parent(initials);
		let picture = phone.screen.area(&screen, picture);
		picture.right - picture.left
	});
	assert_eq!(widths.collect::<Vec<_>>(), [48.; 4], "no ring takes room");

	phone.screen.tap("Amy");
	phone.screen.tap("Ann");
	phone.screen.tap("Abe's channel");
	phone.screen.tap("Back");
	assert_eq!(phone.take_opened(), [
		"stream amy",
		"channel ann",
		"channel abe",
		"back "
	]);
}

#[test]
fn each_half_of_a_search_loads_on_its_own() {
	let mut phone = Phone::search();
	phone.type_text("chess");
	phone.look_at(0..2);
	phone.request("SearchChannels").fail();
	phone.wait_for(UNAVAILABLE);
	assert!(phone.is_loading());
	phone
		.request("SearchCategories")
		.answer(&found_categories(&["Chess"], true));
	phone.wait_for("Chess");
	assert!(phone.shows(UNAVAILABLE));

	let next = phone.request("SearchCategories");
	assert_eq!(next.variables["after"], "chess");
	next.answer(&found_categories(&["Chess", "Chessboxing"], false));
	phone.wait_for("Chessboxing");
	let found = ["Chess", "Chessboxing"];
	assert_eq!(phone.shown_of(&found), found);

	phone.screen.tap("Try again");
	phone.request("SearchChannels").answer(&channels(&[]));
	phone.wait_for("No matching channels.");
	assert!(!phone.shows(UNAVAILABLE));
	assert_eq!(phone.shown_of(&found), found);

	phone.screen.tap("Chess");
	assert_eq!(phone.take_opened(), ["category chess Chess"]);
}

#[test]
fn the_keyboard_s_search_key_hides_the_keyboard() {
	let mut phone = Phone::search();
	phone.type_text("chess");
	phone.submit("chess");
	let batches = phone.screen.app.take_batches();
	let mut batches = batches.iter().map(|bytes| Batch::parse(bytes).unwrap());
	assert!(batches.any(|batch| batch.ops().any(|op| matches!(op, Op::Blur { .. }))));
}
