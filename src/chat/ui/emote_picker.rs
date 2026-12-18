use std::ops::Range;

use gpui::android::{AccessibleElement, ListElement, Role};
use gpui::components::{
	Button, ButtonSize, ConnectedButtonGroup, LinearProgressIndicator, ToggleButton, ToggleRole,
	TypeStyleExt,
};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Entity, EventEmitter, ObjectFit, SharedString, SharedUri, Subscription,
	Window, div, img, px, uniform_list,
};

use super::super::assets::{ChatAssets, ChatEmote, EmoteCategory};
use crate::ui::{EmptyMessage, LoadState, color_scheme, is_dark, radius, spacing, typography};

const COLUMNS: u16 = 5;
const EMOTE_SIZE: f32 = 40.;
const MAX_RECENT: usize = 40;

/// Lets the user pick emotes, which it emits as [`EmotePicked`].
pub struct EmotePicker {
	assets: Entity<ChatAssets>,
	page: Page,
	/// What the user picked, the latest first. What they pick again stays where it is, for they may
	/// tap it several times in a row.
	recent: Vec<ChatEmote>,
	_assets: Subscription,
}

/// The user picked the emote that this token stands for.
pub struct EmotePicked(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
	Recent,
	Category(EmoteCategory),
}

const PAGES: [(Page, &str); 7] = [
	(Page::Recent, "Recent"),
	(Page::Category(EmoteCategory::Channel), "Channel"),
	(Page::Category(EmoteCategory::Global), "Global"),
	(Page::Category(EmoteCategory::Unlocked), "Unlocked"),
	(Page::Category(EmoteCategory::SevenTv), "7TV"),
	(Page::Category(EmoteCategory::Bttv), "BTTV"),
	(Page::Category(EmoteCategory::Ffz), "FFZ"),
];

impl EventEmitter<EmotePicked> for EmotePicker {}

impl EmotePicker {
	pub fn new(assets: Entity<ChatAssets>, cx: &mut Context<Self>) -> Self {
		Self {
			_assets: cx.observe(&assets, |_, _, cx| cx.notify()),
			assets,
			page: Page::Category(EmoteCategory::Channel),
			recent: Vec::new(),
		}
	}

	/// Loads what there is to pick from, as far as it isn't there.
	pub fn load(&mut self, cx: &mut Context<Self>) {
		self.assets.update(cx, |assets, cx| {
			assets.load(EmoteCategory::Channel, cx);
			assets.load(EmoteCategory::Unlocked, cx);
		});
	}

	fn pick(&mut self, emote: &ChatEmote, cx: &mut Context<Self>) {
		if !self.recent.contains(emote) {
			self.recent.insert(0, emote.clone());
			self.recent.truncate(MAX_RECENT);
			cx.notify();
		}
		cx.emit(EmotePicked(emote.token.clone()));
	}

	/// The emotes of the page that is shown.
	fn emotes<'a>(&'a self, cx: &'a App) -> Vec<&'a ChatEmote> {
		let assets = self.assets.read(cx);
		match self.shown_page(cx) {
			Page::Recent => {
				let preferences = assets.preferences(cx);
				let recent = self.recent.iter();
				recent
					.filter(|emote| emote.provider.shows_emotes(&preferences))
					.collect()
			}
			Page::Category(category) => assets.emotes(category).iter().collect(),
		}
	}

	/// Whether the user wants to see the emotes of `page`.
	fn shows(&self, page: Page, cx: &App) -> bool {
		match page {
			Page::Recent => true,
			Page::Category(category) => {
				let preferences = self.assets.read(cx).preferences(cx);
				category.provider().shows_emotes(&preferences)
			}
		}
	}

	/// The page that the user chose, unless they turned its emotes off since.
	fn shown_page(&self, cx: &App) -> Page {
		if self.shows(self.page, cx) {
			self.page
		} else {
			Page::Recent
		}
	}

