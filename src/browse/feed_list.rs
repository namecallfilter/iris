//! What the screens of Browse have in common: a list under a header, which says how the load of
//! its items goes.

use std::rc::Rc;
use std::time::Duration;

use gpui::android::{ListElement, SafeAreaElement, Sides};
use gpui::components::Button;
use gpui::prelude::*;
use gpui::{AnyElement, App, Div, Entity, List, Pixels, SharedString, Window, div, list, px};

use super::BrowseCallbacks;
use super::feed::{Feed, Listing, SortedListing};
use crate::api::TwitchClient;
use crate::settings::PreferencesStore;
use crate::ui::{
	ListScroll, LoadState, PullToRefresh, ScrollChrome, SectionBody, StreamCard,
	StreamCardSkeleton, StreamChannel, StreamSortSelector, color_scheme, refreshable, spacing,
};

/// About as many stream cards as fill a phone's screen.
const STREAM_SKELETONS: usize = 10;
/// The room between the items of a line of lanes.
pub(super) const LANE_GAP: Pixels = px(10.);

/// A [`Feed`] that the user pulls down to load again.
pub(super) struct PulledFeed<L: Listing> {
	pub feed: Entity<Feed<L>>,
	pull: Entity<PullToRefresh>,
}

impl<L: Listing> PulledFeed<L> {
	/// The feed of `listing`, which starts to load.
	pub fn new(client: TwitchClient, listing: L, cx: &mut App) -> Self {
		let feed = cx.new(|cx| {
			let mut feed = Feed::new(client, listing, cx);
			feed.load(Duration::ZERO, cx);
			feed
		});
		let scroll = feed.read(cx).scroll().clone();
		let pulled = feed.clone();
		let on_refresh = move |cx: &mut App| pulled.update(cx, Feed::refresh);
		Self {
			pull: cx.new(|cx| PullToRefresh::new(&scroll, on_refresh, cx)),
			feed,
		}
	}

	/// The screen that shows the feed in `rows`, under `header`.
	pub fn screen(&self, header: impl IntoElement, rows: List, window: &Window, cx: &App) -> Div {
		let rows = refreshable(rows.size_full(), &self.pull, window, cx);
		screen(self.feed.read(cx).scroll(), header, rows, window, cx)
	}
}

/// A screen that shows `content`, which has the list that `scroll` follows, under `header`.
pub(super) fn screen(
	scroll: &Entity<ListScroll>, header: impl IntoElement, content: impl IntoElement,
	window: &Window, cx: &App,
) -> Div {
	div()
		.size_full()
		.safe_area_padding_at(Sides::LEFT | Sides::RIGHT)
		.bg(color_scheme(window, cx).background)
		.child(ScrollChrome::new(scroll, header).child(content))
}

/// The list of `feed`: `top`, each `item` in its [lane](Listing::LANES), and how their load goes,
/// with `skeleton` in place of the items until the first are there and `empty_message` if there
/// are none. `top` and how the load goes each take a line of the lanes to themselves.
pub(super) fn feed_list<L: Listing>(
	feed: &Entity<Feed<L>>, top: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
	skeleton: fn() -> AnyElement, empty_message: impl Into<SharedString>,
	item: impl Fn(&L::Item) -> AnyElement + 'static, cx: &App,
) -> List {
	let empty_message = empty_message.into();
	let rows = feed.read(cx).list().clone();
	let last_row = rows.item_count() - 1;
	let feed = feed.clone();
	let list = list(rows, move |index, window, cx| {
		let retry = {
			let feed = feed.clone();
			move |cx: &mut App| feed.update(cx, Feed::retry)
		};
		let shown = feed.read(cx);
		let is_loading = shown.is_loading();
		let row = if index == 0 {
			let state = shown.first_page();
			let items = (!shown.items().is_empty()).then(div);
			let body = SectionBody::new(state.clone(), skeleton(), empty_message.clone());
			div()
				.px(spacing::LG)
				.safe_area_padding_at(Sides::TOP)
				.child(top(window, cx))
				.child(with_retry(
					body.content(items),
					"retry-first",
					&state,
					is_loading,
					retry,
				))
		} else if index + 1 == shown.list().item_count() {
			let state = shown.next_page();
			let has_failed = matches!(state, LoadState::Failed(_));
			let body = SectionBody::new(state.clone(), div(), "").content((!has_failed).then(div));
			div().px(spacing::LG).pb(spacing::XXL).child(with_retry(
				body,
				"retry-next",
				&state,
				is_loading,
				retry,
			))
		} else {
			// The items after one that takes a line to itself fill the lanes from the first again.
			let lane = u16::try_from((index - 1) % usize::from(L::LANES))
				.expect("a lane is one of the list's lanes");
			let (left, right) = lane_sides(lane, L::LANES);
			div().pl(left).pr(right).child(item(shown.item(index - 1)))
		};
		row.into_any_element()
	});
	list.lanes(L::LANES).full_span_items([0, last_row])
}

