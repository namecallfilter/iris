//! What the cards of polls and predictions are made of.

use gpui::android::{Accessibility, AccessibleElement, LiveRegion, RippleElement, Role, WindowExt};
use gpui::components::{Button, ButtonSize, RadioButton, Theme, TypeStyleExt};
use gpui::material_symbols::{CHECK_CIRCLE, EMOJI_EVENTS};
use gpui::prelude::*;
use gpui::{
	App, ClickEvent, Div, ElementId, FontWeight, HighlightStyle, Hsla, Pixels, ReadGlobal,
	SharedString, StyledText, Window, black, div, px, relative,
};

use crate::ui::{color_scheme, grouped, radius, spacing};

pub(super) type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The least room for the title of a choice beside how many are for it, at a font scale of 1.
const LEAST_TITLE: f32 = 64.;

/// What tells contenders apart: Twitch's blue and pink, then colors that stay apart from those
/// beside them for those who do not see all colors.
pub(super) const COLORS: [u32; 10] = [
	0x55_afff, 0xe4_6bd4, 0x7f_a800, 0x7a_6cf0, 0x00_b894, 0xb0_4fc0, 0xf2_a600, 0x33_8ced,
	0xe7_6624, 0x98_87ef,
];

/// A choice of a poll or an outcome of a prediction, and how it stands.
#[derive(Clone)]
pub(super) struct Contender {
	pub title: SharedString,
	/// How many votes or points are for it, and what part that is of all.
	pub amount: u64,
	pub percent: u8,
	/// What tells it from the others, apart from its title.
	pub color: Hsla,
	/// Its number among the outcomes of a prediction.
	pub number: Option<usize>,
	/// Whether the user voted for it or spent points on it.
	pub is_own: bool,
	pub has_won: bool,
}

impl Contender {
	/// Its number on a badge in its color, which is a light one.
	pub fn badge(&self, window: &Window, cx: &App) -> Option<Div> {
		let side = px(20. * window.font_scale());
		let badge = |number: usize| {
			div()
				.flex_none()
				.flex()
				.items_center()
				.justify_center()
				.min_w(side)
				.h(side)
				.rounded(radius::PILL)
				.bg(self.color)
				.type_style(Theme::global(cx).typography.label_medium)
				.font_weight(FontWeight::BOLD)
				.text_color(black())
				.child(number.to_string())
		};
		self.number.map(badge)
	}

	/// What marks it as the winner, or as the one that the user is for.
	pub fn mark(&self, window: &Window, cx: &App) -> Option<impl IntoElement + use<>> {
		let icon = if self.has_won {
			EMOJI_EVENTS
		} else if self.is_own {
			CHECK_CIRCLE
		} else {
			return None;
		};
		let color = color_scheme(window, cx).primary;
		Some(icon.svg().flex_none().size(px(20.)).text_color(color))
	}

	/// How many are for it, as `amount` says, for accessibility services.
	pub fn state(&self, amount: &str) -> String {
		let own = if self.is_own { " · Your choice" } else { "" };
		let result = if self.has_won { ", the winner" } else { "" };
		format!("{}%, {amount}{own}{result}", self.percent)
	}
}

/// How many are for each contender: a bar with a segment for each, over what they are.
#[derive(IntoElement)]
pub(super) struct Split(pub Vec<Contender>);

