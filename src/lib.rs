//! Iris — a Twitch client for Android built in Rust with `gpui-native`.

pub mod api;
pub mod navigation;
pub mod player;
pub mod settings;
pub mod ui;

use gpui::components::{ColorScheme, Colors, Theme};
use gpui::material_symbols::MaterialSymbols;
use gpui::native::{SystemBarIcons, WindowExt};
use gpui::prelude::*;
use gpui::{
	App, Application, Entity, Result, Subscription, Task, TaskExt, Window, WindowAppearance,
	WindowHandle, WindowOptions,
};

use crate::navigation::Shell;
use crate::settings::{PreferencesStore, ThemeMode};

#[gpui::native::main]
fn main() {
	Application::new().with_assets(MaterialSymbols).run(|cx| {
		open(cx).detach_and_log_err(cx);
	});
}

/// Root view of the Iris application.
#[derive(Debug)]
pub struct IrisApp {
	shell: Entity<Shell>,
	preferences: Entity<PreferencesStore>,
	/// The appearance that the theme was last set for.
	appearance: Option<WindowAppearance>,
	_subscriptions: [Subscription; 2],
}

impl IrisApp {
	fn new(store: PreferencesStore, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let preferences = cx.new(|_| store);
		let mut app = Self {
			shell: cx.new(Shell::new),
			_subscriptions: [
				cx.observe_in(&preferences, window, |app, _, window, cx| {
					app.show_theme(window, cx);
				}),
				cx.observe_window_appearance(window, Self::show_theme),
			],
			preferences,
			appearance: None,
		};
		app.show_theme(window, cx);
		app
	}

	/// Gives the app and the system bars the colors of the theme that the user picked.
	fn show_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let appearance = match self.preferences.read(cx).preferences().theme {
			ThemeMode::System => window.appearance(),
			ThemeMode::Light => WindowAppearance::Light,
			ThemeMode::Dark => WindowAppearance::Dark,
		};
		if self.appearance.replace(appearance) == Some(appearance) {
			return;
		}
		let (scheme, icons) = match appearance {
			WindowAppearance::Light | WindowAppearance::VibrantLight => {
				(ColorScheme::expressive_light(), SystemBarIcons::Dark)
			}
			WindowAppearance::Dark | WindowAppearance::VibrantDark => {
				(ColorScheme::dark(), SystemBarIcons::Light)
			}
		};
		let theme = Theme {
			colors: Colors::custom(scheme.clone(), scheme),
			..Theme::default()
		};
		Theme::set(theme, cx);
		window.set_status_bar_icons(icons);
		window.set_navigation_bar_icons(icons);
	}
}

impl Render for IrisApp {
	fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
		self.shell.clone()
	}
}

/// Opens the Iris application window once the user's preferences are read, so that its first frame
/// has their theme.
///
/// # Errors
///
/// The task returns an error if the app already has a window.
pub fn open(cx: &mut App) -> Task<Result<WindowHandle<IrisApp>>> {
	let store = PreferencesStore::load(cx);
	cx.spawn(async move |cx| {
		let store = store.await;
		cx.update(|cx| {
			cx.open_window(WindowOptions::default(), |window, cx| {
				cx.new(|cx| IrisApp::new(store, window, cx))
			})
		})
	})
}

#[cfg(test)]
mod tests {
	use gpui::native::{Environment, HostEvent, HostRequest, TestApp};
	use gpui::{Entity, WindowAppearance};
	use gpui_native_wire::{Batch, Op, Prop, PropChange};
	use serde_json::json;

	use super::*;

	/// Answers what the app reads before it opens its window, with `stored` as its preferences.
	fn answer_preferences(app: &mut TestApp, stored: Option<&str>) {
		for request in app.take_host_requests() {
			let (request, stored) = match request {
				HostRequest::Call {
					request,
					name: "gpui.read_preference",
					..
				} => (request, stored),
				HostRequest::Call {
					request,
					name: "gpui.read_secret",
					..
				} => (request, None),
				_ => panic!("the app reads its preferences first, not {request:?}"),
			};
			app.send(HostEvent::Reply {
				request,
				value: json!(stored).to_string(),
			});
		}
	}

	fn launch(stored: &str) -> (TestApp, Entity<IrisApp>) {
		let mut app = TestApp::with_assets(MaterialSymbols);
		let store = app.update(|cx| PreferencesStore::load(cx));
		answer_preferences(&mut app, Some(stored));
		let store = app.block_on(store);
		let mut root = None;
		app.update(|cx| {
			cx.open_window(WindowOptions::default(), |window, cx| {
				let app = cx.new(|cx| IrisApp::new(store, window, cx));
				root.insert(app).clone()
			})
		})
		.unwrap();
		(app, root.unwrap())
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
		let mut app = TestApp::with_assets(MaterialSymbols);
		let opened = app.update(open);
		assert!(app.find_tag("iris-title").is_none());
		answer_preferences(&mut app, None);
		app.block_on(opened).unwrap();
		assert!(app.find_tag("iris-title").is_some());
		let batches = app.take_batches();
		let has_text = batches.iter().any(|bytes| {
			let batch = Batch::parse(bytes).expect("the engine writes well-formed batches");
			batch.ops().any(|op| match op {
				Op::SetProps { props, .. } => props
					.into_iter()
					.any(|change| change == PropChange::Set(Prop::Text("Iris"))),
				_ => false,
			})
		});
		assert!(has_text);
	}

	#[test]
	fn the_app_has_the_theme_that_the_user_picked_and_the_systems_until_then() {
		let (mut app, _root) = launch("{}");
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

		let (mut app, root) = launch(r#"{"theme":"dark"}"#);
		assert_eq!(
			system_bar_icons(&mut app),
			Some((SystemBarIcons::Light, SystemBarIcons::Light))
		);
		app.update(|cx| {
			let preferences = root.read(cx).preferences.clone();
			preferences.update(cx, |store, cx| {
				store.update(|preferences| preferences.theme = ThemeMode::Light, cx);
			});
		});
		assert_eq!(
			system_bar_icons(&mut app),
			Some((SystemBarIcons::Dark, SystemBarIcons::Dark))
		);
	}
}
