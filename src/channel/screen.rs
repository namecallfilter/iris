//! The page of a channel.

use std::fmt;
use std::rc::Rc;

use gpui::android::{AccessibleElement, RippleElement, Role, SafeAreaElement, Sides};
use gpui::components::{
	AlertDialog, Button, SnackbarHost, SnackbarHostState, SnackbarVisuals, ToggleButton,
};
use gpui::material_symbols::{CLOSE, FAVORITE, LOGIN, REFRESH};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Entity, ListAlignment, ListScrollEvent, ListState, Subscription, Task, Window,
	div, list, px,
};
use jiff::Timestamp;

use super::header::{
	CategoryHandler, channel_header, channel_header_skeleton, follow_button_skeleton, name,
};
use super::store::{ChannelStore, Problem, Recording, Viewer};
use super::video_card::{RecordingLength, video_card, video_card_skeleton};
use crate::api::{TwitchClient, User, Video};
use crate::ui::{
	ListScroll, LoadState, PageHeader, PullToRefresh, ScrollChrome, SectionBody, SectionHeader,
	StreamCard, StreamChannel, color_scheme, header_room, refreshable, spacing,
};

/// The rows of the list that are not videos: the channel above them, and how their last load went
/// below them.
const OTHER_ROWS: usize = 2;
/// How many rows before the end of the list come in sight when the next page is loaded.
const NEAR_END: usize = 5;
const PLACEHOLDERS: usize = 5;

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
type StreamHandler = Rc<dyn Fn(&StreamChannel, &mut Window, &mut App)>;
type VideoHandler = Rc<dyn Fn(&User, &Video, &mut Window, &mut App)>;

/// The page of a channel: who it is, its stream if it is live, and its past broadcasts.
///
/// Only what the app gives a handler for can be tapped to open something. The page does not hear
/// of the user signing in or out, after which the app [sets the account](Self::set_account).
pub struct ChannelScreen {
	twitch: TwitchClient,
	/// Who the user is signed in as.
	account: Option<User>,
	store: Entity<ChannelStore>,
	list: ListState,
	scroll: Entity<ListScroll>,
	refresh: Entity<PullToRefresh>,
	snackbars: Entity<SnackbarHostState>,
	/// The row after the last one in sight.
	sight_end: usize,
	asks_to_unfollow: bool,
	on_back: Option<Handler>,
	on_open_login: Option<Handler>,
	on_open_live_player: Option<StreamHandler>,
	on_open_vod_player: Option<VideoHandler>,
	on_open_category: Option<CategoryHandler>,
	/// The length of the video that the channel's stream records, which renders itself as it grows.
	recording: Option<(Recording, Entity<RecordingLength>)>,
	store_changes: [Subscription; 2],
	_scrolls: Subscription,
}

impl fmt::Debug for ChannelScreen {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("ChannelScreen").finish_non_exhaustive()
	}
}

impl ChannelScreen {
	/// The page of the channel whose login is `login`, which starts to load, for `account`, who the
	/// user is signed in as, or nobody.
	pub fn new(
		twitch: TwitchClient, login: impl Into<String>, account: Option<User>,
		cx: &mut Context<Self>,
	) -> Self {
		let list = ListState::new(OTHER_ROWS, ListAlignment::Top, px(0.));
		let scroll = cx.new(|cx| ListScroll::new(&list, cx));
		let this = cx.weak_entity();
		let on_refresh = move |cx: &mut App| {
			let refreshed = this.update(cx, Self::pulled);
			// The page can go while it is being pulled.
			refreshed.unwrap_or_else(|_| Task::ready(()))
		};
		let (store, store_changes) = Self::open(twitch.clone(), login.into(), account.as_ref(), cx);
		Self {
			twitch,
			account,
			store,
			list,
			refresh: cx.new(|cx| PullToRefresh::new(&scroll, on_refresh, cx)),
			snackbars: cx.new(|_| SnackbarHostState::default()),
			sight_end: 0,
			asks_to_unfollow: false,
			on_back: None,
			on_open_login: None,
			on_open_live_player: None,
			on_open_vod_player: None,
			on_open_category: None,
			recording: None,
			store_changes,
			_scrolls: cx.subscribe(&scroll, |this, _, scrolled: &ListScrollEvent, cx| {
				this.sight_end = scrolled.visible_range.end;
				this.load_more_near_end(cx);
			}),
			scroll,
		}
	}

