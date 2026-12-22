use std::fmt::{self, Debug, Formatter};
use std::rc::Rc;
use std::sync::Arc;

use gpui::android::{
	AccessibleElement, Bound, DrivenElement, DrivenValue, GestureElement, LiveRegion,
	LongPressEvent, Role,
};
use gpui::components::{IconButton, LoadingIndicator, TypeStyleExt};
use gpui::material_symbols::{ARROW_DOWNWARD, MORE_VERT};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Div, Entity, ListScrollEvent, Pixels, Subscription, Task, Window, div, list,
	px,
};
use tokio::sync::watch;

use super::super::ChatStatus;
use super::super::account::{Channel, ChatAccount};
use super::super::assets::{AssetInfo, ChatAssetStore, ChatAssets};
use super::super::history::ChatHistory;
use super::super::live::{AccountStatus, LiveChat, LiveChatState, Raid, can_be_replied_to};
use super::super::message::{ChatMessage, Chatter};
use super::super::source::PinnedMessage;
use super::super::vod::{VodChat, VodChatState};
use super::banners::{pin_highlight, raid_highlight};
use super::chat_look::ChatLook;
use super::composer::{Composer, FIELD_HEIGHT, MessageSent, Room};
use super::delay::{ChatVideo, Delay, Hold};
use super::gate::{ChatGate, Gate};
use super::handlers::{Handler, Handlers};
use super::message_row::MessageLook;
use super::notice_text::counted;
use super::room_modes::{StatusChip, delay_chip, room_mode_chips};
use super::thread_sheet::{ReplyHandler, Thread, thread_sheet};
use super::timeline::{Timeline, shown_messages};
use crate::api::TwitchClient;
use crate::moderation::BlockedUsersSet;
use crate::settings::PreferencesStore;
use crate::ui::{
	EmptyMessage, FADE_HEIGHT, Highlight, color_scheme, header_fade, radius, spacing, typography,
};

/// How many lines of its messages the chat keeps in sight, whatever is above it: a few, of which
/// one is cut to show that there are more.
const LEAST_LINES: f32 = 2.5;
/// How tall the pill that jumps to the latest message is, and at least the messages that it is
/// over.
const PILL_HEIGHT: Pixels = px(48.);

/// A chat with everything around it: its messages, and where to write one if it is live. What is
/// pinned or happens in it are [highlights](Self::highlights) for its owner to show above it.
///
/// It takes the size of its parent, which makes room for the keyboard and the system bars.
pub struct ChatPanel {
	source: Source,
	channel: Channel,
	look: ChatLook,
	open_options: Option<Handler>,
	status: ChatStatus,
	timeline: Timeline,
	/// How far, in dp, the messages have scrolled up from where the first is at the top.
	scrolled: Entity<DrivenValue>,
	is_under_header: bool,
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
	gate: Entity<ChatGate>,
	/// Asks Twitch for the threads of replies.
	client: TwitchClient,
	/// The thread that the user opened from the quote of a reply.
	thread: Option<Entity<Thread>>,
	pin: Option<PinnedMessage>,
	is_pin_expanded: bool,
	/// The ID of the last pin that the user closed.
	closed_pin: Option<String>,
	raid: Option<Raid>,
	/// The ID of the last raid that the user closed.
	closed_raid: Option<String>,
	video: ChatVideo,
	hold: Hold,
	/// Shows what the hold lets go of next.
	release: Task<()>,
	_composer: Subscription,
}

impl Debug for ChatPanel {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("ChatPanel").finish_non_exhaustive()
	}
}

