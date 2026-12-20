//! A chat panel along with the Twitch that it shows.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::android::TestApp;
use gpui::prelude::*;
use gpui::{AnyView, App, Entity, SharedString, Window, WindowOptions, div};
use serde_json::{Value, json};
use tokio::runtime::Builder;

use super::super::super::account::{Channel, ChatAccount};
use super::super::super::assets::{AssetInfo, ChatAssetStore, ChatAssets, Providers};
use super::super::super::gql_source::TwitchChatSource;
use super::super::super::live::LiveChat;
use super::super::super::mock_twitch::{MockSocket, MockTwitch};
use super::super::super::worker;
use super::super::delay::ChatVideo;
use super::super::handlers::Handlers;
use super::super::{ChatLook, ChatPanel};
use super::screen::Screen;
use crate::api::test_server::{Reply, Request, Server};
use crate::api::{Session, TwitchClient};
use crate::settings::{ChatPreferences, Preferences, PreferencesStore};
use crate::ui::{ThemeMode, set_theme};

pub fn wait<T>(future: impl Future<Output = T>) -> T {
	let runtime = Builder::new_current_thread().enable_all().build().unwrap();
	runtime.block_on(future)
}

/// What the app was told that the user wants, in order.
pub type Taps = Rc<RefCell<Vec<String>>>;

/// The live chat of `#channel` on the screen of a user.
pub struct Room {
	pub screen: Screen,
	pub twitch: MockTwitch,
	pub irc: MockSocket,
	pub taps: Taps,
	shown: Shown,
	_server: Server,
}

/// The panel in a window, and the preferences of its user.
pub struct Shown {
	panel: Entity<ChatPanel>,
	preferences: Entity<PreferencesStore>,
	window: Entity<Highlighted>,
}

impl Room {
	/// Opens the chat for a user who `is_signed_in`, and joins it.
	pub fn open(
		is_signed_in: bool, answer: impl FnMut(&Request) -> Option<Reply> + Send + 'static,
	) -> Self {
		let (screen, mut twitch, taps, shown, server) = enter(is_signed_in, answer);
		let irc = wait(twitch.join());
		let mut room = Self {
			screen,
			twitch,
			irc,
			taps,
			shown,
			_server: server,
		};
		room.screen
			.until(|screen| !screen.says("Connecting to chat"));
		room
	}

	pub fn signed_in() -> Self {
		Self::open(/* is_signed_in= */ true, |_| None)
	}

	/// Has Bob write `text` as the message `id`, and waits until it is shown.
	pub fn receive(&mut self, id: &str, text: &str) {
		self.send_line(id, "display-name=Bob", text);
		let shown = format!("Bob: {text}");
		self.screen.until(|screen| screen.says(&shown));
	}

	/// Has Bob write `text` as the message `id` with more `tags`.
	pub fn send_line(&mut self, id: &str, tags: &str, text: &str) {
		self.send_from("5", "bob", id, tags, text);
	}

	/// Has the user `user_id`, whose login is `login`, write `text` as the message `id` with more
	/// `tags`.
	pub fn send_from(&mut self, user_id: &str, login: &str, id: &str, tags: &str, text: &str) {
		let line = format!(
			"@id={id};user-id={user_id};tmi-sent-ts=1000;{tags} \
			:{login}!{login}@{login} PRIVMSG #channel :{text}\r\n"
		);
		wait(self.irc.send(&line));
	}

	/// Accepts the connection of the chat to the server of emotes at `host`, and drops those to
	/// others.
	pub fn accept_emotes(&mut self, host: &str) -> MockSocket {
		loop {
			let (url, socket) = wait(self.twitch.accept_emotes());
			if url.host_str() == Some(host) {
				return socket;
			}
		}
	}

	pub fn prefer(&mut self, change: impl FnOnce(&mut ChatPreferences)) {
		self.remember(|preferences| change(&mut preferences.chat));
	}

