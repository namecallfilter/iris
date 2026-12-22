//! The card that every highlight above a list is drawn as, so that they look alike whatever they
//! tell of.

use std::fmt::{self, Debug, Formatter};
use std::ops::Range;
use std::time::SystemTime;

use gpui::android::{Accessibility, AccessibleElement, LiveRegion, Role, WindowExt};
use gpui::components::{
	Button, ButtonSize, IconButton, LinearProgressIndicator, Theme, TypeStyleExt,
};
use gpui::material_symbols::{CLOSE, EXPAND_LESS, EXPAND_MORE};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ClickEvent, Div, ElementId, Pixels, ReadGlobal, Rgba, SharedString, Stateful,
	Window, div, px,
};
use jiff::Timestamp;

use super::{color_scheme, radius, spacing, tick_each_second};

/// How tall the buttons in the title line look, which take touches in 48 dp.
const BUTTON: Pixels = px(32.);
/// How far the box that a button takes touches in reaches past what the button looks like.
const BUTTON_REACH: Pixels = px(8.);
/// The least room for the title beside the card's action, at a font scale of 1. The action goes
/// under a title that would have less.
const LEAST_TITLE: f32 = 120.;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A card in a [`HighlightDeck`](super::HighlightDeck): a title line, which alone holds the
/// buttons, over what the card says, which is as wide as the card.
#[derive(IntoElement)]
#[must_use]
pub struct HighlightCard {
	id: &'static str,
	leading: Option<AnyElement>,
	title: SharedString,
	title_look: Option<AnyElement>,
	action: Option<Button>,
	toggle: Option<(SharedString, ClickHandler)>,
	close: Option<IconButton>,
	status: Option<SharedString>,
	summary: Option<AnyElement>,
	body: Option<AnyElement>,
	time: Option<Range<Timestamp>>,
	is_announced: bool,
}

impl Debug for HighlightCard {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("HighlightCard")
			.field("id", &self.id)
			.finish_non_exhaustive()
	}
}

impl HighlightCard {
	/// A card about what `id` says, which is its test tag as well.
	pub fn new(id: &'static str, title: impl Into<SharedString>) -> Self {
		Self {
			id,
			leading: None,
			title: title.into(),
			title_look: None,
			action: None,
			toggle: None,
			close: None,
			status: None,
			summary: None,
			body: None,
			time: None,
			is_announced: false,
		}
	}

	/// Shows `look` in place of the title, which accessibility services still read.
	pub fn title_look(mut self, look: impl IntoElement) -> Self {
		self.title_look = Some(look.into_any_element());
		self
	}

	/// Puts `leading`, a picture up to 32 dp tall, before the title.
	pub fn leading(mut self, leading: impl IntoElement) -> Self {
		self.leading = Some(leading.into_any_element());
		self
	}

	/// Puts `action` beside the title, or under it where the card is too narrow for both.
	pub fn action(mut self, action: Button) -> Self {
		self.action = Some(action);
		self
	}

	/// Gives the card a button that opens or collapses it, whose `label` accessibility services
	/// read.
	pub fn on_toggle(
		mut self, label: impl Into<SharedString>,
		handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	) -> Self {
		self.toggle = Some((label.into(), Box::new(handler)));
		self
	}

	/// Gives the card a button that closes it, whose `label` accessibility services read.
	pub fn on_close(
		mut self, label: impl Into<SharedString>,
		handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	) -> Self {
		let close = IconButton::standard("close", label, CLOSE.svg());
		self.close = Some(close.on_click(handler));
		self
	}

	/// How what the card tells of stands, on a line of its own under the title.
	pub fn status(mut self, status: impl Into<SharedString>) -> Self {
		self.status = Some(status.into());
		self
	}

	/// What the card says while it is collapsed. Nothing in it can take taps, as a tap on a card
	/// of a spread deck is for the card.
	pub fn summary(mut self, summary: impl IntoElement) -> Self {
		self.summary = Some(summary.into_any_element());
		self
	}

	/// What the card says in place of its [`summary`](Self::summary) while it is open.
	pub fn body(mut self, body: impl IntoElement) -> Self {
		self.body = Some(body.into_any_element());
		self
	}

	/// When what the card tells of begins and ends, of which a bar shows how much is left.
	pub fn time(mut self, time: Range<Timestamp>) -> Self {
		self.time = Some(time);
		self
	}

	/// Has a screen reader say what is on the card as it appears or changes.
	pub fn announced(mut self) -> Self {
		self.is_announced = true;
		self
	}

	/// The color of every card.
	pub(super) fn color(window: &Window, cx: &App) -> Rgba {
		color_scheme(window, cx).surface_container
	}

	/// The card as a spread deck shows it, with `id`: collapsed and without its buttons.
	pub(super) fn at_a_glance(self, id: SharedString, window: &Window, cx: &App) -> Stateful<Div> {
		let card = Self {
			action: None,
			toggle: None,
			close: None,
			body: None,
			is_announced: false,
			..self
		};
		card.surface(ElementId::Name(id), window, cx)
			.test_tag("highlight")
	}

