use std::cell::OnceCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{App, Entity, Window, WindowAppearance, div};
use gpui_android_wire::{NodeKind, PropId};
use serde_json::Value;

use super::screen::{Screen, View};
use super::twitch::{Request, Twitch};
use crate::api::{Session, TwitchClient};
use crate::engagement::{
	ChannelPointsBonusButton, EngagementChannel, EngagementController, MilestoneShareBanner,
	PollCard, PredictionCard,
};
use crate::settings::{ChatPreferences, PreferencesStore};

const PATIENCE: Duration = Duration::from_secs(10);

/// A phone that shows every card and view of the module for one controller, one under the other,
/// and the Twitch that it talks to.
pub struct Phone {
	pub screen: Screen,
	pub client: TwitchClient,
	controller: Entity<EngagementController>,
	preferences: Entity<PreferencesStore>,
	twitch: Twitch,
	/// The requests that no test has looked at.
	waiting: Vec<Request>,
}

struct Views {
	controller: Entity<EngagementController>,
	preferences: Entity<PreferencesStore>,
	poll: Entity<PollCard>,
	prediction: Entity<PredictionCard>,
	bonus: Entity<ChannelPointsBonusButton>,
	milestone: Entity<MilestoneShareBanner>,
}

impl Views {
	fn new(client: TwitchClient, window: &mut Window, cx: &mut App) -> Self {
		let preferences = cx.new(|_| PreferencesStore::default());
		let controller =
			cx.new(|cx| EngagementController::new(client, preferences.clone(), window, cx));
		Self {
			poll: cx.new(|_| PollCard::new(controller.clone())),
			prediction: cx.new(|cx| PredictionCard::new(controller.clone(), cx)),
			bonus: cx.new(|_| ChannelPointsBonusButton::new(controller.clone())),
			milestone: cx.new(|_| MilestoneShareBanner::new(controller.clone())),
			controller,
			preferences,
		}
	}
}

impl Phone {
	/// A phone whose user is signed in and watches the channel `1`.
	pub fn watching() -> Self {
		let twitch = Twitch::start();
		let client = TwitchClient::with_endpoint(&twitch.endpoint).unwrap();
		client.sign_in(session());
		let views: Arc<OnceCell<Views>> = Arc::default();
		let shown = Arc::clone(&views);
		let used = client.clone();
		let screen = Screen::with_state(
			WindowAppearance::Dark,
			|_| shown,
			move |views, window, cx| {
				let views = views.get_or_init(|| Views::new(used.clone(), window, cx));
				let poll = views.poll.update(cx, |card, cx| card.highlight(cx));
				let prediction = (views.prediction).update(cx, |card, cx| card.highlight(cx));
				let milestone = (views.milestone).update(cx, |card, cx| card.highlight(window, cx));
				let cards = [poll, prediction, milestone].into_iter().flatten();
				div()
					.children(cards.map(|highlight| highlight.card))
					.child(views.prediction.clone())
					.child(views.bonus.clone())
			},
		);
		let views = views.get().unwrap();
		let (controller, preferences) = (views.controller.clone(), views.preferences.clone());
		let mut phone = Self {
			screen,
			client,
			controller,
			preferences,
			twitch,
			waiting: Vec::new(),
		};
		phone.resume(true);
		phone.watch(Some("1"));
		phone
	}

	/// Switches to the channel whose ID is `id`.
	pub fn watch(&mut self, id: Option<&str>) {
		let channel = id.map(|id| EngagementChannel {
			id: id.to_owned(),
			login: format!("login{id}"),
		});
		let controller = &self.controller;
		(self.screen.app).update(|cx| {
			controller.update(cx, |controller, cx| controller.set_channel(channel, cx));
		});
		self.screen.sync();
	}

	pub fn prefer(&mut self, change: impl FnOnce(&mut ChatPreferences)) {
		let preferences = &self.preferences;
		(self.screen.app).update(|cx| {
			preferences.update(cx, |store, cx| {
				store.update(|preferences| change(&mut preferences.chat), cx);
			});
		});
		self.screen.sync();
	}

