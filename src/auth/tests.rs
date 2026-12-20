use std::thread;
use std::time::{Duration, Instant};

use gpui::WindowAppearance;
use gpui::android::{HostError, HostEvent, HostRequest, NodeId, RequestId, TestApp};
use gpui_android_wire::NodeKind;
use reqwest::Url;
use serde_json::{Value, json};

use super::login_screen::LoginError;
use super::*;
use crate::api::test_server::{Reply, Request, Server};
use crate::api::{ApiError, IntegrityGrant, TwitchClient, WEB_CLIENT_ID};
use crate::channel::tests::operation;
use crate::following::tests as following;
use crate::open;
use crate::ui::tests::screen::{Screen, appearing};
use crate::ui::{ThemeMode, set_theme};

const WEBVIEW: &str = "io.github.namecallfilter.gpui.webview.";
const OFFER: &str = "Welcome to Iris";
const OAUTH_TOKEN: &str = "oauth-s3cret";
const INTEGRITY: &str = "integrity-s3cret";
const LIGHT_BACKGROUND: &str = "#f8f8f8ff";
const DARK_BACKGROUND: &str = "#000000ff";

/// The app on a phone, whose client sends its requests to a [`Server`].
struct Phone {
	screen: Screen,
	server: Server,
	twitch: TwitchClient,
	device: Device,
}

/// What Android does for the app.
#[derive(Default)]
struct Device {
	/// What the app keeps encrypted of its session.
	session: Option<String>,
	/// The cookies of Twitch's website.
	cookies: Option<String>,
	/// What the app keeps of the user's preferences.
	preferences: Option<String>,
	/// Whether the system is in dark mode.
	appearance: WindowAppearance,
	/// The pages that are open, each with its options, which follow what the app changes of them.
	pages: Vec<(RequestId, Value)>,
	/// What the app had the device do, such as `go_back`, in order.
	done: Vec<&'static str>,
	toast: Option<String>,
}

impl Device {
	/// Has the web page say that `login` is logged in on it.
	fn log_in(&mut self, login: &str) {
		self.cookies = Some(format!(
			"unique_id=device-{login}; auth-token={login}; theme=dark"
		));
	}

	/// Does what the app asks for, until it asks for nothing more.
	fn serve(&mut self, app: &mut TestApp) {
		loop {
			let requests = app.take_host_requests();
			if requests.is_empty() {
				return;
			}
			for request in requests {
				self.answer(request, app);
			}
		}
	}

	fn answer(&mut self, request: HostRequest, app: &mut TestApp) {
		match request {
			HostRequest::Call {
				request,
				name,
				arguments,
			} => {
				let arguments: Value = serde_json::from_str(&arguments).unwrap();
				let value = self.call(name, &arguments).to_string();
				app.send(HostEvent::Reply { request, value });
			}
			HostRequest::OpenStream {
				request,
				name,
				arguments,
			} if name.starts_with(WEBVIEW) => {
				let options = serde_json::from_str(&arguments).unwrap();
				self.pages.push((request, options));
			}
			HostRequest::Cancel { request } => {
				let open = self.pages.len();
				self.pages.retain(|(page, _)| *page != request);
				if self.pages.len() < open {
					self.done.push("close");
				}
			}
			_ => {}
		}
	}

	fn call(&mut self, name: &'static str, arguments: &Value) -> Value {
		let is_session = arguments["key"] == "twitch_session";
		match name.strip_prefix(WEBVIEW).unwrap_or(name) {
			"gpui.read_secret" if is_session => return json!(self.session),
			"gpui.read_preference" => return json!(self.preferences),
			"gpui.write_secret" if is_session => {
				self.session = arguments["value"].as_str().map(str::to_owned);
				self.done.push(if self.session.is_some() {
					"keep"
				} else {
					"forget"
				});
			}
			"gpui.show_toast" => self.toast = arguments["text"].as_str().map(str::to_owned),
			"cookies" => {
				assert_eq!(arguments["url"], "https://www.twitch.tv/");
				return json!(self.cookies);
			}
			"clear_browsing_data" => {
				assert_eq!(
					*arguments,
					json!({"cookies": true, "dom_storage": true, "cache": true}),
					"signing out clears all that Twitch's website keeps"
				);
				self.cookies = None;
				self.done.push("clear");
			}
			"evaluate_javascript" => {
				self.done.push("script");
				return json!("1");
			}
			"go_back" => self.done.push("go_back"),
			"configure" => {
				let (_, page) = (self.pages.iter_mut())
					.find(|(_, page)| page["page"] == arguments["page"])
					.expect("the app configures an open page");
				for setting in ["theme", "background_color"] {
					if !arguments[setting].is_null() {
						page[setting] = arguments[setting].clone();
					}
				}
				self.done.push("configure");
			}
			_ => {}
		}
		Value::Null
	}
}

