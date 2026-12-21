use std::rc::Rc;
use std::time::Duration;

use gpui::android::{AccessibleElement, AppExt, ToastDuration};
use gpui::components::SheetState;
use gpui::prelude::*;
use gpui::{
	App, Div, Entity, EventEmitter, Result, SharedString, Stateful, Task, Window, div, relative,
};
use tokio::sync::watch;

use super::chat_options::{ChatOption, ChatOptions, LiveOptions, VideoOption, chat_options_sheet};
use super::chats::Chats;
use super::watching::Show;
use crate::api::{ChatUser, TwitchClient};
use crate::chat::{
	AssetInfo, AssetSheet, Channel, ChatAccount, ChatAssetStore, ChatHistory, ChatPanel,
	ChatStatus, ChatVideo, LiveChat, VodChat,
};
use crate::engagement::{
	ChannelPointsBonusButton, EngagementChannel, MilestoneShareBanner, PollCard, PredictionCard,
};
use crate::moderation::{BlockedUsersSet, ChatUserCard, ChattersSheet};
use crate::ui::{DeckState, HighlightDeck, StreamChannel, color_scheme, spacing};

/// The chat of what the user watches, with what they can do in the channel, and who a chatter is or
/// who is there over it.
pub(super) struct ChatSide {
	client: TwitchClient,
	blocked: Entity<BlockedUsersSet>,
	assets: ChatAssetStore,
	channel_id: SharedString,
	channel_login: SharedString,
	chat: Chat,
	panel: Entity<ChatPanel>,
	playback: Playback,
	sheet: Option<Sheet>,
	/// The sheet of a badge or an emote that the user tapped, over the chat or the card of a user.
	asset: Option<Entity<AssetSheet>>,
	/// Takes away the options once they are hidden.
	options_closing: Task<()>,
}

/// What the player shows along with the chat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Playback {
	pub video: ChatVideo,
	pub video_option: VideoOption,
}

enum Chat {
	Live {
		chat: Rc<LiveChat>,
		engagement: Engagement,
	},
	Replay(VodChat),
}

/// What viewers do in a live channel beside chatting.
struct Engagement {
	poll: Entity<PollCard>,
	prediction: Entity<PredictionCard>,
	milestone: Entity<MilestoneShareBanner>,
	bonus: Entity<ChannelPointsBonusButton>,
	/// The cards of the channel and of its chat, which lie in one deck.
	deck: Entity<DeckState>,
}

enum Sheet {
	User {
		login: String,
		card: Entity<ChatUserCard>,
		/// Gives the card the user's messages as they come.
		_messages: Task<()>,
	},
	Chatters(Entity<ChattersSheet>),
	Options(Entity<SheetState>),
}

/// The screen that the user wants to go to from the chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ChatSideEvent {
	Channel(SharedString),
	Report(SharedString),
	Login,
	ToggleChatOnly,
	Settings,
}

impl EventEmitter<ChatSideEvent> for ChatSide {}

impl ChatSide {
	/// The chat of `show`, that of a video at `position`. There is none as long as the channel is not
	/// known.
	pub fn open(
		chats: &Chats, show: &Show, position: Duration, cx: &mut App,
	) -> Option<Entity<Self>> {
		let shown = show.channel()?;
		Self::try_open(chats, show, shown, position, cx)
			.inspect_err(|error| log::error!("the chat cannot be opened: {error}"))
			.ok()
	}

	fn try_open(
		chats: &Chats, show: &Show, shown: &StreamChannel, position: Duration, cx: &mut App,
	) -> Result<Entity<Self>> {
		let channel = Channel::new(&shown.id, &shown.login)?;
		Ok(match show {
			Show::Live(_) => {
				let account = chats.auth.read(cx).chat_account();
				let chat = (chats.connector).join(channel.clone(), account.clone())?;
				let watched = EngagementChannel {
					id: shown.id.to_string(),
					login: shown.login.to_string(),
				};
				(chats.engagement).update(cx, |engagement, cx| {
					engagement.set_channel(Some(watched), cx);
				});
				cx.new(|cx| Self::live(chats, chat, channel, shown, account.as_ref(), cx))
			}
			Show::Video { id, .. } => {
				let chat = chats.connector.replay(id.to_string(), position)?;
				cx.new(|cx| Self::replay(chats, chat, channel, shown, cx))
			}
		})
	}

