use std::rc::Rc;

use gpui::components::Navigator;
use gpui::prelude::*;
use gpui::{AnyView, App, Entity, EventEmitter, SharedString, Window};

use crate::api::{TwitchClient, User};
use crate::auth::{AuthStore, LoginClosed, LoginScreen};
use crate::browse::{BrowseCallbacks, BrowseScreen, CategoryStreamsScreen, SearchScreen};
use crate::channel::ChannelScreen;
use crate::following::{FollowingScreen, FollowingStore, LoginOfferScreen};
use crate::moderation::ReportScreen;
use crate::navigation::{Route, Tab};
use crate::player::{PlayerScreen, Show};
use crate::settings::{PreferencesStore, SettingsEvent, SettingsScreen};
use crate::ui::{BrowseCategory, StreamChannel};

/// Makes the app's screens from what they share.
pub(super) struct Screens {
	twitch: TwitchClient,
	auth: Entity<AuthStore>,
	preferences: Entity<PreferencesStore>,
	/// Who is signed in, which each screen that depends on it observes.
	account: Entity<Option<User>>,
	following: Entity<FollowingStore>,
	player: Entity<PlayerScreen>,
}

impl Screens {
	pub fn new(
		twitch: TwitchClient, auth: Entity<AuthStore>, preferences: Entity<PreferencesStore>,
		account: Entity<Option<User>>, player: Entity<PlayerScreen>, cx: &mut App,
	) -> Self {
		let following = cx.new(|cx| {
			cx.observe(&account, |following: &mut FollowingStore, account, cx| {
				following.set_account(account.read(cx).clone(), cx);
			})
			.detach();
			let account = account.read(cx).clone();
			FollowingStore::new(twitch.clone(), account, preferences.clone(), cx)
		});
		Self {
			twitch,
			auth,
			preferences,
			account,
			following,
			player,
		}
	}

	/// The view of `route`, which goes to other screens on the navigator of `cx`.
	pub fn view(&self, route: &Route, cx: &mut Context<Navigator<Route>>) -> AnyView {
		match route {
			Route::Tab(Tab::Following) => {
				let following = self.following(cx);
				to_top_when_reselected(following, FollowingScreen::animate_to_top, cx).into()
			}
			Route::Tab(Tab::Browse) => {
				let callbacks = self.browse_callbacks(cx);
				let browse = cx.new(|cx| {
					cx.observe(&self.account, |browse: &mut BrowseScreen, _, cx| {
						browse.account_changed(cx);
					})
					.detach();
					BrowseScreen::new(self.twitch.clone(), self.preferences.clone(), callbacks, cx)
				});
				to_top_when_reselected(browse, BrowseScreen::animate_to_top, cx).into()
			}
			Route::Tab(Tab::Settings) => {
				let settings = self.settings(cx);
				to_top_when_reselected(settings, SettingsScreen::animate_to_top, cx).into()
			}
			Route::Search => {
				let callbacks = self.browse_callbacks(cx);
				cx.new(|cx| {
					SearchScreen::new(self.twitch.clone(), self.preferences.clone(), callbacks, cx)
				})
				.into()
			}
			Route::CategoryStreams { id, name } => {
				let callbacks = self.browse_callbacks(cx);
				let category = BrowseCategory {
					id: id.clone(),
					name: name.clone(),
					..BrowseCategory::default()
				};
				cx.new(|cx| {
					cx.observe(
						&self.account,
						|streams: &mut CategoryStreamsScreen, _, cx| {
							streams.account_changed(cx);
						},
					)
					.detach();
					CategoryStreamsScreen::new(
						self.twitch.clone(),
						self.preferences.clone(),
						category,
						callbacks,
						cx,
					)
				})
				.into()
			}
			Route::Channel { login } => self.channel(login, cx).into(),
			Route::LoginOffer => {
				let on_log_in = goes(|navigator, cx| navigator.replace(Route::Login, cx), cx);
				let on_close = goes(Navigator::pop, cx);
				cx.new(|_| LoginOfferScreen::new(on_log_in, on_close))
					.into()
			}
			Route::Login => self.login(cx).into(),
			Route::Report { login } => self.report(login, cx).into(),
		}
	}

