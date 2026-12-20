use gpui::android::{AppExt, Intents};
use gpui::components::{Navigator, ShortNavigationBar, ShortNavigationBarItem, TabNavigator};
use gpui::material_symbols::{EXPLORE, FAVORITE, LIVE_TV, SETTINGS};
use gpui::prelude::*;
use gpui::{App, Entity, EventEmitter, Result, Subscription, Svg, Task, TaskExt, Window, div, px};

use crate::api::{TwitchClient, User};
use crate::auth::{AccountChanged, AuthStore};
use crate::chat::ChatConnector;
use crate::navigation::screen::{self, Screens};
use crate::navigation::{Link, Route, Tab, links};
use crate::player::{PlayerScreen, PlayerScreenEvent, Show};
use crate::settings::PreferencesStore;
use crate::ui::color_scheme;

/// The app's tabs, each with its own stack of screens, over the bar that selects them, and the
/// player, which is over the tabs or in a bar between the two. It follows the links that open the
/// app.
///
/// The bar pads itself by the safe area at the bottom, and a screen pads itself at the sides of the
/// window that it reaches: all of them if it [`fills_window`](Route::fills_window), and all but the
/// bottom otherwise.
#[derive(Debug)]
pub struct Shell {
	tabs: Entity<TabNavigator<Route>>,
	account: Entity<Option<User>>,
	player: Entity<PlayerScreen>,
	_subscriptions: [Subscription; 4],
}

/// A link that the system opened the app with.
impl EventEmitter<Link> for Shell {}

impl Shell {
	/// The shell of the user whom `auth` has signed in, if any, whose screens load with `twitch` and
	/// whose chats `connector` opens.
	pub fn new(
		twitch: TwitchClient, auth: Entity<AuthStore>, preferences: Entity<PreferencesStore>,
		connector: ChatConnector, window: &mut Window, cx: &mut Context<Self>,
	) -> Self {
		follow_links(cx).detach_and_log_err(cx);
		let account = auth.read(cx).user().cloned();
		let account = cx.new(|_| account);
		let player = cx.new(|cx| {
			let (twitch, auth) = (twitch.clone(), auth.clone());
			PlayerScreen::new(
				twitch,
				auth,
				&account,
				preferences.clone(),
				connector,
				window,
				cx,
			)
		});
		let subscriptions = [
			cx.subscribe(&auth, |shell, auth, _: &AccountChanged, cx| {
				let account = auth.read(cx).user().cloned();
				shell.set_account(account, cx);
			}),
			cx.subscribe_in(&cx.entity(), window, |shell, _, link, window, cx| {
				shell.follow(link, window, cx);
			}),
			cx.observe(&player, |_, _, cx| cx.notify()),
			cx.subscribe(&player, |shell, _, event, cx| match route_of(event) {
				// A tab's own screen is where the tab starts, not over the one that the user is on.
				route @ Route::Tab(_) => {
					shell.tabs.update(cx, |tabs, cx| tabs.open(route, cx));
				}
				route => shell.open(route, cx),
			}),
		];
		let screens = Screens::new(
			twitch,
			auth,
			preferences,
			account.clone(),
			player.clone(),
			cx,
		);
		Self {
			tabs: cx.new(|cx| {
				TabNavigator::lazy(
					Tab::ALL.map(Route::Tab),
					move |route, cx| screens.view(route, cx),
					cx,
				)
			}),
			account,
			player,
			_subscriptions: subscriptions,
		}
	}

	/// Has every screen show that `account` is signed in, or that nobody is, and load again what
	/// depends on it. It is called right after the [`AuthStore`] has signed the app's
	/// [`TwitchClient`] in or out, also if the user signs in to the same account again.
	pub fn set_account(&mut self, account: Option<User>, cx: &mut Context<Self>) {
		self.account.write(cx, account);
		cx.notify();
	}

	/// The navigator of the tab that the user is on.
	fn navigator(&self, cx: &mut App) -> Entity<Navigator<Route>> {
		self.tabs
			.update(cx, |tabs, cx| tabs.tab(tabs.selected(), cx))
	}

	/// Shows the tab at `index`, or, if it is shown, takes it back to its first screen, or that screen
	/// back to its top.
	fn select(&self, index: usize, cx: &mut App) {
		if self.tabs.read(cx).selected() == index {
			self.navigator(cx).update(cx, screen::reselect);
		} else {
			self.tabs.update(cx, |tabs, cx| tabs.select(index, cx));
		}
	}