	fn live(
		chats: &Chats, chat: LiveChat, channel: Channel, shown: &StreamChannel,
		account: Option<&ChatAccount>, cx: &mut Context<Self>,
	) -> Self {
		let chat = Rc::new(chat);
		let joined = Rc::clone(&chat);
		let (client, preferences) = (chats.client.clone(), chats.preferences.clone());
		let panel = Self::panel(
			|cx| {
				ChatPanel::live(
					joined,
					channel,
					account,
					client,
					&chats.assets,
					preferences,
					cx,
				)
			},
			chats,
			cx,
		);
		let engagement = &chats.engagement;
		let engagement = Engagement {
			poll: cx.new(|_| PollCard::new(engagement.clone())),
			prediction: cx.new(|cx| PredictionCard::new(engagement.clone(), cx)),
			milestone: cx.new(|_| MilestoneShareBanner::new(engagement.clone())),
			bonus: cx.new(|_| ChannelPointsBonusButton::new(engagement.clone())),
			deck: cx.new(|_| DeckState::default()),
		};
		Self::new(chats, shown, Chat::Live { chat, engagement }, panel)
	}

	fn replay(
		chats: &Chats, chat: VodChat, channel: Channel, shown: &StreamChannel,
		cx: &mut Context<Self>,
	) -> Self {
		let preferences = chats.preferences.clone();
		let panel = Self::panel(
			|cx| ChatPanel::replay(&chat, channel, &chats.assets, preferences, cx),
			chats,
			cx,
		);
		Self::new(chats, shown, Chat::Replay(chat), panel)
	}

	fn new(chats: &Chats, shown: &StreamChannel, chat: Chat, panel: Entity<ChatPanel>) -> Self {
		Self {
			client: chats.client.clone(),
			blocked: chats.blocked.clone(),
			assets: chats.assets.clone(),
			channel_id: shown.id.clone(),
			channel_login: shown.login.clone(),
			chat,
			panel,
			playback: Playback::default(),
			sheet: None,
			asset: None,
			options_closing: Task::ready(()),
		}
	}

	/// The panel that `make` makes, with what its taps lead to.
	fn panel(
		make: impl FnOnce(&mut Context<ChatPanel>) -> ChatPanel, chats: &Chats,
		cx: &mut Context<Self>,
	) -> Entity<ChatPanel> {
		let open_user = cx.listener(|this, login: &str, _, cx| this.open_user(login, cx));
		let open_asset = cx.listener(|this, asset: &AssetInfo, _, cx| this.open_asset(asset, cx));
		let open_login = Self::emits(|| ChatSideEvent::Login, cx);
		let open_options = cx.listener(|this, (): &(), _, cx| this.open_options(cx));
		let blocked = chats.blocked.clone();
		cx.new(|cx| {
			make(cx)
				.without_blocked(blocked, cx)
				.on_tap_username(open_user)
				.on_open_asset(open_asset)
				.on_open_url(|url, _, cx| cx.open_custom_tab(url), cx)
				.on_open_login(open_login, cx)
				.on_open_options(move |window, cx| open_options(&(), window, cx), cx)
		})
	}

