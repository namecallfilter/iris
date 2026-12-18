mod ad_proxy;
mod chat;
mod proxy_sheet;
mod row;
#[cfg(test)]
mod tests;

use std::fmt;

use gpui::android::{AccessibleElement, SafeAreaElement, Sides};
use gpui::components::{Button, ConnectedButtonGroup, Slider, ToggleButton, ToggleRole};
use gpui::material_symbols::{
	ACCOUNT_CIRCLE, ARROW_UPWARD, CHAT, DARK_MODE, GROUP, INFO, LOGIN, LOGOUT, OPEN_IN_NEW,
	PLAY_ARROW, SYNC, Symbol,
};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Entity, EventEmitter, ListAlignment, ListState, Pixels, Window, div, list, px,
};

use self::ad_proxy::AdProxySettings;
use self::chat::ChatSettings;
use self::row::{Pill, Row};
use crate::api::User;
use crate::settings::{PlaybackPreferences, Preferences, PreferencesStore};
use crate::ui::{
	AvatarRing, ListScroll, PageHeader, ScrollChrome, SectionHeader, SegmentedGroup, ThemeMode,
	TintedIcon, color_scheme, spacing,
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
	list: ListState,
	scroll: Entity<ListScroll>,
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

/// The sections of the screen, from the top.
const SECTIONS: [Section; 6] = [
	Section::Account,
	Section::Appearance,
	Section::Playback,
	Section::Chat,
	Section::Advanced,
	Section::About,
];

impl SettingsScreen {
	/// The settings of a user who is signed out.
	pub fn new(preferences: &Entity<PreferencesStore>, cx: &mut Context<Self>) -> Self {
		let list = ListState::new(SECTIONS.len(), ListAlignment::Top, px(0.));
		Self {
			account: None,
			preferences: preferences.clone(),
			chat: cx.new(|_| ChatSettings::new(preferences)),
			ad_proxy: cx.new(|_| AdProxySettings::new(preferences)),
			scroll: cx.new(|cx| ListScroll::new(&list, cx)),
			list,
		}
	}

	/// Shows `account` as the one that is signed in, or that none is.
	pub fn set_account(&mut self, account: Option<User>, cx: &mut Context<Self>) {
		self.account = account;
		cx.notify();
	}

	fn section(&self, section: Section, cx: &Context<Self>) -> AnyElement {
		let (title, content) = match section {
			Section::Account => ("Account", self.account(cx).into_any_element()),
			Section::Appearance => ("Appearance", self.appearance(cx).into_any_element()),
			Section::Playback => ("Playback", self.playback(cx).into_any_element()),
			Section::Chat => ("Chat", self.chat.clone().into_any_element()),
			Section::Advanced => ("Advanced", self.ad_proxy.clone().into_any_element()),
			Section::About => ("About", about().into_any_element()),
		};
		div()
			.flex()
			.flex_col()
			.w_full()
			.gap(spacing::SM)
			.px(spacing::LG)
			.pb(spacing::MD)
			.child(SectionHeader::new(title))
			.child(content)
			.into_any_element()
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

	/// The button at the end of the screen that goes back to its top.
	fn back_to_top(&self) -> impl IntoElement {
		let scroll = self.scroll.clone();
		div().flex().justify_center().pt(spacing::LG).child(
			Button::tonal("back-to-top", "Back to top")
				.icon(ARROW_UPWARD.svg())
				.on_click(move |_, _, cx| scroll.update(cx, ListScroll::scroll_to_top)),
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
		let sections = cx.processor(|this, index, window, cx| {
			let section = this.section(SECTIONS[index], cx);
			if index + 1 == SECTIONS.len() {
				return div()
					.child(section)
					.child(this.back_to_top())
					.into_any_element();
			}
			if index > 0 {
				return section;
			}
			div()
				.safe_area_padding_at(Sides::TOP)
				.child(
					div()
						.pt(PageHeader::MAIN_LAYOUT.content_top(window))
						.child(section),
				)
				.into_any_element()
		});
		let header = div()
			.test_tag("settings-title")
			.child(PageHeader::new("Settings"));
		div()
			.size_full()
			.safe_area_padding_at(Sides::LEFT | Sides::RIGHT)
			.bg(color_scheme(window, cx).background)
			.child(
				ScrollChrome::new(&self.scroll, header)
					.child(list(self.list.clone(), sections).size_full()),
			)
			.children(self.ad_proxy.read(cx).sheet().cloned())
	}
}

/// Makes `edit` to the user's preferences, and keeps them.
fn change(
	preferences: &Entity<PreferencesStore>, edit: impl FnOnce(&mut Preferences), cx: &mut App,
) {
	preferences.update(cx, |preferences, cx| preferences.update(edit, cx));
}
