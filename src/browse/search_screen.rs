use std::cmp::Reverse;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use gpui::android::{
	AccessibleElement, FrameElement, FrameLength, KeyboardAvoidingElement, RippleElement, Role,
	SafeAreaElement, Sides, StyledExt, TextInputEvent, TextInputState,
};
use gpui::components::{Button, IconButton, SearchBar, Theme, TypeStyleExt};
use gpui::material_symbols::{ARROW_BACK, CLOSE, HISTORY, SEARCH};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Div, Entity, ReadGlobal, SharedString, Subscription, Task, Window, div, px,
};

use super::BrowseCallbacks;
use super::feed::Feed;
use super::feed_list::{feed_list, screen, with_retry};
use super::listings::CategorySearch;
use super::mappers::{FoundChannel, found_channel};
use super::search_results::{CategoryRow, ChannelRow, category_skeleton, channel_skeleton};
use crate::api::{SearchChannels, TwitchClient};
use crate::settings::{PreferencesStore, SearchHistory};
use crate::ui::{
	LoadState, SectionBody, SectionHeader, SegmentedGroup, TintedIcon, color_scheme, header_room,
	spacing,
};

/// How long the query has to stay the same before it is sent.
const DEBOUNCE: Duration = Duration::from_millis(300);
const CHANNEL_SKELETONS: usize = 4;
const CATEGORY_SKELETONS: usize = 3;

/// The screen that finds channels and categories as the user types.
pub struct SearchScreen {
	client: TwitchClient,
	preferences: Entity<PreferencesStore>,
	callbacks: BrowseCallbacks,
	input: Entity<TextInputState>,
	/// What the results are of, which is blank if there are none to show.
	query: SharedString,
	/// The recent search that is there only because its results loaded, if the user still types the
	/// same search. The next query of that search takes its place. A query that begins with another
	/// letter is another search.
	draft: Option<SharedString>,
	channels: Channels,
	categories: Entity<Feed<CategorySearch>>,
	/// Hears of what the user types, from when the screen is first shown.
	typed: Option<Subscription>,
}

/// The channels that match the query. The request is aborted as another state takes its place.
enum Channels {
	Searching { _request: Task<()> },
	Found(Rc<[FoundChannel]>),
	Failed(SharedString),
}

impl fmt::Debug for SearchScreen {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("SearchScreen").finish_non_exhaustive()
	}
}

impl SearchScreen {
	/// The screen with an empty query. It offers the recent searches that `preferences` has, and
	/// adds each query there whose channels have loaded, or that the user submits or opens a result
	/// of.
	pub fn new(
		client: TwitchClient, preferences: Entity<PreferencesStore>, callbacks: BrowseCallbacks,
		cx: &mut Context<Self>,
	) -> Self {
		let this = cx.weak_entity();
		let callbacks = callbacks.after(move |cx| {
			// A tap comes from the screen, so it is there.
			let _ = this.update(cx, Self::remember_query);
		});
		let categories = cx.new(|cx| Feed::new(client.clone(), CategorySearch::default(), cx));
		Self {
			client,
			preferences,
			callbacks,
			input: cx.new(TextInputState::new),
			query: SharedString::default(),
			draft: None,
			channels: Channels::Found(Rc::default()),
			categories,
			typed: None,
		}
	}

	/// Searches for what is in the field, in place of the query before it.
	fn search(&mut self, cx: &mut Context<Self>) {
		let query = SharedString::new(self.input.read(cx).text().trim());
		if query == self.query {
			return;
		}
		if query.chars().next() != self.query.chars().next() {
			self.draft = None;
		}
		self.query = query.clone();
		let is_blank = query.is_empty();
		let client = self.client.clone();
		// The header slides as the feed's list scrolls, and stands still once the hint is in the
		// list's place, so each query has a feed that starts at its top.
		self.categories = cx.new(|cx| {
			let mut categories = Feed::new(client, CategorySearch { query }, cx);
			if !is_blank {
				categories.load(DEBOUNCE, cx);
			}
			categories
		});
		if is_blank {
			self.channels = Channels::Found(Rc::default());
		} else {
			self.search_channels(DEBOUNCE, cx);
		}
		cx.notify();
	}