	fn cell(index: usize, emote: &ChatEmote, window: &Window, cx: &Context<Self>) -> AnyElement {
		let emote = emote.clone();
		let token = SharedString::from(&emote.token);
		let image = SharedUri::from(emote.url(is_dark(window, cx)));
		let scheme = color_scheme(window, cx);
		div()
			.id(("emote", index))
			.w_full()
			.accessibility(|cell| cell.role(Role::Button).label(token.clone()))
			.flex()
			.flex_col()
			.items_center()
			.gap(spacing::XS)
			.p(spacing::XS)
			.rounded(radius::SM)
			.active(|cell| cell.bg(scheme.surface_container_highest))
			.child(
				img(image)
					.size(px(EMOTE_SIZE))
					.object_fit(ObjectFit::Contain),
			)
			.child(
				div()
					.w_full()
					.truncate()
					.text_center()
					.type_style(typography::BADGE)
					.text_color(scheme.on_surface_variant)
					.child(token),
			)
			.on_click(cx.listener(move |picker, _, _, cx| picker.pick(&emote, cx)))
			.into_any_element()
	}

	/// What is shown in the place of emotes if there are none.
	fn empty_page(&self, cx: &Context<Self>) -> Option<AnyElement> {
		let message = match self.shown_page(cx) {
			Page::Recent => EmptyMessage::new("Emotes you use will appear here."),
			Page::Category(category) => match self.assets.read(cx).emotes(category).state {
				LoadState::Loading => return None,
				LoadState::Loaded => EmptyMessage::new("There are no emotes here."),
				LoadState::Failed(message) => {
					let retry = Button::text("retry-emotes", "Retry").on_click(cx.listener(
						move |picker, _, _, cx| {
							picker
								.assets
								.update(cx, |assets, cx| assets.load(category, cx));
						},
					));
					let page = div().flex().flex_col().items_center();
					return Some(
						page.child(EmptyMessage::new(message))
							.child(retry)
							.into_any_element(),
					);
				}
			},
		};
		Some(message.into_any_element())
	}

	fn is_loading(&self, cx: &Context<Self>) -> bool {
		match self.shown_page(cx) {
			Page::Recent => false,
			Page::Category(category) => {
				self.assets.read(cx).emotes(category).state == LoadState::Loading
			}
		}
	}
}

impl Render for EmotePicker {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let shown = self.shown_page(cx);
		let selected = PAGES.iter().position(|(page, _)| *page == shown);
		let selected = selected.expect("every page is in the row of tabs");
		let pages = PAGES.into_iter().filter(|(page, _)| self.shows(*page, cx));
		let pages: Vec<_> = pages
			.map(|(page, name)| {
				ToggleButton::tonal(name, name, page == shown)
					.button_size(ButtonSize::ExtraSmall)
					.on_change(cx.listener(move |picker, _: &bool, _, cx| {
						picker.page = page;
						cx.notify();
					}))
			})
			.collect();
		let count = self.emotes(cx).len();
		let content = if count == 0 {
			self.empty_page(cx)
		} else {
			let cells = cx.processor(|picker: &mut Self, range: Range<usize>, window, cx| {
				let emotes = picker.emotes(cx);
				let cells = range.filter_map(|index| Some((index, *emotes.get(index)?)));
				cells
					.map(|(index, emote)| Self::cell(index, emote, window, cx))
					.collect()
			});
			let grid = uniform_list(("emotes", selected), count, cells);
			Some(grid.lanes(COLUMNS).size_full().into_any_element())
		};
		div()
			.flex()
			.flex_col()
			.size_full()
			.bg(scheme.surface_container_low)
			.child(
				div()
					.id("emote-pages")
					.overflow_x_scroll()
					.px(spacing::MD)
					.py(spacing::SM)
					.child(
						ConnectedButtonGroup::new()
							.role(ToggleRole::Tab)
							.buttons(pages),
					),
			)
			.when(self.is_loading(cx), |picker| {
				picker.child(
					LinearProgressIndicator::indeterminate("loading-emotes", "Loading emotes")
						.w_full(),
				)
			})
			.child(div().flex_1().min_h(px(0.)).children(content))
	}
}