	/// Changes what the app keeps for the user, as another of its screens would.
	pub fn remember(&mut self, change: impl FnOnce(&mut Preferences)) {
		let preferences = &self.shown.preferences;
		self.screen.app.update(|cx| {
			preferences.update(cx, |store, cx| store.update(change, cx));
		});
		self.screen.sync();
	}

	/// What the app keeps for the user.
	pub fn preferences(&mut self) -> Preferences {
		let preferences = &self.shown.preferences;
		(self.screen.app).update(|cx| preferences.read(cx).preferences().clone())
	}

	/// What the chips that say what holds the chat back say, which its options show.
	pub fn status(&mut self) -> Vec<SharedString> {
		let panel = &self.shown.panel;
		self.screen.app.update(|cx| {
			let chips = panel.read(cx).status_chips(cx).into_iter();
			chips.map(|chip| chip.label).collect()
		})
	}

	/// Waits until the chips that say what holds the chat back say `labels`.
	#[track_caller]
	pub fn until_status(&mut self, labels: &[&str]) {
		let started = Instant::now();
		loop {
			self.screen.sync();
			let status = self.status();
			if status == labels {
				return;
			}
			assert!(
				started.elapsed() < Duration::from_secs(20),
				"the status is still {status:?}"
			);
			thread::sleep(Duration::from_millis(5));
		}
	}

	/// Shows over the chat the view that `make` makes with how the chat draws its messages, as the
	/// player shows the card of a chatter.
	pub fn show_over<V: Render>(
		&mut self, make: impl FnOnce(ChatLook, &mut Context<V>) -> V + 'static,
	) {
		let Shown { panel, window, .. } = &self.shown;
		self.screen.app.update(|cx| {
			let look = panel.read(cx).look();
			let over = cx.new(|cx| make(look, cx));
			window.update(cx, |window, cx| {
				window.over = Some(over.into());
				cx.notify();
			});
		});
		self.screen.sync();
	}

	/// Plays `video` along with the chat.
	pub fn play(&mut self, video: ChatVideo) {
		let panel = &self.shown.panel;
		self.screen.app.update(|cx| {
			panel.update(cx, |panel, cx| panel.set_video(video, cx));
		});
		self.screen.sync();
	}
}

/// Opens a chat that has yet to be joined.
pub fn enter(
	is_signed_in: bool, answer: impl FnMut(&Request) -> Option<Reply> + Send + 'static,
) -> (Screen, MockTwitch, Taps, Shown, Server) {
	let server = serve(answer);
	let client = client(&server, is_signed_in);
	let account = is_signed_in.then(|| {
		ChatAccount::new("77", "viewer", "Viewer", "chat-token").expect("the account is valid")
	});
	let (twitch, dial) = MockTwitch::new();
	let providers = Providers::local(&server.origin, Arc::clone(&dial));
	let source = Arc::new(TwitchChatSource::new(client.clone()));
	let (chat, work) = LiveChat::prepare(dial, channel(), account.clone(), source);
	worker::spawn("test-chat", work).unwrap();
	let taps = Taps::default();
	let told = Rc::clone(&taps);
	let (app, shown) = open_window(move |preferences, cx| {
		let assets = ChatAssetStore::new(client.clone(), providers);
		let panel = ChatPanel::live(
			Rc::new(chat),
			channel(),
			account.as_ref(),
			client,
			&assets,
			preferences,
			cx,
		);
		let [users, urls, logins, options, assets] = [&told; 5].map(Rc::clone);
		panel
			.on_tap_username(move |login, _, _| users.borrow_mut().push(format!("user {login}")))
			.on_open_asset(move |asset, _, _| {
				let tapped = format!("{} {} {}", asset.origin(), asset.name, asset.url);
				assets.borrow_mut().push(tapped);
			})
			.on_open_url(
				move |url, _, _| urls.borrow_mut().push(format!("open {url}")),
				cx,
			)
			.on_open_login(
				move |_, _| logins.borrow_mut().push("sign in".to_owned()),
				cx,
			)
			.on_open_options(
				move |_, _| options.borrow_mut().push("options".to_owned()),
				cx,
			)
	});
	(Screen::new(app), twitch, taps, shown, server)
}