	fn emits(
		event: impl Fn() -> ChatSideEvent + 'static, cx: &Context<Self>,
	) -> impl Fn(&mut Window, &mut App) + 'static {
		let emit = cx.listener(move |_, (): &(), _, cx| cx.emit(event()));
		move |window, cx| emit(&(), window, cx)
	}

	/// Tells a recorded chat where the video is.
	pub fn set_position(&self, position: Duration) {
		if let Chat::Replay(chat) = &self.chat {
			chat.set_position(position);
		}
	}

	/// Has the chat go along with what the player shows.
	pub fn set_playback(&mut self, playback: Playback, cx: &mut Context<Self>) {
		if self.playback == playback {
			return;
		}
		self.playback = playback;
		self.panel.update(cx, |panel, cx| {
			panel.set_video(playback.video, cx);
			panel.set_under_header(playback.video_option != VideoOption::ChatOnly, cx);
		});
		if matches!(self.sheet, Some(Sheet::Options(_))) {
			cx.notify();
		}
	}

	/// Has the chat start at its latest message, where the player shows it anew.
	pub fn show_anew(&mut self, cx: &mut Context<Self>) {
		self.panel.update(cx, ChatPanel::show_anew);
	}

	/// Whether the card of the user whose login is `login` is open.
	pub fn shows_user(&self, login: &str) -> bool {
		matches!(&self.sheet, Some(Sheet::User { login: shown, .. }) if shown.eq_ignore_ascii_case(login))
	}

	fn open_user(&mut self, login: &str, cx: &mut Context<Self>) {
		if self.shows_user(login) {
			return;
		}
		let target = ChatUser {
			login: login.to_owned(),
			channel_id: self.channel_id.to_string(),
			channel_login: self.channel_login.to_string(),
		};
		let (client, blocked) = (self.client.clone(), &self.blocked);
		let close = Self::closes_sheet(cx);
		let open_login = Self::emits(|| ChatSideEvent::Login, cx);
		let open_channel = cx.listener(|_, login: &str, _, cx| {
			cx.emit(ChatSideEvent::Channel(SharedString::new(login)));
		});
		let open_report = cx.listener(|_, login: &str, _, cx| {
			cx.emit(ChatSideEvent::Report(SharedString::new(login)));
		});
		let look = self.panel.read(cx).look();
		let card = cx.new(|cx| {
			ChatUserCard::new(client, blocked, target, look, cx)
				.on_close(close)
				.on_open_login(open_login)
				.on_open_channel(open_channel)
				.on_open_report(open_report)
		});
		let messages = match &self.chat {
			Chat::Live { chat, .. } => show_messages(&card, chat.state(), |s| &s.history, cx),
			Chat::Replay(chat) => show_messages(&card, chat.state(), |s| &s.history, cx),
		};
		self.sheet = Some(Sheet::User {
			login: login.to_owned(),
			card,
			_messages: messages,
		});
		cx.notify();
	}

	fn open_asset(&mut self, asset: &AssetInfo, cx: &mut Context<Self>) {
		let close = cx.listener(|this, (): &(), _, cx| {
			this.asset = None;
			cx.notify();
		});
		let close = move |window: &mut Window, cx: &mut App| close(&(), window, cx);
		self.asset = Some(cx.new(|cx| AssetSheet::new(asset.clone(), close, cx)));
		cx.notify();
	}

	fn open_chatters(&mut self, cx: &mut Context<Self>) {
		let (client, login) = (self.client.clone(), self.channel_login.to_string());
		let close = Self::closes_sheet(cx);
		let open_user = cx.listener(|this, login: &str, _, cx| this.open_user(login, cx));
		let sheet = cx.new(|cx| {
			ChattersSheet::new(client, login, cx)
				.on_close(close)
				.on_open_user(open_user)
		});
		self.sheet = Some(Sheet::Chatters(sheet));
		cx.notify();
	}

	fn open_options(&mut self, cx: &mut Context<Self>) {
		let sheet = cx.new(|cx| SheetState::new(cx).skip_partially_expanded());
		self.sheet = Some(Sheet::Options(sheet));
		self.options_closing = Task::ready(());
		cx.notify();
	}

	fn options(&self, cx: &App) -> ChatOptions {
		let live = match &self.chat {
			Chat::Live { chat, .. } => {
				let state = chat.state();
				let panel = self.panel.read(cx);
				Some(LiveOptions {
					chips: panel.status_chips(cx),
					can_reconnect: state.borrow().status != ChatStatus::Unavailable,
					has_rules: !panel.rules(cx).is_empty(),
				})
			}
			Chat::Replay(_) => None,
		};
		ChatOptions {
			video: self.playback.video_option,
			live,
		}
	}

	fn pick(&mut self, option: ChatOption, cx: &mut Context<Self>) {
		match option {
			ChatOption::ToggleChatOnly => cx.emit(ChatSideEvent::ToggleChatOnly),
			ChatOption::RefreshAssets => {
				self.assets.refresh();
				cx.show_toast("Reloading emotes and badges", ToastDuration::Short);
			}
			ChatOption::Reconnect => {
				if let Chat::Live { chat, .. } = &self.chat {
					chat.reconnect();
				}
			}
			ChatOption::Chatters => return self.open_chatters(cx),
			ChatOption::Rules => {
				// The rules take the place of the options, as the chatters do.
				self.sheet = None;
				self.panel.update(cx, ChatPanel::show_rules);
				return cx.notify();
			}
			ChatOption::Settings => cx.emit(ChatSideEvent::Settings),
		}
		self.hide_options(cx);
	}

	fn hide_options(&mut self, cx: &mut Context<Self>) {
		let Some(Sheet::Options(sheet)) = &self.sheet else {
			return;
		};
		let hidden = sheet.update(cx, SheetState::hide);
		self.options_closing = cx.spawn(async move |this, cx| {
			hidden.await;
			// The sheet is gone along with the chat.
			let _ = this.update(cx, |this, cx| {
				if matches!(this.sheet, Some(Sheet::Options(_))) {
					this.sheet = None;
					cx.notify();
				}
			});
		});
	}

	fn closes_sheet(cx: &Context<Self>) -> impl Fn(&mut Window, &mut App) + 'static {
		let close = cx.listener(|this, (): &(), _, cx| {
			this.sheet = None;
			cx.notify();
		});
		move |window, cx| close(&(), window, cx)
	}

	/// What stands out in a live channel: the bonus to claim and the deck of what happens and what
	/// the viewers can take part in, which scrolls rather than leaving no room for the chat.
	fn highlights(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
		let Chat::Live { engagement, .. } = &self.chat else {
			return None;
		};
		let mut highlights = self
			.panel
			.update(cx, |panel, cx| panel.highlights(window, cx));
		highlights.extend(
			engagement
				.poll
				.update(cx, |card, cx| card.highlight(window, cx)),
		);
		highlights.extend(
			engagement
				.prediction
				.update(cx, |card, cx| card.highlight(cx)),
		);
		highlights.extend(
			engagement
				.milestone
				.update(cx, |card, cx| card.highlight(window, cx)),
		);
		let highlights = div()
			.id("engagement")
			.flex()
			.flex_col()
			.flex_none()
			.max_h(relative(0.5))
			.px(spacing::SM)
			.overflow_y_scroll()
			.child(engagement.bonus.clone())
			.child(HighlightDeck::new(&engagement.deck, highlights))
			.child(engagement.prediction.clone());
		Some(highlights)
	}
}

