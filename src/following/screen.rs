use std::fmt;
use std::rc::Rc;

use gpui::android::{
	Accessibility, AccessibleElement, ContextExt, RippleElement, Role, SafeAreaElement, Sides,
	TouchTargetElement, WindowExt,
};
use gpui::components::{Button, IconButton};
use gpui::material_symbols::PERSON;
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ClickEvent, Div, Entity, Hsla, ListAlignment, ListScrollEvent, ListState,
	SharedString, Subscription, Task, Window, div, list, px,
};

use super::channel_row::{ChannelHandler, ChannelRow};
use super::offline_header::OfflineHeader;
use super::store::{Followed, FollowingStore, Rest, Shown};
use super::welcome_card::WelcomeCard;
use crate::api::User;
use crate::ui::{
	AvatarRing, EmptyMessage, ErrorBanner, ListScroll, LoadState, PageHeader, PullToRefresh,
	ScrollChrome, SectionBody, SegmentedItem, StreamCard, StreamCardSkeleton, StreamChannel,
	StreamSort, StreamSortSelector, color_scheme, header_room, loading_row, refreshable, spacing,
};

/// How many rows before the end of the list comes into sight the next page loads.
const ROWS_AHEAD: usize = 12;
const SKELETONS: usize = 6;
const SORTS: &[StreamSort] = &[
	StreamSort::RecommendedForYou,
	StreamSort::ViewersHighToLow,
	StreamSort::ViewersLowToHigh,
	StreamSort::RecentlyStarted,
];

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
type LiveHandler = Rc<dyn Fn(&StreamChannel, &mut Window, &mut App)>;

/// The screen of the Following tab, which shows a [`FollowingStore`].
pub struct FollowingScreen {
	store: Entity<FollowingStore>,
	list: ListState,
	rows: Vec<Row>,
	/// Where the rows in sight end.
	seen: usize,
	/// Whether the followed channels that are not live show.
	offline: Fold,
	scroll: Entity<ListScroll>,
	pull: Entity<PullToRefresh>,
	on_open_login: Handler,
	on_open_login_offer: Handler,
	on_open_live_player: LiveHandler,
	on_open_channel: ChannelHandler,
	on_open_category: LiveHandler,
	_subscriptions: [Subscription; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
	/// The room that the header takes.
	Header,
	/// What signing in is for, over the live channels that a user who is signed out sees.
	Welcome,
	Sort,
	/// That the first load, or one that the user asked for with a button, runs or has failed.
	State,
	/// That nobody is live on Twitch, or that the user follows nobody.
	Empty,
	NobodyLive,
	Live(usize),
	/// That the next page of the live channels loads or has failed to.
	Rest,
	/// A row of the grouped list of the followed channels that are not live.
	Offline(OfflineRow),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OfflineRow {
	/// The header, which folds the channels.
	Header,
	Channel(usize),
	/// That the next page loads or has failed to.
	Rest,
}

/// Whether a section shows what it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fold {
	Folded,
	Unfolded,
}

impl Row {
	/// The rows that show `store`, whose channels load again because the list was pulled if it is
	/// `pulled`, with the followed channels that are not live unless they are folded.
	fn all(store: &FollowingStore, pulled: bool, offline_fold: Fold) -> Vec<Self> {
		let shown = store.shown();
		let shows_state = match store.state() {
			LoadState::Loading => !shown.has_loaded() || !pulled,
			LoadState::Loaded => false,
			LoadState::Failed(_) => true,
		};
		let mut rows = vec![Self::Header];
		match shown {
			Shown::LiveChannels(channels) => {
				rows.extend([Self::Welcome, Self::Sort]);
				if shows_state {
					rows.push(Self::State);
				}
				let Some(channels) = channels else {
					return rows;
				};
				let has_rest = !matches!(channels.rest, Rest::Nothing);
				if channels.items.is_empty() && !has_rest {
					rows.push(Self::Empty);
				}
				rows.extend((0..channels.items.len()).map(Self::Live));
				if has_rest {
					rows.push(Self::Rest);
				}
			}
			Shown::Following { feed, .. } => {
				let has_live = feed.as_ref().is_some_and(|feed| !feed.live.is_empty());
				if has_live {
					rows.push(Self::Sort);
				}
				if shows_state {
					rows.push(Self::State);
				}
				let Some(feed) = feed else {
					return rows;
				};
				let offline = &feed.offline;
				let has_rest = !matches!(offline.rest, Rest::Nothing);
				if !has_live && offline.items.is_empty() && !has_rest {
					rows.push(Self::Empty);
					return rows;
				}
				if !has_live {
					rows.push(Self::NobodyLive);
				}
				rows.extend((0..feed.live.len()).map(Self::Live));
				if offline.items.is_empty() && !has_rest {
					return rows;
				}
				rows.push(Self::Offline(OfflineRow::Header));
				if offline_fold == Fold::Unfolded {
					let channels = (0..offline.items.len()).map(OfflineRow::Channel);
					rows.extend(channels.map(Self::Offline));
					if has_rest {
						rows.push(Self::Offline(OfflineRow::Rest));
					}
				}
			}
		}
		rows
	}
}

impl fmt::Debug for FollowingScreen {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("FollowingScreen")
			.field("store", &self.store)
			.finish_non_exhaustive()
	}
}