	pub fn session_changed(&mut self) {
		let controller = &self.controller;
		(self.screen.app).update(|cx| {
			controller.update(cx, EngagementController::session_changed);
		});
		self.screen.sync();
	}

	pub fn resume(&mut self, is_resumed: bool) {
		self.screen.app.activity_resumed(is_resumed);
		self.screen.sync();
	}

	/// Forgets the requests so far, and has the app ask for everything again that is not waiting
	/// for an answer to what the user did.
	pub fn refresh(&mut self) {
		self.resume(false);
		self.run();
		self.waiting.clear();
		self.resume(true);
	}

	/// Runs the app for a moment.
	pub fn run(&mut self) {
		let moment = self.screen.app.update(|cx| {
			let executor = cx.background_executor();
			executor.timer(Duration::from_millis(5))
		});
		self.screen.app.block_on(moment);
		self.screen.sync();
		self.waiting.extend(self.twitch.take_requests());
	}

	/// Runs the app until it has asked Twitch for `operation`.
	pub fn request(&mut self, operation: &str) -> Request {
		let start = Instant::now();
		loop {
			let mut waiting = self.waiting.iter();
			if let Some(at) = waiting.position(|request| request.operation == operation) {
				return self.waiting.remove(at);
			}
			assert!(start.elapsed() < PATIENCE, "the app asks for {operation}");
			self.run();
		}
	}

	/// Answers the next request for `operation` with `data`.
	pub fn answer(&mut self, operation: &str, data: &Value) {
		self.request(operation).answer(data);
	}

	/// Runs the app for long enough that it would have sent `operation` if it had to.
	pub fn assert_does_not_send(&mut self, operation: &str) {
		for _ in 0..20 {
			self.run();
		}
		let is_sent = |request: &Request| request.operation == operation;
		assert!(
			!self.waiting.iter().any(is_sent),
			"the app asks for {operation}"
		);
	}

	/// Runs the app until it shows `text`.
	pub fn wait_for(&mut self, text: &str) {
		self.wait_until(text, |phone| phone.shows(text));
	}

	/// Runs the app until it does not show `text` anymore.
	pub fn wait_until_gone(&mut self, text: &str) {
		self.wait_until(text, |phone| !phone.shows(text));
	}

	fn wait_until(&mut self, text: &str, is_so: impl Fn(&Self) -> bool) {
		let start = Instant::now();
		while !is_so(self) {
			let shown = self.screen.texts();
			assert!(
				start.elapsed() < PATIENCE,
				"{text:?} is not in {shown:?}, or still is"
			);
			self.run();
		}
	}

	pub fn shows(&self, text: &str) -> bool {
		self.screen.has(|view| view.text == text)
	}

	/// Whether a text shown has `part` in it.
	pub fn mentions(&self, part: &str) -> bool {
		self.screen.has(|view| view.text.contains(part))
	}

	/// How the choice or the outcome `title` stands, as a screen reader says it.
	pub fn state(&self, title: &str) -> &str {
		let option = |view: &View| view.label == title && !view.state.is_empty();
		let option = self.screen.only(option);
		&self.screen.view(option).state
	}

	/// Whether the button that says `text` takes taps.
	pub fn can_tap(&self, text: &str) -> bool {
		self.screen.taps(text).is_some()
	}

	/// Taps the choice or the outcome `title`, of which another card can show one that takes no
	/// taps.
	pub fn choose(&mut self, title: &str) {
		let option = |view: &View| view.label == title && view.is(PropId::Clickable);
		let option = self.screen.only(option);
		self.screen.app.click(option);
		self.screen.sync();
	}

	pub fn is_empty(&self) -> bool {
		self.screen.texts().is_empty()
	}

	/// Types `text` in the only text field in place of what is there, as the edit `revision` of it.
	pub fn type_text(&mut self, revision: u32, text: &str) {
		let field = (self.screen).only(|view| view.kind == Some(NodeKind::TextInput));
		self.screen.app.edit_text(field, revision, text);
		self.screen.sync();
	}
}

pub fn session() -> Session {
	Session::new("token", None, Arc::new(|| Box::pin(async { None }))).unwrap()
}
