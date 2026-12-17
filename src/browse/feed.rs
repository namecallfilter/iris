//! A list on Twitch that comes in pages, and how much of it has loaded.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
	Context, Entity, ListAlignment, ListScrollEvent, ListState, SharedString, Subscription, Task,
	px,
};
use tokio::sync::oneshot;

use crate::api::{ApiError, Auth, Cacheable, Operation, Page, TwitchClient};
use crate::settings::BrowsePreferences;
use crate::ui::{ListScroll, LoadState, StreamSort};

/// The rows of a feed's [`ListState`] above and below those of its items.
const FRAME_ROWS: usize = 2;
/// How many rows before the end of the list comes into sight the next page starts to load.
const ROWS_AHEAD: usize = 5;

/// A list on Twitch that comes in pages.
pub(super) trait Listing: 'static {
	/// The request for a page.
	type Operation: Cacheable<Output = Page<Self::Entry>>;
	/// What Twitch lists.
	type Entry: Send + Sync + 'static;
	/// What the app shows of an entry.
	type Item: 'static;

	/// How many items share a row.
	const COLUMNS: usize = 1;

	/// The request for the first page, or for the one that `cursor` leads to.
	fn page(&self, cursor: Option<String>) -> Self::Operation;

	fn item(entry: &Self::Entry) -> Self::Item;

	/// What tells `item` apart from the others.
	fn key(item: &Self::Item) -> &SharedString;

	/// Puts the items of every page so far in order. Twitch's order can lag behind what it says of
	/// the items.
	fn arrange(&self, _items: &mut [Self::Item]) {}
}

/// A [`Listing`] that Twitch gives in several orders.
pub(super) trait SortedListing: Listing {
	const SORTS: &'static [StreamSort];

	/// Where the user's preferences have the order of this list.
	fn preference(preferences: &mut BrowsePreferences) -> &mut StreamSort;

	fn sort(&self) -> StreamSort;

	/// The same list in the order `sort`, which is one of [`SORTS`](Self::SORTS).
	fn sorted(&self, sort: StreamSort) -> Self;
}

/// The pages of a [`Listing`] that have loaded, as the rows of a list that loads the next page as
/// the user nears its end.
///
/// One request runs at a time. A new one takes the place of the one that runs, which is aborted, so
/// that a late answer never replaces a newer one.
pub(super) struct Feed<L: Listing> {
	client: TwitchClient,
	listing: L,
	items: Vec<L::Item>,
	next_cursor: Option<String>,
	/// Every `next_cursor` since the first page. Twitch can lead back to one of them.
	cursors: HashSet<String>,
	loading: Option<Loading>,
	failed: Option<(Part, SharedString)>,
	list: ListState,
	scroll: Entity<ListScroll>,
	/// The end of the rows that were last in sight.
	sight_end: usize,
	_scrolled: Subscription,
}

struct Loading {
	part: Part,
	_request: Task<()>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
	First,
	Next,
}

/// Whether a page that loaded within the last minute is good enough.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
	Cache,
	Twitch,
}

impl<L: Listing> Feed<L> {
	/// A feed of `listing` that has yet to [load](Self::load).
	pub fn new(client: TwitchClient, listing: L, cx: &mut Context<Self>) -> Self {
		let list = ListState::new(FRAME_ROWS, ListAlignment::Top, px(0.));
		let scroll = cx.new(|cx| ListScroll::new(&list, cx));
		Self {
			client,
			listing,
			items: Vec::new(),
			next_cursor: None,
			cursors: HashSet::new(),
			loading: None,
			failed: None,
			list,
			_scrolled: cx.subscribe(&scroll, |this, _, event: &ListScrollEvent, cx| {
				this.sight_end = event.visible_range.end;
				this.load_more(cx);
			}),
			scroll,
			sight_end: 0,
		}
	}

	pub fn listing(&self) -> &L {
		&self.listing
	}

	pub fn items(&self) -> &[L::Item] {
		&self.items
	}

	/// The rows: one for what is above the items, those of the items, and one for what is below.
	pub fn list(&self) -> &ListState {
		&self.list
	}

	pub fn scroll(&self) -> &Entity<ListScroll> {
		&self.scroll
	}

	/// Whether the first page is loading, or why it last did not. It says nothing of a load that
	/// the items of an earlier one are shown during.
	pub fn first_page(&self) -> LoadState {
		match &self.failed {
			_ if self.items.is_empty() && self.is_loading() => LoadState::Loading,
			Some((Part::First, message)) => LoadState::Failed(message.clone()),
			_ => LoadState::Loaded,
		}
	}

	/// Whether the page after the items is loading, or why it last did not.
	pub fn next_page(&self) -> LoadState {
		match (&self.loading, &self.failed) {
			(Some(loading), _) if loading.part == Part::Next => LoadState::Loading,
			(_, Some((Part::Next, message))) => LoadState::Failed(message.clone()),
			_ => LoadState::Loaded,
		}
	}

	pub fn is_loading(&self) -> bool {
		self.loading.is_some()
	}

	/// The items that share the row `row` of those of the items.
	pub fn row(&self, row: usize) -> &[L::Item] {
		let start = row * L::COLUMNS;
		&self.items[start..self.items.len().min(start + L::COLUMNS)]
	}

