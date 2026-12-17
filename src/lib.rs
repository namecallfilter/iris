//! Iris — a Twitch client for Android built in Rust with `gpui-native`.

pub mod api;
pub mod auth;
pub mod browse;
pub mod channel;
pub mod chat;
pub mod engagement;
pub mod following;
pub mod moderation;
pub mod navigation;
pub mod player;
pub mod settings;
pub mod ui;

use std::io;

use gpui::material_symbols::MaterialSymbols;
use gpui::native::{SystemBarIcons, WindowExt};
use gpui::prelude::*;
use gpui::{
	App, Application, Entity, Result, Subscription, Task, TaskExt, Window, WindowHandle,
	WindowOptions,
};

use crate::api::TwitchClient;
use crate::auth::{AuthStore, IntegrityPage, SavedSession};
use crate::chat::ChatConnector;
use crate::navigation::Shell;
use crate::settings::PreferencesStore;

#[gpui::native::main]
fn main() {
	Application::new().with_assets(MaterialSymbols).run(|cx| {
		let twitch = twitch_client().expect("the system can start a thread for the client");
		open(twitch, cx).detach_and_log_err(cx);
	});
}

/// The client of Twitch, or, in a debug build, of the server that the instrumentation tests stand in
/// for Twitch with, so that they run offline.
fn twitch_client() -> io::Result<TwitchClient> {
	#[cfg(debug_assertions)]
	{
		use std::env;
		if let Ok(endpoint) = env::var("IRIS_TWITCH_ENDPOINT") {
			return TwitchClient::with_endpoint(&endpoint);
		}
	}
	TwitchClient::new()
}

/// Root view of the Iris application.
#[derive(Debug)]
pub struct IrisApp {
	auth: Entity<AuthStore>,
	shell: Entity<Shell>,
	_subscriptions: [Subscription; 3],
}

impl IrisApp {
	fn new(
		twitch: TwitchClient, session: Option<SavedSession>,
		preferences: &Entity<PreferencesStore>, window: &mut Window, cx: &mut Context<Self>,
	) -> Self {
		show_system_bar_icons(window, cx);
		let mut theme = preferences.read(cx).preferences().theme;
		let auth = cx.new(|cx| AuthStore::new(twitch.clone(), session, cx));
		Self {
			shell: cx.new(|cx| {
				let connector = ChatConnector::new(twitch.clone());
				Shell::new(
					twitch,
					auth.clone(),
					preferences.clone(),
					connector,
					window,
					cx,
				)
			}),
			_subscriptions: [
				cx.observe(&auth, |_, _, cx| cx.notify()),
				cx.observe_window_appearance(window, |_, window, cx| {
					show_system_bar_icons(window, cx);
				}),
				cx.observe_in(preferences, window, move |_, preferences, window, cx| {
					let chosen = preferences.read(cx).preferences().theme;
					if chosen != theme {
						theme = chosen;
						ui::set_theme(theme, cx);
						show_system_bar_icons(window, cx);
					}
				}),
			],
			auth,
		}
	}
}

/// Gives the system bars the icons that show on the theme's background.
fn show_system_bar_icons(window: &mut Window, cx: &App) {
	let icons = if ui::is_dark(window, cx) {
		SystemBarIcons::Light
	} else {
		SystemBarIcons::Dark
	};
	window.set_status_bar_icons(icons);
	window.set_navigation_bar_icons(icons);
}

impl Render for IrisApp {
	fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		IntegrityPage::behind(self.auth.read(cx).integrity_page(), self.shell.clone())
	}
}

