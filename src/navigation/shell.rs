use gpui::components::{ShortNavigationBar, ShortNavigationBarItem, TabNavigator};
use gpui::material_symbols::{APPS, FAVORITE, SETTINGS};
use gpui::native::{AppExt, Intents};
use gpui::prelude::*;
use gpui::{Entity, Result, Task, TaskExt, Window, div, px};

use crate::api::{TwitchClient, User};
use crate::navigation::screen::Screens;
use crate::navigation::{Route, Tab, links};
use crate::settings::PreferencesStore;
use crate::ui::color_scheme;

/// The app's tabs, each with its own stack of screens, over the bar that selects them. It follows
/// the links that open the app.
///
/// The bar pads itself by the safe area at the bottom, and a screen pads itself at the sides of the
/// window that it reaches: all of them if it [`fills_window`](Route::fills_window), and all but the
/// bottom otherwise.
#[derive(Debug)]
pub struct Shell {
	tabs: Entity<TabNavigator<Route>>,
	account: Entity<Option<User>>,
}

impl Shell {
	/// The shell of a user who is signed out, whose screens load with `twitch`.
	pub fn new(
		twitch: TwitchClient, preferences: Entity<PreferencesStore>, cx: &mut Context<Self>,
	) -> Self {
		follow_links(cx).detach_and_log_err(cx);
		let account = cx.new(|_| None);
		let screens = Screens::new(twitch, preferences, account.clone(), cx);
		Self {
			tabs: cx.new(|cx| {
				TabNavigator::new(
					Tab::ALL.map(Route::Tab),
					move |route, cx| screens.view(route, cx),
					cx,
				)
			}),
			account,
		}
	}

	/// Has every screen show that `account` is signed in, or that nobody is, and load again what
	/// depends on it. The app calls it right after it signs its [`TwitchClient`] in or out, also if
	/// the user signs in to the same account again.
	pub fn set_account(&mut self, account: Option<User>, cx: &mut Context<Self>) {
		self.account.write(cx, account);
	}
}

fn navigation_bar(selected: usize, cx: &Context<Shell>) -> ShortNavigationBar {
	ShortNavigationBar::new().items(Tab::ALL.into_iter().enumerate().map(|(index, tab)| {
		let (id, label, symbol) = match tab {
			Tab::Following => ("following", "Following", FAVORITE),
			Tab::Browse => ("browse", "Browse", APPS),
			Tab::Settings => ("settings", "Settings", SETTINGS),
		};
		let is_selected = index == selected;
		let icon = if is_selected {
			symbol.filled()
		} else {
			symbol.svg()
		};
		ShortNavigationBarItem::new(id, label, icon, is_selected).on_click(cx.listener(
			move |shell, _, _, cx| {
				shell.tabs.update(cx, |tabs, cx| tabs.select(index, cx));
			},
		))
	}))
}

fn follow_links(cx: &Context<Shell>) -> Task<Result<()>> {
	let links = links();
	let mut intents = cx.open_host_stream(&Intents);
	cx.spawn(async move |shell, cx| {
		while let Some(intent) = intents.next().await {
			if let Some(route) = intent?.data.and_then(|url| links.route(&url)) {
				shell.update(cx, |shell, cx| {
					shell.tabs.update(cx, |tabs, cx| tabs.open(route, cx));
				})?;
			}
		}
		Ok(())
	})
}

impl Render for Shell {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let tabs = self.tabs.read(cx);
		let selected = tabs.selected();
		let fills_window = tabs.tabs()[selected]
			.read(cx)
			.routes()
			.last()
			.is_some_and(Route::fills_window);
		div()
			.flex()
			.flex_col()
			.size_full()
			.bg(scheme.background)
			.text_color(scheme.on_background)
			.child(div().flex_1().min_h(px(0.)).child(self.tabs.clone()))
			.when(!fills_window, |shell| {
				shell.child(navigation_bar(selected, cx))
			})
	}
}

#[cfg(test)]
mod tests;
