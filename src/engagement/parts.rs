//! What the cards of polls and predictions are made of.

use gpui::android::{Accessibility, AccessibleElement, LiveRegion, RippleElement, Role};
use gpui::components::{Button, ButtonSize, RadioButton, Theme, TypeStyleExt};
use gpui::material_symbols::{CHECK_CIRCLE, EMOJI_EVENTS};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ClickEvent, Div, ElementId, FontWeight, Hsla, ReadGlobal, SharedString, Svg,
	Window, black, div, px, relative, transparent_black,
};

use crate::ui::{color_scheme, radius, spacing};

pub(super) type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A choice of a poll or an outcome of a prediction, over a bar that shows how many are for it.
#[derive(IntoElement)]
pub(super) struct OptionRow {
	pub id: ElementId,
	pub title: SharedString,
	pub percent: u8,
	/// How many are for it, in words.
	pub detail: SharedString,
	pub color: Hsla,
	/// Its number among the outcomes of a prediction, on a badge in its color.
	pub number: Option<usize>,
	/// Whether the user voted for it or spent points on it.
	pub is_own: bool,
	pub has_won: bool,
	/// Whether it is what the user is about to vote for or to spend points on.
	pub is_selected: bool,
	/// Is `None` if the user cannot choose it.
	pub on_click: Option<ClickHandler>,
}

impl RenderOnce for OptionRow {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let Self {
			id,
			title,
			color,
			is_selected,
			..
		} = self;
		let percent = format!("{}%", self.percent);
		let can_choose = self.on_click.is_some();
		let detail = if self.is_own {
			format!("{} · Your choice", self.detail).into()
		} else {
			self.detail
		};
		let mark = if self.has_won {
			let trophy = EMOJI_EVENTS.svg();
			Some(marked(trophy, scheme.primary.into()))
		} else if self.is_own {
			Some(marked(CHECK_CIRCLE.svg(), scheme.primary.into()))
		} else {
			can_choose
				.then(|| RadioButton::new("choice", title.clone(), is_selected).into_any_element())
		};
		let badge = self.number.map(|number| badge(number, color, cx));
		let result = if self.has_won { ", the winner" } else { "" };
		let state = format!("{percent}, {detail}{result}");
		let bar = div()
			.absolute()
			.top_0()
			.bottom_0()
			.left_0()
			.w(relative(f32::from(self.percent) / 100.))
			.bg(color.alpha(0.24));
		let content = div()
			.flex()
			.items_center()
			.gap(spacing::SM)
			.min_h(px(48.))
			.px(spacing::MD)
			.py(spacing::XS)
			.children(badge)
			.children(mark)
			.child(
				div()
					.flex_1()
					.min_w_0()
					.child(
						div()
							.type_style(typography.body_medium)
							.child(title.clone()),
					)
					.child(
						div()
							.type_style(typography.body_small)
							.text_color(scheme.on_surface_variant)
							.child(detail),
					),
			)
			.child(
				div()
					.flex_none()
					.type_style(typography.title_small)
					.font_weight(FontWeight::EXTRA_BOLD)
					.child(percent),
			);
		div()
			.id(id)
			.relative()
			.w_full()
			.overflow_hidden()
			.rounded(radius::SM)
			.bg(scheme.surface_container_high)
			.border_2()
			.border_color(if is_selected {
				color
			} else {
				transparent_black()
			})
			.accessibility(|row| {
				let row = row.label(title).state_description(state);
				if can_choose {
					row.role(Role::RadioButton).selected(is_selected)
				} else {
					row
				}
			})
			.child(bar)
			.child(content)
			.when_some(self.on_click, |row, on_click| {
				row.ripple(Hsla::from(scheme.on_surface).alpha(0.1))
					.on_click(on_click)
			})
	}
}

/// The `number` of an outcome of a prediction, in its `color`, which is a light one.
fn badge(number: usize, color: Hsla, cx: &App) -> Div {
	div()
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.size(px(24.))
		.rounded(radius::PILL)
		.bg(color)
		.type_style(Theme::global(cx).typography.label_medium)
		.font_weight(FontWeight::BOLD)
		.text_color(black())
		.accessibility(Accessibility::hidden)
		.child(number.to_string())
}

fn marked(icon: Svg, color: Hsla) -> AnyElement {
	div()
		.flex_none()
		.accessibility(Accessibility::hidden)
		.child(icon.size(px(20.)).text_color(color))
		.into_any_element()
}

/// Why something that the user did failed, which a screen reader says at once.
#[derive(IntoElement)]
pub(super) struct ErrorText(pub SharedString);

impl RenderOnce for ErrorText {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		div()
			.type_style(Theme::global(cx).typography.body_small)
			.text_color(color_scheme(window, cx).error)
			.accessibility(|error| error.live_region(LiveRegion::Polite))
			.child(self.0)
	}
}

/// A text that says less than those around it.
#[derive(IntoElement)]
pub(super) struct Note(pub SharedString);

impl RenderOnce for Note {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		div()
			.type_style(Theme::global(cx).typography.body_small)
			.text_color(color_scheme(window, cx).on_surface_variant)
			.child(self.0)
	}
}

/// The button at the end of a card, which is disabled without `on_click`.
pub(super) fn action(
	id: &'static str, label: impl Into<SharedString>, on_click: Option<ClickHandler>,
) -> Button {
	let button = Button::filled(id, label)
		.button_size(ButtonSize::Small)
		.disabled(on_click.is_none());
	match on_click {
		Some(on_click) => button.on_click(on_click),
		None => button,
	}
}
