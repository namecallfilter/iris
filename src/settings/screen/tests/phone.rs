use std::collections::HashMap;

use gpui::android::{
	DragEnded, Environment, HostEvent, HostRequest, NodeId, Role, TestApp, ValueId,
};
use gpui::{TaskExt, WindowAppearance};
use gpui_android_wire::{NodeKind, PropId};
use serde_json::{Value, json};

use crate::api::TwitchClient;
use crate::settings::Preferences;
use crate::ui::tests::screen::{Screen, View};

/// A phone with the app open on its Settings tab, which has room for all of it.
pub struct Phone {
	pub screen: Screen,
	storage: Storage,
	/// How often the user has typed.
	edits: u32,
}

/// What the app has the phone keep, which outlives the app.
#[derive(Debug, Default)]
struct Storage {
	preferences: HashMap<String, String>,
	secrets: HashMap<String, String>,
}

impl Storage {
	/// The phone's reply to the call of `name`, if it is one that reads or writes.
	fn reply(&mut self, name: &str, arguments: &str) -> Option<Value> {
		let (method, kept) = match name.strip_prefix("gpui.")?.split_once('_')? {
			(method, "preference") => (method, &mut self.preferences),
			(method, "secret") => (method, &mut self.secrets),
			_ => return None,
		};
		let arguments: Value = serde_json::from_str(arguments).unwrap();
		let key = arguments["key"].as_str().unwrap();
		match method {
			"read" => Some(json!(kept.get(key))),
			"write" => {
				let value = arguments["value"].as_str().unwrap();
				kept.insert(key.to_owned(), value.to_owned());
				Some(Value::Null)
			}
			_ => None,
		}
	}
}

impl Phone {
	/// A phone in light mode that the app was never open on.
	pub fn new() -> Self {
		Self::start(Storage::default())
	}

	fn start(storage: Storage) -> Self {
		let mut app = TestApp::new();
		let twitch = TwitchClient::with_endpoint("http://127.0.0.1:0").unwrap();
		app.update(|cx| crate::open(twitch, cx).detach_and_log_err(cx));
		let mut phone = Self {
			screen: Screen::of(app),
			storage,
			edits: 0,
		};
		phone.settle();
		phone.tap("Settings");
		phone
	}

	/// Closes the app, and opens it again.
	pub fn restart(self) -> Self {
		Self::start(self.storage)
	}

	/// Does what the app has asked of the phone.
	pub fn settle(&mut self) {
		for request in self.screen.app.take_host_requests() {
			if let HostRequest::Call {
				request,
				name,
				arguments,
			} = request
				&& let Some(value) = self.storage.reply(name, &arguments)
			{
				let value = value.to_string();
				self.screen.app.send(HostEvent::Reply { request, value });
			}
		}
		self.screen.sync();
		self.screen.fill_lists();
		self.screen.finish_animations();
	}

	pub fn turn(&mut self, appearance: WindowAppearance) {
		self.screen.app.environment_changed(Environment {
			appearance,
			..Environment::default()
		});
		self.settle();
	}

	/// Taps the view that says `text` or is labelled so.
	pub fn tap(&mut self, text: &str) {
		self.screen.tap(text);
		self.settle();
	}

	/// Whether the switch or the choice that says `text` is on.
	pub fn is_on(&self, text: &str) -> bool {
		let node = self.screen.taps(text).expect("the setting takes taps");
		self.screen.view(node).is(PropId::Checked)
	}

	/// Whether the option that says `text` is the one chosen of its group, which a screen reader
	/// is told is a group of radio buttons.
	pub fn is_chosen(&self, text: &str) -> bool {
		let node = self.screen.taps(text).expect("the option takes taps");
		let view = self.screen.view(node);
		assert_eq!(
			view.role,
			Some(Role::RadioButton),
			"{text:?} is a radio button"
		);
		view.is(PropId::Selected)
	}

	/// The value that a finger on the slider of the setting `title` moves, if one can.
	pub fn thumb(&self, title: &str) -> Option<ValueId> {
		self.screen
			.view(self.screen.only(|view| view.label == title))
			.drags
	}

	/// Drags the slider of the setting `title` to `value`.
	pub fn slide(&mut self, title: &str, value: f32) {
		let thumb = self.thumb(title).expect("a finger moves the slider");
		self.screen.app.value_changed(thumb, value);
		let ended = DragEnded::Settled {
			snap: None,
			number: value,
		};
		self.screen.app.drag_ended(thumb, ended);
		self.settle();
	}

	/// Types `text` in the one text field, in place of what it has.
	pub fn type_text(&mut self, text: &str) {
		self.edits += 1;
		let input = self.input();
		self.screen.app.edit_text(input, self.edits, text);
		self.settle();
	}

	/// Presses the keyboard's action key in the one text field, which says `text`.
	pub fn submit(&mut self, text: &str) {
		let input = self.input();
		self.screen.app.submit_text(input, self.edits, text);
		self.settle();
	}

	fn input(&self) -> NodeId {
		let is_input = |view: &View| view.kind == Some(NodeKind::TextInput);
		self.screen.only(is_input)
	}

	/// Whether a sheet or a menu covers the screen.
	pub fn is_covered(&self) -> bool {
		self.screen.has(|view| view.kind == Some(NodeKind::Overlay))
	}

	pub fn has(&self, text: &str) -> bool {
		self.screen.has(|view| view.text == text)
	}

	/// The preferences that the phone keeps, apart from the secrets, as JSON.
	pub fn kept(&self) -> Value {
		match self.storage.preferences.get("preferences") {
			Some(json) => serde_json::from_str(json).unwrap(),
			None => json!(Preferences::default()),
		}
	}

	/// The ad proxies that the phone keeps as a secret, as JSON.
	pub fn kept_secret(&self) -> Value {
		serde_json::from_str(&self.storage.secrets["ad_proxy"]).unwrap()
	}
}
