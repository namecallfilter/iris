//! A phone whose user watches Twitch in an app that has nothing but the player.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use gpui::android::{Environment, NodeId, TestApp, ValueId};
use gpui::prelude::*;
use gpui::{Entity, Pixels, Subscription, Window, WindowOptions, div, px, size};
use gpui_android_wire::{NodeKind, ValueSource};
use serde_json::{Value, json};

use crate::api::test_server::{Reply, Request, Server};
use crate::api::{Session, TwitchClient, User};
use crate::auth::{AuthStore, SavedSession};
use crate::chat::ChatConnector;
use crate::chat::mock_twitch::{MockSocket, MockTwitch};
use crate::chat::test_room::{operation, quiet_channel, wait};
use crate::player::tests::host::Host;
use crate::player::tests::phone::access_token;
use crate::player::{PlayerScreen, PlayerScreenEvent, Show};
use crate::settings::{Preferences, PreferencesStore};
use crate::ui::tests::fit::Area;
use crate::ui::tests::screen::Screen;
use crate::ui::{StreamChannel, ThemeMode, set_theme};

/// A change to the player, which needs the window.
type Change = Box<dyn FnOnce(&mut PlayerScreen, &mut Window, &mut Context<PlayerScreen>)>;

pub struct Phone {
	pub host: Host<Screen>,
	environment: Environment,
	/// What the app is to do to the player next.
	changes: Entity<Option<Change>>,
	pub preferences: Entity<PreferencesStore>,
	pub chat: MockTwitch,
	pub twitch: Server,
	client: TwitchClient,
	account: Entity<Option<User>>,
	events: Rc<RefCell<Vec<PlayerScreenEvent>>>,
	_events: Subscription,
}

/// What the app shows under the player, with room for the bar that it is in.
struct Elsewhere(Entity<PlayerScreen>);

impl Render for Elsewhere {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let room = (self.0).update(cx, |player, cx| player.room_for_bar(window, cx));
		(div().relative().flex().flex_col().size_full())
			.child(div().flex_1())
			.children(room)
			.child(self.0.clone())
	}
}

impl Phone {
	/// An upright phone that plays nothing yet.
	pub fn new() -> Self {
		Self::with_twitch(|_| None)
	}

	/// The same, with a Twitch that answers as `answer` does, and otherwise as [`answer`].
	pub fn with_twitch(special: impl FnMut(&Request) -> Option<Reply> + Send + 'static) -> Self {
		Self::with_session(special, None)
	}

	/// The same, with the user Viewer signed in to chat.
	pub fn chatting(special: impl FnMut(&Request) -> Option<Reply> + Send + 'static) -> Self {
		let saved = json!({
			"oauth_token": "oauth-token",
			"web": {"token": "web-token", "device_id": null, "integrity": null},
			"user": {
				"id": "id-viewer",
				"login": "viewer",
				"displayName": "Viewer",
				"isPartner": false,
				"profileImageURL": null,
			},
		});
		Self::with_session(special, Some(serde_json::from_value(saved).unwrap()))
	}

	fn with_session(
		mut special: impl FnMut(&Request) -> Option<Reply> + Send + 'static,
		saved: Option<SavedSession>,
	) -> Self {
		let twitch = Server::start(move |request| {
			special(request)
				.or_else(|| quiet_channel(request))
				.unwrap_or_else(|| answer(request))
		});
		let client = TwitchClient::with_endpoint(&twitch.endpoint).unwrap();
		let (chat, dial) = MockTwitch::new();
		let connector = ChatConnector::with_dial(client.clone(), dial);
		let mut app = TestApp::new();
		let upright = environment(px(400.), px(800.));
		app.environment_changed(upright.clone());
		let events: Rc<RefCell<Vec<PlayerScreenEvent>>> = Rc::default();
		let heard = Rc::clone(&events);
		let twitch_client = client.clone();
		let (changes, preferences, account, subscription) = app.update(|cx| {
			set_theme(ThemeMode::Dark, cx);
			let preferences = cx.new(|_| PreferencesStore::default());
			let account = cx.new(|_| None);
			let auth = cx.new(|cx| AuthStore::new(client.clone(), saved, cx));
			let mut player = None;
			let changes: Entity<Option<Change>> = cx.new(|_| None);
			let observed = changes.clone();
			cx.open_window(WindowOptions::default(), |window, cx| {
				let shown = cx.new(|cx| {
					PlayerScreen::new(
						client,
						auth,
						&account,
						preferences.clone(),
						connector,
						window,
						cx,
					)
				});
				player = Some(shown.clone());
				cx.new(|cx: &mut Context<Elsewhere>| {
					cx.observe(&shown, |_, _, cx| cx.notify()).detach();
					cx.observe_in(
						&observed,
						window,
						|this: &mut Elsewhere, changes, window, cx| {
							if let Some(change) = changes.update(cx, |changes, _| changes.take()) {
								this.0.update(cx, |player, cx| change(player, window, cx));
							}
						},
					)
					.detach();
					Elsewhere(shown)
				})
			})
			.unwrap();
			let player = player.unwrap();
			let subscription = cx.subscribe(&player, move |_, event: &PlayerScreenEvent, _| {
				heard.borrow_mut().push(event.clone());
			});
			(changes, preferences, account, subscription)
		});
		app.activity_started(true);
		app.activity_resumed(true);
		let mut phone = Self {
			host: Host::new(Screen::of(app)),
			environment: upright,
			changes,
			preferences,
			chat,
			twitch,
			client: twitch_client,
			account,
			events,
			_events: subscription,
		};
		phone.sync();
		phone.host.take_calls();
		phone
	}

