use gpui::android::{AppExt, Intents};
use gpui::components::{Navigator, ShortNavigationBar, ShortNavigationBarItem, TabNavigator};
use gpui::material_symbols::{EXPLORE, FAVORITE, LIVE_TV, SETTINGS};
use gpui::prelude::*;
use gpui::{App, Entity, EventEmitter, Result, Subscription, Svg, Task, TaskExt, Window, div, px};

use crate::api::{TwitchClient, User};
use crate::auth::{AccountChanged, AuthStore};
use crate::chat::ChatConnector;
use crate::navigation::screen::{self, Opened, Screens};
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
///
/// The screen that the player makes way for, of a channel or a category that the user opened from
/// it, leads back to the player, until the user goes elsewhere: Back from it shows the player in the
/// whole window again.
#[derive(Debug)]
pub struct Shell {
	tabs: Entity<TabNavigator<Route>>,
	account: Entity<Option<User>>,
	player: Entity<PlayerScreen>,
	made_way_for: Option<MadeWay>,
	_subscriptions: [Subscription; 5],
}

/// Where the screen is that the player made way for: on top of the stack of the tab at `tab` when
/// the stack has `len` screens.
#[derive(Debug)]
struct MadeWay {
	tab: usize,
	len: usize,
	/// Forgets the screen once a screen of the tab opens one under it, which takes it away as Back
	/// would.
	_opened: Subscription,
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
		let account_changed = cx.subscribe(&auth, |shell, auth, _: &AccountChanged, cx| {
			let account = auth.read(cx).user().cloned();
			shell.set_account(account, cx);
		});
		let screens = Screens::new(
			twitch,
			auth,
			preferences,
			account.clone(),
			player.clone(),
			cx,
		);
		let tabs = cx.new(|cx| {
			TabNavigator::lazy(
				Tab::ALL.map(Route::Tab),
				move |route, cx| screens.view(route, cx),
				cx,
			)
		});
		let subscriptions = [
			account_changed,
			cx.subscribe_in(&cx.entity(), window, |shell, _, link, window, cx| {
				shell.follow(link, window, cx);
			}),
			cx.observe(&player, |shell, player, cx| {
				if !player.read(cx).is_minimized() {
					shell.made_way_for = None;
				}
				cx.notify();
			}),
			cx.subscribe(&player, |shell, player, event, cx| match route_of(event) {
				// A tab's own screen is where the tab starts, not over the one that the user is on.
				route @ Route::Tab(_) => {
					shell.tabs.update(cx, |tabs, cx| tabs.open(route, cx));
				}
				route => {
					shell.open(route, cx);
					if player.read(cx).is_minimized() {
						shell.made_way_for = Some(shell.made_way(cx));
					}
				}
			}),
			cx.observe_in(&tabs, window, |shell, _, window, cx| {
				shell.return_to_player(window, cx);
			}),
		];
		Self {
			tabs,
			account,
			player,
			made_way_for: None,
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
	fn select(&mut self, index: usize, cx: &mut App) {
		self.made_way_for = None;
		if self.tabs.read(cx).selected() == index {
			self.navigator(cx).update(cx, screen::reselect);
		} else {
			self.tabs.update(cx, |tabs, cx| tabs.select(index, cx));
		}
	}

	/// Opens the screen of `route` on the tab that the user is on.
	fn open(&self, route: Route, cx: &mut App) {
		let navigator = self.navigator(cx);
		navigator.update(cx, |navigator, cx| screen::open(navigator, route, cx));
	}

	/// The screen on top of the tab that the user is on, which the player has made way for.
	fn made_way(&self, cx: &mut Context<Self>) -> MadeWay {
		let tab = self.tabs.read(cx).selected();
		let navigator = self.navigator(cx);
		let len = navigator.read(cx).len();
		let opened = cx.subscribe(&navigator, move |shell, navigator, _: &Opened, cx| {
			if navigator.read(cx).len() < len {
				shell.made_way_for = None;
			}
		});
		MadeWay {
			tab,
			len,
			_opened: opened,
		}
	}

	/// Shows the player in the whole window again once Back has taken away the screen that it made
	/// way for, and forgets that screen once the user is on another tab.
	fn return_to_player(&mut self, window: &Window, cx: &mut Context<Self>) {
		let Some(&MadeWay { tab, len, .. }) = self.made_way_for.as_ref() else {
			return;
		};
		let tabs = self.tabs.read(cx);
		if tabs.selected() != tab {
			self.made_way_for = None;
			return;
		}
		let navigator = tabs.tabs().nth(tab).flatten();
		if navigator.is_some_and(|navigator| navigator.read(cx).len() < len) {
			self.made_way_for = None;
			self.player
				.update(cx, |player, cx| player.expand(window, cx));
		}
	}

	fn follow(&mut self, link: &Link, window: &mut Window, cx: &mut Context<Self>) {
		self.made_way_for = None;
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
		let player = self.player.read(cx);
		let signed_in = self.account.read(cx).is_some();
		let tabs = div().flex_1().min_h(px(0.)).child(self.tabs.clone());
		let bar = (!covers_player).then(|| player.under(navigation_bar(selected, signed_in, cx)));
		let shell = div()
			.relative()
			.flex()
			.flex_col()
			.size_full()
			.bg(scheme.background)
			.text_color(scheme.on_background)
			.child(player.under(tabs));
		// The player is drawn over what comes before it, and only the bar of a minimized one is
		// between the tabs and the navigation bar.
		if player.fills_window() {
			shell.children(bar).child(self.player.clone())
		} else {
			shell.child(self.player.clone()).children(bar)
		}
	}
}

#[cfg(test)]
mod tests;