	fn surface(self, id: ElementId, window: &Window, cx: &App) -> Stateful<Div> {
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		// The buttons are centered on the first line of the title, however many it has.
		let line = typography.title_small.line_height * window.font_scale();
		let first_line = line.max(BUTTON);
		let on_first_line = || div().flex().flex_none().items_center().min_h(first_line);
		let title = heading(self.title, self.title_look, window, cx)
			.min_h(first_line)
			.py((first_line - line) / 2.);
		let action = self.action.map(|action| {
			let action = action.button_size(ButtonSize::ExtraSmall);
			on_first_line().child(action.my(-BUTTON_REACH))
		});
		let toggle = self.toggle.map(|(label, on_toggle)| {
			let icon = if self.body.is_some() {
				EXPAND_LESS
			} else {
				EXPAND_MORE
			};
			IconButton::standard("toggle", label, icon.svg()).on_click(on_toggle)
		});
		let buttons = [toggle, self.close].into_iter().flatten();
		let buttons =
			buttons.map(|button| button.button_size(ButtonSize::ExtraSmall).m(-BUTTON_REACH));
		let title_line = div()
			.flex()
			.items_start()
			.gap(spacing::SM)
			.children(self.leading.map(|leading| {
				on_first_line()
					.accessibility(Accessibility::hidden)
					.child(leading)
			}))
			.child(
				div()
					.flex()
					.flex_1()
					.flex_wrap()
					.min_w_0()
					.items_start()
					.gap_x(spacing::SM)
					.gap_y(spacing::XS)
					.child(title)
					.children(action),
			)
			.child(on_first_line().gap(spacing::XS).children(buttons));

		// The title line is as tall as its buttons, which is room enough under a title alone.
		let gap = if self.status.is_some() {
			spacing::SM
		} else {
			spacing::XS
		};
		let content = self.body.or(self.summary);
		let content = div()
			.flex()
			.flex_col()
			.child(title_line)
			.children(self.status.map(|status| {
				div()
					.mt(spacing::XS)
					.type_style(typography.body_small)
					.text_color(scheme.on_surface_variant)
					.child(status)
			}))
			.children(content.map(|content| {
				div()
					.pt(gap)
					.pr(spacing::SM)
					.type_style(typography.body_medium)
					.child(content)
			}))
			// The bar moves on its own, which is no news.
			.when(self.is_announced, |content| {
				content.accessibility(|content| content.live_region(LiveRegion::Polite))
			});
		let time_left = self
			.time
			.map(|time| div().pt(spacing::MD).pr(spacing::SM).child(TimeLeft(time)));
		div()
			.id(id)
			.w_full()
			.pl(spacing::LG)
			.pr(spacing::SM)
			.pt(spacing::SM)
			.pb(spacing::MD)
			.rounded(radius::LG)
			.bg(Self::color(window, cx))
			.text_color(scheme.on_surface)
			.child(content)
			.children(time_left)
	}
}

/// The title of a card, which shows `look` in place of `text` if there is one.
fn heading(text: SharedString, look: Option<AnyElement>, window: &Window, cx: &App) -> Div {
	div()
		.flex()
		.flex_col()
		.flex_grow(1.)
		.flex_basis(px(LEAST_TITLE * window.font_scale()))
		.min_w_0()
		.justify_center()
		.type_style(Theme::global(cx).typography.title_small)
		.accessibility(|title| title.role(Role::Heading))
		.map(|title| match look {
			Some(look) => title
				.accessibility(|title| title.label(text))
				.child(div().accessibility(Accessibility::hidden).child(look)),
			None => title.child(text),
		})
}

impl RenderOnce for HighlightCard {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let id = self.id;
		self.surface(id.into(), window, cx).test_tag(id)
	}
}

/// A bar that shows how much of a time is left as it passes.
#[derive(IntoElement)]
struct TimeLeft(Range<Timestamp>);

impl RenderOnce for TimeLeft {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		tick_each_second(SystemTime::UNIX_EPOCH, window, cx);
		let part = part_left(&self.0, Timestamp::now());
		LinearProgressIndicator::determinate("time-left", "Time left", part)
			.track_color(color_scheme(window, cx).surface_container_highest)
			.w_full()
	}
}

/// How much of `time` is left at `now`, from 1 down to 0.
fn part_left(time: &Range<Timestamp>, now: Timestamp) -> f32 {
	let length = time.end.duration_since(time.start);
	if length.is_positive() {
		let left = time.end.duration_since(now);
		left.div_duration_f32(length).clamp(0., 1.)
	} else {
		0.
	}
}

#[cfg(test)]
mod tests {
	use std::cell::Cell;
	use std::rc::Rc;
	use std::thread;
	use std::time::Duration;

	use jiff::SignedDuration;

	use super::*;
	use crate::ui::tests::screen::Screen;