/// The room at the left and the right of an item in `lane` of `lanes`, which share the list's width
/// evenly, so that the items are as wide as each other, [`LANE_GAP`] apart, and as far from the
/// sides of the list as a line across the lanes is.
pub(super) fn lane_sides(lane: u16, lanes: u16) -> (Pixels, Pixels) {
	let step = (spacing::LG * 2. - LANE_GAP) / f32::from(lanes);
	let side = |lanes_beyond: u16| spacing::LG - step * f32::from(lanes_beyond);
	(side(lane), side(lanes - 1 - lane))
}

/// `body`, with a button that calls `retry` under the error if `state` is one.
pub(super) fn with_retry(
	body: SectionBody, id: &'static str, state: &LoadState, is_loading: bool,
	retry: impl Fn(&mut App) + 'static,
) -> Div {
	div()
		.child(body)
		.when(matches!(state, LoadState::Failed(_)), |section| {
			section.child(
				div().flex().justify_center().py(spacing::SM).child(
					Button::tonal(id, "Try again")
						.disabled(is_loading)
						.on_click(move |_, _, cx| retry(cx)),
				),
			)
		})
}

/// The button that says what order `feed` is in, and changes it there and in `preferences`.
pub(super) fn sort_selector<L: SortedListing>(
	feed: &Entity<Feed<L>>, preferences: &Entity<PreferencesStore>, cx: &App,
) -> StreamSortSelector {
	let sort = feed.read(cx).listing().sort();
	let (feed, preferences) = (feed.clone(), preferences.clone());
	StreamSortSelector::new("sort", sort, L::SORTS, move |sort, _, cx| {
		feed.update(cx, |feed, cx| feed.sort_by(sort, cx));
		preferences.update(cx, |preferences, cx| {
			preferences.update(|kept| *L::preference(&mut kept.browse) = sort, cx);
		});
	})
}

/// The card of `channel`'s stream, which opens the stream and the channel.
pub(super) fn stream_card(channel: &StreamChannel, callbacks: &BrowseCallbacks) -> StreamCard {
	let on_open_stream = Rc::clone(&callbacks.on_open_live_stream);
	let on_open_channel = Rc::clone(&callbacks.on_open_channel);
	StreamCard::new(channel.clone())
		.on_open_stream(move |channel, window, cx| on_open_stream(channel, window, cx))
		.on_open_channel(move |channel, window, cx| on_open_channel(&channel.login, window, cx))
}

/// The placeholders, each a `card`, of the first streams of a list.
pub(super) fn stream_skeletons(card: fn() -> StreamCardSkeleton) -> AnyElement {
	div()
		.children((0..STREAM_SKELETONS).map(|_| card_row(card())))
		.into_any_element()
}

/// `card` as a row of a list.
pub(super) fn card_row(card: impl IntoElement) -> Div {
	div().pb(spacing::SM).child(card)
}