impl Phone {
	/// Starts the app on `device`, where Twitch answers with what `reply` returns.
	fn launch(mut device: Device, reply: impl FnMut(&Request) -> Reply + Send + 'static) -> Self {
		let server = Server::start(reply);
		let twitch = TwitchClient::with_endpoint(&server.endpoint).unwrap();
		let mut app = TestApp::new();
		app.environment_changed(appearing(device.appearance));
		let opened = app.update(|cx| open(twitch.clone(), cx));
		device.serve(&mut app);
		app.block_on(opened).expect("the app has no window yet");
		let mut phone = Self {
			screen: Screen::of(app),
			server,
			twitch,
			device,
		};
		phone.sync();
		phone
	}

	/// The app with the session of `login`, who signed in before it was started.
	fn signed_in(login: &str, reply: impl FnMut(&Request) -> Reply + Send + 'static) -> Self {
		Self::launch(device_of(login), reply)
	}

	fn sync(&mut self) {
		self.screen.app.run_until_parked();
		self.device.serve(&mut self.screen.app);
		self.screen.sync();
		self.screen.fill_lists();
		self.screen.finish_animations();
	}

	/// Runs the app until `is_so` holds.
	fn until(&mut self, what: &str, is_so: impl Fn(&Self) -> bool) {
		let started = Instant::now();
		loop {
			self.sync();
			if is_so(self) {
				return;
			}
			let shown = self.screen.texts();
			assert!(
				started.elapsed() < Duration::from_secs(10),
				"{what} does not happen, and the app shows {shown:?}"
			);
			thread::sleep(Duration::from_millis(1));
		}
	}

	fn until_says(&mut self, text: &str) {
		self.until(text, |phone| phone.screen.says(text));
	}

	fn tap(&mut self, text: &str) {
		self.screen.tap(text);
		self.sync();
	}

	fn open_login(&mut self) {
		self.tap("Log in with Twitch");
		assert!(self.screen.says("Sign in"));
	}

	/// The options of the one page that is open.
	fn page(&self) -> &Value {
		let [(_, page)] = &self.device.pages[..] else {
			panic!("one page is open, not {}", self.device.pages.len());
		};
		page
	}

	/// Has the one page that is open tell the app of `event`.
	fn tell(&mut self, event: &Value) {
		self.page();
		self.screen.app.send(HostEvent::StreamItem {
			request: self.device.pages[0].0,
			value: event.to_string(),
		});
		self.sync();
	}

	/// The parameter `name` of the URL that the login page was opened at.
	fn parameter(&self, name: &str) -> String {
		let url = Url::parse(self.page()["url"].as_str().unwrap()).unwrap();
		let mut parameters = url.query_pairs();
		let value = parameters.find_map(|(key, value)| (key == name).then(|| value.into_owned()));
		value.unwrap_or_else(|| panic!("the URL has the parameter {name}"))
	}