/// The panel under the cards of what happens in its chat, one under the other, and what is shown
/// over it.
struct Highlighted {
	panel: Entity<ChatPanel>,
	over: Option<AnyView>,
}

impl Render for Highlighted {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let highlights = (self.panel).update(cx, |panel, cx| panel.highlights(window, cx));
		div()
			.flex()
			.flex_col()
			.size_full()
			.children(highlights.into_iter().map(|highlight| highlight.card))
			.child(div().flex_1().min_h_0().child(self.panel.clone()))
			.children(self.over.clone())
	}
}

/// Opens a window with the panel that `make` makes, under what happens in its chat, for a user who
/// has the default preferences.
pub fn open_window(
	make: impl FnOnce(Entity<PreferencesStore>, &mut Context<ChatPanel>) -> ChatPanel + 'static,
) -> (TestApp, Shown) {
	let mut app = TestApp::new();
	let shown = app.update(|cx| {
		set_theme(ThemeMode::System, cx);
		let preferences = cx.new(|_| PreferencesStore::default());
		let given = preferences.clone();
		let mut shown = None;
		cx.open_window(WindowOptions::default(), |_, cx| {
			let panel = cx.new(|cx| make(given, cx));
			let window = cx.new(|_| Highlighted {
				panel: panel.clone(),
				over: None,
			});
			shown = Some((panel, window.clone()));
			window
		})
		.unwrap();
		let (panel, window) = shown.expect("the window shows the panel");
		Shown {
			panel,
			preferences,
			window,
		}
	});
	(app, shown)
}

/// How the chat of `#channel` draws its messages for a user who has the default preferences, with
/// badges and emotes that never load, and with `open_asset` called with the badge or emote that the
/// user taps.
pub fn look(
	open_asset: impl Fn(&AssetInfo, &mut Window, &mut App) + 'static, cx: &mut App,
) -> ChatLook {
	// Nothing answers there.
	let nowhere = "http://127.0.0.1:9";
	let client = TwitchClient::with_endpoint(nowhere).unwrap();
	let (_, dial) = MockTwitch::new();
	let store = ChatAssetStore::new(client, Providers::local(nowhere, dial));
	let preferences = cx.new(|_| PreferencesStore::default());
	let given = preferences.clone();
	ChatLook {
		assets: cx.new(|cx| ChatAssets::new(store, channel(), given, cx)),
		preferences,
		viewer: None,
		blocked: None,
		handlers: Handlers {
			open_asset: Some(Rc::new(open_asset)),
			..Handlers::default()
		},
	}
}

pub fn channel() -> Channel {
	Channel::new("1", "Channel").unwrap()
}

pub fn client(server: &Server, is_signed_in: bool) -> TwitchClient {
	let client = TwitchClient::with_endpoint(&server.endpoint).unwrap();
	if is_signed_in {
		let session = Session::new("token", None, Arc::new(|| Box::pin(async { None })));
		client.sign_in(session.unwrap());
	}
	client
}

/// Answers as `answer` does, and otherwise as a channel with a few emotes, no messages and no rules,
/// which the user does not follow.
pub fn serve(mut answer: impl FnMut(&Request) -> Option<Reply> + Send + 'static) -> Server {
	Server::start(move |request| {
		answer(request)
			.or_else(|| quiet_channel(request))
			.or_else(|| chat_access(request, &[], &Value::Null))
			.unwrap_or_else(|| panic!("the panel has no use for {request:?}"))
	})
}