	/// Called to leave the page, which has no back button without it.
	#[must_use]
	pub fn on_back(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
		self.on_back = Some(Rc::new(handler));
		self
	}

	/// Called to have a user who is signed out sign in, as they must to follow the channel.
	#[must_use]
	pub fn on_open_login(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
		self.on_open_login = Some(Rc::new(handler));
		self
	}

	/// Called to open the channel's stream.
	#[must_use]
	pub fn on_open_live_player(
		mut self, handler: impl Fn(&StreamChannel, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_live_player = Some(Rc::new(handler));
		self
	}

	/// Called to open a past broadcast, with the channel's user.
	#[must_use]
	pub fn on_open_vod_player(
		mut self, handler: impl Fn(&User, &Video, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_vod_player = Some(Rc::new(handler));
		self
	}

	/// Called to open the category of the channel's stream, or of a past broadcast, with the channel
	/// in that category.
	#[must_use]
	pub fn on_open_category(
		mut self, handler: impl Fn(&StreamChannel, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_category = Some(Rc::new(handler));
		self
	}

	/// Shows the channel whose login is `login` in place of the one that is shown, whose requests
	/// are aborted.
	pub fn show_channel(&mut self, login: impl Into<String>, cx: &mut Context<Self>) {
		(self.store, self.store_changes) =
			Self::open(self.twitch.clone(), login.into(), self.account.as_ref(), cx);
		self.snackbars = cx.new(|_| SnackbarHostState::default());
		self.recording = None;
		self.asks_to_unfollow = false;
		self.sight_end = 0;
		self.list.reset(OTHER_ROWS);
		self.scroll.read(cx).scroll_to_top();
		cx.notify();
	}

	/// Has the page show what `account`, who the user has just signed in as, or nobody, is to the
	/// channel, which loads again. The task ends when the channel is loaded, which dropping the task
	/// does not stop.
	pub fn set_account(&mut self, account: Option<User>, cx: &mut Context<Self>) -> Task<()> {
		self.store
			.update(cx, |store, cx| store.set_account(account.as_ref(), cx));
		self.account = account;
		self.load_channel(cx)
	}

	fn refresh(&mut self, cx: &mut Context<Self>) -> Task<()> {
		self.store.update(cx, ChannelStore::load_viewer);
		self.load_channel(cx)
	}

	fn pulled(&mut self, cx: &mut Context<Self>) -> Task<()> {
		self.store.update(cx, ChannelStore::refresh_viewer);
		self.load_channel(cx)
	}

	fn load_channel(&mut self, cx: &mut Context<Self>) -> Task<()> {
		let loaded = self.store.update(cx, ChannelStore::load);
		cx.foreground_executor().spawn(loaded)
	}

	fn open(
		twitch: TwitchClient, login: String, account: Option<&User>, cx: &mut Context<Self>,
	) -> (Entity<ChannelStore>, [Subscription; 2]) {
		let store = cx.new(|cx| ChannelStore::new(twitch, login, account, cx));
		let changes = [
			cx.observe(&store, |this, _, cx| this.store_changed(cx)),
			cx.subscribe(&store, |this, _, Problem(message), cx| {
				let visuals = SnackbarVisuals::new(message.clone());
				this.snackbars
					.update(cx, |snackbars, cx| snackbars.show(visuals, cx))
					.detach();
			}),
		];
		(store, changes)
	}

	fn store_changed(&mut self, cx: &mut Context<Self>) {
		let recording = self.store.read(cx).recording();
		if self.recording.as_ref().map(|(shown, _)| shown) != recording {
			let recording = recording.cloned();
			self.recording = recording.map(|recording| {
				let length = cx.new(|_| RecordingLength::new(recording.since));
				(recording, length)
			});
		}
		let videos = self.store.read(cx).videos().len();
		let shown = self.list.item_count() - OTHER_ROWS;
		let kept = shown.min(videos);
		self.list.splice(1 + kept..1 + shown, videos - kept);
		self.load_more_near_end(cx);
		cx.notify();
	}

	fn load_more_near_end(&mut self, cx: &mut Context<Self>) {
		let is_near_end = self.sight_end + NEAR_END >= self.list.item_count();
		// After a failure, the next try is up to the user.
		let has_failed = matches!(self.store.read(cx).videos_state(), LoadState::Failed(_));
		if is_near_end && !has_failed {
			self.store.update(cx, ChannelStore::load_more_videos);
		}
	}

	fn retry(&mut self, cx: &mut Context<Self>) {
		if self.store.read(cx).channel().is_some() {
			self.store.update(cx, ChannelStore::load_more_videos);
		} else {
			self.refresh(cx).detach();
		}
	}

	fn row(&self, row: usize, window: &Window, cx: &Context<Self>) -> AnyElement {
		let videos = self.store.read(cx).videos();
		match row.checked_sub(1) {
			None => self.top(window, cx),
			Some(index) => match videos.get(index) {
				Some(video) => self.video(video, window, cx),
				None => self.end(cx),
			},
		}
	}

	/// The channel, its stream and the title of the list of its videos.
	fn top(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
		let store = self.store.read(cx);
		let row = div()
			.flex()
			.flex_col()
			.gap(spacing::MD)
			.px(spacing::LG)
			.pb(spacing::SM);
		let row = match store.channel() {
			Some(channel) => {
				let is_subscribed = match store.viewer() {
					Viewer::SignedIn { is_subscribed, .. } => Some(is_subscribed),
					Viewer::Loading | Viewer::SignedOut | Viewer::Owner | Viewer::Unknown => None,
				};
				let stream = channel.stream.as_ref().map(|stream| {
					let card = StreamCard::new(stream.into()).with_uptime();
					let card = match self.on_open_live_player.clone() {
						Some(open) => card
							.on_open_stream(move |channel, window, cx| open(channel, window, cx)),
						None => card,
					};
					match self.on_open_category.clone() {
						Some(open) => card
							.on_open_category(move |channel, window, cx| open(channel, window, cx)),
						None => card,
					}
				});
				let button = self.follow_button(store, cx);
				let on_open_category = self.on_open_category.clone();
				row.child(channel_header(
					channel,
					is_subscribed,
					button,
					on_open_category,
					window,
					cx,
				))
				.when_some(stream, |row, stream| {
					row.child(SectionHeader::new("Live now")).child(stream)
				})
				.child(SectionHeader::new("Past broadcasts"))
			}
			None if *store.videos_state() == LoadState::Loading => {
				row.child(channel_header_skeleton(window, cx))
			}
			None => row,
		};
		div()
			.safe_area_padding_at(Sides::TOP)
			.child(header_room(self.scroll.read(cx), PageHeader::BACK_GAP))
			.child(row)
			.into_any_element()
	}

	fn follow_button(&self, store: &ChannelStore, cx: &Context<Self>) -> Option<AnyElement> {
		let button = match store.viewer() {
			Viewer::Owner => return None,
			Viewer::Loading => follow_button_skeleton().into_any_element(),
			Viewer::SignedOut => {
				let button = Button::tonal("follow", "Sign in to follow").icon(LOGIN.svg());
				match self.on_open_login.clone() {
					Some(open) => button.on_click(move |_, window, cx| open(window, cx)),
					None => button.disabled(true),
				}
				.into_any_element()
			}
			Viewer::Unknown => Button::tonal("follow", "Retry follow status")
				.icon(REFRESH.svg())
				.on_click(cx.listener(|this, _, _, cx| {
					this.store.update(cx, ChannelStore::load_viewer);
				}))
				.into_any_element(),
			Viewer::SignedIn { follows, .. } => {
				let (label, icon) = if follows {
					("Following", FAVORITE.svg_filled())
				} else {
					("Follow", FAVORITE.svg())
				};
				ToggleButton::tonal("follow", label, follows)
					.icon(icon)
					.disabled(store.is_changing_follow())
					.on_change(cx.listener(|this, &follow, _, cx| {
						if follow {
							this.store
								.update(cx, |store, cx| store.set_follows(true, cx));
						} else {
							this.asks_to_unfollow = true;
							cx.notify();
						}
					}))
					.into_any_element()
			}
		};
		Some(button)
	}

	fn video(&self, video: &Video, window: &Window, cx: &App) -> AnyElement {
		let ripple = color_scheme(window, cx).on_surface.alpha(0.1);
		let user = self.store.read(cx).channel().map(|channel| &channel.user);
		let opens = self.on_open_vod_player.clone().zip(user);
		let recording = (self.recording.as_ref())
			.filter(|(recording, _)| recording.video_id == video.id)
			.map(|(_, length)| length.clone());
		let category = self
			.on_open_category
			.clone()
			.zip(user)
			.zip(video.game.as_ref());
		let on_open_category = category.map(|((open, user), game)| {
			let channel = StreamChannel {
				category_id: game.id.clone().into(),
				category: game.name.clone().into(),
				..user.into()
			};
			move |window: &mut Window, cx: &mut App| open(&channel, window, cx)
		});
		let now = Timestamp::now();
		let card = video_card(video, recording, on_open_category, now, window, cx);
		let card = card.when_some(opens, |card, (open, user)| {
			let (user, video) = (user.clone(), video.clone());
			card.ripple(ripple)
				.accessibility(|card| card.role(Role::Button).click_label("Play"))
				.on_click(move |_, window, cx| open(&user, &video, window, cx))
		});
		div()
			.px(spacing::LG)
			.pb(spacing::MD)
			.child(card)
			.into_any_element()
	}

	/// What comes after the videos: that they load, why they did not, or that there are none.
	fn end(&self, cx: &Context<Self>) -> AnyElement {
		let store = self.store.read(cx);
		let state = store.videos_state().clone();
		let retry = matches!(state, LoadState::Failed(_)).then(|| {
			div().flex().justify_center().pt(spacing::SM).child(
				Button::tonal("retry", "Try again")
					.icon(REFRESH.svg())
					.on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
			)
		});
		let placeholders = div()
			.flex()
			.flex_col()
			.gap(spacing::MD)
			.children((0..PLACEHOLDERS).map(|_| video_card_skeleton()));
		// The rows above have the videos themselves.
		let content = (!store.videos().is_empty()).then(div);
		div()
			.px(spacing::LG)
			.pb(spacing::XXL)
			.child(SectionBody::new(state, placeholders, "No past broadcasts.").content(content))
			.children(retry)
			.into_any_element()
	}

	fn unfollow_dialog(&self, cx: &Context<Self>) -> Option<AlertDialog> {
		let channel = self.store.read(cx).channel();
		let channel = channel.filter(|_| self.asks_to_unfollow)?;
		let unfollow = cx.listener(|this, _, _, cx| {
			this.asks_to_unfollow = false;
			this.store
				.update(cx, |store, cx| store.set_follows(false, cx));
			cx.notify();
		});
		let cancel = cx.listener(|this, _, _, cx| {
			this.asks_to_unfollow = false;
			cx.notify();
		});
		let dismiss = cx.listener(|this, _, _, cx| {
			this.asks_to_unfollow = false;
			cx.notify();
		});
		Some(
			AlertDialog::new(
				dismiss,
				Button::text("unfollow", "Unfollow").on_click(unfollow),
			)
			.dismiss_button(Button::text("cancel", "Cancel").on_click(cancel))
			.title(format!("Unfollow {}?", name(&channel.user))),
		)
	}
}

impl Render for ChannelScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let header = PageHeader::new("Channel");
		let header = match self.on_back.clone() {
			Some(on_back) => header.on_back(move |_, window, cx| on_back(window, cx)),
			None => header,
		};
		let header = div().test_tag("channel-title").child(header);
		let rows = list(
			self.list.clone(),
			cx.processor(|this, row, window, cx| this.row(row, window, cx)),
		);
		// The page ends above the navigation bar, which snackbars at the bottom of the window cover.
		let snackbars = div()
			.absolute()
			.left_0()
			.right_0()
			.bottom_0()
			.safe_area_padding_at(Sides::LEFT | Sides::RIGHT)
			.child(
				SnackbarHost::new("snackbars", self.snackbars.clone())
					.dismiss_icon(CLOSE.svg())
					.inline(),
			);
		div()
			.relative()
			.size_full()
			.bg(color_scheme(window, cx).background)
			.safe_area_padding_at(Sides::LEFT | Sides::RIGHT)
			.child(ScrollChrome::new(&self.scroll, header).child(refreshable(
				rows.size_full(),
				&self.refresh,
				window,
				cx,
			)))
			.children(self.unfollow_dialog(cx))
			.child(snackbars)
	}
}
