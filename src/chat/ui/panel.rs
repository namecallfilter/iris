use std::fmt::{self, Debug, Formatter};
use std::rc::Rc;
use std::sync::Arc;

use gpui::android::{
	AccessibleElement, GestureElement, LiveRegion, LongPressEvent, Role, WindowExt,
};
use gpui::components::{LoadingIndicator, TypeStyleExt};
use gpui::material_symbols::ARROW_DOWNWARD;
use gpui::prelude::*;
use gpui::{AnyElement, App, Entity, ListScrollEvent, Subscription, Task, Window, div, list, px};
use tokio::sync::watch;

use super::super::ChatStatus;
use super::super::account::{Channel, ChatAccount};
use super::super::assets::{ChatAssetStore, ChatAssets};
use super::super::history::ChatHistory;
use super::super::live::{AccountStatus, LiveChat, LiveChatState, Raid, can_be_replied_to};
use super::super::message::{ChatMessage, Chatter};
use super::super::source::PinnedMessage;
use super::super::vod::{VodChat, VodChatState};
use super::banners::{pin_banner, raid_banner};
use super::composer::{Composer, MessageSent, Room};
use super::handlers::Handlers;
use super::message_row::MessageLook;
use super::notice_text::counted;
use super::timeline::{Timeline, shown_messages};
use crate::moderation::BlockedUsersSet;
use crate::settings::PreferencesStore;
use crate::ui::{EmptyMessage, color_scheme, is_dark, radius, spacing, typography};

/// A chat with everything around it: what is pinned or happens, its messages, and where to write
/// one if it is live.
///
/// It takes the size of its parent, which makes room for the keyboard and the system bars.
pub struct ChatPanel {
	source: Source,
	channel: Channel,
	viewer: Option<Chatter>,
	assets: Entity<ChatAssets>,
	preferences: Entity<PreferencesStore>,
	/// Whose messages are left out.
	blocked: Option<Entity<BlockedUsersSet>>,
	handlers: Handlers,
	status: ChatStatus,
	timeline: Timeline,
	_updates: Task<()>,
	_assets: Subscription,
	_preferences: Subscription,
}

enum Source {
	Live(Box<Live>),
	Replay(watch::Receiver<VodChatState>),
}

/// What only a live chat has.
struct Live {
	state: watch::Receiver<LiveChatState>,
	composer: Entity<Composer>,
	pin: Option<PinnedMessage>,
	is_pin_expanded: bool,
	/// The ID of the last pin that the user closed.
	closed_pin: Option<String>,
	raid: Option<Raid>,
	/// The ID of the last raid that the user closed.
	closed_raid: Option<String>,
	_composer: Subscription,
}

impl Debug for ChatPanel {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("ChatPanel").finish_non_exhaustive()
	}
}

impl ChatPanel {
	/// Shows the chat of `channel`, which the user joined with `account`, or to read if there is
	/// none.
	pub fn live(
		chat: Rc<LiveChat>, channel: Channel, account: Option<&ChatAccount>,
		assets: &ChatAssetStore, preferences: Entity<PreferencesStore>, cx: &mut Context<Self>,
	) -> Self {
		let viewer = account.map(|account| Chatter {
			id: account.user_id.clone(),
			login: account.login.clone(),
			display_name: account.display_name.clone(),
		});
		let assets =
			cx.new(|cx| ChatAssets::new(assets.clone(), channel.clone(), preferences.clone(), cx));
		let state = chat.state();
		let room = Room::from(&*state.borrow());
		let composer = cx.new(|cx| Composer::new(chat, room, assets.clone(), cx));
		let updates = follow(state.clone(), cx);
		let live = Live {
			state,
			_composer: cx.subscribe(&composer, |panel, _, _: &MessageSent, _| {
				panel.timeline.jump_to_latest();
			}),
			composer,
			pin: None,
			is_pin_expanded: false,
			closed_pin: None,
			raid: None,
			closed_raid: None,
		};
		Self::new(
			Source::Live(Box::new(live)),
			updates,
			channel,
			viewer,
			assets,
			preferences,
			cx,
		)
	}