/// What Twitch says of the room, which has `rules`, and of the user in it, who follows the channel
/// as `follower` has it, if `request` asks.
pub fn chat_access(request: &Request, rules: &[&str], follower: &Value) -> Option<Reply> {
	(operation(request) == "ChatAccess").then(|| {
		Reply::data(&json!({"user": {
			"id": "1",
			"displayName": "Channel",
			"chatSettings": {"rules": rules},
			"self": {
				"follower": follower,
				"isModerator": false,
				"isVIP": false,
				"chatRestrictedReasons": null,
				"lastRecentChatMessageAt": null,
				"banStatus": null,
			},
		}}))
	})
}

/// The answer of a channel with a few emotes and no messages, if `request` asks for its chat. The
/// user can send one of its two emotes.
pub fn quiet_channel(request: &Request) -> Option<Reply> {
	if let Some(reply) = quiet_providers(request) {
		return Some(reply);
	}
	Some(Reply::data(&match operation(request) {
		"ChatAssets" => assets(),
		"RecentChat" => recent(&[]),
		"PinnedChat" => json!({"channel": {"pinnedChatMessages": {"edges": []}}}),
		"UnlockedChatEmotes" => {
			let sets = json!({
				"edges": [{"cursor": "", "node": {"emotes": [emote("chanHi"), emote("subWave")]}}],
				"pageInfo": {"hasNextPage": false},
			});
			json!({"channel": {"self": {"availableEmoteSetsPaginated": sets}}})
		}
		_ => return None,
	}))
}

/// What 7TV, BetterTTV and FrankerFaceZ answer for a channel that none of their users has, if
/// `request` is for one of them.
fn quiet_providers(request: &Request) -> Option<Reply> {
	let body = match request.path.as_str() {
		"/7tv/v3/emote-sets/global" => json!({"id": "global", "emotes": []}),
		"/bttv/3/cached/emotes/global" | "/bttv/3/cached/badges" => json!([]),
		"/ffz/v1/set/global" => json!({"default_sets": [], "sets": {}}),
		"/ffz/v1/badges" => json!({"badges": [], "users": {}}),
		"/7tv/v4/gql" => {
			let nobody = json!({"data": {"users": {"userByConnection": null}}});
			Value::from(vec![nobody; request.body.as_array()?.len()])
		}
		"/7tv/v3/users/twitch/1" | "/bttv/3/cached/users/twitch/1" | "/ffz/v1/room/channel" => {
			return Some(Reply::Status(404));
		}
		_ => return None,
	};
	Some(Reply::Body(body.to_string()))
}

/// The name of the GraphQL operation of `request`, which is empty for one of another API.
pub fn operation(request: &Request) -> &str {
	request.body["operationName"].as_str().unwrap_or_default()
}

fn emote(token: &str) -> Value {
	json!({"id": format!("id-{token}"), "token": token})
}

/// What Twitch says of the badges and emotes of `#channel`.
pub fn assets() -> Value {
	json!({
		"badges": [{
			"setID": "vip", "version": "1", "title": "VIP",
			"imageURL": "https://images.test/vip.png",
		}],
		"emoteSet": {"emotes": [emote("Kappa"), emote("LUL")]},
		"user": {
			"id": "1", "login": "channel", "displayName": "Channel", "isPartner": true,
			"profileImageURL": null, "chatColor": null, "broadcastBadges": null,
			"subscriptionProducts": [{"emotes": [emote("chanHi"), emote("chanLocked")]}],
			"channel": null,
		},
	})
}

pub fn recent(messages: &[Value]) -> Value {
	json!({"channel": {"recentChatMessages": messages}})
}

/// What Cat wrote as the message `id`, as GraphQL has it.
pub fn written(id: &str, text: &str, deleted_at: Option<&str>) -> Value {
	json!({
		"id": id,
		"sentAt": "1970-01-01T00:00:01Z",
		"deletedAt": deleted_at,
		"sender": {"id": "6", "login": "cat", "displayName": "Cat"},
		"senderChatColor": null,
		"senderBadges": null,
		"sourceChannel": null,
		"content": {"text": text, "fragments": [{"text": text, "content": null}]},
		"parentMessage": null,
		"threadParentMessage": null,
	})
}
