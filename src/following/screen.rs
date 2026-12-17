use std::fmt;
use std::rc::Rc;

use gpui::components::{Button, CircularProgressIndicator};
use gpui::native::{AccessibleElement, SafeAreaElement, Sides};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ClickEvent, Div, Entity, ListAlignment, ListScrollEvent, ListState,
	SharedString, Subscription, Window, div, list, px,
};

use super::LoginOfferView;
use super::channel_row::{ChannelHandler, ChannelRow};
use super::store::{Account, FollowingStore, Rest};
use crate::api::FollowedChannel;
use crate::ui::{
	EmptyMessage, ErrorBanner, ListScroll, LoadState, PageHeader, PullToRefresh, PullToRefreshArea,
	ScrollChrome, SectionBody, SectionHeader, StreamCard, StreamCardSkeleton, StreamChannel,
	color_scheme, spacing,
};

/// How many rows before the end of the list comes into sight the next page loads.
const ROWS_AHEAD: usize = 12;
const SKELETONS: usize = 6;

type LoginHandler = Rc<dyn Fn(&mut Window, &mut App)>;
type LiveHandler = Rc<dyn Fn(&StreamChannel, &mut Window, &mut App)>;

/// The screen of the Following tab, which shows a [`FollowingStore`].
pub struct FollowingScreen {
	store: Entity<FollowingStore>,
	list: ListState,
	rows: Vec<Row>,
	/// Where the rows in sight end.
	seen: usize,
	scroll: Entity<ListScroll>,
	pull: Entity<PullToRefresh>,
	on_open_login: LoginHandler,
	on_open_live_player: LiveHandler,
	on_open_channel: ChannelHandler,
	_subscriptions: [Subscription; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
	/// The room that the header takes.
	Header,
	/// That the first load, or one that the user asked for with a button, runs or has failed.
	State,
	FollowsNobody,
	LiveTitle,
	NobodyLive,
	Live(usize),
	OfflineTitle,
	Offline(usize),
	/// That the next page loads or has failed to.
	Rest,
}

impl Row {
	/// The rows that show `account`, whose channels load again because the list was pulled if it
	/// is `pulled`.
	fn all(account: &Account, pulled: bool) -> Vec<Self> {
		let mut rows = vec![Self::Header];
		let shows_state = match &account.state {
			LoadState::Loading => account.feed.is_none() || !pulled,
			LoadState::Loaded => false,
			LoadState::Failed(_) => true,
		};
		if shows_state {
			rows.push(Self::State);
		}
		let Some(feed) = &account.feed else {
			return rows;
		};
		let has_rest = !matches!(feed.rest, Rest::Nothing);
		if feed.live.is_empty() && feed.offline.is_empty() && !has_rest {
			rows.push(Self::FollowsNobody);
			return rows;
		}
		rows.push(Self::LiveTitle);
		if feed.live.is_empty() {
			rows.push(Self::NobodyLive);
		}
		rows.extend((0..feed.live.len()).map(Self::Live));
		if !feed.offline.is_empty() || has_rest {
			rows.push(Self::OfflineTitle);
		}
		rows.extend((0..feed.offline.len()).map(Self::Offline));
		if has_rest {
			rows.push(Self::Rest);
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
			on_open_live_player: Rc::new(|_, _, _| {}),
			on_open_channel: Rc::new(|_, _, _| {}),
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

	/// Called to open the player with the stream of a channel that is live.
	#[must_use]
	pub fn on_open_live_player(
		mut self, handler: impl Fn(&StreamChannel, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_live_player = Rc::new(handler);
		self
	}

	/// Called to open the page of a channel that is not live.
	#[must_use]
	pub fn on_open_channel(
		mut self, handler: impl Fn(&FollowedChannel, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_open_channel = Rc::new(handler);
		self
	}

	/// Brings the rows up to date with the store, and the list with the rows.
	fn update_rows(&mut self, cx: &mut Context<Self>) {
		let pulled = self.pull.read(cx).is_refreshing();
		let account = self.store.read(cx).account();
		let shows_channels = account.is_some_and(|account| account.feed.is_some());
		let rows = account.map_or_else(Vec::new, |account| Row::all(account, pulled));
		if !shows_channels {
			self.scroll.update(cx, ListScroll::scroll_to_top);
			self.list.reset(0);
			self.rows.clear();
		}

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

	/// Loads the next page if the rows in sight are near the end of the list.
	fn load_ahead(&self, cx: &mut Context<Self>) {
		let account = self.store.read(cx).account();
		let feed = account.and_then(|account| account.feed.as_ref());
		let waits = feed.is_some_and(|feed| matches!(feed.rest, Rest::Waiting(_)));
		if waits && self.seen + ROWS_AHEAD >= self.rows.len() {
			self.store.update(cx, FollowingStore::load_more);
		}
	}

	fn row(&self, row: usize, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		let account = self.store.read(cx).account()?;
		let feed = account.feed.as_ref();
		let element = match self.rows[row] {
			Row::Header => div()
				.safe_area_padding_at(Sides::TOP)
				.child(div().h(PageHeader::MAIN_LAYOUT.content_top(window)))
				.into_any_element(),
			Row::State => match &account.state {
				LoadState::Failed(message) => {
					let retry = cx.listener(|this, _, _, cx| {
						this.store.update(cx, FollowingStore::refresh).detach();
					});
					failure("retry", message.clone(), retry).into_any_element()
				}
				LoadState::Loading | LoadState::Loaded if feed.is_none() => {
					SectionBody::new(LoadState::Loading, skeleton(), "").into_any_element()
				}
				LoadState::Loading | LoadState::Loaded => spinner().into_any_element(),
			},
			Row::FollowsNobody => {
				EmptyMessage::new("You don't follow any channels yet.").into_any_element()
			}
			Row::LiveTitle => SectionHeader::new("Live").into_any_element(),
			Row::NobodyLive => {
				EmptyMessage::new("None of the channels you follow are live.").into_any_element()
			}
			Row::Live(channel) => {
				let on_open = Rc::clone(&self.on_open_live_player);
				StreamCard::new(feed?.live.get(channel)?.clone())
					.with_uptime()
					.on_open_stream(move |channel, window, cx| on_open(channel, window, cx))
					.into_any_element()
			}
			Row::OfflineTitle => SectionHeader::new("Offline").into_any_element(),
			Row::Offline(channel) => ChannelRow {
				channel: feed?.offline.get(channel)?.clone(),
				on_open: Rc::clone(&self.on_open_channel),
			}
			.into_any_element(),
			Row::Rest => match &feed?.rest {
				Rest::Failed(_) => {
					let message = "Couldn't load more of the channels you follow.";
					let retry = cx.listener(|this, _, _, cx| {
						this.store.update(cx, FollowingStore::load_more);
					});
					failure("retry-more", message.into(), retry).into_any_element()
				}
				Rest::Nothing | Rest::Waiting(_) | Rest::Loading { .. } => {
					spinner().into_any_element()
				}
			},
		};
		Some(element)
	}
}

impl Render for FollowingScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if !self.store.read(cx).is_signed_in() {
			let on_open_login = Rc::clone(&self.on_open_login);
			return LoginOfferView::new(move |_, window, cx| on_open_login(window, cx))
				.into_any_element();
		}
		let rows = cx.processor(|this, row, window, cx| {
			div()
				.px(spacing::LG)
				.pb(px(7.))
				.children(this.row(row, window, cx))
				.into_any_element()
		});
		let list = PullToRefreshArea::new(&self.pull, PageHeader::MAIN_LAYOUT)
			.child(list(self.list.clone(), rows).size_full());
		let header = div()
			.test_tag("following-title")
			.child(PageHeader::new("Following"));
		div()
			.size_full()
			.bg(color_scheme(window, cx).background)
			.safe_area_padding_at(Sides::LEFT | Sides::RIGHT)
			.child(ScrollChrome::new(&self.scroll, header).child(list))
			.into_any_element()
	}
}

fn skeleton() -> Div {
	let cards = (0..SKELETONS).map(|card| div().id(card).child(StreamCardSkeleton::new()));
	div().flex().flex_col().gap(px(7.)).children(cards)
}

fn spinner() -> Div {
	div()
		.flex()
		.justify_center()
		.p(spacing::LG)
		.child(CircularProgressIndicator::indeterminate("loading-more", "Loading").size(px(22.)))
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
		.child(ErrorBanner::new(message))
		.child(Button::tonal(id, "Try again").on_click(on_retry))
}
