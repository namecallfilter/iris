mod chat_user_card;
mod chatters_sheet;
mod report;
#[expect(
	dead_code,
	clippy::duplicate_mod,
	reason = "the tests of the API client have it, and use more of it"
)]
#[path = "../../api/client/tests/server.rs"]
mod server;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use gpui::android::{AttachmentId, Environment, HostEvent, NodeId};
use gpui::prelude::*;
use gpui::{App, Entity, Window, WindowAppearance, div};
use gpui_android_wire::{NodeKind, PropId};
use serde_json::{Value, json};

use self::server::{Reply, Request, Server};
use crate::api::{Session, TwitchClient};
use crate::ui::tests::screen::Screen;

const LOG_IN: &str = "Log in with Twitch";
const TRY_AGAIN: &str = "Try again";

/// Where the views asked the app to go.
#[derive(Clone, Default)]
struct Opened(Rc<RefCell<Vec<String>>>);

impl Opened {
	fn open(&self, what: &'static str) -> impl Fn(&mut Window, &mut App) + use<> {
		let opened = self.clone();
		move |_, _| opened.0.borrow_mut().push(what.to_owned())
	}

	fn open_user(&self, what: &'static str) -> impl Fn(&str, &mut Window, &mut App) + use<> {
		let opened = self.clone();
		move |login, _, _| opened.0.borrow_mut().push(format!("{what} {login}"))
	}

	fn take(&self) -> Vec<String> {
		self.0.take()
	}
}

/// A phone that shows one view.
struct Phone<V> {
	screen: Screen,
	twitch: TwitchClient,
	view: Entity<V>,
	opened: Opened,
	/// How often the user has edited each field.
	edits: HashMap<NodeId, u32>,
	/// The last host, if the test holds the acknowledgements.
	held_at: Option<AttachmentId>,
}

impl<V: Render> Phone<V> {
	fn signed_out(
		server: &Server, new: impl FnOnce(TwitchClient, &Opened, &mut Context<V>) -> V,
	) -> Self {
		Self::open(TwitchClient::with_endpoint(&server.endpoint).unwrap(), new)
	}

	fn signed_in(
		server: &Server, new: impl FnOnce(TwitchClient, &Opened, &mut Context<V>) -> V,
	) -> Self {
		let twitch = TwitchClient::with_endpoint(&server.endpoint).unwrap();
		sign_in(&twitch);
		Self::open(twitch, new)
	}

	fn open(
		twitch: TwitchClient, new: impl FnOnce(TwitchClient, &Opened, &mut Context<V>) -> V,
	) -> Self {
		let opened = Opened::default();
		let mut shown = None;
		let screen = Screen::with_state(
			WindowAppearance::Dark,
			|cx| {
				let view = cx.new(|cx| new(twitch.clone(), &opened, cx));
				shown = Some(view.clone());
				view
			},
			|view, _, _| div().size_full().child(view.clone()),
		);
		Self {
			screen,
			twitch,
			view: shown.unwrap(),
			opened,
			edits: HashMap::new(),
			held_at: None,
		}
	}

	/// Runs the app until what it shows `is_so`.
	fn until(&mut self, is_so: impl Fn(&Screen) -> bool) {
		let started = Instant::now();
		loop {
			self.screen.app.run_until_parked();
			self.sync();
			if is_so(&self.screen) {
				return;
			}
			assert!(
				started.elapsed() < Duration::from_secs(10),
				"the app still shows {:?}",
				self.screen.texts()
			);
			thread::sleep(Duration::from_millis(1));
		}
	}

	fn until_says(&mut self, text: &str) {
		self.until(|screen| screen.texts().contains(&text));
	}

	fn says(&self, text: &str) -> bool {
		self.screen.texts().contains(&text)
	}

	fn tap(&mut self, text: &str) {
		self.screen.tap(text);
	}

	/// Taps `text` twice before the phone has drawn what comes of the first tap.
	fn tap_twice(&mut self, text: &str) {
		let takes_taps = self.screen.taps(text).expect("the view takes taps");
		self.screen.app.hold_acknowledgements();
		self.screen.app.click(takes_taps);
		self.screen.app.click(takes_taps);
		self.held_at = Some(AttachmentId(1));
		self.sync();
	}

	/// Takes in what the app shows. Once the test holds the acknowledgements, the app sends each
	/// host only its first batch, which has all that is shown, so another host takes it.
	fn sync(&mut self) {
		if let Some(AttachmentId(last)) = &mut self.held_at {
			*last += 1;
			self.screen.app.send(HostEvent::Attached {
				attachment: AttachmentId(*last),
				window: None,
				environment: Environment::default(),
			});
		}
		self.screen.sync();
	}

	fn update(&mut self, change: impl FnOnce(&mut V, &mut Context<V>)) {
		let view = self.view.clone();
		self.screen.app.update(|cx| view.update(cx, change));
		self.screen.sync();
	}

	/// Replaces what is in the field whose label starts with `label`.
	fn write(&mut self, label: &str, text: &str) {
		let field = self
			.screen
			.only(|view| view.kind == Some(NodeKind::TextInput) && view.label.starts_with(label));
		let edits = self.edits.entry(field).or_default();
		*edits += 1;
		self.screen.app.edit_text(field, *edits, text);
		self.screen.sync();
	}
}

fn sign_in(twitch: &TwitchClient) {
	let no_grant = Arc::new(|| Box::pin(async { None }) as _);
	twitch.sign_in(Session::new("token", None, no_grant).unwrap());
}

fn operation(request: &Request) -> &str {
	request.body["operationName"].as_str().unwrap()
}

/// A server that answers the requests for `held` only when the test says, so that what is shown
/// before can be looked at, and the others with what `reply` returns.
fn holding(
	held: &'static str, reply: impl Fn(&Request) -> Reply + Send + 'static,
) -> (Server, Sender<Reply>) {
	let (answer, answers) = mpsc::channel();
	let server = Server::start(move |request| {
		if operation(request) == held {
			answers.recv().unwrap()
		} else {
			reply(request)
		}
	});
	(server, answer)
}

fn user(login: &str) -> Value {
	json!({
		"id": format!("id-{login}"),
		"login": login,
		"displayName": login.to_uppercase(),
		"isPartner": false,
		"profileImageURL": null,
	})
}
