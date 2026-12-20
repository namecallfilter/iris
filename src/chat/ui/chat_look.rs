use std::sync::Arc;

use gpui::android::WindowExt;
use gpui::prelude::*;
use gpui::{AnyElement, App, Entity, HighlightStyle, Rgba, Subscription, Window};

use super::super::assets::{AssetInfo, ChatAssets};
use super::super::message::{ChatMessage, Chatter, KnownChatter};
use super::handlers::{AssetHandler, Handlers};
use super::message_row::{MessageLook, name_style};
use super::timeline::shown_messages;
use crate::moderation::BlockedUsersSet;
use crate::settings::PreferencesStore;
use crate::ui::{color_scheme, is_dark};

/// What the messages of a chat are drawn with, and what tapping them does, so that what shows them
/// outside the chat draws them as the chat does.
#[derive(Clone)]
pub struct ChatLook {
	pub(super) assets: Entity<ChatAssets>,
	pub(super) preferences: Entity<PreferencesStore>,
	pub(super) viewer: Option<Chatter>,
	/// Whose messages are left out.
	pub(super) blocked: Option<Entity<BlockedUsersSet>>,
	pub(super) handlers: Handlers,
}

impl ChatLook {
	pub(super) fn message_look<'a>(&'a self, window: &Window, cx: &'a App) -> MessageLook<'a> {
		MessageLook {
			preferences: self.preferences.read(cx).preferences().chat,
			assets: self.assets.read(cx),
			viewer: self.viewer.as_ref(),
			blocked: self.blocked.as_ref().map(|blocked| blocked.read(cx)),
			handlers: &self.handlers,
			quotes_parents: true,
			scheme: color_scheme(window, cx),
			is_dark: is_dark(window, cx),
			font_scale: window.font_scale(),
		}
	}

	/// Calls `changed` on the view of `cx` whenever what the messages are drawn with or what the
	/// user wants to see of them changes.
	pub fn observe<V: 'static>(
		&self, cx: &mut Context<V>, changed: fn(&mut V, &mut Context<V>),
	) -> [Subscription; 2] {
		[
			cx.observe(&self.assets, move |view, _, cx| changed(view, cx)),
			cx.observe(&self.preferences, move |view, _, cx| changed(view, cx)),
		]
	}

	/// Those of `messages`, which have the oldest first, that the chat would show.
	pub fn shown<'a>(
		&self, messages: impl DoubleEndedIterator<Item = &'a Arc<ChatMessage>>, cx: &App,
	) -> Vec<Arc<ChatMessage>> {
		shown_messages(messages, &self.preferences.read(cx).preferences().chat)
	}

	/// The row of `message` as the chat shows it, along with when it was sent, as in the history of
	/// a chatter.
	pub fn history_row(&self, message: &ChatMessage, window: &Window, cx: &App) -> AnyElement {
		let mut look = self.message_look(window, cx);
		look.preferences.show_timestamps = true;
		look.row(message).into_any_element()
	}

	/// What the chat knows of the chatter whose login is `login`.
	pub fn chatter(&self, login: &str, cx: &App) -> Option<KnownChatter> {
		self.assets.read(cx).chatter(login).cloned()
	}

	/// The name of `chatter`, whose own color is `color`, as the chat writes it on `background`.
	pub fn name_style(
		&self, chatter: &Chatter, color: Option<u32>, background: Rgba, cx: &App,
	) -> HighlightStyle {
		let preferences = self.preferences.read(cx).preferences().chat;
		name_style(
			self.assets.read(cx),
			&preferences,
			chatter,
			color,
			background,
		)
	}

	/// The badges that `chatter` wears from other providers than Twitch, as far as the user wants to
	/// see them.
	pub fn third_party_badges(&self, chatter: &Chatter, cx: &App) -> Vec<AssetInfo> {
		let preferences = self.preferences.read(cx).preferences().chat;
		let badges = self
			.assets
			.read(cx)
			.third_party_badges(chatter, &preferences);
		badges.map(AssetInfo::badge).collect()
	}

	/// What is called with a badge or an emote that the user taps, if it can be tapped.
	#[must_use]
	pub fn open_asset(&self) -> Option<AssetHandler> {
		self.handlers.open_asset.clone()
	}
}
