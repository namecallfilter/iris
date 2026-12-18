use std::rc::Rc;
use std::{fmt, iter};

use gpui::android::{AccessibleElement, AppExt, HapticFeedback, RippleElement, Role};
use gpui::components::{ConnectedButtonGroup, Theme, ToggleButton, ToggleRole, TypeStyleExt};
use gpui::material_symbols::SEARCH;
use gpui::prelude::*;
use gpui::{AnyElement, App, Div, Entity, Pixels, ReadGlobal, WeakEntity, Window, div, px};

use super::BrowseCallbacks;
use super::feed::{Feed, Listing, SortedListing};
use super::feed_list::{
	PulledFeed, card_row, feed_list, sort_selector, stream_card, stream_skeletons,
};
use super::listings::{Categories, LiveStreams};
use crate::api::TwitchClient;
use crate::settings::PreferencesStore;
use crate::ui::{
	BrowseCategory, CategoryCard, CategoryCardSkeleton, PageHeader, StreamCardSkeleton,
	color_scheme, header_room, spacing,
};

const SEARCH_FIELD_HEIGHT: Pixels = px(56.);
const GRID_GAP: Pixels = px(10.);
/// About as many rows of categories as fill a phone's screen.
const GRID_SKELETON_ROWS: usize = 4;

/// The screen of the Browse tab: the categories with live streams, or the live channels of all of
/// them, and the way to the search.
pub struct BrowseScreen {
	section: Section,
	categories: PulledFeed<Categories>,
	live_channels: PulledFeed<LiveStreams>,
	preferences: Entity<PreferencesStore>,
	callbacks: BrowseCallbacks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
	Categories,
	LiveChannels,
}

impl Section {
	const ALL: [Self; 2] = [Self::Categories, Self::LiveChannels];

	const fn label(self) -> &'static str {
		match self {
			Self::Categories => "Categories",
			Self::LiveChannels => "Live Channels",
		}
	}
}

impl fmt::Debug for BrowseScreen {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("BrowseScreen")
			.field("section", &self.section)
			.finish_non_exhaustive()
	}
}

impl BrowseScreen {
	/// The screen, which starts to load both of its lists in the orders that `preferences` has and
	/// keeps the orders that the user chooses there.
	pub fn new(
		client: TwitchClient, preferences: Entity<PreferencesStore>, callbacks: BrowseCallbacks,
		cx: &mut Context<Self>,
	) -> Self {
		let sorts = preferences.read(cx).preferences().browse;
		let categories = Categories::default().sorted(sorts.category_sort);
		let streams = LiveStreams {
			sort: sorts.live_channel_sort,
			client: client.clone(),
		};
		Self {
			section: Section::Categories,
			categories: PulledFeed::new(client.clone(), categories, cx),
			live_channels: PulledFeed::new(client, streams, cx),
			preferences,
			callbacks,
		}
	}

	/// Loads again what depends on who is signed in, which has changed.
	pub fn account_changed(&mut self, cx: &mut Context<Self>) {
		self.categories.feed.update(cx, Feed::account_changed);
		self.live_channels.feed.update(cx, Feed::account_changed);
	}

	/// Scrolls up to the top of the list shown a frame at a time.
	pub fn animate_to_top(&self, cx: &App) {
		let scroll = match self.section {
			Section::Categories => self.categories.feed.read(cx).scroll(),
			Section::LiveChannels => self.live_channels.feed.read(cx).scroll(),
		};
		scroll.read(cx).animate_to_top();
	}

	fn select(&mut self, section: Section, cx: &mut Context<Self>) {
		if section != self.section {
			cx.perform_haptic_feedback(HapticFeedback::SegmentTick);
			self.section = section;
			cx.notify();
		}
	}