	fn following(&self, cx: &mut Context<Navigator<Route>>) -> Entity<FollowingScreen> {
		let on_open_login = goes(|navigator, cx| navigator.push(Route::Login, cx), cx);
		let on_open_login_offer = goes(|navigator, cx| navigator.push(Route::LoginOffer, cx), cx);
		let on_open_live_player = self.watches_stream();
		let on_open_channel = opens(
			|login: &SharedString| Route::Channel {
				login: login.clone(),
			},
			cx,
		);
		let on_open_category = opens(
			|channel: &StreamChannel| Route::CategoryStreams {
				id: channel.category_id.clone(),
				name: channel.category.clone(),
			},
			cx,
		);
		cx.new(|cx| {
			FollowingScreen::new(&self.following, cx)
				.on_open_login(on_open_login)
				.on_open_login_offer(on_open_login_offer)
				.on_open_live_player(on_open_live_player)
				.on_open_channel(on_open_channel)
				.on_open_category(on_open_category)
		})
	}

	fn channel(
		&self, login: &SharedString, cx: &mut Context<Navigator<Route>>,
	) -> Entity<ChannelScreen> {
		let on_back = goes(Navigator::pop, cx);
		let on_open_login = goes(|navigator, cx| navigator.push(Route::Login, cx), cx);
		let on_open_live_player = self.watches_stream();
		let on_open_category = opens(
			|channel: &StreamChannel| Route::CategoryStreams {
				id: channel.category_id.clone(),
				name: channel.category.clone(),
			},
			cx,
		);
		let player = self.player.clone();
		cx.new(|cx| {
			cx.observe(&self.account, |channel: &mut ChannelScreen, account, cx| {
				channel.set_account(account.read(cx).clone(), cx).detach();
			})
			.detach();
			let account = self.account.read(cx).clone();
			ChannelScreen::new(self.twitch.clone(), login.to_string(), account, cx)
				.on_back(on_back)
				.on_open_login(on_open_login)
				.on_open_live_player(on_open_live_player)
				.on_open_category(on_open_category)
				.on_open_vod_player(move |user, video, window, cx| {
					let video = Show::video(user, video);
					player.update(cx, |player, cx| player.watch(video, window, cx));
				})
		})
	}

	fn login(&self, cx: &mut Context<Navigator<Route>>) -> Entity<LoginScreen> {
		let navigator = cx.entity();
		let login = cx.new(|cx| {
			cx.observe(&navigator, |login: &mut LoginScreen, navigator, cx| {
				if !navigator
					.read(cx)
					.routes()
					.any(|route| *route == Route::Login)
				{
					login.give_up();
				}
			})
			.detach();
			LoginScreen::new(self.auth.clone())
		});
		cx.subscribe(&login, |navigator, _, _: &LoginClosed, cx| {
			// The user may have left the screen already, which is then still moving out.
			if navigator.routes().last() == Some(&Route::Login) {
				navigator.pop(cx);
			}
		})
		.detach();
		login
	}

	fn report(
		&self, login: &SharedString, cx: &mut Context<Navigator<Route>>,
	) -> Entity<ReportScreen> {
		let on_back = goes(Navigator::pop, cx);
		let on_open_login = goes(|navigator, cx| navigator.push(Route::Login, cx), cx);
		cx.new(|cx| {
			cx.observe(&self.account, |report: &mut ReportScreen, _, cx| {
				report.refresh(cx);
			})
			.detach();
			ReportScreen::new(self.twitch.clone(), login.to_string(), cx)
				.on_back(on_back)
				.on_open_login(on_open_login)
		})
	}

	fn settings(&self, cx: &mut Context<Navigator<Route>>) -> Entity<SettingsScreen> {
		let settings = cx.new(|cx| {
			cx.observe(
				&self.account,
				|settings: &mut SettingsScreen, account, cx| {
					settings.set_account(account.read(cx).clone(), cx);
				},
			)
			.detach();
			let mut settings = SettingsScreen::new(&self.preferences, cx);
			settings.set_account(self.account.read(cx).clone(), cx);
			settings
		});
		let auth = self.auth.clone();
		cx.subscribe(&settings, move |navigator, _, event, cx| match event {
			SettingsEvent::SignIn => navigator.push(Route::Login, cx),
			SettingsEvent::SignOut => auth.update(cx, AuthStore::sign_out),
		})
		.detach();
		settings
	}

