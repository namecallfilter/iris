//! What the cards of polls and predictions are made of.

use gpui::android::{Accessibility, AccessibleElement, LiveRegion, RippleElement, Role};
use gpui::components::{
	Button, ButtonSize, IconButton, LinearWavyProgressIndicator, RadioButton, Theme, TypeStyleExt,
};
use gpui::material_symbols::{CHECK_CIRCLE, CLOSE, EMOJI_EVENTS, EXPAND_LESS, EXPAND_MORE};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ClickEvent, Div, ElementId, FontWeight, Hsla, ReadGlobal, SharedString, Svg,
	Window, black, div, px, relative, transparent_black,
};

use crate::ui::{color_scheme, highlight_card, radius, spacing};

pub(super) type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The card of a poll or of a prediction, which the user can minimize to its heading or close.
#[derive(IntoElement)]
pub(super) struct EventCard {
	/// What the card is about, as in `poll`.
	pub kind: &'static str,
	pub title: SharedString,
	/// How the event stands, such as how long it still takes votes.
	pub status: SharedString,
	/// How much of the time to take part is left, from 1 down to 0, while there is some.
	pub time_left: Option<f32>,
	pub on_minimize: ClickHandler,
	pub on_close: ClickHandler,
	/// Is `None` while the card is minimized.
	pub body: Option<AnyElement>,
}

impl RenderOnce for EventCard {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let kind = self.kind;
		let (verb, icon) = if self.body.is_some() {
			("Minimize", EXPAND_LESS)
		} else {
			("Expand", EXPAND_MORE)
		};
		let heading = div()
			.flex()
			.items_center()
			.child(
				div()
					.flex_1()
					.min_w_0()
					.child(
						div()
							.type_style(typography.title_small)
							.accessibility(|title| title.role(Role::Heading))
							.line_clamp(2)
							.child(self.title),
					)
					.child(
						div()
							.type_style(typography.body_small)
							.text_color(scheme.on_surface_variant)
							.child(self.status),
					),
			)
			.child(
				IconButton::standard("minimize", format!("{verb} {kind}"), icon.svg())
					.on_click(self.on_minimize),
			)
			.child(
				IconButton::standard("close", format!("Close {kind}"), CLOSE.svg())
					.on_click(self.on_close),
			);
		let time_left = self.time_left.map(|part| {
			LinearWavyProgressIndicator::determinate("time-left", "Time left", part).w_full()
		});
		highlight_card(kind, &scheme)
			.flex()
			.flex_col()
			.gap(spacing::SM)
			.pl(spacing::LG)
			.pr(spacing::XS)
			.pt(spacing::XS)
			.pb(spacing::MD)
			.child(heading)
			.children(self.body.map(|body| div().pr(spacing::MD).child(body)))
			.children(time_left.map(|time_left| div().pr(spacing::MD).child(time_left)))
	}
}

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