	/// An upright phone that plays the stream of the channel.
	pub fn watching_stream() -> Self {
		let mut phone = Self::new();
		phone.watch(stream());
		phone.plays();
		phone
	}

	/// An upright phone that plays an hour long video of the channel, a minute into it.
	pub fn watching_video() -> Self {
		let mut phone = Self::new();
		phone.watch(video());
		phone.plays();
		phone
	}

	pub fn watch(&mut self, show: Show) {
		self.update(|player, window, cx| player.watch(show, window, cx));
	}

	/// Waits for the player, which then plays.
	pub fn plays(&mut self) {
		self.until("the player's opening", |phone| {
			phone.host.stream("playback").is_some()
		});
		self.host.plays(&json!({}));
		self.sync();
	}

	/// Changes what the player does by the fields of `change`.
	pub fn player_tells(&mut self, change: &Value) {
		self.host.plays(change);
		self.sync();
	}

	pub fn update(
		&mut self,
		update: impl FnOnce(&mut PlayerScreen, &mut Window, &mut Context<PlayerScreen>) + 'static,
	) {
		let changes = self.changes.clone();
		(self.screen().app).update(|cx| changes.write(cx, Some(Box::new(update))));
		self.sync();
	}

	pub fn prefer(&mut self, change: impl FnOnce(&mut Preferences)) {
		let preferences = self.preferences.clone();
		(self.screen().app)
			.update(|cx| preferences.update(cx, |store, cx| store.update(change, cx)));
		self.sync();
	}

	pub fn screen(&mut self) -> &mut Screen {
		&mut self.host.app
	}

	/// Takes in what the app shows and asks for, until it does nothing more.
	pub fn sync(&mut self) {
		self.host.sync();
		self.screen().sync();
		self.screen().fill_lists();
		self.screen().finish_animations();
		(self.host.app).lay_out_tagged(&self.environment, "room-for-bar");
		self.host.sync();
	}

	pub fn until(&mut self, what: &str, mut is_so: impl FnMut(&mut Self) -> bool) {
		let started = Instant::now();
		while !is_so(self) {
			let shown = self.host.app.texts();
			assert!(
				started.elapsed() < Duration::from_secs(10),
				"{what} does not happen while the app shows {shown:?}"
			);
			self.host.run();
			self.sync();
		}
	}

	pub fn until_says(&mut self, text: &str) {
		self.until(text, |phone| phone.says(text));
	}

	pub fn says(&self, text: &str) -> bool {
		self.host.app.says(text)
	}

	pub fn has(&self, label: &str) -> bool {
		self.host.app.has_label(label)
	}

	pub fn tap(&mut self, text: &str) {
		self.screen().tap(text);
		self.sync();
	}

	/// The view with the tag `tag`, if it is shown.
	pub fn tagged(&self, tag: &str) -> Option<NodeId> {
		let node = self.host.app.app.find_tag(tag)?;
		self.host.app.all(|_| true).contains(&node).then_some(node)
	}

	/// Taps the video outside of its controls.
	pub fn tap_video(&mut self) {
		let surface = self.tagged("player-surface").expect("the video is shown");
		self.screen().app.click(surface);
		self.sync();
	}

	/// The view that shows the player's video.
	pub fn video(&self) -> Option<NodeId> {
		let videos = self
			.host
			.app
			.all(|view| view.kind == Some(NodeKind::NativeView));
		assert!(videos.len() < 2, "the video is shown once");
		let video = videos.first().copied();
		let was_detached = video.is_some_and(|video| self.host.app.was_detached(video));
		assert!(
			!was_detached,
			"the video goes black as it leaves the window"
		);
		video
	}

	pub fn back(&mut self) {
		let handler = self.back_handler().expect("the app takes back");
		self.screen().app.back(handler, false);
		self.sync();
	}

	pub fn back_handler(&self) -> Option<NodeId> {
		let handlers = self.host.app.all(|view| view.back.is_some()).into_iter();
		handlers.max_by_key(|&node| self.host.app.view(node).back)
	}