impl FollowingScreen {
	/// The screen that shows `store`, whose buttons and channels do nothing until they are given
	/// handlers.
	pub fn new(store: &Entity<FollowingStore>, cx: &mut Context<Self>) -> Self {
		let list = ListState::new(0, ListAlignment::Top, px(0.));
		let scroll = cx.new(|cx| ListScroll::new(&list, cx));
		let pull = cx.new(|cx| {
			let store = store.clone();
			PullToRefresh::new(
				&scroll,
				move |cx| store.update(cx, FollowingStore::refresh),
				cx,
			)
		});
		let mut this = Self {
			store: store.clone(),
			list,
			rows: Vec::new(),
			seen: 0,
			offline: Fold::Folded,
			_subscriptions: [
				cx.observe(store, |this, _, cx| this.update_rows(cx)),
				cx.subscribe(&scroll, |this, _, event: &ListScrollEvent, cx| {
					this.seen = event.visible_range.end;
					this.load_ahead(cx);
				}),
			],
			scroll,
			pull,
			on_open_login: Rc::new(|_, _| {}),
			on_open_login_offer: Rc::new(|_, _| {}),
			on_open_live_player: Rc::new(|_, _, _| {}),
			on_open_channel: Rc::new(|_, _, _| {}),
			on_open_category: Rc::new(|_, _, _| {}),
		};
		this.update_rows(cx);
		this
	}

	/// Called to start signing in.
	#[must_use]
	pub fn on_open_login(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
		self.on_open_login = Rc::new(handler);
		self
	}

