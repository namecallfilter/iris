use std::fmt;
use std::rc::Rc;

use gpui::android::{AccessibleElement, RippleElement, Role, TextInputEvent, TextInputState};
use gpui::components::{
	Button, IconButton, ModalBottomSheet, SearchBar, SheetState, Theme, TypeStyleExt,
};
use gpui::material_symbols::{CLOSE, REFRESH, SEARCH};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Div, Entity, FontWeight, ListAlignment, ListState, Pixels, ReadGlobal,
	SharedString, Subscription, Task, Window, div, list, px,
};

use super::{Handler, LoginHandler};
use crate::api::{ApiError, ChatterList, Chatters, TwitchClient};
use crate::ui::{
	EmptyMessage, ErrorBanner, LoadState, SegmentedItem, color_scheme, loading_row, spacing,
	typography,
};

/// How much of the window's height the sheet takes, whether or not its list fills it.
const HEIGHT: f32 = 0.8;
const CHATTER_HEIGHT: Pixels = px(52.);

/// A sheet that lists who is in the chat of a channel, grouped by what they are there.
///
/// It is shown as long as it is rendered, and shows one channel. Another channel has another sheet.
pub struct ChattersSheet {
	client: TwitchClient,
	channel_login: String,
	state: LoadState,
	/// Who was there at the last load, which stays while it loads again or if that fails.
	chatters: Option<ChatterList>,
	request: Task<()>,
	search: Entity<TextInputState>,
	rows: Vec<Row>,
	list: ListState,
	sheet: Entity<SheetState>,
	on_close: Handler,
	on_open_user: LoginHandler,
	_typed: Subscription,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
	Group {
		title: &'static str,
		count: usize,
	},
	/// The chatter `login`, `index` places from the top of a group of `count`.
	Chatter {
		login: SharedString,
		index: usize,
		count: usize,
	},
}

impl fmt::Debug for ChattersSheet {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("ChattersSheet").finish_non_exhaustive()
	}
}

impl ChattersSheet {
	/// The sheet of the channel whose login is `channel_login`, which starts to load.
	pub fn new(
		client: TwitchClient, channel_login: impl Into<String>, cx: &mut Context<Self>,
	) -> Self {
		let search = cx.new(TextInputState::new);
		let mut this = Self {
			client,
			channel_login: channel_login.into(),
			state: LoadState::Loading,
			chatters: None,
			request: Task::ready(()),
			rows: Vec::new(),
			list: ListState::new(0, ListAlignment::Top, px(0.)),
			sheet: cx.new(|cx| SheetState::new(cx).skip_partially_expanded()),
			on_close: Rc::new(|_, _| {}),
			on_open_user: Rc::new(|_, _, _| {}),
			_typed: cx.subscribe(&search, |this, _, event, cx| {
				if matches!(event, TextInputEvent::Changed) {
					this.update_rows(cx);
				}
			}),
			search,
		};
		this.load(cx);
		this
	}