/// Opens the Iris application window once it has read the user's preferences and session, so that
/// the window shows from the start in the theme that they chose and what they are signed in to see.
/// Every screen loads with `twitch`.
///
/// # Errors
///
/// The task returns an error if the app already has a window.
pub fn open(twitch: TwitchClient, cx: &App) -> Task<Result<WindowHandle<IrisApp>>> {
	let preferences = PreferencesStore::load(cx);
	let session = SavedSession::load(cx);
	cx.spawn(async move |cx| {
		let preferences = preferences.await;
		let session = session.await;
		cx.update(|cx| {
			ui::set_theme(preferences.preferences().theme, cx);
			let preferences = cx.new(|_| preferences);
			cx.open_window(WindowOptions::default(), |window, cx| {
				cx.new(|cx| IrisApp::new(twitch, session, &preferences, window, cx))
			})
		})
	})
}

#[cfg(test)]
mod tests {
	use gpui::WindowAppearance;
	use gpui::native::{Environment, HostEvent, HostRequest, TestApp};
	use gpui_native_wire::{Batch, Op, Prop, PropChange};
	use serde_json::json;

	use super::*;

	/// Launches the app on a phone in `appearance` that keeps `preferences`.
	fn launch(appearance: WindowAppearance, preferences: Option<&str>) -> TestApp {
		let mut app = TestApp::with_assets(MaterialSymbols);
		app.environment_changed(Environment {
			appearance,
			..Environment::default()
		});
		let twitch = TwitchClient::with_endpoint("http://127.0.0.1:0").unwrap();
		let opened = app.update(|cx| open(twitch, cx));
		for request in app.take_host_requests() {
			let HostRequest::Call { request, name, .. } = request else {
				panic!("the app reads its preferences before it opens, not {request:?}");
			};
			let stored = preferences.filter(|_| name == "gpui.read_preference");
			app.send(HostEvent::Reply {
				request,
				value: json!(stored).to_string(),
			});
		}
		app.block_on(opened).expect("the app has no window yet");
		app
	}

	/// The icons of the status bar and of the navigation bar, as the app last gave them.
	fn system_bar_icons(app: &mut TestApp) -> Option<(SystemBarIcons, SystemBarIcons)> {
		let batches = app.take_batches();
		let icons = batches.iter().flat_map(|bytes| {
			let batch = Batch::parse(bytes).expect("the engine writes well-formed batches");
			let icons = batch.ops().filter_map(|op| match op {
				Op::SetSystemBarIcons {
					status, navigation, ..
				} => Some((status?, navigation?)),
				_ => None,
			});
			icons.collect::<Vec<_>>()
		});
		icons.last()
	}

	#[test]
	fn launches_iris_root_screen() {
		let mut app = launch(WindowAppearance::Light, None);
		assert!(app.find_tag("welcome-title").is_some());
		let batches = app.take_batches();
		let has_text = batches.iter().any(|bytes| {
			let batch = Batch::parse(bytes).expect("the engine writes well-formed batches");
			batch.ops().any(|op| match op {
				Op::SetProps { props, .. } => props
					.into_iter()
					.any(|change| change == PropChange::Set(Prop::Text("Welcome to Iris"))),
				_ => false,
			})
		});
		assert!(has_text);
	}

	#[test]
	fn the_system_bars_icons_show_on_the_systems_light_and_dark_themes() {
		let mut app = launch(WindowAppearance::Light, None);
		assert_eq!(
			system_bar_icons(&mut app),
			Some((SystemBarIcons::Dark, SystemBarIcons::Dark))
		);
		app.environment_changed(Environment {
			appearance: WindowAppearance::Dark,
			..Environment::default()
		});
		assert_eq!(
			system_bar_icons(&mut app),
			Some((SystemBarIcons::Light, SystemBarIcons::Light))
		);
	}

	#[test]
	fn the_app_opens_in_the_theme_that_the_user_chose() {
		for (theme, appearance, icons) in [
			("light", WindowAppearance::Dark, SystemBarIcons::Dark),
			("dark", WindowAppearance::Light, SystemBarIcons::Light),
		] {
			let preferences = json!({ "theme": theme }).to_string();
			let mut app = launch(appearance, Some(&preferences));
			assert_eq!(system_bar_icons(&mut app), Some((icons, icons)), "{theme}");
		}
	}
}