	/// Called to offer a user who is signed out to sign in.
	#[must_use]
	pub fn on_open_login_offer(
		mut self, handler: impl Fn(&mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_login_offer = Rc::new(handler);
		self
	}

	/// Called to open the player with the stream of a channel that is live.
	#[must_use]
	pub fn on_open_live_player(
		mut self, handler: impl Fn(&StreamChannel, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_live_player = Rc::new(handler);
		self
	}

	/// Called with its login to open the page of a channel, or of the user's own.
	#[must_use]
	pub fn on_open_channel(
		mut self, handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_channel = Rc::new(handler);
		self
	}

	/// Called to open the category that a channel that is live streams in.
	#[must_use]
	pub fn on_open_category(
		mut self, handler: impl Fn(&StreamChannel, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_category = Rc::new(handler);
		self
	}

	/// Scrolls up to the top of the list a frame at a time.
	pub fn animate_to_top(&self, cx: &App) {
		self.scroll.read(cx).animate_to_top();
	}

	/// Brings the rows up to date with the store, and the list with the rows.
	fn update_rows(&mut self, cx: &mut Context<Self>) {
		let pulled = self.pull.read(cx).is_refreshing();
		if !self.store.read(cx).shown().has_loaded() {
			self.offline = Fold::Folded;
			self.scroll.read(cx).scroll_to_top();
			self.list.reset(0);
			self.rows.clear();
		}
		let rows = Row::all(self.store.read(cx), pulled, self.offline);

		let same = |(old, new): &(&Row, &Row)| old == new;
		let before = self.rows.iter().zip(&rows).take_while(same).count();
		let (old, new) = (&self.rows[before..], &rows[before..]);
		let after = old.iter().rev().zip(new.iter().rev());
		let after = after.take_while(same).count();
		let replaced = before..self.rows.len() - after;
		self.list.splice(replaced, new.len() - after);
		self.seen = self.seen.min(rows.len());
		self.rows = rows;
		self.load_ahead(cx);
		cx.notify();
	}

	/// Loads the next page if the list ends with it and the rows in sight are near the end.
	fn load_ahead(&self, cx: &mut Context<Self>) {
		let is_near_end = self.seen + ROWS_AHEAD >= self.rows.len();
		let ends_with_rest = matches!(
			self.rows.last(),
			Some(Row::Rest | Row::Offline(OfflineRow::Rest))
		);
		if is_near_end && ends_with_rest && self.store.read(cx).waits_for_more() {
			self.store.update(cx, FollowingStore::load_more);
		}
	}

	fn toggle_offline(&mut self, cx: &mut Context<Self>) {
		self.offline = match self.offline {
			Fold::Folded => Fold::Unfolded,
			Fold::Unfolded => Fold::Folded,
		};
		self.update_rows(cx);
	}

	/// How many items the group of the followed channels that are not live has: its header, and
	/// the channels and what follows them while they show.
	fn offline_group(&self, feed: &Followed) -> usize {
		match self.offline {
			Fold::Folded => 1,
			Fold::Unfolded => {
				let has_rest = !matches!(feed.offline.rest, Rest::Nothing);
				1 + feed.offline.items.len() + usize::from(has_rest)
			}
		}
	}

	fn row(&self, row: usize, cx: &Context<Self>) -> Option<AnyElement> {
		let store = self.store.read(cx);
		let shown = store.shown();
		let (channels, feed) = match shown {
			Shown::LiveChannels(channels) => (channels.as_ref(), None),
			Shown::Following { feed, .. } => (None, feed.as_ref()),
		};
		let element = match self.rows[row] {
			Row::Header => div()
				.safe_area_padding_at(Sides::TOP)
				.child(header_room(self.scroll.read(cx), PageHeader::MAIN_GAP))
				.into_any_element(),
			Row::Welcome => {
				let on_open_login = Rc::clone(&self.on_open_login);
				let on_log_in = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
					on_open_login(window, cx);
				};
				div()
					.pb(spacing::MD)
					.child(WelcomeCard {
						on_log_in: Box::new(on_log_in),
					})
					.into_any_element()
			}
			Row::Sort => {
				let sorted = self.store.clone();
				let on_select = move |sort, _: &mut Window, cx: &mut App| {
					sorted.update(cx, |store, cx| store.sort_by(sort, cx));
				};
				StreamSortSelector::new("sort", store.sort(), SORTS, on_select).into_any_element()
			}
			Row::State => match store.state() {
				LoadState::Failed(message) => {
					let retry = cx.listener(|this, _, _, cx| {
						this.store.update(cx, FollowingStore::refresh).detach();
					});
					failure("retry", message.clone(), retry).into_any_element()
				}
				LoadState::Loading | LoadState::Loaded if !shown.has_loaded() => {
					SectionBody::new(LoadState::Loading, skeleton(), "").into_any_element()
				}
				LoadState::Loading | LoadState::Loaded => {
					loading_row("loading-more", "Loading").into_any_element()
				}
			},
			Row::Empty => {
				let message = match shown {
					Shown::LiveChannels(_) => "No channels are live right now.",
					Shown::Following { .. } => "You don't follow any channels yet.",
				};
				EmptyMessage::new(message).into_any_element()
			}
			Row::NobodyLive => div()
				.pb(spacing::SM)
				.child(EmptyMessage::new(
					"None of the channels you follow are live.",
				))
				.into_any_element(),
			Row::Live(channel) => {
				let card = match (channels, feed) {
					(Some(channels), _) => StreamCard::new(channels.items.get(channel)?.clone()),
					(None, feed) => StreamCard::new(feed?.live.get(channel)?.clone()).with_uptime(),
				};
				let on_open_stream = Rc::clone(&self.on_open_live_player);
				let on_open_channel = Rc::clone(&self.on_open_channel);
				let on_open_category = Rc::clone(&self.on_open_category);
				let card = card
					.on_open_stream(move |channel, window, cx| on_open_stream(channel, window, cx))
					.on_open_channel(move |channel, window, cx| {
						on_open_channel(&channel.login, window, cx);
					})
					.on_open_category(move |channel, window, cx| {
						on_open_category(channel, window, cx);
					});
				div().pb(spacing::SM).child(card).into_any_element()
			}
			Row::Rest => {
				let failed = matches!(channels?.rest, Rest::Failed(_));
				rest(failed, "Couldn't load more live channels.", cx).into_any_element()
			}
			Row::Offline(row) => self.offline_row(row, feed?, cx)?,
		};
		Some(element)
	}

	/// A row of the grouped list of the followed channels that are not live, of which `feed` has
	/// those that have loaded.
	fn offline_row(
		&self, row: OfflineRow, feed: &Followed, cx: &Context<Self>,
	) -> Option<AnyElement> {
		let offline = &feed.offline;
		let group = self.offline_group(feed);
		let element = match row {
			OfflineRow::Header => {
				let has_rest = !matches!(offline.rest, Rest::Nothing);
				let count = offline.items.len();
				let toggle = cx.listener(|this, _, _, cx| this.toggle_offline(cx));
				OfflineHeader {
					count: format!("{count}{}", if has_rest { "+" } else { "" }).into(),
					expanded: self.offline == Fold::Unfolded,
					group,
					on_toggle: Box::new(toggle),
				}
				.into_any_element()
			}
			OfflineRow::Channel(channel) => SegmentedItem::new(channel + 1, group)
				.child(ChannelRow {
					user: offline.items.get(channel)?.user.clone(),
					on_open: Rc::clone(&self.on_open_channel),
				})
				.into_any_element(),
			OfflineRow::Rest => {
				let failed = matches!(offline.rest, Rest::Failed(_));
				let message = "Couldn't load more of the channels you follow.";
				SegmentedItem::new(group - 1, group)
					.child(rest(failed, message, cx).p(spacing::MD))
					.into_any_element()
			}
		};
		Some(element)
	}

	/// The button at the end of the header: the user's picture, which opens their channel, or a
	/// button that offers to sign in.
	fn account_button(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
		let Shown::Following { user, .. } = self.store.read(cx).shown() else {
			let on_open_login_offer = Rc::clone(&self.on_open_login_offer);
			return IconButton::tonal("account", "Account", PERSON.svg())
				.on_click(move |_, window, cx| on_open_login_offer(window, cx))
				.into_any_element();
		};
		let on_open_channel = Rc::clone(&self.on_open_channel);
		let login = SharedString::from(&user.login);
		let on_surface = Hsla::from(color_scheme(window, cx).on_surface);
		div()
			.id("account")
			.rounded_full()
			.touch_target(px(48.))
			.ripple(on_surface.alpha(0.1))
			.accessibility(|button| button.role(Role::Button).label("Your channel"))
			.on_click(move |_, window, cx| on_open_channel(&login, window, cx))
			.child(
				div()
					.accessibility(Accessibility::hidden)
					.child(own_picture(user)),
			)
			.into_any_element()
	}
}

impl Render for FollowingScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let store = self.store.clone();
		window.use_keyed_state("auto-refresh", cx, |window, cx| {
			AutoRefresh::new(store, window, cx)
		});
		let rows = cx.processor(|this, row, _, cx| {
			let is_last = row + 1 == this.rows.len();
			div()
				.px(spacing::LG)
				.when(is_last, |last| last.pb(spacing::XXL))
				.children(this.row(row, cx))
				.into_any_element()
		});
		let list = refreshable(
			list(self.list.clone(), rows).size_full(),
			&self.pull,
			window,
			cx,
		);
		let title = match self.store.read(cx).shown() {
			Shown::LiveChannels(_) => "Live",
			Shown::Following { .. } => "Following",
		};
		let header = div()
			.test_tag("following-title")
			.child(PageHeader::new(title).trailing(self.account_button(window, cx)));
		div()
			.size_full()
			.bg(color_scheme(window, cx).background)
			.safe_area_padding_at(Sides::LEFT | Sides::RIGHT)
			.child(ScrollChrome::new(&self.scroll, header).child(list))
	}
}