	/// Opens the screen of `route` on the tab that the user is on.
	fn open(&self, route: Route, cx: &mut App) {
		let navigator = self.navigator(cx);
		navigator.update(cx, |navigator, cx| navigator.push(route, cx));
	}

	fn follow(&self, link: &Link, window: &mut Window, cx: &mut Context<Self>) {
		let route = match link {
			Link::Channel { login } => Route::Channel {
				login: login.clone(),
			},
			Link::Video { .. } => Route::Tab(Tab::Following),
		};
		self.tabs.update(cx, |tabs, cx| tabs.open(route, cx));
		self.player.update(cx, |player, cx| match link {
			Link::Channel { .. } => player.minimize(window, cx),
			Link::Video { id } => player.watch(Show::linked_video(id.clone()), window, cx),
		});
	}
}

fn route_of(event: &PlayerScreenEvent) -> Route {
	match event {
		PlayerScreenEvent::OpenChannel(login) => Route::Channel {
			login: login.clone(),
		},
		PlayerScreenEvent::OpenCategory { id, name } => Route::CategoryStreams {
			id: id.clone(),
			name: name.clone(),
		},
		PlayerScreenEvent::OpenLogin => Route::Login,
		PlayerScreenEvent::OpenReport(login) => Route::Report {
			login: login.clone(),
		},
		PlayerScreenEvent::OpenSettings => Route::Tab(Tab::Settings),
	}
}

/// The bar of the tabs, whose first is the Following tab of a user who is `signed_in` and the live
/// channels of Twitch otherwise.
fn navigation_bar(selected: usize, signed_in: bool, cx: &Context<Shell>) -> ShortNavigationBar {
	ShortNavigationBar::new().items(Tab::ALL.into_iter().enumerate().map(|(index, tab)| {
		let is_selected = index == selected;
		let pick = |outlined: Svg, filled: Svg| if is_selected { filled } else { outlined };
		let (id, label, icon) = match tab {
			Tab::Following if signed_in => (
				"following",
				"Following",
				pick(FAVORITE.svg(), FAVORITE.svg_filled()),
			),
			Tab::Following => (
				"following",
				"Live",
				pick(LIVE_TV.svg(), LIVE_TV.svg_filled()),
			),
			Tab::Browse => (
				"browse",
				"Browse",
				pick(EXPLORE.svg(), EXPLORE.svg_filled()),
			),
			Tab::Settings => (
				"settings",
				"Settings",
				pick(SETTINGS.svg(), SETTINGS.svg_filled()),
			),
		};
		ShortNavigationBarItem::new(id, label, icon, is_selected)
			.on_click(cx.listener(move |shell, _, _, cx| shell.select(index, cx)))
	}))
}

fn follow_links(cx: &Context<Shell>) -> Task<Result<()>> {
	let links = links();
	let mut intents = cx.open_host_stream(&Intents);
	cx.spawn(async move |shell, cx| {
		while let Some(intent) = intents.next().await {
			if let Some(link) = intent?.data.and_then(|url| links.route(&url)) {
				shell.update(cx, |_, cx| cx.emit(link))?;
			}
		}
		Ok(())
	})
}

impl Render for Shell {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let selected = self.tabs.read(cx).selected();
		let navigator = self.navigator(cx);
		let covers_player = navigator
			.read(cx)
			.routes()
			.last()
			.is_some_and(Route::fills_window);
		self.player
			.update(cx, |player, cx| player.set_covered(covers_player, cx));
		let shows_player_alone = self.player.read(cx).fills_window();
		let signed_in = self.account.read(cx).is_some();
		div()
			.relative()
			.flex()
			.flex_col()
			.size_full()
			.bg(scheme.background)
			.text_color(scheme.on_background)
			.child(
				div()
					.flex_1()
					.min_h(px(0.))
					.when(shows_player_alone, Styled::invisible)
					.child(self.tabs.clone()),
			)
			.child(self.player.clone())
			.when(!covers_player && !shows_player_alone, |shell| {
				shell.child(navigation_bar(selected, signed_in, cx))
			})
	}
}

#[cfg(test)]
mod tests;
