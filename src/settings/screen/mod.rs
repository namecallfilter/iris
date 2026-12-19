mod ad_proxy;
mod chat;
mod proxy_sheet;
mod row;
#[cfg(test)]
mod tests;

use std::fmt;
use std::ops::Range;

use gpui::android::{AccessibleElement, ListElement, ReorderEvent, SafeAreaElement, Sides};
use gpui::components::{Button, ConnectedButtonGroup, Slider, ToggleButton, ToggleRole};
use gpui::material_symbols::{
	ACCOUNT_CIRCLE, CHAT, DARK_MODE, GROUP, INFO, LOGIN, LOGOUT, OPEN_IN_NEW, PLAY_ARROW, SYNC,
	Symbol,
};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Div, Entity, EventEmitter, ListAlignment, ListState, Pixels, Subscription,
	Window, div, list, px,
};

use self::ad_proxy::AdProxySettings;
use self::chat::ChatSettings;
use self::row::{Pill, Row};
use crate::api::User;
use crate::settings::{PlaybackPreferences, Preferences, PreferencesStore};
use crate::ui::{
	AvatarRing, ListScroll, PageHeader, ScrollChrome, SectionHeader, SegmentedGroup, ThemeMode,
	TintedIcon, color_scheme, header_room, spacing,
};

/// Where the thumb of the landscape chat's width is until the user sets one.
const UNSET_CHAT_WIDTH: f32 = 0.35;
/// How wide the user's picture is, as wide as a [`TintedIcon`].
const AVATAR: Pixels = px(40.);

/// What the user asks of their account on a [`SettingsScreen`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsEvent {
	/// To sign in, or to do so with another account.
	SignIn,
	SignOut,
}

/// The screen of the Settings tab, which shows and changes a [`PreferencesStore`].
pub struct SettingsScreen {
	account: Option<User>,
	preferences: Entity<PreferencesStore>,
	chat: Entity<ChatSettings>,
	ad_proxy: Entity<AdProxySettings>,
	/// How many ad proxies the list has an item for.
	proxies: usize,
	list: ListState,
	scroll: Entity<ListScroll>,
	_proxies_changed: Subscription,
}

impl EventEmitter<SettingsEvent> for SettingsScreen {}

impl fmt::Debug for SettingsScreen {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("SettingsScreen")
			.field("is_signed_in", &self.account.is_some())
			.finish_non_exhaustive()
	}
}

#[derive(Debug, Clone, Copy)]
enum Section {
	Account,
	Appearance,
	Playback,
	Chat,
	Advanced,
	About,
}

/// The sections of the screen above the ad proxies, from the top. The last one's rows go on in an
/// item for each proxy, which the user can drag to reorder them.
const ABOVE_PROXIES: [Section; 5] = [
	Section::Account,
	Section::Appearance,
	Section::Playback,
	Section::Chat,
	Section::Advanced,
];
/// The sections of the screen below the ad proxies, from the top.
const BELOW_PROXIES: [Section; 1] = [Section::About];

/// What an item of the screen's list shows.
#[derive(Debug, Clone, Copy)]
enum Item {
	/// The section's title and rows, but for the ad proxies.
	Section(Section),
	/// The row of the ad proxy at this index of the list of them.
	Proxy(usize),
}

impl SettingsScreen {
	/// The settings of a user who is signed out.
	pub fn new(preferences: &Entity<PreferencesStore>, cx: &mut Context<Self>) -> Self {
		let proxies = proxy_count(preferences, cx);
		let items = ABOVE_PROXIES.len() + proxies + BELOW_PROXIES.len();
		let list = ListState::new(items, ListAlignment::Top, px(0.));
		Self {
			account: None,
			preferences: preferences.clone(),
			chat: cx.new(|_| ChatSettings::new(preferences)),
			ad_proxy: cx.new(|_| AdProxySettings::new(preferences)),
			proxies,
			scroll: cx.new(|cx| ListScroll::new(&list, cx)),
			list,
			_proxies_changed: cx.observe(preferences, |this, preferences, cx| {
				let proxies = proxy_count(&preferences, cx);
				if proxies != this.proxies {
					// Only items at the end come or go, so the others keep their views where they are.
					let shown = this.proxy_items();
					let kept = shown.start + proxies.min(this.proxies);
					this.list
						.splice(kept..shown.end, shown.start + proxies - kept);
					this.proxies = proxies;
				}
			}),
		}
	}

	/// Shows `account` as the one that is signed in, or that none is.
	pub fn set_account(&mut self, account: Option<User>, cx: &mut Context<Self>) {
		self.account = account;
		cx.notify();
	}