/// Gives `card` those of the messages in the `history` of a chat's `state` that its user sent, for as
/// long as the task is kept.
fn show_messages<S: 'static>(
	card: &Entity<ChatUserCard>, mut state: watch::Receiver<S>, history: fn(&S) -> &ChatHistory,
	cx: &Context<ChatSide>,
) -> Task<()> {
	let card = card.downgrade();
	cx.spawn(async move |_, cx| {
		loop {
			let shown = card.update(cx, |card, cx| {
				card.show_messages(history(&state.borrow_and_update()).iter(), cx);
			});
			if shown.is_err() || state.changed().await.is_err() {
				return;
			}
		}
	})
}

impl Render for ChatSide {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let sheet = self.sheet.as_ref().map(|sheet| match sheet {
			Sheet::User { card, .. } => card.clone().into_any_element(),
			Sheet::Chatters(sheet) => sheet.clone().into_any_element(),
			Sheet::Options(state) => {
				let pick = cx.listener(|this, option: &ChatOption, _, cx| this.pick(*option, cx));
				let options = self.options(cx);
				let on_pick =
					move |option, window: &mut Window, cx: &mut App| pick(&option, window, cx);
				chat_options_sheet(state, &options, on_pick, Self::closes_sheet(cx), window, cx)
					.into_any_element()
			}
		});
		div()
			.test_tag("chat")
			.flex()
			.flex_col()
			.size_full()
			.bg(scheme.background)
			.text_color(scheme.on_background)
			.children(self.highlights(window, cx))
			.child(div().flex_1().min_h_0().child(self.panel.clone()))
			.children(sheet)
			.children(self.asset.clone())
	}
}