	/// Has the user let the app in on the login page.
	fn authorize(&mut self) {
		let state = self.parameter("state");
		self.tell(&json!({
			"event": "navigation_blocked",
			"url": format!("https://twitch.tv/login#access_token={OAUTH_TOKEN}&scope=&state={state}"),
			"main_frame": true,
		}));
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

	fn back_handler(&self) -> Option<NodeId> {
		let handlers = self.screen.all(|view| view.back.is_some()).into_iter();
		handlers.max_by_key(|&node| self.screen.view(node).back)
	}

	fn back(&mut self) {
		let handler = self.back_handler().expect("the app takes back");
		self.screen.app.back(handler, false);
		self.sync();
	}

	/// Has the system go into dark mode, or out of it.
	fn turn(&mut self, appearance: WindowAppearance) {
		self.device.appearance = appearance;
		self.screen.app.environment_changed(appearing(appearance));
		self.sync();
	}

	/// Whether the window shows a view of the host's own, such as a web page.
	fn shows_native_view(&self) -> bool {
		(self.screen).has(|view| view.kind == Some(NodeKind::NativeView))
	}
}

/// A device on which `login` signed in to the app.
fn device_of(login: &str) -> Device {
	let mut device = Device {
		session: Some(
			json!({
				"oauth_token": OAUTH_TOKEN,
				"web": {"token": login, "device_id": format!("device-{login}"), "integrity": null},
				"user": user(login),
			})
			.to_string(),
		),
		..Device::default()
	};
	device.log_in(login);
	device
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

/// What Twitch answers, whose tokens are the logins of their users, who follow the live channel 1.
fn answer(request: &Request) -> Reply {
	match (operation(request), request.header("authorization")) {
		("CurrentUser", Some(authorization)) => {
			let login = authorization.trim_start_matches("OAuth ");
			Reply::data(&json!({"currentUser": user(login)}))
		}
		("FollowedLiveUsers", Some(_)) => following::live(&["1"]),
		("FollowedUsers", Some(_)) => following::followed(["1"], None),
		_ => Reply::error("not in this test"),
	}
}

/// What Twitch answers to a session that needs an integrity grant.
fn guarded(request: &Request) -> Reply {
	match request.header("client-integrity") {
		Some(INTEGRITY) => answer(request),
		_ => Reply::error("failed integrity check"),
	}
}

fn web_headers(login: &str) -> Value {
	json!({
		"Authorization": format!("OAuth {login}"),
		"Client-Id": WEB_CLIENT_ID,
		"Client-Integrity": INTEGRITY,
		"Client-Session-Id": "session",
		"Client-Version": "version",
		"Device-ID": "web-device",
		"User-Agent": "browser",
	})
}

fn requested(headers: &Value) -> Value {
	let url = "https://gql.twitch.tv/gql";
	json!({"event": "requested", "url": url, "method": "POST", "headers": headers})
}

#[test]
fn the_user_signs_in_on_twitchs_page_and_stays_so_once_the_app_starts_again() {
	let mut phone = Phone::launch(Device::default(), answer);
	assert!(phone.screen.says(OFFER));
	phone.open_login();
	assert!(
		phone.page()["url"]
			.as_str()
			.unwrap()
			.starts_with("https://id.twitch.tv/oauth2/authorize?")
	);
	assert_eq!(phone.page()["dom_storage"], true);
	assert_eq!(phone.page()["headless"], Value::Null);
	assert!(phone.shows_native_view());
	assert!(phone.screen.has_label("Loading"));
	phone.tell(&json!({"event": "finished", "url": "https://www.twitch.tv/login?client_id=1"}));
	assert!(!phone.screen.has_label("Loading"));

	phone.device.log_in("ann");
	phone.authorize();
	phone.until_says("Title1");
	assert!(!phone.screen.says("Sign in"));
	assert_eq!(phone.device.pages.len(), 0);
	let confirmed = phone.received("CurrentUser");
	assert_eq!(confirmed.header("authorization"), Some("OAuth ann"));
	assert_eq!(confirmed.header("x-device-id"), Some("device-ann"));
	phone.tap("Settings");
	assert!(phone.screen.says("@ann"));

	let session = phone.device.session.clone();
	let kept: Value = serde_json::from_str(session.as_ref().unwrap()).unwrap();
	assert_eq!(kept["oauth_token"], OAUTH_TOKEN);
	assert_eq!(kept["web"]["token"], "ann");
	let device = Device {
		session,
		..Device::default()
	};
	let mut phone = Phone::launch(device, |_| Reply::Never);
	assert!(!phone.screen.says(OFFER));
	assert!(phone.twitch.is_signed_in());
	phone.tap("Settings");
	assert!(phone.screen.says("@ann"));
}

#[test]
fn a_session_that_the_app_keeps_never_shows_the_login_offer() {
	let mut device = device_of("ann");
	let twitch = TwitchClient::with_endpoint("http://127.0.0.1:0").unwrap();
	let mut app = TestApp::new();
	let opened = app.update(|cx| open(twitch, cx));
	let mut frames = app.take_batches();
	device.serve(&mut app);
	app.block_on(opened).unwrap();
	frames.extend(app.take_batches());
	assert_ne!(frames.len(), 0);
	let offer = OFFER.as_bytes();
	assert!(
		!frames
			.iter()
			.any(|frame| frame.windows(offer.len()).any(|text| text == offer))
	);
}

#[test]
fn a_session_that_cannot_be_read_is_none() {
	for session in ["", "{", "{}", r#"{"oauth_token": "a", "web": {}}"#] {
		let device = Device {
			session: Some(session.to_owned()),
			..Device::default()
		};
		let phone = Phone::launch(device, answer);
		assert!(phone.screen.says(OFFER), "{session}");
		assert!(!phone.twitch.is_signed_in());
	}
	let mut blank: Value = serde_json::from_str(&device_of("ann").session.unwrap()).unwrap();
	blank["web"]["token"] = json!("");
	let device = Device {
		session: Some(blank.to_string()),
		..Device::default()
	};
	assert!(Phone::launch(device, answer).screen.says(OFFER));
}

#[test]
fn signing_out_aborts_requests_and_leaves_nothing_of_the_user() {
	let mut phone = Phone::signed_in("ann", |request| {
		match (operation(request), request.header("authorization")) {
			("CurrentUser", _) => Reply::error("failed integrity check"),
			("TopStreams", Some(_)) => Reply::Never,
			_ => answer(request),
		}
	});
	phone.until("the integrity page", |phone| !phone.device.pages.is_empty());
	phone.until_says("Title1");
	phone.tap("Browse");
	phone.tap("Live Channels");
	let signed = phone.received("TopStreams");
	assert_eq!(signed.header("authorization"), Some("OAuth ann"));
	let restricted = "/variables/options/includeRestricted";
	assert_eq!(
		signed.body.pointer(restricted),
		Some(&json!(["SUB_ONLY_LIVE"]))
	);

	phone.tap("Settings");
	phone.tap("Sign out of Twitch");
	phone.server.aborted();
	assert!(phone.screen.says("Signed out"));
	assert!(!phone.twitch.is_signed_in());
	assert_eq!(phone.device.session, None);
	assert_eq!(phone.device.cookies, None);
	assert_eq!(phone.device.done, ["forget", "close", "clear"]);
	assert_eq!(phone.device.toast, None);

	let anonymous = phone.received("TopStreams");
	assert_eq!(anonymous.header("authorization"), None);
	assert_eq!(anonymous.body.pointer(restricted), Some(&Value::Null));
	phone.tap("Live");
	assert!(phone.screen.says(OFFER));
	assert_eq!(phone.device.session, None);
}

#[test]
fn a_session_that_twitch_refuses_is_signed_out_and_the_user_is_told() {
	let mut phone = Phone::signed_in("ann", |_| Reply::Status(401));
	phone.until_says(OFFER);
	assert!(!phone.twitch.is_signed_in());
	assert_eq!(phone.device.session, None);
	assert_eq!(phone.device.done, ["forget", "clear"]);
	let toast = phone.device.toast.take();
	assert_eq!(
		toast.as_deref(),
		Some("Your Twitch session ended. Sign in again.")
	);
}

#[test]
fn an_error_that_does_not_refuse_the_session_keeps_it() {
	let mut phone = Phone::signed_in("ann", |_| Reply::Status(503));
	phone.until_says("Couldn't load the channels you follow.");
	phone.received("CurrentUser");
	phone.sync();
	assert!(phone.twitch.is_signed_in());
	assert!(phone.device.session.is_some());
	assert_eq!(phone.device.done, [""; 0]);
}

#[test]
fn another_account_takes_the_place_of_the_one_before() {
	let mut phone = Phone::signed_in("ann", answer);
	phone.until_says("Title1");
	phone.tap("Settings");
	phone.tap("Switch Twitch account");
	assert!(phone.screen.says("Sign in"));
	phone.device.log_in("bob");
	phone.authorize();
	phone.until_says("@bob");
	assert!(!phone.screen.says("@ann"));
	let kept: Value = serde_json::from_str(&phone.device.session.clone().unwrap()).unwrap();
	assert_eq!(kept["user"]["login"], "bob");
	let authorization = |request: &Request| request.header("authorization").map(str::to_owned);
	while authorization(&phone.received("FollowedUsers")).as_deref() != Some("OAuth bob") {}
}

#[test]
fn the_users_new_name_is_shown_and_kept() {
	let mut phone = Phone::signed_in("ann", |request| match operation(request) {
		"CurrentUser" => {
			let mut user = user("ann");
			user["displayName"] = json!("Annie");
			Reply::data(&json!({"currentUser": user}))
		}
		_ => answer(request),
	});
	phone.tap("Settings");
	phone.until_says("Annie");
	assert!(phone.device.session.unwrap().contains("Annie"));
}

#[test]
fn a_headless_page_renews_the_integrity_grant_that_the_session_keeps() {
	let mut phone = Phone::signed_in("ann", guarded);
	phone.until("the integrity page", |phone| !phone.device.pages.is_empty());
	let page = phone.page();
	assert_eq!(page["url"], "https://www.twitch.tv/directory/all");
	assert_eq!(
		page["observe_requests"],
		json!([{"endpoint": "https://gql.twitch.tv/gql"}])
	);
	assert_eq!(page["headless"], json!({"size": null}));
	assert!(!phone.shows_native_view());

	let mut anonymous = web_headers("ann");
	anonymous.as_object_mut().unwrap().remove("Authorization");
	let mut without_grant = web_headers("ann");
	let headers = without_grant.as_object_mut().unwrap();
	headers.remove("Client-Integrity");
	phone.tell(&requested(&anonymous));
	phone.tell(&requested(&without_grant));
	phone.tell(&json!({"event": "finished", "url": "https://www.twitch.tv/directory/all"}));
	assert_eq!(phone.device.done, ["script"]);
	phone.tell(&requested(&web_headers("ann")));
	phone.until_says("Title1");
	assert_eq!(phone.device.done, ["script", "close", "keep"]);

	let device = Device {
		session: phone.device.session.clone(),
		..Device::default()
	};
	let mut phone = Phone::launch(device, guarded);
	phone.until_says("Title1");
	assert_eq!(phone.device.done, [""; 0]);
	let request = phone.received("FollowedUsers");
	assert_eq!(request.header("x-device-id"), Some("web-device"));
	assert_eq!(request.header("user-agent"), Some("browser"));
}

#[test]
fn a_page_of_another_user_or_one_that_does_not_load_gives_no_grant() {
	let failed = json!({"event": "failed", "url": "", "code": -2, "description": "net::ERR"});
	for event in [
		requested(&web_headers("bob")),
		failed,
		json!({"event": "renderer_gone", "crashed": true}),
	] {
		let mut phone = Phone::signed_in("ann", |request| match operation(request) {
			"CurrentUser" | "FollowedLiveUsers" | "FollowedUsers" => {
				Reply::error("failed integrity check")
			}
			_ => answer(request),
		});
		phone.until("the integrity page", |phone| !phone.device.pages.is_empty());
		phone.tell(&event);
		phone.until("the end", |phone| phone.device.done.contains(&"close"));
		assert!(phone.twitch.is_signed_in());
		assert!(!phone.device.done.contains(&"keep"));
	}
}

#[test]
fn a_grant_that_the_sign_in_needed_is_the_sessions_first() {
	let mut phone = Phone::launch(Device::default(), guarded);
	phone.open_login();
	phone.device.log_in("ann");
	phone.authorize();
	phone.until("the integrity page", |phone| !phone.device.pages.is_empty());
	assert_eq!(phone.page()["headless"], json!({"size": null}));
	assert!(phone.screen.says("Signing you in…"));
	assert!(!phone.shows_native_view());
	phone.tell(&requested(&web_headers("ann")));
	phone.until_says("Title1");
	assert_eq!(phone.device.done, ["close", "close", "keep"]);
	assert!(phone.device.session.unwrap().contains(INTEGRITY));
}

#[test]
fn a_sign_in_that_fails_says_so_and_can_be_tried_again() {
	const NOT_LOADED: &str = "Couldn't load Twitch's sign-in page. Check your connection.";
	const CLOSED: &str = "Twitch's sign-in page closed unexpectedly.";
	const NOT_CONFIRMED: &str = "Twitch didn't confirm the sign-in.";
	let url = "https://www.twitch.tv/login";
	let mut phone = Phone::launch(Device::default(), |_| Reply::Status(401));
	phone.open_login();
	let mut states = vec![phone.parameter("state")];
	for (event, message) in [
		(
			json!({"event": "failed", "url": url, "code": -2, "description": "net::ERR"}),
			NOT_LOADED,
		),
		(
			json!({"event": "http_error", "url": url, "status": 503}),
			NOT_LOADED,
		),
		(json!({"event": "renderer_gone", "crashed": true}), CLOSED),
		(
			json!({
				"event": "navigation_blocked",
				"url": "https://twitch.tv/login?error=access_denied&state=1",
				"main_frame": true,
			}),
			"Twitch didn't let Iris use your account.",
		),
		(
			json!({"event": "started", "url": "https://www.twitch.tv/login#access_token=a&state=1"}),
			NOT_CONFIRMED,
		),
	] {
		phone.tell(&event);
		assert!(phone.screen.says(message), "{event}");
		assert_eq!(phone.device.pages.len(), 0);
		phone.tap("Try again");
		assert!(!phone.screen.says(message));
		let state = phone.parameter("state");
		assert!(!states.contains(&state));
		states.push(state);
	}

	// Nobody is logged in on the website, and then Twitch refuses the token of who is.
	phone.authorize();
	assert!(phone.screen.says(NOT_CONFIRMED));
	phone.tap("Try again");
	phone.device.log_in("ann");
	phone.authorize();
	phone.until_says(NOT_CONFIRMED);
	assert!(!phone.twitch.is_signed_in());
	assert_eq!(phone.device.session, None);

	phone.tap("Back");
	assert!(phone.screen.says(OFFER));
}

#[test]
fn an_error_of_the_website_that_the_page_explains_stays_on_it() {
	let mut phone = Phone::launch(Device::default(), answer);
	phone.open_login();
	let url = "https://www.twitch.tv/login";
	phone.tell(&json!({"event": "http_error", "url": url, "status": 404}));
	phone.tell(&json!({
		"event": "navigation_blocked",
		"url": "https://twitch.tv/login?error=access_denied",
		"main_frame": false,
	}));
	assert_eq!(phone.device.pages.len(), 1);
	assert!(!phone.screen.says("Try again"));
}

#[test]
fn a_host_without_web_pages_says_so() {
	let mut phone = Phone::launch(Device::default(), answer);
	phone.open_login();
	let (request, _) = phone.device.pages.remove(0);
	phone.screen.app.send(HostEvent::RequestFailed {
		request,
		error: HostError::Failed("no WebView".to_owned()),
	});
	phone.sync();
	assert!(phone.screen.says("Couldn't open Twitch's sign-in page."));
}

#[test]
fn back_goes_through_the_pages_of_the_website_and_then_gives_the_sign_in_up() {
	let mut phone = Phone::launch(Device::default(), answer);
	phone.open_login();
	let url = "https://www.twitch.tv/signup";
	phone.tell(&json!({"event": "visited", "url": url, "can_go_back": true}));
	phone.back();
	assert_eq!(phone.device.done, ["go_back"]);
	assert!(phone.screen.says("Sign in"));

	let url = "https://www.twitch.tv/login";
	phone.tell(&json!({"event": "visited", "url": url, "can_go_back": false}));
	phone.back();
	phone.until("the end of the page", |phone| phone.device.pages.is_empty());
	assert_eq!(phone.device.done, ["go_back", "close"]);
	assert!(phone.screen.says(OFFER));
	assert_eq!(phone.back_handler(), None);
}

#[test]
fn twitchs_page_opens_in_the_apps_theme_on_the_apps_background() {
	for (chosen, appearance, theme, background) in [
		("light", WindowAppearance::Dark, "light", LIGHT_BACKGROUND),
		("dark", WindowAppearance::Light, "dark", DARK_BACKGROUND),
		("system", WindowAppearance::Light, "light", LIGHT_BACKGROUND),
		("system", WindowAppearance::Dark, "dark", DARK_BACKGROUND),
	] {
		let device = Device {
			preferences: Some(json!({"theme": chosen}).to_string()),
			appearance,
			..Device::default()
		};
		let mut phone = Phone::launch(device, answer);
		phone.open_login();
		let case = format!("{chosen} in {appearance:?}");
		assert_eq!(phone.page()["theme"], theme, "{case}");
		assert_eq!(phone.page()["background_color"], background, "{case}");
		assert_eq!(phone.device.done, [""; 0], "{case}");
	}
}

#[test]
fn twitchs_page_follows_the_system_and_the_theme_that_the_user_chooses() {
	let mut phone = Phone::launch(Device::default(), answer);
	phone.open_login();
	assert_eq!(phone.page()["theme"], "light");
	phone.turn(WindowAppearance::Dark);
	assert_eq!(phone.page()["theme"], "dark");
	assert_eq!(phone.page()["background_color"], DARK_BACKGROUND);

	phone
		.screen
		.app
		.update(|cx| set_theme(ThemeMode::Light, cx));
	phone.sync();
	assert_eq!(phone.page()["theme"], "light");
	assert_eq!(phone.page()["background_color"], LIGHT_BACKGROUND);
	phone.turn(WindowAppearance::Light);
	assert_eq!(phone.device.done, ["configure", "configure"]);

	let url = "https://www.twitch.tv/login";
	phone.tell(&json!({"event": "failed", "url": url, "code": -2, "description": "net::ERR"}));
	phone.screen.app.update(|cx| set_theme(ThemeMode::Dark, cx));
	phone.sync();
	phone.tap("Try again");
	assert_eq!(phone.page()["theme"], "dark");
	assert_eq!(phone.page()["background_color"], DARK_BACKGROUND);
}

#[test]
fn a_sign_in_that_the_user_leaves_while_twitch_confirms_it_is_given_up() {
	let mut phone = Phone::launch(Device::default(), |request| match operation(request) {
		"CurrentUser" => Reply::Never,
		_ => answer(request),
	});
	phone.open_login();
	phone.device.log_in("ann");
	phone.authorize();
	assert!(phone.screen.says("Signing you in…"));
	phone.received("CurrentUser");
	phone.back();
	phone.server.aborted();
	assert!(phone.screen.says(OFFER));
	assert!(!phone.twitch.is_signed_in());
	assert_eq!(phone.device.session, None);
}

#[test]
fn a_sign_in_ends_while_the_screen_that_the_user_left_still_moves_out() {
	let mut phone = Phone::launch(Device::default(), |request| match operation(request) {
		"CurrentUser" => Reply::Never,
		_ => answer(request),
	});
	phone.tap("Settings");
	phone.tap("Sign in to Twitch");
	phone.device.log_in("ann");
	phone.authorize();
	phone.received("CurrentUser");
	let back = phone.screen.taps("Back").unwrap();
	phone.screen.app.click(back);
	phone.server.aborted();
	phone.sync();
	assert!(phone.screen.says("Signed out"));
	assert!(!phone.twitch.is_signed_in());
	assert_eq!(phone.device.session, None);
}

#[test]
fn another_account_that_twitch_refuses_leaves_the_user_signed_in() {
	let mut phone = Phone::signed_in("ann", |request| {
		if request.header("authorization") == Some("OAuth bob") {
			Reply::Status(401)
		} else {
			answer(request)
		}
	});
	phone.until_says("Title1");
	phone.tap("Settings");
	phone.tap("Switch Twitch account");
	phone.device.log_in("bob");
	phone.authorize();
	phone.until_says("Twitch didn't confirm the sign-in.");
	phone.back();
	phone.until_says("@ann");
	assert!(phone.twitch.is_signed_in());
	assert!(phone.device.session.unwrap().contains("ann"));
}

#[test]
fn nothing_secret_is_in_the_debug_or_the_error_of_a_value() {
	let session = device_of("ann-s3cret").session.unwrap();
	let mut session: SavedSession = serde_json::from_str(&session).unwrap();
	let headers = web_headers("ann-s3cret");
	let headers = headers.as_object().unwrap().iter();
	let headers = headers.map(|(name, value)| (&**name, value.as_str().unwrap()));
	let grant = IntegrityGrant::from_web_headers(headers.chain([("X-Device-Id", "s3cret")]));
	session.web.integrity = grant.clone();

	let leaked = HostError::Value("invalid type: string \"auth-token=s3cret\"".to_owned());
	let host = LoginError::from(leaked);
	let twitch = LoginError::from(ApiError::Status(401));
	let mut app = TestApp::new();
	let store = app.update(|cx| {
		use gpui::prelude::*;
		let twitch = TwitchClient::with_endpoint("http://127.0.0.1:0").unwrap();
		let store = cx.new(|cx| AuthStore::new(twitch, Some(session.clone()), cx));
		format!("{:?}", store.read(cx))
	});
	for shown in [
		format!("{session:?} {session:#?}"),
		format!("{grant:?}"),
		format!("{host} {host:?} {twitch} {twitch:?}"),
		store,
	] {
		assert!(!shown.contains("s3cret"), "{shown}");
	}
}