	/// Shows the chat that was recorded along with a video of `channel`.
	pub fn replay(
		chat: &VodChat, channel: Channel, assets: &ChatAssetStore,
		preferences: Entity<PreferencesStore>, cx: &mut Context<Self>,
	) -> Self {
		let assets =
			cx.new(|cx| ChatAssets::new(assets.clone(), channel.clone(), preferences.clone(), cx));
		let state = chat.state();
		let updates = follow(state.clone(), cx);
		Self::new(
			Source::Replay(state),
			updates,
			channel,
			None,
			assets,
			preferences,
			cx,
		)
	}

	fn new(
		source: Source, updates: Task<()>, channel: Channel, viewer: Option<Chatter>,
		assets: Entity<ChatAssets>, preferences: Entity<PreferencesStore>, cx: &mut Context<Self>,
	) -> Self {
		let timeline = Timeline::new();
		let scrolled = cx.listener(|panel: &mut Self, event: &ListScrollEvent, _, cx| {
			if panel.timeline.scrolled(event.is_scrolled) {
				cx.notify();
			}
		});
		timeline.list().set_scroll_handler(scrolled);
		let mut panel = Self {
			source,
			channel,
			viewer,
			_assets: cx.observe(&assets, |_, _, cx| cx.notify()),
			assets,
			_preferences: cx.observe(&preferences, |panel, _, cx| panel.refresh(cx)),
			preferences,
			blocked: None,
			handlers: Handlers::default(),
			status: ChatStatus::default(),
			timeline,
			_updates: updates,
		};
		panel.refresh(cx);
		panel
	}

	/// Leaves out what the users in `blocked` wrote, also where a reply quotes it.
	#[must_use]
	pub fn without_blocked(
		mut self, blocked: Entity<BlockedUsersSet>, cx: &mut Context<Self>,
	) -> Self {
		cx.observe(&blocked, |panel, _, cx| panel.refresh(cx))
			.detach();
		self.blocked = Some(blocked);
		self.refresh(cx);
		self
	}

	/// Called with the login of a user whose name is tapped.
	#[must_use]
	pub fn on_tap_username(
		mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static,
	) -> Self {
		self.handlers.tap_username = Some(Rc::new(handler));
		self
	}

	/// Called with the HTTP or HTTPS address of a link that is tapped.
	#[must_use]
	pub fn on_open_url(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
		self.handlers.open_url = Some(Rc::new(handler));
		self
	}

	/// Called when a user who isn't signed in wants to chat.
	#[must_use]
	pub fn on_open_login(
		self, handler: impl Fn(&mut Window, &mut App) + 'static, cx: &mut Context<Self>,
	) -> Self {
		if let Source::Live(live) = &self.source {
			live.composer.update(cx, |composer, cx| {
				composer.set_on_open_login(Rc::new(handler), cx);
			});
		}
		self
	}

	/// Takes in what the chat says now, and what the user wants to see of it.
	fn refresh(&mut self, cx: &mut Context<Self>) {
		if let Source::Live(live) = &mut self.source {
			let state = live.state.borrow();
			if live.pin != state.pin {
				live.pin.clone_from(&state.pin);
			}
			if live.raid != state.raid {
				live.raid.clone_from(&state.raid);
			}
			let composer = &live.composer;
			composer.update(cx, |composer, cx| composer.refresh(&state, cx));
		}
		let (status, messages) = match &self.source {
			Source::Live(live) => {
				let state = live.state.borrow();
				(state.status, self.shown(&state.history, cx))
			}
			Source::Replay(state) => {
				let state = state.borrow();
				(state.status, self.shown(&state.history, cx))
			}
		};
		let senders = messages
			.iter()
			.filter_map(|message| message.sender.as_ref());
		let user_ids = senders.map(|sender| sender.chatter.id.as_str());
		self.assets
			.update(cx, |assets, cx| assets.observe(user_ids, cx));
		self.timeline.show(messages);
		self.status = status;
		cx.notify();
	}