	/// Scrolls up to the top of the screen a frame at a time.
	pub fn animate_to_top(&self, cx: &App) {
		self.scroll.read(cx).animate_to_top();
	}

	/// The items of the ad proxies, which come after the rows of the section above them.
	const fn proxy_items(&self) -> Range<usize> {
		ABOVE_PROXIES.len()..ABOVE_PROXIES.len() + self.proxies
	}

	fn item(&self, index: usize) -> Item {
		let proxies = self.proxy_items();
		if index < proxies.start {
			Item::Section(ABOVE_PROXIES[index])
		} else if proxies.contains(&index) {
			Item::Proxy(index - proxies.start)
		} else {
			Item::Section(BELOW_PROXIES[index - proxies.end])
		}
	}

	fn render_item(
		&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>,
	) -> AnyElement {
		let section = match self.item(index) {
			Item::Section(section) => self.section(section, cx),
			// The host lifts all of a dragged item, so a proxy's has no room around its surface.
			Item::Proxy(proxy) => {
				return self.ad_proxy.update(cx, |ad_proxy, cx| {
					ad_proxy.proxy(proxy, window, cx).into_any_element()
				});
			}
		};
		if index > 0 {
			let is_last = index + 1 == self.list.item_count();
			return section
				.pt(spacing::MD)
				.when(is_last, |section| section.pb(spacing::MD))
				.into_any_element();
		}
		div()
			.safe_area_padding_at(Sides::TOP)
			.child(header_room(self.scroll.read(cx), PageHeader::MAIN_GAP))
			.child(section)
			.into_any_element()
	}

	fn section(&self, section: Section, cx: &mut Context<Self>) -> Div {
		let (title, content) = match section {
			Section::Account => ("Account", self.account(cx).into_any_element()),
			Section::Appearance => ("Appearance", self.appearance(cx).into_any_element()),
			Section::Playback => ("Playback", self.playback(cx).into_any_element()),
			Section::Chat => ("Chat", self.chat.clone().into_any_element()),
			Section::Advanced => (
				"Advanced",
				self.ad_proxy
					.update(cx, |ad_proxy, cx| ad_proxy.head(cx).into_any_element()),
			),
			Section::About => ("About", about().into_any_element()),
		};
		div()
			.flex()
			.flex_col()
			.w_full()
			.gap(spacing::SM)
			.child(SectionHeader::new(title))
			.child(content)
	}

	/// Moves the ad proxy that the user dragged, which the list has moved, to where they let go
	/// of it.
	fn reorder(&mut self, moved: &ReorderEvent, cx: &mut Context<Self>) {
		let first = self.proxy_items().start;
		let (from, to) = (moved.from - first, moved.to - first);
		change(
			&self.preferences,
			|changed| {
				let urls = &mut changed.ad_proxy.urls;
				let url = urls.remove(from);
				urls.insert(to, url);
			},
			cx,
		);
	}

	fn account(&self, cx: &Context<Self>) -> SegmentedGroup {
		let ask = |event: SettingsEvent| cx.listener(move |_, _, _, cx| cx.emit(event));
		let group = SegmentedGroup::new();
		match &self.account {
			None => group.child(
				Row::new("Signed out")
					.subtitle("Sign in to follow channels and chat.")
					.leading(TintedIcon::primary(ACCOUNT_CIRCLE.svg()))
					.below(
						Button::filled("sign-in", "Sign in to Twitch")
							.icon(LOGIN.svg())
							.on_click(ask(SettingsEvent::SignIn))
							.mt(spacing::MD),
					),
			),
			Some(user) => {
				let picture = user.profile_image_url.clone().map(Into::into);
				group
					.child(
						Row::new(user.display_name.clone())
							.subtitle(format!("@{}", user.login))
							.leading(
								AvatarRing::new(user.display_name.clone(), AVATAR)
									.image_url(picture),
							)
							.trailing(Pill::new("Connected")),
					)
					.child(
						Row::new("Switch Twitch account")
							.subtitle("Sign in with a different Twitch account.")
							.leading(TintedIcon::primary(GROUP.svg()))
							.on_click(ask(SettingsEvent::SignIn)),
					)
					.child(
						Row::new("Sign out of Twitch")
							.subtitle("Continue without an account.")
							.leading(TintedIcon::secondary(LOGOUT.svg()))
							.on_click(ask(SettingsEvent::SignOut)),
					)
			}
		}
	}