	fn browse_callbacks(&self, cx: &Context<Navigator<Route>>) -> BrowseCallbacks {
		let channel = |login: &SharedString| Route::Channel {
			login: login.clone(),
		};
		let category = |category: &BrowseCategory| Route::CategoryStreams {
			id: category.id.clone(),
			name: category.name.clone(),
		};
		BrowseCallbacks {
			on_open_channel: Rc::new(opens(channel, cx)),
			on_open_live_stream: Rc::new(self.watches_stream()),
			on_open_category: Rc::new(opens(category, cx)),
			on_open_search: Rc::new(goes(|navigator, cx| navigator.push(Route::Search, cx), cx)),
			on_back: Rc::new(goes(Navigator::pop, cx)),
		}
	}

	/// A handler that plays the stream of the channel that the user tapped.
	fn watches_stream(&self) -> impl Fn(&StreamChannel, &mut Window, &mut App) + use<> {
		let player = self.player.clone();
		move |channel, window, cx| {
			let stream = Show::Live(channel.clone());
			player.update(cx, |player, cx| player.watch(stream, window, cx));
		}
	}
}

/// What the navigator of a tab emits when the user selects the tab again while its first screen is
/// on top.
struct Reselected;

impl EventEmitter<Reselected> for Navigator<Route> {}

/// What the navigator of a tab emits as a screen of the tab opens another.
pub(super) struct Opened;

impl EventEmitter<Opened> for Navigator<Route> {}

/// Takes the tab of `navigator`, which the user selected again, back to its first screen, or that
/// screen back to its top if it is on top already.
pub(super) fn reselect(navigator: &mut Navigator<Route>, cx: &mut Context<Navigator<Route>>) {
	if navigator.routes().nth(1).is_some() {
		navigator.pop_to_root(cx);
	} else {
		cx.emit(Reselected);
	}
}

/// Shows the screen of `route` on the stack of `navigator`: the one that the stack has already, by
/// popping the screens over it, or else a new one on top, so that going back and forth between
/// screens does not pile them up.
pub(super) fn open(
	navigator: &mut Navigator<Route>, route: Route, cx: &mut Context<Navigator<Route>>,
) {
	if !navigator.pop_until(|shown| *shown == route, cx) {
		navigator.push(route, cx);
	}
}

/// `screen`, the first of the tab of the navigator of `cx`, which `to_top` takes back to its top
/// each time that the user selects the tab again while it is on top.
fn to_top_when_reselected<V: 'static>(
	screen: Entity<V>, to_top: fn(&V, &App), cx: &mut Context<Navigator<Route>>,
) -> Entity<V> {
	let navigator = cx.entity();
	screen.update(cx, |_, cx| {
		cx.subscribe(&navigator, move |screen, _, _: &Reselected, cx| {
			to_top(screen, cx);
		})
		.detach();
	});
	screen
}

/// A handler that opens the screen that `route` names for what the user tapped.
fn opens<T: 'static>(
	route: impl Fn(&T) -> Route + 'static, cx: &Context<Navigator<Route>>,
) -> impl Fn(&T, &mut Window, &mut App) + 'static {
	cx.listener(move |navigator, tapped: &T, _, cx| {
		// Ahead of the change to the stack, so that the shell hears of the open before it sees
		// the change.
		cx.emit(Opened);
		open(navigator, route(tapped), cx);
	})
}

/// A handler that makes `change` to the stack.
fn goes(
	change: impl Fn(&mut Navigator<Route>, &mut Context<Navigator<Route>>) + 'static,
	cx: &Context<Navigator<Route>>,
) -> impl Fn(&mut Window, &mut App) + 'static {
	let go = cx.listener(move |navigator, (): &(), _, cx| change(navigator, cx));
	move |window, cx| go(&(), window, cx)
}