	const BODY: &str = "All that there is to say";

	/// A card with everything that a card can have, which is as wide as the window.
	fn card() -> HighlightCard {
		HighlightCard::new("card", "Which game is next?")
			.leading(div().size(px(20.)))
			.action(Button::filled("act", "Predict").on_click(|_, _, _| {}))
			.on_toggle("Expand", |_, _, _| {})
			.on_close("Close", |_, _, _| {})
			.status("Closes in 1:22")
			.summary("In short")
	}

	#[test]
	fn what_the_card_says_is_as_wide_as_the_card() {
		let mut screen = Screen::new(|_, _| card().body(BODY));
		for width in [252., 344.] {
			for font_scale in [1., 2.] {
				let phone = screen.move_to_phone(width, 640., font_scale);
				assert_eq!(screen.misfits(&phone), [""; 0], "{width} at {font_scale}");
				for text in ["Closes in 1:22", BODY] {
					let body = screen.only(|view| view.text == text);
					let body = screen.area(&phone, body);
					assert!(body.left <= 17., "{text} starts at {}", body.left);
					assert!(body.right >= width - 17., "{text} ends at {}", body.right);
				}
			}
		}
	}

	#[test]
	fn the_action_goes_under_a_title_that_it_leaves_too_little_room() {
		let mut screen = Screen::new(|_, _| card());
		let title = screen.only(|view| view.text == "Which game is next?");
		let action = screen.taps_around(screen.only(|view| view.text == "Predict"));
		let status = screen.only(|view| view.text == "Closes in 1:22");
		for (width, font_scale, is_beside) in
			[(344., 1., true), (344., 2., false), (252., 1., false)]
		{
			let phone = screen.move_to_phone(width, 640., font_scale);
			let title = screen.area(&phone, title);
			let action = screen.area(&phone, action);
			let status = screen.area(&phone, status);
			assert_eq!(
				action.left >= title.right,
				is_beside,
				"{width} at {font_scale}"
			);
			assert_eq!(
				action.top > title.bottom,
				!is_beside,
				"{width} at {font_scale}"
			);
			assert!(status.top > action.bottom, "{width} at {font_scale}");
		}
	}

	#[test]
	fn the_buttons_take_touches_in_more_room_than_they_take_up() {
		let mut screen = Screen::new(|_, _| HighlightCard {
			title: "Poll".into(),
			..card()
		});
		let phone = screen.move_to_phone(344., 640., 1.);
		for label in ["Expand", "Close"] {
			let button = screen.only(|view| view.label == label);
			let touched = screen.touch_area(&phone, button);
			assert!(touched.right - touched.left >= 48., "{label}: {touched:?}");
			assert!(touched.bottom - touched.top >= 48., "{label}: {touched:?}");
		}
		let status = screen.only(|view| view.text == "Closes in 1:22");
		let status = screen.area(&phone, status);
		assert!((status.top - 44.).abs() < 0.1, "{status:?}");
	}

	#[test]
	fn a_glance_is_the_collapsed_card_without_its_buttons() {
		let card = || card().body(BODY);
		let whole = Screen::new(move |_, _| card());
		assert!(whole.says(BODY) && !whole.says("In short"));
		let glance = Screen::new(move |window, cx| card().at_a_glance("key".into(), window, cx));
		let shown = ["Which game is next?", "Closes in 1:22", "In short"];
		assert_eq!(glance.texts(), shown);
		assert!(!glance.has_label("Expand") && !glance.has_label("Close"));
	}

	#[test]
	fn the_time_left_is_drawn_by_the_second_while_the_app_is_in_sight() {
		let draws = Rc::new(Cell::new(0));
		let counter = Rc::clone(&draws);
		let now = Timestamp::now();
		let mut screen = Screen::new(move |_, _| {
			counter.set(counter.get() + 1);
			card().time(now..now + SignedDuration::from_mins(5))
		});
		let draws_out_of_sight = |screen: &mut Screen| {
			let before = draws.get();
			thread::sleep(Duration::from_millis(1_500));
			screen.app.run_until_parked();
			draws.get() - before
		};
		assert_eq!(draws_out_of_sight(&mut screen), 0);

		let before = draws.get();
		screen.app.activity_started(true);
		screen.until(|_| draws.get() >= before + 3);

		screen.app.activity_started(false);
		screen.sync();
		assert_eq!(draws_out_of_sight(&mut screen), 0);
	}

	#[test]
	fn the_time_left_goes_down_to_none() {
		let at = |second| Timestamp::from_second(second).unwrap();
		for (now, part) in [
			(-5, 1.),
			(0, 1.),
			(25, 0.75),
			(91, 0.09),
			(100, 0.),
			(300, 0.),
		] {
			let left = part_left(&(at(0)..at(100)), at(now));
			assert!((left - part).abs() < 1e-6, "{left} at {now}");
		}
		assert!(part_left(&(at(0)..at(0)), at(0)).abs() < f32::EPSILON);
	}
}
