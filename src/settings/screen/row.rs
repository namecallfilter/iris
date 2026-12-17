use std::rc::Rc;

use gpui::components::{ConnectedButtonGroup, Switch, Theme, ToggleButton, TypeStyleExt};
use gpui::material_symbols::{EXPAND_LESS, EXPAND_MORE, Symbol};
use gpui::native::{AccessibleElement, RippleElement, Role};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ClickEvent, FontWeight, Hsla, ReadGlobal, SharedString, Window, div, px,
};

use crate::ui::{color_scheme, is_dark, radius, spacing};

const DISABLED_OPACITY: f32 = 0.38;

/// A card of rows, with a line between each two.
#[derive(Default, IntoElement)]
pub(super) struct Group {
	rows: Vec<AnyElement>,
}

impl ParentElement for Group {
	fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
		self.rows.extend(elements);
	}
}

impl RenderOnce for Group {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let opacity = if is_dark(window, cx) { 0.14 } else { 0.42 };
		let outline = scheme.outline_variant.alpha(opacity);
		div()
			.flex()
			.flex_col()
			.overflow_hidden()
			.rounded(radius::LG)
			.border_1()
			.border_color(outline)
			.bg(scheme.surface)
			.children(self.rows.into_iter().enumerate().map(|(index, row)| {
				div()
					.when(index > 0, |row| row.border_t_1().border_color(outline))
					.child(row)
			}))
	}
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What a click on a row does, which the row's end shows.
enum Action {
	Press,
	Toggle { checked: bool },
	Unfold { unfolded: bool },
}

/// A row of a [`Group`], whose title tells it apart from the others.
#[derive(IntoElement)]
pub(super) struct Row {
	title: SharedString,
	subtitle: Option<SharedString>,
	icon: Option<Symbol>,
	trailing: Option<AnyElement>,
	below: Option<AnyElement>,
	disabled: bool,
	action: Option<(Action, ClickHandler)>,
}

impl Row {
	pub fn new(title: impl Into<SharedString>) -> Self {
		Self {
			title: title.into(),
			subtitle: None,
			icon: None,
			trailing: None,
			below: None,
			disabled: false,
			action: None,
		}
	}

	pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
		self.subtitle = Some(subtitle.into());
		self
	}

	pub fn icon(mut self, icon: Symbol) -> Self {
		self.icon = Some(icon);
		self
	}

	/// Puts `trailing` at the end of the row.
	pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
		self.trailing = Some(trailing.into_any_element());
		self
	}

	/// Puts `below` under the title, as wide as the row.
	pub fn below(mut self, below: impl IntoElement) -> Self {
		self.below = Some(below.into_any_element());
		self
	}

	pub fn disabled(mut self, disabled: bool) -> Self {
		self.disabled = disabled;
		self
	}

	pub fn on_click(
		mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	) -> Self {
		self.action = Some((Action::Press, Box::new(handler)));
		self
	}

	/// Ends the row in a switch, which a click anywhere on the row turns.
	pub fn toggle(mut self, checked: bool, on_change: impl Fn(bool, &mut App) + 'static) -> Self {
		self.action = Some((
			Action::Toggle { checked },
			Box::new(move |_, _, cx| on_change(!checked, cx)),
		));
		self
	}

	/// Has a click on the row call `on_click` to unfold the rows after it, or to fold them again.
	pub fn unfolds(
		mut self, unfolded: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	) -> Self {
		self.action = Some((Action::Unfold { unfolded }, Box::new(on_click)));
		self
	}
}

impl RenderOnce for Row {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let opacity = if self.disabled { DISABLED_OPACITY } else { 1. };
		let on_surface = Hsla::from(scheme.on_surface);
		let primary = Hsla::from(scheme.primary);
		let faint = on_surface.alpha(0.58 * opacity);
		let icon = self.icon.map(|icon| {
			div()
				.flex()
				.flex_none()
				.items_center()
				.justify_center()
				.size(px(36.))
				.rounded(px(12.))
				.bg(primary.alpha(0.16))
				.child(icon.svg().size(px(20.)).text_color(primary.alpha(0.9)))
		});
		let shown = self.action.as_ref().and_then(|(action, _)| match action {
			Action::Press => None,
			Action::Toggle { checked } => Some(
				Switch::new("switch", self.title.clone(), *checked)
					.disabled(self.disabled)
					.into_any_element(),
			),
			Action::Unfold { unfolded } => {
				let symbol = if *unfolded { EXPAND_LESS } else { EXPAND_MORE };
				Some(
					symbol
						.svg()
						.size(px(24.))
						.text_color(faint)
						.into_any_element(),
				)
			}
		});
		let text = div()
			.flex()
			.flex_col()
			.flex_1()
			.min_w_0()
			.child(
				div()
					.type_style(typography.title_medium)
					.font_weight(FontWeight::EXTRA_BOLD)
					.text_color(on_surface.alpha(opacity))
					.child(self.title.clone()),
			)
			.children(self.subtitle.map(|subtitle| {
				div()
					.type_style(typography.body_medium)
					.text_color(faint)
					.child(subtitle)
			}));
		div()
			.id(self.title)
			.flex()
			.flex_col()
			.px(spacing::LG)
			.py(spacing::MD)
			.accessibility(|row| match &self.action {
				None => row,
				Some((action, _)) => {
					let row = row.disabled(self.disabled);
					match action {
						Action::Press => row.role(Role::Button),
						Action::Toggle { checked } => row.role(Role::Switch).checked(*checked),
						Action::Unfold { unfolded } => row.role(Role::Button).expanded(*unfolded),
					}
				}
			})
			.when_some(
				self.action.filter(|_| !self.disabled),
				|row, (_, on_click)| row.ripple(on_surface.alpha(0.1)).on_click(on_click),
			)
			.child(
				div()
					.flex()
					.items_center()
					.gap(spacing::MD)
					.min_h(px(36.))
					.children(icon)
					.child(text)
					.children(self.trailing.or(shown).map(|trailing| {
						div()
							.flex_none()
							.type_style(typography.body_medium)
							.text_color(faint)
							.child(trailing)
					})),
			)
			.children(self.below)
	}
}

/// A button for each of `options`, beside each other, of which `chosen` is checked.
pub(super) fn choices<T: Copy + PartialEq + 'static>(
	options: impl IntoIterator<Item = (&'static str, T)>, chosen: T, disabled: bool,
	on_choose: impl Fn(T, &mut App) + 'static,
) -> ConnectedButtonGroup {
	let on_choose = Rc::new(on_choose);
	let buttons = options.into_iter().map(|(label, option)| {
		let on_choose = Rc::clone(&on_choose);
		ToggleButton::tonal(label, label, option == chosen)
			.disabled(disabled)
			.on_change(move |_, _, cx| on_choose(option, cx))
			// A share of the row as wide as each other's would break a long label up at large text.
			.flex_grow(1.)
	});
	ConnectedButtonGroup::new().buttons(buttons)
}