	fn search_channels(&mut self, delay: Duration, cx: &mut Context<Self>) {
		let client = self.client.clone();
		let operation = SearchChannels {
			query: self.query.to_string(),
			live_only: false,
		};
		let request = cx.spawn(async move |this, cx| {
			cx.background_executor().timer(delay).await;
			let channels = match client.cached(operation).await {
				Ok(matches) => {
					let mut found: Vec<_> = matches.iter().map(found_channel).collect();
					found.sort_by_key(|found| Reverse((found.is_live, found.channel.viewer_count)));
					Channels::Found(found.into())
				}
				Err(error) => Channels::Failed(error.to_string().into()),
			};
			// The request is aborted when the screen goes, so the screen is there.
			let _ = this.update(cx, |this, cx| {
				if matches!(channels, Channels::Found(_)) {
					this.remember_draft(cx);
				}
				this.channels = channels;
				cx.notify();
			});
		});
		self.channels = Channels::Searching { _request: request };
		cx.notify();
	}

	/// Adds the query to the recent searches, in place of the draft.
	fn remember_query(&mut self, cx: &mut Context<Self>) {
		let draft = self.draft.take();
		self.preferences.update(cx, |preferences, cx| {
			preferences.update(
				|kept| {
					if let Some(draft) = draft {
						kept.recent_searches.remove(&draft);
					}
					kept.recent_searches.add(&self.query);
				},
				cx,
			);
		});
	}

	/// Adds the query to the recent searches as the draft, unless it was there before this search.
	fn remember_draft(&mut self, cx: &mut Context<Self>) {
		let query = self.query.clone();
		let recent = &self.preferences.read(cx).preferences().recent_searches;
		let is_draft = self.draft.as_ref() == Some(&query) || !recent.contains(&query);
		self.remember_query(cx);
		self.draft = is_draft.then_some(query);
	}

	/// Takes `query` out of the recent searches.
	fn forget_query(&self, query: &str, cx: &mut Context<Self>) {
		self.preferences.update(cx, |preferences, cx| {
			preferences.update(|kept| kept.recent_searches.remove(query), cx);
		});
		cx.notify();
	}

	/// Where what is under the header starts, below the safe area.
	fn content_top(&self, cx: &App) -> FrameLength {
		let scroll = self.categories.read(cx).scroll().read(cx);
		scroll.header_frame().height() + spacing::LG
	}

	fn header(&self, cx: &Context<Self>) -> impl IntoElement {
		let on_back = Rc::clone(&self.callbacks.on_back);
		let back = IconButton::standard("back", "Back", ARROW_BACK.svg().auto_mirrored())
			.on_click(move |_, window, cx| on_back(window, cx));
		let clear = IconButton::standard("clear", "Clear", CLOSE.svg()).on_click(cx.listener(
			|this, _, _, cx| {
				this.input
					.update(cx, |input, cx| input.replace_text("", cx));
				this.search(cx);
			},
		));
		let bar = SearchBar::inline("search", &self.input)
			.flex_1()
			.min_w_0()
			.placeholder("Search channels or categories")
			.leading_icon(SEARCH.svg().size(px(24.)));
		let is_empty = self.input.read(cx).text().is_empty();
		div()
			.flex()
			.items_center()
			.gap(spacing::XS)
			.pl(spacing::XS)
			.pr(spacing::LG)
			.pt(spacing::SM)
			.child(back)
			.child(if is_empty {
				bar
			} else {
				bar.trailing_icon(clear)
			})
	}

	/// What the user searched for before, if anything, to search for it again.
	fn recent_searches(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		let recent = self
			.preferences
			.read(cx)
			.preferences()
			.recent_searches
			.queries();
		if recent.is_empty() {
			return None;
		}
		let scheme = color_scheme(window, cx);
		let clear = cx.listener(|this, _, _, cx| {
			this.preferences.update(cx, |preferences, cx| {
				preferences.update(|kept| kept.recent_searches = SearchHistory::default(), cx);
			});
			cx.notify();
		});
		let rows = recent.iter().map(|query| {
			let query = SharedString::from(query);
			let (searched, removed) = (query.clone(), query.clone());
			let remove = IconButton::standard("remove", format!("Remove {query}"), CLOSE.svg())
				.on_click(cx.listener(move |this, _, _, cx| {
					cx.stop_propagation();
					this.forget_query(&removed, cx);
				}));
			div()
				.id(query.clone())
				.flex()
				.items_center()
				.gap(spacing::LG)
				.min_h(px(64.))
				.pl(spacing::LG)
				.pr(spacing::XS)
				.ripple(scheme.on_surface.alpha(0.1))
				.accessibility(|row| row.role(Role::Button).click_label("Search again"))
				.on_click(cx.listener(move |this, _, _, cx| {
					this.input
						.update(cx, |input, cx| input.replace_text(&searched, cx));
					this.search(cx);
				}))
				.child(TintedIcon::secondary(HISTORY.svg()))
				.child(
					div()
						.flex_1()
						.min_w_0()
						.type_style(Theme::global(cx).typography.title_medium)
						.text_color(scheme.on_surface)
						.truncate()
						.child(query),
				)
				.child(remove)
		});
		let header = div()
			.flex()
			.items_center()
			.child(
				div()
					.flex_1()
					.min_w_0()
					.child(SectionHeader::new("Recent searches")),
			)
			.child(Button::text("clear-recent", "Clear").on_click(clear));
		Some(
			div()
				.id("recent")
				.size_full()
				.overflow_y_scroll()
				.safe_area_padding_at(Sides::TOP)
				.avoid_keyboard()
				.child(
					div()
						.px(spacing::LG)
						.pt_frame(self.content_top(cx))
						.pb(spacing::XXL)
						.child(header)
						.child(SegmentedGroup::new().children(rows)),
				)
				.into_any_element(),
		)
	}