/// What keeps the channels of a store fresh while the Activity is resumed. It goes on while another
/// tab or screen hides this one, as the navigators of gpui-android keep it mounted and tell it
/// nothing.
struct AutoRefresh {
	store: Entity<FollowingStore>,
	keeping_fresh: Option<Task<()>>,
	_resumption: Subscription,
}

impl AutoRefresh {
	fn new(store: Entity<FollowingStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let mut refresh = Self {
			store,
			keeping_fresh: None,
			_resumption: cx.observe_activity_resumption(window, |refresh, window, cx| {
				refresh.keep_fresh_while(window.is_activity_resumed(), cx);
			}),
		};
		refresh.keep_fresh_while(window.is_activity_resumed(), cx);
		refresh
	}

	fn keep_fresh_while(&mut self, resumed: bool, cx: &mut Context<Self>) {
		self.keeping_fresh = resumed.then(|| self.store.update(cx, FollowingStore::keep_fresh));
	}
}

/// The round picture of the user who is signed in.
fn own_picture(user: &User) -> AvatarRing {
	let name = if user.display_name.is_empty() {
		&user.login
	} else {
		&user.display_name
	};
	let picture = user.profile_image_url.as_deref().map(SharedString::new);
	AvatarRing::new(SharedString::new(name), px(40.)).image_url(picture)
}

fn skeleton() -> Div {
	let cards = (0..SKELETONS).map(|card| div().id(card).child(StreamCardSkeleton::new()));
	div()
		.flex()
		.flex_col()
		.gap(spacing::SM)
		.pb(spacing::SM)
		.children(cards)
}

/// That the next page loads, or that it has `failed` to, as `message` says, with a button that loads
/// it again.
fn rest(failed: bool, message: &'static str, cx: &Context<FollowingScreen>) -> Div {
	if failed {
		let retry = cx.listener(|this, _, _, cx| {
			this.store.update(cx, FollowingStore::load_more);
		});
		failure("retry-more", message.into(), retry)
	} else {
		loading_row("loading-more", "Loading")
	}
}

fn failure(
	id: &'static str, message: SharedString,
	on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
	div()
		.flex()
		.flex_col()
		.items_center()
		.gap(spacing::SM)
		.pb(spacing::SM)
		.child(ErrorBanner::new(message))
		.child(Button::tonal(id, "Try again").on_click(on_retry))
}