	/// Those of `history` that the user wants to see.
	fn shown(&self, history: &ChatHistory, cx: &App) -> Vec<Arc<ChatMessage>> {
		let preferences = self.preferences.read(cx).preferences().chat;
		let messages = history
			.iter()
			.filter(|message| !self.is_hidden(message, cx));
		shown_messages(messages, &preferences)
	}

	/// Whether a user whom the user of the app has blocked wrote `message`.
	fn is_hidden(&self, message: &ChatMessage, cx: &App) -> bool {
		let blocked = self.blocked.as_ref();
		blocked.is_some_and(|blocked| blocked.read(cx).hides(message))
	}

	fn look<'a>(&'a self, window: &Window, cx: &'a App) -> MessageLook<'a> {
		MessageLook {
			preferences: self.preferences.read(cx).preferences().chat,
			assets: self.assets.read(cx),
			viewer: self.viewer.as_ref(),
			blocked: self.blocked.as_ref().map(|blocked| blocked.read(cx)),
			handlers: &self.handlers,
			scheme: color_scheme(window, cx),
			is_dark: is_dark(window, cx),
			font_scale: window.font_scale(),
		}
	}

	fn row(&self, index: usize, window: &Window, cx: &Context<Self>) -> AnyElement {
		let message = &self.timeline.messages()[index];
		let row = self.look(window, cx).row(message);
		let can_reply = match &self.source {
			Source::Live(live) => {
				let account = live.state.borrow().account;
				account == AccountStatus::SignedIn && can_be_replied_to(message)
			}
			Source::Replay(_) => false,
		};
		if !can_reply {
			return row.into_any_element();
		}
		let message = Arc::clone(message);
		row.accessibility(|row| row.long_press_label("Reply"))
			.on_long_press(cx.listener(move |panel, _: &LongPressEvent, window, cx| {
				panel.reply_to(Arc::clone(&message), window, cx);
			}))
			.into_any_element()
	}

	fn reply_to(&mut self, message: Arc<ChatMessage>, window: &mut Window, cx: &mut Context<Self>) {
		if let Source::Live(live) = &self.source {
			live.composer
				.update(cx, |composer, cx| composer.reply_to(message, window, cx));
		}
	}

	/// The list of messages, or why there are none.
	fn messages(&self, cx: &Context<Self>) -> AnyElement {
		if !self.timeline.messages().is_empty() {
			let rows =
				cx.processor(|panel: &mut Self, index, window, cx| panel.row(index, window, cx));
			let list = list(self.timeline.list().clone(), rows).size_full();
			return list.into_any_element();
		}
		let content = match self.status {
			ChatStatus::Connecting | ChatStatus::Reconnecting => {
				LoadingIndicator::indeterminate("connecting", "Connecting to chat")
					.contained()
					.into_any_element()
			}
			ChatStatus::Connected => EmptyMessage::new("No messages yet.").into_any_element(),
			ChatStatus::Unavailable => {
				EmptyMessage::new("This chat is not available.").into_any_element()
			}
		};
		div()
			.flex()
			.size_full()
			.items_center()
			.justify_center()
			.px(spacing::LG)
			.child(content)
			.into_any_element()
	}

