use gpui::components::{Navigator, Theme, TypeStyleExt};
use gpui::native::{AccessibleElement, SafeAreaElement, Sides};
use gpui::prelude::*;
use gpui::{AnyView, Entity, ReadGlobal, SharedString, Window, div};

use crate::navigation::{Playback, Route, Tab};
use crate::settings::{PreferencesStore, SettingsEvent, SettingsScreen};
use crate::ui::color_scheme;

/// The view of `route`, where the user can change `preferences`.
pub(super) fn screen(
	route: &Route, preferences: &Entity<PreferencesStore>, cx: &mut Context<Navigator<Route>>,
) -> AnyView {
	match route {
		Route::Tab(Tab::Settings) => settings_screen(preferences, cx).into(),
		route => {
			let route = route.clone();
			cx.new(|_| TitleScreen { route }).into()
		}
	}
}

fn settings_screen(
	preferences: &Entity<PreferencesStore>, cx: &mut Context<Navigator<Route>>,
) -> Entity<SettingsScreen> {
	let settings = cx.new(|cx| SettingsScreen::new(preferences, cx));
	cx.subscribe(&settings, |navigator, settings, event, cx| match event {
		SettingsEvent::SignIn => navigator.push(Route::Login, cx),
		SettingsEvent::SignOut => {
			settings.update(cx, |settings, cx| settings.set_account(None, cx));
		}
	})
	.detach();
	settings
}

/// A screen that shows only what it is.
struct TitleScreen {
	route: Route,
}

impl TitleScreen {
	fn title(&self) -> (&'static str, SharedString) {
		match &self.route {
			Route::Tab(Tab::Following) => ("iris-title", "Iris".into()),
			Route::Tab(Tab::Browse) => ("browse-title", "Browse".into()),
			Route::Tab(Tab::Settings) => ("settings-title", "Settings".into()),
			Route::Channel { login } => ("channel-title", login.clone()),
			Route::CategoryStreams { name, .. } => ("category-title", name.clone()),
			Route::Player(Playback::Live { login }) => ("live-title", login.clone()),
			Route::Player(Playback::Vod { id }) => ("vod-title", format!("Video {id}").into()),
			Route::Login => ("login-title", "Sign in".into()),
			Route::Report { login } => ("report-title", format!("Report {login}").into()),
		}
	}
}

impl Render for TitleScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let type_style = Theme::global(cx).typography.headline_small;
		let (tag, title) = self.title();
		let sides = Sides::TOP | Sides::LEFT | Sides::RIGHT;
		div()
			.size_full()
			.bg(color_scheme(window, cx).background)
			.safe_area_padding_at(if self.route.fills_window() {
				sides | Sides::BOTTOM
			} else {
				sides
			})
			.p_4()
			.child(div().test_tag(tag).type_style(type_style).child(title))
	}
}