	/// Called to stop showing the sheet, once the user has dismissed it.
	#[must_use]
	pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
		self.on_close = Rc::new(handler);
		self
	}

	/// Called with the login of a chatter to show their [`ChatUserCard`](super::ChatUserCard).
	#[must_use]
	pub fn on_open_user(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
		self.on_open_user = Rc::new(handler);
		self
	}

	fn load(&mut self, cx: &mut Context<Self>) {
		let client = self.client.clone();
		let login = self.channel_login.clone();
		self.state = LoadState::Loading;
		self.request = cx.spawn(async move |this, cx| {
			let loaded = client.send(Chatters { login }).await;
			// The request is aborted when the sheet goes, so the sheet is there.
			let _ = this.update(cx, |this, cx| this.loaded(loaded, cx));
		});
		cx.notify();
	}

	fn loaded(&mut self, loaded: Result<ChatterList, ApiError>, cx: &mut Context<Self>) {
		match loaded {
			Ok(chatters) => {
				self.state = LoadState::Loaded;
				self.chatters = Some(chatters);
				self.update_rows(cx);
			}
			Err(error) => {
				log::warn!("loading the chatters failed: {error}");
				self.state = LoadState::Failed("Couldn't load the chatters.".into());
				cx.notify();
			}
		}
	}

	fn update_rows(&mut self, cx: &mut Context<Self>) {
		let query = self.search.read(cx).text().trim().to_lowercase();
		self.rows = self
			.chatters
			.as_ref()
			.map_or_else(Vec::new, |chatters| rows(chatters, &query));
		self.list.reset(self.rows.len());
		cx.notify();
	}

	fn header(&self, window: &Window, cx: &Context<Self>) -> Div {
		let scheme = color_scheme(window, cx);
		let chatters = self.chatters.as_ref();
		let title = chatters.map_or_else(
			|| "Chatters".to_owned(),
			|chatters| format!("Chatters · {}", chatters.count),
		);
		let listed = chatters.map(|chatters| groups(chatters).map(|(_, logins)| logins.len()));
		let listed: usize = listed.into_iter().flatten().sum();
		let is_partial = chatters
			.is_some_and(|chatters| u64::try_from(listed).expect("a length fits") < chatters.count);
		let refresh = IconButton::standard("refresh", "Refresh", REFRESH.svg())
			.disabled(self.state == LoadState::Loading)
			.on_click(cx.listener(|this, _, _, cx| this.load(cx)));
		div()
			.flex()
			.items_center()
			.child(
				div()
					.flex_1()
					.min_w_0()
					.child(
						div()
							.type_style(Theme::global(cx).typography.title_large)
							.font_weight(FontWeight::EXTRA_BOLD)
							.text_color(scheme.on_surface)
							.truncate()
							.accessibility(|title| title.role(Role::Heading))
							.child(title),
					)
					.children(is_partial.then(|| {
						div()
							.type_style(typography::CARD_DETAIL)
							.text_color(scheme.on_surface_variant)
							.child(format!("Twitch lists only {listed} of them."))
					})),
			)
			.child(refresh)
	}

	fn search_bar(&self, window: &Window, cx: &Context<Self>) -> SearchBar {
		let bar = SearchBar::docked("search-chatters", &self.search, false, |_, _, _| {})
			.w_full()
			.placeholder("Search chatters")
			.leading_icon(
				SEARCH
					.svg()
					.size(px(24.))
					.text_color(color_scheme(window, cx).on_surface),
			);
		if self.search.read(cx).text().is_empty() {
			return bar;
		}
		let clear = cx.listener(|this, _, _, cx| {
			this.search
				.update(cx, |search, cx| search.replace_text("", cx));
			this.update_rows(cx);
		});
		bar.trailing_icon(IconButton::standard("clear", "Clear", CLOSE.svg()).on_click(clear))
	}

	fn failure(&self, cx: &Context<Self>) -> Option<Div> {
		let LoadState::Failed(message) = &self.state else {
			return None;
		};
		let retry = cx.listener(|this, _, _, cx| this.load(cx));
		Some(
			div()
				.flex()
				.flex_col()
				.items_center()
				.gap(spacing::SM)
				.child(ErrorBanner::new(message.clone()))
				.child(
					Button::tonal("retry", "Try again")
						.icon(REFRESH.svg())
						.on_click(retry),
				),
		)
	}

	fn chatters(&self, cx: &Context<Self>) -> AnyElement {
		if !self.rows.is_empty() {
			let rows = cx.processor(|this, row, window, cx| this.row(row, window, cx));
			return list(self.list.clone(), rows).size_full().into_any_element();
		}
		if self.chatters.is_some() {
			return EmptyMessage::new("No chatters found.").into_any_element();
		}
		let spinner = (self.state == LoadState::Loading).then(|| loading_row("loading", "Loading"));
		div().children(spinner).into_any_element()
	}

	fn row(&self, row: usize, window: &Window, cx: &App) -> AnyElement {
		match &self.rows[row] {
			Row::Group { title, count } => div()
				.pt(spacing::LG)
				.pb(spacing::SM)
				.px(spacing::XS)
				.type_style(typography::STATUS)
				.text_color(color_scheme(window, cx).primary)
				.accessibility(|title| title.role(Role::Heading))
				.child(format!("{title} · {count}"))
				.into_any_element(),
			Row::Chatter {
				login,
				index,
				count,
			} => {
				let open = Rc::clone(&self.on_open_user);
				let user = login.clone();
				let scheme = color_scheme(window, cx);
				let chatter = div()
					.id(("chatter", row))
					.w_full()
					.flex()
					.items_center()
					.h(CHATTER_HEIGHT)
					.px(spacing::LG)
					.bg(scheme.surface_container_high)
					.ripple(scheme.on_surface.alpha(0.1))
					.accessibility(|chatter| chatter.role(Role::Button))
					.type_style(Theme::global(cx).typography.body_large)
					.text_color(scheme.on_surface)
					.on_click(move |_, window, cx| open(&user, window, cx))
					.child(login.clone());
				SegmentedItem::new(*index, *count)
					.child(chatter)
					.into_any_element()
			}
		}
	}
}

impl Render for ChattersSheet {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let on_close = Rc::clone(&self.on_close);
		ModalBottomSheet::new(&self.sheet, move |_, window, cx| on_close(window, cx))
			.pane_title("Chatters")
			.child(
				div()
					.flex()
					.flex_col()
					.gap(spacing::SM)
					.h(window.viewport_size().height * HEIGHT)
					.min_h_0()
					.px(spacing::LG)
					.child(self.header(window, cx))
					.child(self.search_bar(window, cx))
					.children(self.failure(cx))
					.child(
						div()
							.id("chatters")
							.flex_1()
							.min_h_0()
							.child(self.chatters(cx)),
					),
			)
	}
}

/// The groups of `chatters` with the logins in them, in the order in which they are shown.
fn groups(chatters: &ChatterList) -> [(&'static str, &[String]); 6] {
	[
		("Broadcaster", &chatters.broadcasters),
		("Moderators", &chatters.moderators),
		("VIPs", &chatters.vips),
		("Staff", &chatters.staff),
		("Chatbots", &chatters.chatbots),
		("Viewers", &chatters.viewers),
	]
}

/// The chatters whose login has `query`, which is in lowercase, under the titles of their groups.
fn rows(chatters: &ChatterList, query: &str) -> Vec<Row> {
	let mut rows = Vec::new();
	for (title, logins) in groups(chatters) {
		let found: Vec<&String> = logins
			.iter()
			.filter(|login| login.to_lowercase().contains(query))
			.collect();
		let count = found.len();
		if count > 0 {
			rows.push(Row::Group { title, count });
		}
		rows.extend(
			found
				.into_iter()
				.enumerate()
				.map(|(index, login)| Row::Chatter {
					login: login.into(),
					index,
					count,
				}),
		);
	}
	rows
}