impl RenderOnce for Split {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		const DOT: Pixels = px(8.);
		let scheme = color_scheme(window, cx);
		let small = Theme::global(cx).typography.body_small;
		let shown = self.0.iter().filter(|contender| contender.percent > 0);
		let segments = shown.map(|contender| {
			div()
				.flex_grow(f32::from(contender.percent))
				.flex_basis(px(0.))
				.min_w(DOT)
				.rounded(radius::PILL)
				.bg(contender.color)
		});
		let segments: Vec<_> = segments.collect();
		let is_empty = segments.is_empty();
		let bar = div()
			.flex()
			.gap(px(3.))
			.h(DOT)
			.accessibility(Accessibility::hidden)
			.when(is_empty, |bar| {
				bar.rounded(radius::PILL)
					.bg(scheme.surface_container_highest)
			})
			.children(segments);
		let names = self.0.into_iter().map(|contender| {
			// The percentage stays beside the last word of a title that wraps.
			let title = format!("{}\u{A0}", contender.title);
			let text = format!("{title}{}%", contender.percent);
			let percent = HighlightStyle {
				color: Some(scheme.on_surface.into()),
				font_weight: Some(FontWeight::BOLD),
				..HighlightStyle::default()
			};
			let percent = (title.len()..text.len(), percent);
			let dot = div().size(DOT).rounded(radius::PILL).bg(contender.color);
			div()
				.flex()
				.max_w_full()
				.gap(px(6.))
				.child(
					div()
						.flex()
						.flex_none()
						.items_center()
						.h(small.line_height * window.font_scale())
						.child(dot),
				)
				.child(
					div()
						.min_w_0()
						.child(StyledText::new(text).with_highlights([percent])),
				)
		});
		let names = div()
			.flex()
			.flex_wrap()
			.gap_x(spacing::MD)
			.gap_y(px(2.))
			.type_style(small)
			.text_color(scheme.on_surface_variant)
			.children(names);
		div().flex().flex_col().gap(px(6.)).child(bar).child(names)
	}
}

/// Rows of contenders that lie together as one.
pub(super) fn contender_rows(rows: impl Iterator<Item = ContenderRow>) -> Div {
	div()
		.flex()
		.flex_col()
		.gap(px(2.))
		.rounded(radius::SM)
		.overflow_hidden()
		.children(rows)
}

/// A contender over a bar that shows how many are for it.
#[derive(IntoElement)]
pub(super) struct ContenderRow {
	pub id: ElementId,
	pub contender: Contender,
	/// How many are for it, in words.
	pub detail: SharedString,
	/// Whether it is what the user is about to vote for.
	pub is_selected: bool,
	/// Is `None` if the user cannot choose it.
	pub on_click: Option<ClickHandler>,
}

impl RenderOnce for ContenderRow {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let Self {
			id,
			contender,
			detail,
			is_selected,
			on_click,
		} = self;
		let title = contender.title.clone();
		let state = contender.state(&detail);
		let small = || {
			div()
				.type_style(typography.body_small)
				.text_color(scheme.on_surface_variant)
		};
		let radio =
			(on_click.is_some()).then(|| RadioButton::new("choice", title.clone(), is_selected));
		let own = contender.is_own.then(|| small().child("Your choice"));
		let name = div()
			.flex_grow(1.)
			.flex_basis(px(LEAST_TITLE * window.font_scale()))
			.min_w_0()
			.child(title.clone())
			.children(own);
		let count = div()
			.flex()
			.flex_col()
			.items_end()
			.child(
				div()
					.font_weight(FontWeight::BOLD)
					.child(format!("{}%", contender.percent)),
			)
			.child(small().child(grouped(contender.amount)));
		let count = div()
			.flex()
			.flex_none()
			.items_center()
			.gap(spacing::SM)
			.ml_auto()
			.children(contender.mark(window, cx))
			.child(count);
		let bar = div()
			.absolute()
			.top_0()
			.bottom_0()
			.left_0()
			.w(relative(f32::from(contender.percent) / 100.))
			.bg(contender.color.alpha(0.24));
		let content = div()
			.flex()
			.items_center()
			.gap(spacing::SM)
			.min_h(px(48.))
			.px(spacing::MD)
			.py(px(6.))
			.type_style(typography.body_medium)
			.accessibility(Accessibility::hidden)
			.children(contender.badge(window, cx))
			.children(radio)
			.child(
				div()
					.flex()
					.flex_1()
					.flex_wrap()
					.items_center()
					.gap_x(spacing::SM)
					.min_w_0()
					.child(name)
					.child(count),
			);
		div()
			.id(id)
			.relative()
			.w_full()
			.overflow_hidden()
			.rounded(px(4.))
			.bg(scheme.surface_container_high)
			.accessibility(|row| {
				let row = row.label(title).state_description(state);
				if on_click.is_some() {
					row.role(Role::RadioButton).selected(is_selected)
				} else {
					row
				}
			})
			.child(bar)
			.child(content)
			.when_some(on_click, |row, on_click| {
				row.ripple(Hsla::from(scheme.on_surface).alpha(0.1))
					.on_click(on_click)
			})
	}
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