impl ChatPanel {
	/// Shows the chat of `channel`, which the user joined with `account`, or to read if there is
	/// none. What the user is to the channel, such as whether they follow it, is asked with
	/// `client`.
	pub fn live(
		chat: Rc<LiveChat>, channel: Channel, account: Option<&ChatAccount>, client: TwitchClient,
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
		let gate = {
			let (client, channel) = (client.clone(), channel.clone());
			let viewer_id = viewer.as_ref().map(|viewer| viewer.id.clone());
			let preferences = preferences.clone();
			cx.new(|cx| ChatGate::new(client, channel, room, viewer_id, preferences, cx))
		};
		let composer = {
			let (gate, client, viewer) = (gate.clone(), client.clone(), viewer.clone());
			let (channel, assets) = (channel.clone(), assets.clone());
			cx.new(|cx| Composer::new(chat, viewer, gate, client, channel, assets, cx))
		};
		let updates = follow(state.clone(), cx);
		let live = Live {
			state,
			_composer: cx.subscribe(&composer, |panel, _, _: &MessageSent, _| {
				panel.timeline.jump_to_latest();
			}),
			composer,
			gate,
			client,
			thread: None,
			pin: None,
			is_pin_expanded: false,
			closed_pin: None,
			raid: None,
			closed_raid: None,
			video: ChatVideo::None,
			hold: Hold::default(),
			release: Task::ready(()),
		};
		let mut panel = Self::new(
			Source::Live(Box::new(live)),
			updates,
			channel,
			viewer,
			assets,
			preferences,
			cx,
		);
		let open_thread = cx.listener(|panel, id: &str, _, cx| panel.open_thread(id, cx));
		panel.look.handlers.open_thread = Some(Rc::new(open_thread));
		panel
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
		let timeline = Timeline::default();
		let scrolled = cx.listener(|panel: &mut Self, event: &ListScrollEvent, _, cx| {
			if panel.timeline.scrolled(event.is_scrolled) {
				cx.notify();
			}
		});
		timeline.list().set_scroll_handler(scrolled);
		let mut panel = Self {
			source,
			channel,
			_assets: cx.observe(&assets, |_, _, cx| cx.notify()),
			_preferences: cx.observe(&preferences, |panel, _, cx| panel.refresh(cx)),
			look: ChatLook {
				assets,
				preferences,
				viewer,
				blocked: None,
				handlers: Handlers::default(),
			},
			open_options: None,
			status: ChatStatus::default(),
			scrolled: cx.new(|cx| DrivenValue::list_offset(timeline.list(), cx)),
			timeline,
			is_under_header: false,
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
		self.look.blocked = Some(blocked);
		self.refresh(cx);
		self
	}

	/// Called with the login of a user whose name is tapped.
	#[must_use]
	pub fn on_tap_username(
		mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static,
	) -> Self {
		self.look.handlers.tap_username = Some(Rc::new(handler));
		self
	}

	/// Called with the badge or emote that the user taps.
	#[must_use]
	pub fn on_open_asset(
		mut self, handler: impl Fn(&AssetInfo, &mut Window, &mut App) + 'static,
	) -> Self {
		self.look.handlers.open_asset = Some(Rc::new(handler));
		self
	}

	/// How the chat draws its messages and what tapping them does, to draw them elsewhere. The quotes
	/// of replies don't lead to threads there.
	#[must_use]
	pub fn look(&self) -> ChatLook {
		let mut look = self.look.clone();
		look.handlers.open_thread = None;
		look
	}

	/// Called with the HTTP or HTTPS address of a link that is tapped.
	#[must_use]
	pub fn on_open_url(
		mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static, cx: &mut Context<Self>,
	) -> Self {
		let handler = Rc::new(handler);
		if let Source::Live(live) = &self.source {
			let handler = Rc::clone(&handler);
			live.composer
				.update(cx, |composer, cx| composer.set_on_open_url(handler, cx));
		}
		self.look.handlers.open_url = Some(handler);
		self
	}

	/// Called when the user wants the options of the chat. Its button is beside where the user
	/// writes, or reads that the chat is recorded.
	#[must_use]
	pub fn on_open_options(
		mut self, handler: impl Fn(&mut Window, &mut App) + 'static, cx: &mut Context<Self>,
	) -> Self {
		let handler: Handler = Rc::new(handler);
		if let Source::Live(live) = &self.source {
			let handler = Rc::clone(&handler);
			live.composer
				.update(cx, |composer, cx| composer.set_on_open_options(handler, cx));
		}
		self.open_options = Some(handler);
		self
	}

	/// Has a live chat hold its messages back for as long as the user wants along `video`.
	pub fn set_video(&mut self, video: ChatVideo, cx: &mut Context<Self>) {
		if let Source::Live(live) = &mut self.source
			&& live.video != video
		{
			live.video = video;
			self.refresh(cx);
		}
	}

	/// Says whether the messages scroll under a header, which they then fade out under.
	pub fn set_under_header(&mut self, is_under_header: bool, cx: &mut Context<Self>) {
		if self.is_under_header != is_under_header {
			self.is_under_header = is_under_header;
			cx.notify();
		}
	}

	/// Starts the messages at the latest one where the panel is shown next. Its owner calls this
	/// when it shows the panel again, or in another place.
	pub fn show_anew(&mut self, cx: &mut Context<Self>) {
		self.timeline.start_at_latest();
		cx.notify();
	}

	/// The rules of a live chat, as far as Twitch has said.
	pub fn rules<'a>(&self, cx: &'a App) -> &'a [String] {
		match &self.source {
			Source::Live(live) => live.gate.read(cx).rules(),
			Source::Replay(_) => &[],
		}
	}

	/// What holds a live chat back: its room modes, and how far behind the broadcast it waits for
	/// the video.
	pub fn status_chips(&self, cx: &App) -> Vec<StatusChip> {
		let Source::Live(live) = &self.source else {
			return Vec::new();
		};
		let mut chips = room_mode_chips(&live.state.borrow().modes);
		chips.extend(self.delay(cx).map(delay_chip));
		chips
	}

	/// Shows the rules of a live chat, which the user may have accepted already.
	pub fn show_rules(&mut self, cx: &mut Context<Self>) {
		if let Source::Live(live) = &self.source {
			live.gate.update(cx, |gate, cx| gate.open(Gate::Rules, cx));
		}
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
		let messages = self.release(messages, status, cx);
		(self.look.assets).update(cx, |assets, cx| assets.observe(&messages, cx));
		self.timeline.show(messages);
		self.status = status;
		cx.notify();
	}

	/// Those of `messages` that a live chat lets the user see now, as it holds them back for the
	/// video. It shows the rest once their time comes.
	fn release(
		&mut self, messages: Vec<Arc<ChatMessage>>, status: ChatStatus, cx: &mut Context<Self>,
	) -> Vec<Arc<ChatMessage>> {
		let delay = self.delay(cx);
		let Source::Live(live) = &mut self.source else {
			return messages;
		};
		let viewer = self.look.viewer.as_ref();
		let is_connected = status == ChatStatus::Connected;
		let released = (live.hold).release(messages, viewer, delay, is_connected, live.video.now());
		live.release = match released.next_change {
			Some(wait) => cx.spawn(async move |panel, cx| {
				cx.background_executor().timer(wait).await;
				// The task goes with the panel.
				let _ = panel.update(cx, Self::refresh);
			}),
			None => Task::ready(()),
		};
		released.messages
	}

	/// How long a live chat holds its messages back, if it does.
	fn delay(&self, cx: &App) -> Option<Delay> {
		let Source::Live(live) = &self.source else {
			return None;
		};
		Delay::of(
			live.video,
			&self.look.preferences.read(cx).preferences().chat,
		)
	}

	/// Those of `history` that the user wants to see.
	fn shown(&self, history: &ChatHistory, cx: &App) -> Vec<Arc<ChatMessage>> {
		let preferences = self.look.preferences.read(cx).preferences().chat;
		let messages = history
			.iter()
			.filter(|message| !self.is_hidden(message, cx));
		shown_messages(messages, &preferences)
	}

	/// Whether a user whom the user of the app has blocked wrote `message`.
	fn is_hidden(&self, message: &ChatMessage, cx: &App) -> bool {
		let blocked = self.look.blocked.as_ref();
		blocked.is_some_and(|blocked| blocked.read(cx).hides(message))
	}

	fn row(&self, index: usize, window: &Window, cx: &Context<Self>) -> AnyElement {
		let message = &self.timeline.messages()[index];
		let row = self.look.message_look(window, cx).row(message);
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

	/// Opens the thread of the reply `id`, which the chat shows or has pinned.
	fn open_thread(&mut self, id: &str, cx: &mut Context<Self>) {
		let Source::Live(live) = &mut self.source else {
			return;
		};
		let mut messages = self.timeline.messages().iter().rev();
		let shown = messages.find(|message| message.id == id).map(Arc::clone);
		let pinned = live.pin.as_ref().map(|pin| &pin.message);
		let pinned = pinned.filter(|message| message.id == id);
		let Some(opened) = shown.or_else(|| pinned.map(|message| Arc::new(message.clone()))) else {
			return;
		};
		let client = live.client.clone();
		let thread = cx.new(|cx| Thread::new(opened, client, cx));
		cx.observe(&thread, |_, _, cx| cx.notify()).detach();
		live.thread = Some(thread);
		cx.notify();
	}

	/// The sheet of the thread that the user opened, which they can answer if they are signed in.
	fn thread_sheet(&self, live: &Live, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		let thread = live.thread.as_ref()?;
		let look = MessageLook {
			quotes_parents: false,
			..self.look.message_look(window, cx)
		};
		let can_reply = live.state.borrow().account == AccountStatus::SignedIn;
		let on_reply = can_reply.then(|| {
			let reply = cx.listener(|panel, message: &Arc<ChatMessage>, window, cx| {
				panel.with_live(cx, |live| live.thread = None);
				panel.reply_to(Arc::clone(message), window, cx);
			});
			let reply: ReplyHandler = Rc::new(reply);
			reply
		});
		let close = cx.listener(|panel, (): &(), _, cx| {
			panel.with_live(cx, |live| live.thread = None);
		});
		let close: Handler = Rc::new(move |window, cx| close(&(), window, cx));
		let messages = self.timeline.messages();
		let sheet = thread_sheet(
			thread,
			&look,
			messages,
			on_reply.as_ref(),
			close,
			window,
			cx,
		);
		Some(sheet.into_any_element())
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
			.overflow_hidden()
			.px(spacing::LG)
			.child(content)
			.into_any_element()
	}

	/// What the messages fade out behind, once the first of them is no longer whole in sight.
	fn header_fade(&self, window: &Window, cx: &App) -> Option<Div> {
		let shown = [(0., 0.), (FADE_HEIGHT.into(), 1.)];
		self.is_under_header.then(|| {
			header_fade(window, cx)
				.test_tag("header-fade")
				.absolute()
				.top_0()
				.left_0()
				.bind(&self.scrolled, Bound::opacity(shown))
		})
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
			.min_h(PILL_HEIGHT)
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
			.bottom_0()
			.left_0()
			.right_0()
			.max_h_full()
			.flex()
			.flex_col()
			.items_center()
			.child(pill)
			.child(div().h(spacing::SM));
		Some(place.into_any_element())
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

	/// What happens in a live chat, for its owner to put in the deck above it: the raid that its
	/// viewers are sent on, and the message that is pinned, unless the user closed them.
	pub fn highlights(&self, window: &Window, cx: &Context<Self>) -> Vec<Highlight> {
		let Source::Live(live) = &self.source else {
			return Vec::new();
		};
		let mut highlights = Vec::new();
		let raid = live.raid.as_ref();
		if let Some(raid) = raid.filter(|raid| live.closed_raid.as_ref() != Some(&raid.id)) {
			let id = raid.id.clone();
			let close = cx.listener(move |panel: &mut Self, _: &_, _, cx| {
				panel.with_live(cx, |live| live.closed_raid = Some(id.clone()));
			});
			let handlers = &self.look.handlers;
			highlights.push(raid_highlight(&self.channel.login, raid, handlers, close));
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
			let look = self.look.message_look(window, cx);
			highlights.push(pin_highlight(
				&look,
				pin,
				live.is_pin_expanded,
				toggle,
				close,
			));
		}
		highlights
	}

	/// The bar under a recorded chat, which says so and has its options.
	fn replay_bar(&self, window: &Window, cx: &App) -> AnyElement {
		let scheme = color_scheme(window, cx);
		let options = self.open_options.clone().map(|open_options| {
			IconButton::standard("chat-options", "Chat options", MORE_VERT.svg())
				.on_click(move |_, window, cx| open_options(window, cx))
		});
		div()
			.flex()
			.flex_none()
			.items_center()
			.gap(spacing::XS)
			.py(spacing::SM)
			.pl(spacing::MD)
			.pr(spacing::XS)
			.child(
				div()
					.flex()
					.flex_1()
					.min_w(px(0.))
					.items_center()
					.min_h(FIELD_HEIGHT)
					.px(spacing::XL)
					.rounded(radius::PILL)
					.bg(scheme.surface_container_high)
					.type_style(typography::STATUS)
					.text_color(scheme.on_surface_variant)
					.child("Chat replay"),
			)
			.children(options)
			.into_any_element()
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
		let lines = self.look.message_look(window, cx).line_height() * LEAST_LINES;
		let scheme = color_scheme(window, cx);
		let (bottom, thread) = match &self.source {
			Source::Live(live) => (
				live.composer.clone().into_any_element(),
				self.thread_sheet(live, window, cx),
			),
			Source::Replay(_) => (self.replay_bar(window, cx), None),
		};
		div()
			.flex()
			.flex_col()
			.size_full()
			.bg(scheme.background)
			.text_color(scheme.on_surface)
			.children(self.reconnecting_line(window, cx))
			.child(
				div()
					.test_tag("messages")
					.relative()
					.h(lines.max(PILL_HEIGHT))
					.flex_grow(1.)
					.min_h(px(0.))
					.child(self.messages(cx))
					.children(self.header_fade(window, cx))
					.children(self.jump_pill(window, cx)),
			)
			.child(bottom)
			.children(thread)
	}
}
