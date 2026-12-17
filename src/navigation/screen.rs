use std::rc::Rc;

use gpui::components::{Navigator, Theme, TypeStyleExt};
use gpui::native::{AccessibleElement, SafeAreaElement};
use gpui::prelude::*;
use gpui::{AnyView, App, Entity, ReadGlobal, SharedString, Window, div};

use crate::api::{FollowedChannel, TwitchClient, User, Video};
use crate::auth::{AuthStore, LoginClosed, LoginScreen};
use crate::browse::{BrowseCallbacks, BrowseScreen, CategoryStreamsScreen, SearchScreen};
use crate::channel::ChannelScreen;
use crate::following::{FollowingScreen, FollowingStore};
use crate::navigation::{Playback, Route, Tab};
use crate::settings::{PreferencesStore, SettingsEvent, SettingsScreen};
use crate::ui::{BrowseCategory, StreamChannel, color_scheme};

/// Makes the app's screens from what they share.
pub(super) struct Screens {
	twitch: TwitchClient,
	auth: Entity<AuthStore>,
	preferences: Entity<PreferencesStore>,
	/// Who is signed in, which each screen that depends on it observes.
	account: Entity<Option<User>>,
	following: Entity<FollowingStore>,
}

impl Screens {
	pub fn new(
		twitch: TwitchClient, auth: Entity<AuthStore>, preferences: Entity<PreferencesStore>,
		account: Entity<Option<User>>, cx: &mut App,
	) -> Self {
		let following = cx.new(|cx| {
			cx.observe(&account, |following: &mut FollowingStore, account, cx| {
				if account.read(cx).is_some() {
					following.signed_in(cx);
				} else {
					following.signed_out(cx);
				}
			})
			.detach();
			let mut following = FollowingStore::new(twitch.clone());
			if account.read(cx).is_some() {
				following.signed_in(cx);
			}
			following
		});
		Self {
			twitch,
			auth,
			preferences,
			account,
			following,
		}
	}

	/// The view of `route`, which goes to other screens on the navigator of `cx`.
	pub fn view(&self, route: &Route, cx: &mut Context<Navigator<Route>>) -> AnyView {
		match route {
			Route::Tab(Tab::Following) => self.following(cx).into(),
			Route::Tab(Tab::Browse) => {
				let callbacks = browse_callbacks(cx);
				cx.new(|cx| {
					cx.observe(&self.account, |browse: &mut BrowseScreen, _, cx| {
						browse.account_changed(cx);
					})
					.detach();
					BrowseScreen::new(self.twitch.clone(), self.preferences.clone(), callbacks, cx)
				})
				.into()
			}
			Route::Tab(Tab::Settings) => self.settings(cx).into(),
			Route::Search => {
				let callbacks = browse_callbacks(cx);
				cx.new(|cx| {
					SearchScreen::new(self.twitch.clone(), self.preferences.clone(), callbacks, cx)
				})
				.into()
			}
			Route::CategoryStreams { id, name } => {
				let callbacks = browse_callbacks(cx);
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
			Route::Player(Playback::Live { login }) => {
				title_screen("live-title", login.clone(), cx)
			}
			Route::Player(Playback::Vod { id }) => {
				title_screen("vod-title", format!("Video {id}"), cx)
			}
			Route::Login => self.login(cx).into(),
			Route::Report { login } => title_screen("report-title", format!("Report {login}"), cx),
		}
	}

	fn following(&self, cx: &mut Context<Navigator<Route>>) -> Entity<FollowingScreen> {
		let on_open_login = goes(|navigator, cx| navigator.push(Route::Login, cx), cx);
		let on_open_live_player = opens(live_player, cx);
		let on_open_channel = opens(
			|channel: &FollowedChannel| Route::Channel {
				login: SharedString::from(&channel.user.login),
			},
			cx,
		);
		cx.new(|cx| {
			FollowingScreen::new(&self.following, cx)
				.on_open_login(on_open_login)
				.on_open_live_player(on_open_live_player)
				.on_open_channel(on_open_channel)
		})
	}

	fn channel(
		&self, login: &SharedString, cx: &mut Context<Navigator<Route>>,
	) -> Entity<ChannelScreen> {
		let on_back = goes(Navigator::pop, cx);
		let on_open_login = goes(|navigator, cx| navigator.push(Route::Login, cx), cx);
		let on_open_live_player = opens(live_player, cx);
		let on_open_video = opens(
			|video: &Video| {
				Route::Player(Playback::Vod {
					id: SharedString::from(&video.id),
				})
			},
			cx,
		);
		cx.new(|cx| {
			cx.observe(&self.account, |channel: &mut ChannelScreen, _, cx| {
				channel.refresh(cx).detach();
			})
			.detach();
			ChannelScreen::new(self.twitch.clone(), login.to_string(), cx)
				.on_back(on_back)
				.on_open_login(on_open_login)
				.on_open_live_player(on_open_live_player)
				.on_open_vod_player(move |_, video, window, cx| on_open_video(video, window, cx))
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
			LoginScreen::new(self.auth.clone(), cx)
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
}

fn browse_callbacks(cx: &Context<Navigator<Route>>) -> BrowseCallbacks {
	let channel = |login: &SharedString| Route::Channel {
		login: login.clone(),
	};
	let category = |category: &BrowseCategory| Route::CategoryStreams {
		id: category.id.clone(),
		name: category.name.clone(),
	};
	BrowseCallbacks {
		on_open_channel: Rc::new(opens(channel, cx)),
		on_open_live_stream: Rc::new(opens(live_player, cx)),
		on_open_category: Rc::new(opens(category, cx)),
		on_open_search: Rc::new(goes(|navigator, cx| navigator.push(Route::Search, cx), cx)),
		on_back: Rc::new(goes(Navigator::pop, cx)),
	}
}

fn live_player(channel: &StreamChannel) -> Route {
	Route::Player(Playback::Live {
		login: channel.login.clone(),
	})
}

/// A handler that opens the screen that `route` names for what the user tapped.
fn opens<T: 'static>(
	route: impl Fn(&T) -> Route + 'static, cx: &Context<Navigator<Route>>,
) -> impl Fn(&T, &mut Window, &mut App) + 'static {
	cx.listener(move |navigator, tapped: &T, _, cx| navigator.push(route(tapped), cx))
}

/// A handler that makes `change` to the stack.
fn goes(
	change: impl Fn(&mut Navigator<Route>, &mut Context<Navigator<Route>>) + 'static,
	cx: &Context<Navigator<Route>>,
) -> impl Fn(&mut Window, &mut App) + 'static {
	let go = cx.listener(move |navigator, (): &(), _, cx| change(navigator, cx));
	move |window, cx| go(&(), window, cx)
}

/// A screen that shows only what it is, in place of one that the app does not have yet.
struct TitleScreen {
	tag: &'static str,
	title: SharedString,
}

fn title_screen(tag: &'static str, title: impl Into<SharedString>, cx: &mut App) -> AnyView {
	let title = title.into();
	cx.new(|_| TitleScreen { tag, title }).into()
}

impl Render for TitleScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let type_style = Theme::global(cx).typography.headline_small;
		div()
			.size_full()
			.bg(color_scheme(window, cx).background)
			.safe_area_padding()
			.p_4()
			.child(
				div()
					.test_tag(self.tag)
					.type_style(type_style)
					.child(self.title.clone()),
			)
	}
}
