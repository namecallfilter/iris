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

/// Lets the user pick emotes, which it emits as [`EmotePicked`].
pub struct EmotePicker {
	assets: Entity<ChatAssets>,
	/// The page that the user chose.
	chosen: Page,
	/// The page that is shown, which is the chosen one unless there is nothing to show on it, or
	/// `None` if there is nothing to show on any.
	shown: Option<Page>,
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
		let mut picker = Self {
			_assets: cx.observe(&assets, |picker, _, cx| picker.refresh(cx)),
			assets,
			chosen: Page::Category(EmoteCategory::Channel),
			shown: None,
		};
		picker.refresh(cx);
		picker
	}

	/// Shows the page that the user chose. While there is nothing to show on it, shows the first
	/// other one and stays there, also when one before it gets its first emotes.
	fn refresh(&mut self, cx: &mut Context<Self>) {
		let pages = [Some(self.chosen), self.shown].into_iter().flatten();
		let mut pages = pages.chain(PAGES.map(|(page, _)| page));
		self.shown = pages.find(|&page| self.shows(page, cx));
		cx.notify();
	}

	/// Loads what there is to pick from, as far as it isn't there.
	pub fn load(&mut self, cx: &mut Context<Self>) {
		self.assets.update(cx, |assets, cx| {
			assets.load(EmoteCategory::Channel, cx);
			assets.load(EmoteCategory::Unlocked, cx);
		});
	}

	fn pick(&self, token: &str, cx: &mut Context<Self>) {
		// What the user picks from the recent ones stays where it is until it is sent, for they may
		// tap it several times in a row.
		if self.shown != Some(Page::Recent) {
			self.assets
				.update(cx, |assets, cx| assets.remember_used([token], cx));
		}
		cx.emit(EmotePicked(token.to_owned()));
	}

	/// The emotes of the page that is shown.
	fn emotes<'a>(&'a self, cx: &'a App) -> Vec<&'a ChatEmote> {
		let assets = self.assets.read(cx);
		match self.shown {
			None => Vec::new(),
			Some(Page::Recent) => assets.recent_emotes(cx),
			Some(Page::Category(category)) => assets.emotes(category).iter().collect(),
		}
	}

	/// Whether `page` has emotes that the user wants to see, or may once it has loaded.
	fn shows(&self, page: Page, cx: &App) -> bool {
		let assets = self.assets.read(cx);
		match page {
			Page::Recent => !assets.recent_emotes(cx).is_empty(),
			Page::Category(category) => {
				let emotes = assets.emotes(category);
				category.provider().shows_emotes(&assets.preferences(cx))
					&& (emotes.state != LoadState::Loaded || emotes.iter().next().is_some())
			}
		}
	}

	fn cell(index: usize, emote: &ChatEmote, window: &Window, cx: &Context<Self>) -> AnyElement {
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
					.child(token.clone()),
			)
			.on_click(cx.listener(move |picker, _, _, cx| picker.pick(&token, cx)))
			.into_any_element()
	}

	/// What is shown in the place of emotes if there are none.
	fn empty_page(&self, cx: &Context<Self>) -> Option<AnyElement> {
		match self.shown {
			None => Some(EmptyMessage::new("There are no emotes here.").into_any_element()),
			Some(Page::Category(category)) => {
				let LoadState::Failed(message) = self.assets.read(cx).emotes(category).state else {
					return None;
				};
				let retry = Button::text("retry-emotes", "Retry").on_click(cx.listener(
					move |picker, _, _, cx| {
						picker
							.assets
							.update(cx, |assets, cx| assets.load(category, cx));
					},
				));
				let page = div().flex().flex_col().items_center();
				let page = page.child(EmptyMessage::new(message)).child(retry);
				Some(page.into_any_element())
			}
			Some(Page::Recent) => None,
		}
	}

	fn is_loading(&self, cx: &Context<Self>) -> bool {
		let Some(Page::Category(category)) = self.shown else {
			return false;
		};
		self.assets.read(cx).emotes(category).state == LoadState::Loading
	}
}

impl Render for EmotePicker {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let shown = PAGES.iter().position(|(page, _)| self.shown == Some(*page));
		let pages = PAGES.into_iter().filter(|(page, _)| self.shows(*page, cx));
		let pages: Vec<_> = pages
			.map(|(page, name)| {
				ToggleButton::tonal(name, name, self.shown == Some(page))
					.button_size(ButtonSize::ExtraSmall)
					.on_change(cx.listener(move |picker, _: &bool, _, cx| {
						picker.chosen = page;
						picker.refresh(cx);
					}))
			})
			.collect();
		let count = self.emotes(cx).len();
		let content = match shown {
			Some(shown) if count > 0 => {
				let cells = cx.processor(|picker: &mut Self, range: Range<usize>, window, cx| {
					let emotes = picker.emotes(cx);
					let cells = range.filter_map(|index| Some((index, *emotes.get(index)?)));
					cells
						.map(|(index, emote)| Self::cell(index, emote, window, cx))
						.collect()
				});
				let grid = uniform_list(("emotes", shown), count, cells);
				Some(grid.lanes(COLUMNS).size_full().into_any_element())
			}
			_ => self.empty_page(cx),
		};
		let tabs = shown.is_some().then(|| {
			div()
				.id("emote-pages")
				.flex()
				.overflow_x_scroll()
				.px(spacing::MD)
				.py(spacing::SM)
				.child(
					ConnectedButtonGroup::new()
						.role(ToggleRole::Tab)
						.flex_none()
						.buttons(pages),
				)
		});
		div()
			.flex()
			.flex_col()
			.size_full()
			.bg(scheme.surface_container_low)
			.children(tabs)
			.when(self.is_loading(cx), |picker| {
				picker.child(
					LinearProgressIndicator::indeterminate("loading-emotes", "Loading emotes")
						.w_full(),
				)
			})
			.child(div().flex_1().min_h(px(0.)).children(content))
	}
}
