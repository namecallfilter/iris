//! Iris — a Twitch client for Android built in Rust with `gpui-native`.

pub mod api;
pub mod channel;
pub mod player;
pub mod ui;

use gpui::native::{AccessibleElement, SafeAreaElement};
use gpui::prelude::*;
use gpui::{App, Application, Result, Window, WindowHandle, WindowOptions, div, rgb, white};

#[gpui::native::main]
fn main() {
	Application::new().run(|cx| {
		open(cx).expect("the app has no window yet");
	});
}

/// Root view of the Iris application.
#[derive(Debug, Default)]
pub struct IrisApp;

impl Render for IrisApp {
	fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
		div()
			.flex()
			.flex_col()
			.size_full()
			.safe_area_padding()
			.p_4()
			.bg(rgb(0x0e_0e10))
			.text_color(white())
			.child(div().test_tag("iris-title").text_xl().child("Iris"))
	}
}

/// Opens the Iris application window.
///
/// # Errors
///
/// Returns an error if the app already has a window.
pub fn open(cx: &mut App) -> Result<WindowHandle<IrisApp>> {
	cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| IrisApp))
}

#[cfg(test)]
mod tests {
	use gpui::native::TestApp;
	use gpui_native_wire::{Batch, Op, Prop, PropChange};

	fn texts(app: &mut TestApp) -> Vec<String> {
		let mut texts = Vec::new();
		for bytes in app.take_batches() {
			let batch = Batch::parse(&bytes).expect("the engine writes well-formed batches");
			for op in batch.ops() {
				let Op::SetProps { props, .. } = op else {
					continue;
				};
				for change in props {
					if let PropChange::Set(Prop::Text(text)) = change {
						texts.push(text.to_owned());
					}
				}
			}
		}
		texts
	}

	#[test]
	fn launches_iris_root_screen() {
		let mut app = TestApp::new();
		app.update(super::open).expect("the app has no window yet");
		assert!(app.find_tag("iris-title").is_some());
		assert_eq!(texts(&mut app), ["Iris"]);
	}
}
