//! A phone whose user watches Twitch.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::android::TestApp;
use gpui::prelude::*;
use gpui::{App, Empty, Entity, Subscription, Window, WindowOptions};
use serde_json::{Value, json};

use super::host::Host;
use crate::api::TwitchClient;
use crate::api::test_server::{Reply, Request, Server};
use crate::player::hls::QualitySelection;
use crate::player::{PlayerController, PlayerEvent, PlayerState, Program, ProgramSource};
use crate::settings::{Preferences, PreferencesStore};

pub const TOKEN: &str = "token-secret";
pub const SIGNATURE: &str = "signature-secret";

pub struct Phone {
	pub host: Host,
	/// `None` once the app has dropped it.
	pub controller: Option<Entity<PlayerController>>,
	pub client: TwitchClient,
	preferences: Entity<PreferencesStore>,
	twitch: Server,
	events: Rc<RefCell<Vec<PlayerEvent>>>,
	_events: Subscription,
}

impl Phone {
	/// A phone with the app in front, which plays nothing.
	pub fn new() -> Self {
		Self::with_twitch(Server::start(access_token))
	}

	pub fn with_twitch(twitch: Server) -> Self {
		let mut host = Host::new(TestApp::new());
		let client = TwitchClient::with_endpoint(&twitch.endpoint).unwrap();
		let events: Rc<RefCell<Vec<PlayerEvent>>> = Rc::default();
		let heard = Rc::clone(&events);
		let used = client.clone();
		let (preferences, controller, subscription) = host.app.update(|cx| {
			let preferences = cx.new(|_| PreferencesStore::default());
			let mut controller = None;
			cx.open_window(WindowOptions::default(), |window: &mut Window, cx| {
				controller =
					Some(cx.new(|cx| PlayerController::new(used, preferences.clone(), window, cx)));
				cx.new(|_| Empty)
			})
			.unwrap();
			let controller = controller.unwrap();
			let subscription = cx.subscribe(&controller, move |_, event: &PlayerEvent, _| {
				heard.borrow_mut().push(*event);
			});
			(preferences, controller, subscription)
		});
		let mut phone = Self {
			host,
			controller: Some(controller),
			client,
			preferences,
			twitch,
			events,
			_events: subscription,
		};
		phone.host.sync();
		phone.enter();
		phone.host.take_calls();
		phone
	}

	/// A phone that plays the live stream of `channel`.
	pub fn watching(channel: &str) -> Self {
		let mut phone = Self::new();
		phone.watch(live(channel));
		phone
	}

	/// Opens `program`, and waits until it plays.
	pub fn watch(&mut self, program: Program) {
		self.update(|player, cx| player.open(program, cx));
		self.wait_for_player();
		self.host.plays(&json!({}));
		assert_eq!(self.state(), Some(PlayerState::Playing));
		self.host.take_calls();
	}

	pub fn wait_for_player(&mut self) {
		self.host.wait_until("the player's opening", |host| {
			host.stream("playback").is_some()
		});
	}

	pub fn controller(&self) -> &Entity<PlayerController> {
		(self.controller.as_ref()).expect("the app has not dropped the controller")
	}

	pub fn update<R>(
		&mut self, update: impl FnOnce(&mut PlayerController, &mut Context<PlayerController>) -> R,
	) -> R {
		let controller = self.controller().clone();
		let result = self.host.app.update(|cx| controller.update(cx, update));
		drop(controller);
		self.host.sync();
		result
	}

	pub fn read<R>(&mut self, read: impl FnOnce(&PlayerController, &App) -> R) -> R {
		let controller = self.controller().clone();
		self.host.app.update(|cx| read(controller.read(cx), cx))
	}

	pub fn select(&mut self, quality: QualitySelection) {
		self.update(|player, cx| player.select_quality(quality, cx));
	}

	pub fn state(&mut self) -> Option<PlayerState> {
		self.read(PlayerController::state)
	}

	pub fn prefer(&mut self, change: impl FnOnce(&mut Preferences)) {
		let preferences = &self.preferences;
		(self.host.app).update(|cx| preferences.update(cx, |store, cx| store.update(change, cx)));
		self.host.sync();
	}

	/// The next request that Twitch received.
	pub fn request(&self) -> Request {
		self.twitch.received()
	}

	pub fn take_events(&self) -> Vec<PlayerEvent> {
		self.events.take()
	}

	/// The user comes to the app.
	pub fn enter(&mut self) {
		self.host.app.activity_started(true);
		self.host.app.activity_resumed(true);
		self.host.sync();
	}

	/// The user leaves the app, or turns the screen off.
	pub fn leave(&mut self) {
		self.host.app.activity_resumed(false);
		self.host.app.activity_started(false);
		self.host.sync();
	}

	/// The user leaves the app, which goes on in picture-in-picture.
	pub fn enter_picture_in_picture(&mut self) {
		self.host.app.activity_resumed(false);
		self.host.emit("picture_in_picture_changes", &json!(true));
	}

	/// The media session that Android shows last.
	pub fn media_session(&self) -> Value {
		let sessions = self.host.calls("set_media_session");
		sessions.last().expect("the app tells of a media session")["session"].clone()
	}
}

/// Lets the user watch the stream or video that they ask for.
pub fn access_token(request: &Request) -> Reply {
	Reply::data(&if request.body["variables"]["isLive"] == true {
		json!({
			"streamPlaybackAccessToken": {
				"value": TOKEN,
				"signature": SIGNATURE,
				"authorization": {"isForbidden": false, "forbiddenReasonCode": "NONE"},
			},
		})
	} else {
		json!({"videoPlaybackAccessToken": {"value": TOKEN, "signature": SIGNATURE}})
	})
}

pub fn live(channel: &str) -> Program {
	Program {
		source: ProgramSource::Live {
			login: channel.to_owned(),
		},
		title: format!("{channel} plays chess").into(),
		channel: channel.to_owned().into(),
		artwork: None,
	}
}

pub fn video(start: Duration) -> Program {
	Program {
		source: ProgramSource::Video {
			id: "123".to_owned(),
			start,
		},
		title: "Yesterday's stream".into(),
		channel: "channel".into(),
		artwork: None,
	}
}
