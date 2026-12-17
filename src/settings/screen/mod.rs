mod ad_proxy;
mod chat;
mod proxy_sheet;
mod row;
#[cfg(test)]
mod tests;

use std::fmt;

use gpui::components::Slider;
use gpui::material_symbols::{
	ACCOUNT_CIRCLE, CHAT, DARK_MODE, GROUP, LOGIN, LOGOUT, OPEN_IN_NEW, PLAY_ARROW, SYNC, Symbol,
};
use gpui::native::{AccessibleElement, SafeAreaElement, Sides};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Entity, EventEmitter, ListAlignment, ListState, Window, div, list, px,
};

use self::ad_proxy::AdProxySettings;
use self::chat::ChatSettings;
use self::row::{Group, Row, choices};
use crate::api::User;
use crate::settings::{PlaybackPreferences, Preferences, PreferencesStore};
use crate::ui::{
	ListScroll, PageHeader, ScrollChrome, SectionHeader, ThemeMode, color_scheme, spacing,
};

/// Where the thumb of the landscape chat's width is until the user sets one.
const UNSET_CHAT_WIDTH: f32 = 0.35;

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
}

/// The sections of the screen, from the top.
const SECTIONS: [Section; 5] = [
	Section::Account,
	Section::Appearance,
	Section::Playback,
	Section::Chat,
	Section::Advanced,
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

	fn account(&self, cx: &Context<Self>) -> Group {
		let ask = |event: SettingsEvent| cx.listener(move |_, _, _, cx| cx.emit(event));
		let group = Group::default();
		match &self.account {
			None => group
				.child(
					Row::new("Signed out")
						.subtitle("Browsing without a Twitch account.")
						.icon(ACCOUNT_CIRCLE),
				)
				.child(
					Row::new("Sign in to Twitch")
						.subtitle("Follow channels and chat.")
						.icon(LOGIN)
						.on_click(ask(SettingsEvent::SignIn)),
				),
			Some(user) => group
				.child(
					Row::new(user.display_name.clone())
						.subtitle(format!("@{}", user.login))
						.icon(ACCOUNT_CIRCLE)
						.trailing("Connected"),
				)
				.child(
					Row::new("Switch Twitch account")
						.subtitle("Sign in with a different Twitch account.")
						.icon(GROUP)
						.on_click(ask(SettingsEvent::SignIn)),
				)
				.child(
					Row::new("Sign out of Twitch")
						.subtitle("Continue without an account.")
						.icon(LOGOUT)
						.on_click(ask(SettingsEvent::SignOut)),
				),
		}
	}

	fn appearance(&self, cx: &App) -> Group {
		let preferences = self.preferences.clone();
		let modes = [
			("System", ThemeMode::System),
			("Light", ThemeMode::Light),
			("Dark", ThemeMode::Dark),
		];
		let chosen = preferences.read(cx).preferences().theme;
		Group::default().child(
			Row::new("Theme")
				.subtitle("Choose how Iris looks.")
				.icon(DARK_MODE)
				.below(
					choices(modes, chosen, false, move |mode, cx| {
						change(&preferences, |changed| changed.theme = mode, cx);
					})
					.pt(spacing::SM),
				),
		)
	}

	fn playback(&self, cx: &App) -> Group {
		let playback = self.preferences.read(cx).preferences().playback;
		let switch = |title: &'static str,
		              subtitle: &'static str,
		              icon: Symbol,
		              field: fn(&mut PlaybackPreferences) -> &mut bool| {
			let preferences = self.preferences.clone();
			let mut playback = playback;
			Row::new(title).subtitle(subtitle).icon(icon).toggle(
				*field(&mut playback),
				move |on, cx| {
					change(
						&preferences,
						|changed| *field(&mut changed.playback) = on,
						cx,
					);
				},
			)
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
		Group::default()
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
					.icon(CHAT)
					.trailing(match width {
						Some(width) => format!("{:.0}%", width * 100.),
						None => "Default".to_owned(),
					})
					.below(width_slider),
			)
	}
}

impl Render for SettingsScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let sections = cx.processor(|this, index, window, cx| {
			let section = this.section(SECTIONS[index], cx);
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