	fn header(&self, window: &Window, cx: &App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let on_open_search = Rc::clone(&self.callbacks.on_open_search);
		div()
			.child(
				div()
					.test_tag("browse-title")
					.child(PageHeader::new("Browse")),
			)
			.child(
				div().px(spacing::LG).child(
					div()
						.id("search")
						.flex()
						.items_center()
						.gap(spacing::MD)
						.h(SEARCH_FIELD_HEIGHT)
						.px(spacing::LG)
						.rounded_full()
						.bg(scheme.surface_container_high)
						.ripple(scheme.on_surface.alpha(0.1))
						.accessibility(|field| field.role(Role::Button))
						.type_style(Theme::global(cx).typography.body_large)
						.text_color(scheme.on_surface_variant)
						.on_click(move |_, window, cx| on_open_search(window, cx))
						.child(
							SEARCH
								.svg()
								.flex_none()
								.size(px(24.))
								.text_color(scheme.on_surface),
						)
						.child("Search Twitch"),
				),
			)
	}

	/// What is above the items of `list`, which `section` shows.
	fn top<L: SortedListing>(
		&self, section: Section, list: &PulledFeed<L>, cx: &Context<Self>,
	) -> impl Fn(&mut Window, &mut App) -> AnyElement + 'static + use<L> {
		let this = cx.weak_entity();
		let feed = list.feed.clone();
		let preferences = self.preferences.clone();
		move |_, cx| {
			let selectors = div()
				.flex()
				.flex_col()
				.gap(spacing::SM)
				.child(section_selector(section, &this))
				.child(sort_selector(&feed, &preferences, cx));
			div()
				.child(header_room(feed.read(cx).scroll().read(cx), spacing::XXL))
				.child(selectors)
				.into_any_element()
		}
	}
}

impl Render for BrowseScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let header = self.header(window, cx);
		let callbacks = self.callbacks.clone();
		match self.section {
			Section::Categories => {
				let categories = &self.categories;
				let rows = feed_list(
					&categories.feed,
					self.top(self.section, categories, cx),
					grid_skeleton,
					"No categories found.",
					move |categories| category_row(categories, &callbacks).into_any_element(),
					cx,
				);
				categories.screen(header, rows, window, cx)
			}
			Section::LiveChannels => {
				let channels = &self.live_channels;
				let rows = feed_list(
					&channels.feed,
					self.top(self.section, channels, cx),
					|| stream_skeletons(StreamCardSkeleton::new),
					"No live channels found.",
					move |channels| {
						let cards = channels.iter().map(|channel| {
							let callbacks = callbacks.clone();
							let card = stream_card(channel, &callbacks);
							card_row(card.on_open_category(move |channel, window, cx| {
								callbacks.open_category_of(channel, window, cx);
							}))
						});
						div().children(cards).into_any_element()
					},
					cx,
				);
				channels.screen(header, rows, window, cx)
			}
		}
	}
}

/// A row of the grid, which has room for [`Categories::COLUMNS`] tiles.
fn category_row(categories: &[BrowseCategory], callbacks: &BrowseCallbacks) -> Div {
	let tiles = categories.iter().map(|category| {
		let on_open_category = Rc::clone(&callbacks.on_open_category);
		let opened = category.clone();
		CategoryCard::new(category.clone(), move |_, window, cx| {
			on_open_category(&opened, window, cx);
		})
		.into_any_element()
	});
	grid_row(tiles)
}

fn grid_row(tiles: impl Iterator<Item = AnyElement>) -> Div {
	let tiles = tiles.map(Some).chain(iter::repeat_with(|| None));
	div().flex().gap(GRID_GAP).pb(spacing::MD).children(
		tiles
			.take(Categories::COLUMNS)
			.map(|tile| div().flex_1().min_w_0().children(tile)),
	)
}

fn grid_skeleton() -> AnyElement {
	let tiles = || iter::repeat_with(|| CategoryCardSkeleton.into_any_element());
	div()
		.children((0..GRID_SKELETON_ROWS).map(|_| grid_row(tiles())))
		.into_any_element()
}

fn section_selector(selected: Section, screen: &WeakEntity<BrowseScreen>) -> ConnectedButtonGroup {
	ConnectedButtonGroup::new()
		.role(ToggleRole::Tab)
		.buttons(Section::ALL.map(|section| {
			let screen = screen.clone();
			ToggleButton::tonal(section.label(), section.label(), section == selected)
				.flex_1()
				.on_change(move |_, _, cx| {
					// A tap comes from the screen, so it is there.
					let _ = screen.update(cx, |screen, cx| screen.select(section, cx));
				})
		}))
}