	fn results(&self, cx: &Context<Self>) -> AnyElement {
		let (state, channels) = match &self.channels {
			Channels::Searching { .. } => (LoadState::Loading, Rc::default()),
			Channels::Found(channels) => (LoadState::Loaded, Rc::clone(channels)),
			Channels::Failed(message) => (LoadState::Failed(message.clone()), Rc::default()),
		};
		let this = cx.weak_entity();
		let callbacks = self.callbacks.clone();
		let scroll = self.categories.read(cx).scroll().clone();
		let top = move |_: &mut Window, cx: &mut App| {
			let rows = channels
				.iter()
				.map(|found| ChannelRow::new(found.clone(), callbacks.clone()));
			let content = (!channels.is_empty()).then(|| SegmentedGroup::new().children(rows));
			let body = SectionBody::new(
				state.clone(),
				SegmentedGroup::new().children((0..CHANNEL_SKELETONS).map(|_| channel_skeleton())),
				"No matching channels.",
			);
			let this = this.clone();
			let retry = move |cx: &mut App| {
				// A tap comes from the screen, so it is there.
				let _ = this.update(cx, |this, cx| this.search_channels(Duration::ZERO, cx));
			};
			div()
				.child(header_room(scroll.read(cx), spacing::LG))
				.child(SectionHeader::new("Channels"))
				.child(with_retry(
					body.content(content),
					"retry-channels",
					&state,
					false,
					retry,
				))
				.child(SectionHeader::new("Categories"))
				.into_any_element()
		};
		let callbacks = self.callbacks.clone();
		feed_list(
			&self.categories,
			top,
			|| {
				div()
					.children((0..CATEGORY_SKELETONS).map(|_| category_skeleton()))
					.into_any_element()
			},
			"No matching categories.",
			move |category| {
				CategoryRow::new(category.clone(), callbacks.clone()).into_any_element()
			},
			cx,
		)
		.size_full()
		.into_any_element()
	}
}

impl Render for SearchScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if self.typed.is_none() {
			window.focus(&self.input.read(cx).focus_handle().clone(), cx);
			self.typed = Some(cx.subscribe_in(
				&self.input,
				window,
				|this, _, event, window, cx| match event {
					TextInputEvent::Changed => this.search(cx),
					TextInputEvent::Submit { .. } => {
						this.remember_query(cx);
						window.blur(cx);
					}
					_ => {}
				},
			));
		}
		let header = self.header(cx);
		let content = if self.query.is_empty() {
			self.recent_searches(window, cx)
				.unwrap_or_else(|| hint(self.content_top(cx), window, cx).into_any_element())
		} else {
			self.results(cx)
		};
		screen(
			self.categories.read(cx).scroll(),
			header,
			content,
			window,
			cx,
		)
	}
}

/// What is shown before there is a query, or any recent search, which starts `content_top` below
/// the safe area.
fn hint(content_top: FrameLength, window: &Window, cx: &App) -> Div {
	div().size_full().safe_area_padding_at(Sides::TOP).child(
		div()
			.flex()
			.flex_col()
			.items_center()
			.gap(spacing::LG)
			.pt_frame(content_top + spacing::XXXL)
			.px(spacing::XXL)
			.type_style(Theme::global(cx).typography.body_large)
			.text_center()
			.text_color(color_scheme(window, cx).on_surface_variant)
			.child(TintedIcon::primary(SEARCH.svg()))
			.child("Find channels and categories on Twitch."),
	)
}