	fn jump_pill(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		if !self.timeline.is_away() {
			return None;
		}
		let scheme = color_scheme(window, cx);
		let label = match self.timeline.unread() {
			0 => "Jump to latest".to_owned(),
			unread => {
				let unread = u64::try_from(unread).expect("a history is shorter than that");
				counted(unread, "new message")
			}
		};
		let color = scheme.on_primary_container;
		let pill = div()
			.id("jump-to-latest")
			.test_tag("jump-to-latest")
			.accessibility(|pill| pill.role(Role::Button))
			.flex()
			.items_center()
			.gap(spacing::SM)
			.min_h(px(48.))
			.px(spacing::LG)
			.rounded(radius::PILL)
			.bg(scheme.primary_container)
			.type_style(typography::STATUS)
			.text_color(color)
			.shadow_lg()
			.child(ARROW_DOWNWARD.svg().size(px(18.)).text_color(color))
			.child(label)
			.on_click(cx.listener(|panel, _, _, _| panel.timeline.jump_to_latest()));
		let place = div()
			.absolute()
			.bottom(spacing::SM)
			.left_0()
			.right_0()
			.flex()
			.justify_center();
		Some(place.child(pill).into_any_element())
	}

	fn reconnecting_line(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		let is_shown =
			self.status == ChatStatus::Reconnecting && !self.timeline.messages().is_empty();
		let line = || {
			div()
				.id("reconnecting")
				.accessibility(|line| line.live_region(LiveRegion::Polite))
				.w_full()
				.py(spacing::XS)
				.bg(color_scheme(window, cx).surface_container_high)
				.type_style(typography::TILE_LABEL)
				.text_center()
				.child("Reconnecting to chat…")
				.into_any_element()
		};
		is_shown.then(line)
	}

	fn banners(&self, live: &Live, window: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
		let mut banners = Vec::new();
		let raid = live.raid.as_ref();
		if let Some(raid) = raid.filter(|raid| live.closed_raid.as_ref() != Some(&raid.id)) {
			let id = raid.id.clone();
			let close = cx.listener(move |panel: &mut Self, _: &_, _, cx| {
				panel.with_live(cx, |live| live.closed_raid = Some(id.clone()));
			});
			let scheme = color_scheme(window, cx);
			let banner = raid_banner(&scheme, &self.channel.login, raid, &self.handlers, close);
			banners.push(banner.into_any_element());
		}
		let pin = live.pin.as_ref().filter(|pin| {
			live.closed_pin.as_ref() != Some(&pin.id) && !self.is_hidden(&pin.message, cx)
		});
		if let Some(pin) = pin {
			let id = pin.id.clone();
			let close = cx.listener(move |panel: &mut Self, _: &_, _, cx| {
				panel.with_live(cx, |live| live.closed_pin = Some(id.clone()));
			});
			let toggle = cx.listener(|panel: &mut Self, _: &_, _, cx| {
				panel.with_live(cx, |live| live.is_pin_expanded = !live.is_pin_expanded);
			});
			let look = self.look(window, cx);
			let banner = pin_banner(&look, pin, live.is_pin_expanded, toggle, close);
			banners.push(banner.into_any_element());
		}
		banners
	}

	fn with_live(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Live)) {
		if let Source::Live(live) = &mut self.source {
			change(live);
			cx.notify();
		}
	}
}

/// Refreshes the panel whenever `state` changes, until the chat ends.
fn follow<S: 'static>(mut state: watch::Receiver<S>, cx: &Context<ChatPanel>) -> Task<()> {
	cx.spawn(async move |panel, cx| {
		while state.changed().await.is_ok() {
			if panel.update(cx, ChatPanel::refresh).is_err() {
				return;
			}
		}
	})
}

impl Render for ChatPanel {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let (banners, composer) = match &self.source {
			Source::Live(live) => (self.banners(live, window, cx), Some(live.composer.clone())),
			Source::Replay(_) => (Vec::new(), None),
		};
		div()
			.flex()
			.flex_col()
			.size_full()
			.bg(scheme.background)
			.text_color(scheme.on_surface)
			.children(self.reconnecting_line(window, cx))
			.children(banners)
			.child(
				div()
					.relative()
					.flex_1()
					.min_h(px(0.))
					.child(self.messages(cx))
					.children(self.jump_pill(window, cx)),
			)
			.children(composer)
	}
}