	fn appearance(&self, cx: &App) -> SegmentedGroup {
		let modes = [
			("Light", ThemeMode::Light),
			("Dark", ThemeMode::Dark),
			("System", ThemeMode::System),
		];
		let chosen = self.preferences.read(cx).preferences().theme;
		let buttons = modes.map(|(label, mode)| {
			let preferences = self.preferences.clone();
			ToggleButton::tonal(label, label, mode == chosen)
				.on_change(move |_, _, cx| {
					change(&preferences, |changed| changed.theme = mode, cx);
				})
				// A share of the row as wide as each other's would break a long label up at large text.
				.flex_grow(1.)
		});
		SegmentedGroup::new().child(
			Row::new("Theme")
				.subtitle("Choose how Iris looks.")
				.leading(TintedIcon::primary(DARK_MODE.svg()))
				.below(
					ConnectedButtonGroup::new()
						.role(ToggleRole::RadioButton)
						.buttons(buttons)
						.pt(spacing::MD),
				),
		)
	}

	fn playback(&self, cx: &App) -> SegmentedGroup {
		let playback = self.preferences.read(cx).preferences().playback;
		let switch = |title: &'static str,
		              subtitle: &'static str,
		              icon: Symbol,
		              field: fn(&mut PlaybackPreferences) -> &mut bool| {
			let preferences = self.preferences.clone();
			let mut playback = playback;
			Row::new(title)
				.subtitle(subtitle)
				.leading(TintedIcon::primary(icon.svg()))
				.toggle(*field(&mut playback), move |on, cx| {
					change(
						&preferences,
						|changed| *field(&mut changed.playback) = on,
						cx,
					);
				})
		};
		let preferences = self.preferences.clone();
		let width = playback.landscape_chat_width;
		let width_slider = Slider::new(
			"slider",
			"Landscape chat width",
			width.unwrap_or(UNSET_CHAT_WIDTH),
		)
		.range(0.2..=0.6)
		.steps(7)
		.on_change(move |&width, _, cx| {
			change(
				&preferences,
				|changed| changed.playback.landscape_chat_width = Some(width),
				cx,
			);
		});
		SegmentedGroup::new()
			.child(switch(
				"Picture-in-picture",
				"Keep playing when you leave Iris.",
				OPEN_IN_NEW,
				|playback| &mut playback.picture_in_picture,
			))
			.child(switch(
				"Mini-player",
				"Keep playing while you browse Iris.",
				PLAY_ARROW,
				|playback| &mut playback.mini_player,
			))
			.child(switch(
				"Low latency",
				"Buffer less to stay closer to live.",
				SYNC,
				|playback| &mut playback.low_latency,
			))
			.child(
				Row::new("Landscape chat width")
					.leading(TintedIcon::primary(CHAT.svg()))
					.trailing(Pill::new(match width {
						Some(width) => format!("{:.0}%", width * 100.),
						None => "Default".to_owned(),
					}))
					.below(width_slider),
			)
	}
}

/// What Iris is, and which version of it this is.
fn about() -> SegmentedGroup {
	SegmentedGroup::new().child(
		Row::new("Iris")
			.subtitle("Mobile Twitch client.")
			.leading(TintedIcon::primary(INFO.svg()))
			.trailing(Pill::new(env!("CARGO_PKG_VERSION"))),
	)
}

impl Render for SettingsScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let items = cx.processor(Self::render_item);
		// The list, rather than each item, has room at its sides, as the host lifts a dragged item
		// as wide as the list.
		let list = list(self.list.clone(), items)
			.size_full()
			.reorderable_items(self.proxy_items())
			.on_reorder(cx.listener(|this, moved, _, cx| this.reorder(moved, cx)));
		let header = div()
			.test_tag("settings-title")
			.child(PageHeader::new("Settings"));
		div()
			.size_full()
			.safe_area_padding_at(Sides::LEFT | Sides::RIGHT)
			.bg(color_scheme(window, cx).background)
			.child(
				ScrollChrome::new(&self.scroll, header)
					.child(div().size_full().px(spacing::LG).child(list)),
			)
			.children(self.ad_proxy.read(cx).sheet().cloned())
	}
}

fn proxy_count(preferences: &Entity<PreferencesStore>, cx: &App) -> usize {
	preferences.read(cx).preferences().ad_proxy.urls.len()
}

/// Makes `edit` to the user's preferences, and keeps them.
fn change(
	preferences: &Entity<PreferencesStore>, edit: impl FnOnce(&mut Preferences), cx: &mut App,
) {
	preferences.update(cx, |preferences, cx| preferences.update(edit, cx));
}