	/// Turns the phone on its side, or upright again.
	pub fn turn(&mut self, is_landscape: bool) {
		let (width, height) = if is_landscape {
			(px(800.), px(400.))
		} else {
			(px(400.), px(800.))
		};
		self.change(|environment| environment.viewport_size = size(width, height));
	}

	/// Changes the phone's settings, or its size, by `change`.
	pub fn change(&mut self, change: impl FnOnce(&mut Environment)) {
		change(&mut self.environment);
		(self.host.app.app).environment_changed(self.environment.clone());
		self.sync();
	}

	/// The texts shown that do not fit on the phone.
	pub fn misfits(&mut self) -> Vec<String> {
		self.host.app.misfits(&self.environment)
	}

	/// Where the view `node` is on the phone.
	pub fn area(&mut self, node: NodeId) -> Area {
		self.host.app.area(&self.environment, node)
	}

	/// Where the view with the tag `tag` is drawn on the phone.
	pub fn drawn(&mut self, tag: &str) -> Area {
		let node = self.tagged(tag).expect("the view is shown");
		self.host.app.drawn(&self.environment, node)
	}

	/// The value that the system's back gesture moves.
	pub fn back_value(&mut self) -> ValueId {
		let sources = self.screen().sources.iter();
		let mut values = sources.filter(|(_, source)| matches!(source, ValueSource::Back { .. }));
		*values.next().expect("the back gesture moves a value").0
	}

	/// Whether the one text shown that says `text` shows whole on the phone.
	pub fn shows_whole(&mut self, text: &str) -> bool {
		self.host.app.shows_whole(&self.environment, text)
	}

	/// Accepts the app's connection to the chat of the channel, and waits until it is joined.
	pub fn join_chat(&mut self) -> MockSocket {
		let socket = wait(self.chat.join());
		self.until("the chat's joining", |phone| {
			!phone.says("Connecting to chat")
		});
		socket
	}

	/// Signs `login` in, or whoever is signed in out.
	pub fn sign_in(&mut self, login: Option<&str>) {
		match login {
			Some(login) => {
				let no_grant = Arc::new(|| Box::pin(async { None }) as _);
				(self.client).sign_in(Session::new(login, None, no_grant).unwrap());
			}
			None => self.client.sign_out(),
		}
		let user = login.map(|login| User {
			id: format!("id-{login}"),
			login: login.to_owned(),
			display_name: login.to_uppercase(),
			is_partner: false,
			profile_image_url: None,
		});
		let account = self.account.clone();
		self.screen().app.update(|cx| account.write(cx, user));
		self.sync();
	}

	pub fn preferences_now(&mut self) -> Preferences {
		let preferences = self.preferences.clone();
		self.host
			.app
			.app
			.update(|cx| preferences.read(cx).preferences().clone())
	}

	pub fn take_events(&self) -> Vec<PlayerScreenEvent> {
		self.events.take()
	}

	/// Waits for the next request for `name`.
	pub fn received(&self, name: &str) -> Request {
		loop {
			let request = self.twitch.received();
			if operation(&request) == name {
				return request;
			}
		}
	}
}

fn environment(width: Pixels, height: Pixels) -> Environment {
	let mut environment = Environment::default();
	environment.viewport_size = size(width, height);
	environment
}

fn channel() -> StreamChannel {
	StreamChannel {
		id: "1".into(),
		login: "channel".into(),
		display_name: "Channel".into(),
		avatar_url: Some("https://images.test/channel.png".into()),
		title: "Chess all day".into(),
		category_id: "chess".into(),
		category: "Chess".into(),
		viewer_count: 1_234,
		..StreamChannel::default()
	}
}

pub fn stream() -> Show {
	Show::Live(channel())
}

/// The stream of the channel, which has been live for `live_for`.
pub fn stream_live_for(live_for: Duration) -> Show {
	Show::Live(StreamChannel {
		started_at: SystemTime::now().checked_sub(live_for),
		..channel()
	})
}

pub fn video() -> Show {
	Show::Video {
		id: "123".into(),
		channel: Some(StreamChannel {
			title: "Chess yesterday".into(),
			..channel()
		}),
	}
}

/// What Twitch says of the channel and of its video, of which the user is told nothing new.
fn answer(request: &Request) -> Reply {
	Reply::data(&match operation(request) {
		"PlaybackAccessToken" => return access_token(request),
		"Users" => json!({"users": []}),
		"VodSeekMetadata" => json!({"video": {
			"seekPreviewsURL": null,
			"muteInfo": {"mutedSegmentConnection": {"nodes": [{"offset": 600, "duration": 60}]}},
		}}),
		"VodChat" => json!({"video": {"comments": {
			"edges": [],
			"pageInfo": {"hasNextPage": false},
		}}}),
		_ => return Reply::Status(500),
	})
}
