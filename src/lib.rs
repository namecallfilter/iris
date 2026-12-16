//! Iris — a Twitch client for Android built in Rust with `gpui-native`.

pub mod api;
pub mod browse;
pub mod channel;
pub mod chat;
pub mod following;
pub mod moderation;
pub mod navigation;
pub mod player;
pub mod settings;
pub mod ui;

use gpui::components::Theme;
use gpui::material_symbols::MaterialSymbols;
use gpui::native::{SystemBarIcons, WindowExt};
use gpui::prelude::*;
use gpui::{
	App, Application, Entity, Result, Subscription, Window, WindowAppearance, WindowHandle,
	WindowOptions,
};

use crate::navigation::Shell;

#[gpui::native::main]
fn main() {
	Application::new().with_assets(MaterialSymbols).run(|cx| {
		open(cx).expect("the app has no window yet");
	});
}

/// Root view of the Iris application.
#[derive(Debug)]
pub struct IrisApp {
	shell: Entity<Shell>,
	_appearance: Subscription,
}

impl IrisApp {
	fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
		show_system_bar_icons(window);
		Self {
			shell: cx.new(Shell::new),
			_appearance: cx.observe_window_appearance(window, |_, window, _| {
				show_system_bar_icons(window);
			}),
		}
	}
}

/// Gives the system bars the icons that show on the theme's background.
fn show_system_bar_icons(window: &mut Window) {
	let icons = match window.appearance() {
		WindowAppearance::Light | WindowAppearance::VibrantLight => SystemBarIcons::Dark,
		WindowAppearance::Dark | WindowAppearance::VibrantDark => SystemBarIcons::Light,
	};
	window.set_status_bar_icons(icons);
	window.set_navigation_bar_icons(icons);
}

impl Render for IrisApp {
	fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
		self.shell.clone()
	}
}

/// Opens the Iris application window.
///
/// # Errors
///
/// Returns an error if the app already has a window.
pub fn open(cx: &mut App) -> Result<WindowHandle<IrisApp>> {
	Theme::set(ui::theme(), cx);
	cx.open_window(WindowOptions::default(), |window, cx| {
		cx.new(|cx| IrisApp::new(window, cx))
	})
}

#[cfg(test)]
mod tests {
	use gpui::native::{Environment, TestApp};
	use gpui_native_wire::{Batch, Op, Prop, PropChange};

	use super::*;

	fn launch() -> TestApp {
		let mut app = TestApp::with_assets(MaterialSymbols);
		app.update(open).expect("the app has no window yet");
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
		let mut app = launch();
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
	fn the_system_bars_icons_show_on_the_systems_light_and_dark_themes() {
		let mut app = launch();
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
}