	/// Puts `listing`, which has yet to [load](Self::load), in place of what the feed shows and of
	/// what is loading, and goes back to the top.
	pub fn replace(&mut self, listing: L, cx: &mut Context<Self>) {
		self.listing = listing;
		self.loading = None;
		self.failed = None;
		self.items.clear();
		self.next_cursor = None;
		self.sight_end = 0;
		self.update_rows();
		self.scroll.update(cx, ListScroll::scroll_to_top);
		cx.notify();
	}

	/// Loads the first page once `delay` is over.
	pub fn load(&mut self, delay: Duration, cx: &mut Context<Self>) {
		self.request(Part::First, Source::Cache, delay, cx);
	}

	/// Loads the first page again, and keeps the items until it is there. The task is done once it
	/// is, did not load, or is not wanted anymore.
	pub fn refresh(&mut self, cx: &mut Context<Self>) -> Task<()> {
		let over = self.request(Part::First, Source::Twitch, Duration::ZERO, cx);
		cx.spawn(async move |_, _| {
			// Nothing is sent: the sender goes with the request.
			let _ = over.await;
		})
	}

	/// Loads the page that did not load again.
	pub fn retry(&mut self, cx: &mut Context<Self>) {
		if let (None, Some((part, _))) = (&self.loading, &self.failed) {
			self.request(*part, Source::Twitch, Duration::ZERO, cx);
		}
	}

	/// Loads the next page if the user is near the end of the items and nothing is in the way.
	fn load_more(&mut self, cx: &mut Context<Self>) {
		let is_near_end = self.sight_end + ROWS_AHEAD >= self.list.item_count();
		let has_failed = matches!(self.failed, Some((Part::Next, _)));
		if is_near_end && !has_failed && !self.is_loading() && self.next_cursor.is_some() {
			self.request(Part::Next, Source::Cache, Duration::ZERO, cx);
		}
	}

	/// Asks for `part` in place of what is loading. What this returns is done once the request is
	/// over or aborted.
	fn request(
		&mut self, part: Part, source: Source, delay: Duration, cx: &mut Context<Self>,
	) -> oneshot::Receiver<()> {
		let cursor = match part {
			Part::First => None,
			Part::Next => {
				self.failed.take_if(|(part, _)| *part == Part::Next);
				self.next_cursor.clone()
			}
		};
		let operation = self.listing.page(cursor);
		let client = self.client.clone();
		let (running, over) = oneshot::channel();
		let request = cx.spawn(async move |this, cx| {
			let _running = running;
			cx.background_executor().timer(delay).await;
			let page = match source {
				Source::Cache => client.cached(operation).await,
				Source::Twitch => client.refresh(operation).await,
			};
			// The request is aborted when the feed goes, so the feed is there.
			let _ = this.update(cx, |this, cx| this.loaded(part, page, cx));
		});
		self.loading = Some(Loading {
			part,
			_request: request,
		});
		cx.notify();
		over
	}

	fn loaded(
		&mut self, part: Part, page: Result<Arc<Page<L::Entry>>, ApiError>, cx: &mut Context<Self>,
	) {
		self.loading = None;
		match page {
			Ok(page) => {
				if part == Part::First {
					self.failed = None;
					self.items.clear();
					self.cursors.clear();
				}
				merge::<L>(&mut self.items, &page.items);
				self.listing.arrange(&mut self.items);
				let next_cursor = page.next_cursor.clone();
				self.next_cursor = next_cursor.filter(|next| self.cursors.insert(next.clone()));
				self.update_rows();
			}
			Err(error) => self.failed = Some((part, error.to_string().into())),
		}
		cx.notify();
		self.load_more(cx);
	}

	/// Gives the list as many rows as the items need.
	fn update_rows(&self) {
		let rows = self.items.len().div_ceil(L::COLUMNS);
		let shown = self.list.item_count() - FRAME_ROWS;
		let kept = rows.min(shown);
		self.list.splice(1 + kept..1 + shown, rows - kept);
	}
}

impl<L: SortedListing> Feed<L> {
	/// Loads the list from its start in the order `sort`.
	pub fn sort_by(&mut self, sort: StreamSort, cx: &mut Context<Self>) {
		self.replace(self.listing.sorted(sort), cx);
		self.load(Duration::ZERO, cx);
	}

	/// Loads the list from its start if what is in it depends on who is signed in, which has
	/// changed.
	pub fn account_changed(&mut self, cx: &mut Context<Self>) {
		if self.listing.page(None).auth() != Auth::Anonymous {
			self.sort_by(self.listing.sort(), cx);
		}
	}
}

/// Adds what `entries` shows to `items`. The pages of a list that shifts between two requests, and
/// those of Twitch's recommendations, repeat items of the pages before them: such an item stays
/// where it is, as the later page has it.
fn merge<L: Listing>(items: &mut Vec<L::Item>, entries: &[L::Entry]) {
	let places = items.iter().enumerate();
	let mut places: HashMap<SharedString, usize> = places
		.map(|(place, item)| (L::key(item).clone(), place))
		.collect();
	for entry in entries {
		let item = L::item(entry);
		match places.entry(L::key(&item).clone()) {
			Entry::Occupied(place) => items[*place.get()] = item,
			Entry::Vacant(place) => {
				place.insert(items.len());
				items.push(item);
			}
		}
	}
}
