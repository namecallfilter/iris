//! The app's Android host, as far as the player uses it.

use std::time::{Duration, Instant};

use gpui::android::{HostEvent, HostRequest, RequestId, TestApp};
use serde_json::{Value, json};

use crate::ui::tests::screen::Screen;

const PATIENCE: Duration = Duration::from_secs(10);
const VIDEO: &str = "io.github.namecallfilter.gpui.video.";
const IRIS: &str = "io.github.namecallfilter.iris.";

/// What a test has its app in.
pub trait HoldsApp {
	fn test_app(&mut self) -> &mut TestApp;
}

impl HoldsApp for TestApp {
	fn test_app(&mut self) -> &mut TestApp {
		self
	}
}

impl HoldsApp for Screen {
	fn test_app(&mut self) -> &mut TestApp {
		&mut self.app
	}
}

/// Runs an app, whose host does what the app asks without a player that plays.
pub struct Host<A = TestApp> {
	pub app: A,
	/// What the app had the host do since the last [`Host::take_calls`], by the last part of its
	/// name and with its arguments.
	calls: Vec<(&'static str, Value)>,
	streams: Vec<(&'static str, RequestId, Value)>,
	/// What the player answers when it is asked what it does.
	pub playback: Value,
}

impl<A: HoldsApp> Host<A> {
	pub fn new(app: A) -> Self {
		Self {
			app,
			calls: Vec::new(),
			streams: Vec::new(),
			playback: playback(),
		}
	}

	/// Takes in what the app asked for, and answers it.
	pub fn sync(&mut self) {
		loop {
			let requests = self.app.test_app().take_host_requests();
			if requests.is_empty() {
				return;
			}
			for request in requests {
				match request {
					HostRequest::Call {
						request,
						name,
						arguments,
					} => {
						let arguments: Value = serde_json::from_str(&arguments).unwrap();
						let name = short(name);
						let value = match name {
							"decoders" => decoders(&arguments),
							"current_playback" => self.playback.clone(),
							_ => Value::Null,
						};
						self.calls.push((name, arguments));
						self.app.test_app().send(HostEvent::Reply {
							request,
							value: value.to_string(),
						});
					}
					HostRequest::OpenStream {
						request,
						name,
						arguments,
					} => {
						let arguments = serde_json::from_str(&arguments).unwrap();
						self.streams.push((short(name), request, arguments));
					}
					HostRequest::Cancel { request } => {
						self.streams.retain(|(_, open, _)| *open != request);
					}
					other => panic!("the app has no methods of its own, as for {other:?}"),
				}
			}
		}
	}

	/// The arguments of each call of `name` since the last [`take_calls`](Self::take_calls).
	pub fn calls(&self, name: &str) -> Vec<&Value> {
		let calls = self.calls.iter().filter(|(called, _)| *called == name);
		calls.map(|(_, arguments)| arguments).collect()
	}

	/// The names of the calls since the last time, apart from those that ask.
	pub fn take_calls(&mut self) -> Vec<&'static str> {
		let names = self.calls.drain(..).map(|(name, _)| name);
		names
			.filter(|name| !matches!(*name, "decoders" | "current_playback"))
			.collect()
	}

	/// The names of the streams that the app has open.
	pub fn streams(&self) -> Vec<&'static str> {
		self.streams.iter().map(|(name, ..)| *name).collect()
	}

	/// The arguments that the open stream `name` was opened with.
	pub fn stream(&self, name: &str) -> Option<&Value> {
		let mut streams = self.streams.iter();
		streams
			.find(|(open, ..)| *open == name)
			.map(|(.., arguments)| arguments)
	}

	/// Gives the app `item` in its open stream `name`.
	pub fn emit(&mut self, name: &str, item: &Value) {
		let request = self.request(name);
		self.app.test_app().send(HostEvent::StreamItem {
			request,
			value: item.to_string(),
		});
		self.sync();
	}

	pub fn end(&mut self, name: &str) {
		let request = self.request(name);
		self.streams.retain(|(_, open, _)| *open != request);
		self.app.test_app().send(HostEvent::StreamEnded { request });
		self.sync();
	}

	fn request(&self, name: &str) -> RequestId {
		let mut streams = self.streams.iter();
		let stream = streams.find(|(open, ..)| *open == name);
		let (_, request, _) = stream.unwrap_or_else(|| panic!("{name} is not open"));
		*request
	}

	/// Changes what the player does by the fields of `change`, and tells the app.
	pub fn plays(&mut self, change: &Value) {
		for (name, value) in change.as_object().unwrap() {
			self.playback[name] = value.clone();
		}
		let playback = self.playback.clone();
		self.emit("playback", &playback);
	}

	/// Runs the app for a moment.
	pub fn run(&mut self) {
		let moment = self.app.test_app().update(|cx| {
			let executor = cx.background_executor();
			executor.timer(Duration::from_millis(5))
		});
		self.app.test_app().block_on(moment);
		self.sync();
	}

	/// Runs the app until `is_so`.
	pub fn wait_until(&mut self, what: &str, is_so: impl Fn(&mut Self) -> bool) {
		let start = Instant::now();
		while !is_so(self) {
			assert!(start.elapsed() < PATIENCE, "{what} does not happen");
			self.run();
		}
	}
}

/// What a player does that plays a minute into its media.
fn playback() -> Value {
	json!({
		"playing": true,
		"is_playing": true,
		"state": "ready",
		"position_millis": 60_000,
		"buffered_millis": 62_000,
		"duration_millis": 3_600_000,
		"speed": 1,
		"live": null,
		"error": null,
	})
}

/// The phone's decoders of the media type that `arguments` name: one of HEVC and none of AV1.
fn decoders(arguments: &Value) -> Value {
	match arguments["mime"].as_str() {
		Some("video/hevc") => {
			json!([{"name": "c2.android.hevc.decoder", "hardware_accelerated": false}])
		}
		Some("video/av01") => json!([]),
		other => panic!("the player asks for no decoders of {other:?}"),
	}
}

fn short(name: &'static str) -> &'static str {
	(name.strip_prefix(VIDEO))
		.or_else(|| name.strip_prefix(IRIS))
		.or_else(|| name.strip_prefix("gpui."))
		.unwrap()
}
