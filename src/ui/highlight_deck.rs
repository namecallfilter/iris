//! The cards that stand out above a list, as a poll and a pinned message do above the chat, in one
//! deck: the newest lies in front with the card behind it peeking out, and the user spreads the
//! deck to bring another to the front.

use std::collections::HashMap;

use gpui::android::{
	AccessibleElement, Bound, DrivenElement, DrivenValue, MeasuredElement, RippleElement, Role,
	TouchTargetElement,
};
use gpui::prelude::*;
use gpui::{
	App, Axis, Bounds, ClickEvent, Div, Edges, Empty, Entity, Hsla, Pixels, Point, ScrollHandle,
	SharedString, Stateful, Window, div, px,
};
use jiff::Timestamp;

use super::scroll_chrome::fade_from;
use super::{FADE_HEIGHT, HighlightCard, color_scheme, radius, spacing};

/// How far the card behind the one in front peeks out above it.
const PEEK: Pixels = px(12.);
/// How far the card in front is in from the sides of the one behind it.
const INSET: Pixels = px(6.);
/// How far above the bottom of the card in front the one behind it ends, out of sight.
const TUCK: Pixels = px(8.);

/// A card in a [`HighlightDeck`].
#[derive(Debug)]
pub struct Highlight {
	/// What tells the card from the others in the deck, the same for as long as it is there.
	pub key: SharedString,
	/// When what the card tells of began, which puts the newest in front. A card that does not say
	/// begins when the deck first has it.
	pub since: Option<Timestamp>,
	/// The card as it lies in front, which the spread deck shows at a glance.
	pub card: HighlightCard,
}

/// Which card of a [`HighlightDeck`] is in front, whether the user spread the deck, and how much of
/// it is in sight.
#[derive(Debug)]
pub struct DeckState {
	front: Option<SharedString>,
	/// When the newest card that the deck has had began, which a card that arrives has to be newer
	/// than to come to the front.
	newest: Option<Timestamp>,
	is_spread: bool,
	/// When the deck first had each card that does not say when it began.
	first_had: HashMap<SharedString, Timestamp>,
	scroll: ScrollHandle,
	/// How far, in dp, the deck is scrolled.
	scrolled: Entity<DrivenValue>,
	/// How tall the cards are, and how much of that the deck has room for.
	height: Pixels,
	room: Pixels,
}

impl DeckState {
	pub fn new(cx: &mut Context<Self>) -> Self {
		let scroll = ScrollHandle::new();
		Self {
			front: None,
			newest: None,
			is_spread: false,
			first_had: HashMap::new(),
			scrolled: cx.new(|cx| DrivenValue::scroll_offset(&scroll, Axis::Vertical, cx)),
			scroll,
			height: px(0.),
			room: px(0.),
		}
	}

	/// Puts `cards` in order from the newest, and returns them with the place of the one in front:
	/// the one that the user picked, unless a newer one has arrived since.
	fn arrange(&mut self, cards: Vec<Highlight>, now: Timestamp) -> (Vec<Highlight>, usize) {
		self.first_had
			.retain(|key, _| cards.iter().any(|card| card.key == *key));
		let mut cards: Vec<(Timestamp, Highlight)> = cards
			.into_iter()
			.map(|card| {
				let since = card
					.since
					.unwrap_or_else(|| *self.first_had.entry(card.key.clone()).or_insert(now));
				(since, card)
			})
			.collect();
		cards.sort_by(|(since, card), (other_since, other)| {
			other_since
				.cmp(since)
				.then_with(|| card.key.cmp(&other.key))
		});
		if cards.len() < 2 {
			self.is_spread = false;
		}
		if let Some((since, newest)) = cards.first() {
			let is_newer = self.newest.is_none_or(|newest| *since > newest);
			let front = self.front.as_ref();
			let has_front = cards.iter().any(|(_, card)| Some(&card.key) == front);
			if is_newer || !has_front {
				self.bring_to_front(newest.key.clone());
			}
			self.newest = Some(self.newest.map_or(*since, |newest| newest.max(*since)));
		}
		let front = self.front.as_ref();
		let at = cards.iter().position(|(_, card)| Some(&card.key) == front);
		let cards = cards.into_iter().map(|(_, card)| card).collect();
		(cards, at.unwrap_or_default())
	}

	/// Has the card `key` in front, which the user sees from its top.
	fn bring_to_front(&mut self, key: SharedString) {
		self.front = Some(key);
		self.scroll.set_offset(Point::default());
	}

	/// What the cards fade out in at the bottom, where there is no room for all of them, until the
	/// user has scrolled to their end.
	fn fade(&self, window: &Window, cx: &App) -> Option<Div> {
		let cut_off = self.height - self.room;
		let stops = [(cut_off - FADE_HEIGHT, 1.), (cut_off, 0.)];
		let stops = stops.map(|(at, shown)| (f32::from(at), shown));
		(cut_off >= px(1.)).then(|| {
			fade_from(HighlightCard::color(window, cx), 0.)
				.test_tag("highlights-fade")
				.absolute()
				.bottom_0()
				.left_0()
				.bind(&self.scrolled, Bound::opacity(stops))
		})
	}
}

/// The cards of a [`DeckState`]: the one in front, over the card behind it, or each at a glance
/// while the user has spread them to pick another.
#[derive(IntoElement)]
#[must_use]
pub struct HighlightDeck {
	state: Entity<DeckState>,
	cards: Vec<Highlight>,
}

impl HighlightDeck {
	pub fn new(state: &Entity<DeckState>, cards: Vec<Highlight>) -> Self {
		Self {
			state: state.clone(),
			cards,
		}
	}
}

impl RenderOnce for HighlightDeck {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let Self { state, cards } = self;
		let now = Timestamp::now();
		let (cards, front) = state.update(cx, |state, _| state.arrange(cards, now));
		if cards.is_empty() {
			return Empty.into_any_element();
		}
		let deck = deal(cards, front, &state, window, cx)
			.on_layout(measures(&state, |state| &mut state.height));
		let scroll = &state.read(cx).scroll;
		let deck = div()
			.id("highlights")
			.test_tag("highlights")
			.min_h_0()
			.overflow_y_scroll()
			.track_scroll(scroll)
			.on_layout(measures(&state, |state| &mut state.room))
			.child(deck);
		div()
			.relative()
			.flex()
			.flex_col()
			.overflow_hidden()
			.rounded(radius::LG)
			.child(deck)
			.children(state.read(cx).fade(window, cx))
			.into_any_element()
	}
}

/// Has the deck of `state` keep how tall an element is as `length`.
fn measures(
	state: &Entity<DeckState>, length: fn(&mut DeckState) -> &mut Pixels,
) -> impl Fn(&Bounds<Pixels>, &mut Window, &mut App) + 'static {
	let state = state.clone();
	move |laid_out, _, cx| {
		state.update(cx, |state, cx| {
			let length = length(state);
			if *length != laid_out.size.height {
				*length = laid_out.size.height;
				cx.notify();
			}
		});
	}
}

/// The `cards` of the deck of `state`, of which the one at `front` is in front, all in sight.
fn deal(
	cards: Vec<Highlight>, front: usize, state: &Entity<DeckState>, window: &Window, cx: &App,
) -> Stateful<Div> {
	let scheme = color_scheme(window, cx);
	let deck = div()
		.id("highlights-cards")
		.flex()
		.flex_col()
		.w_full()
		.pt(spacing::SM);
	if cards.len() == 1 {
		return deck.children(cards.into_iter().map(|card| card.card));
	}
	if state.read(cx).is_spread {
		let glances = cards
			.into_iter()
			.enumerate()
			.map(|(at, card)| glance(card, at == front, state, window, cx));
		return deck.gap(spacing::SM).children(glances);
	}
	let card = cards.into_iter().nth(front);
	let card = card.map(|card| div().occlude().child(card.card));
	let state = state.clone();
	let spread = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
		state.update(cx, |state, cx| {
			state.is_spread = true;
			cx.notify();
		});
	};
	let behind = div()
		.id("highlights-behind")
		.absolute()
		.top_0()
		.left_0()
		.right_0()
		.bottom(TUCK)
		.rounded(radius::LG)
		.bg(scheme.surface_container_highest)
		.accessibility(|behind| {
			let behind = behind.label("Show all highlights").role(Role::Button);
			behind.expanded(false)
		})
		.ripple(Hsla::from(scheme.on_surface).alpha(0.1))
		// Only a strip of the card behind peeks out, too thin a target for a finger alone.
		.hit_slop(Edges {
			top: spacing::SM,
			..Edges::default()
		})
		.on_click(spread);
	let stack = div()
		.relative()
		.child(behind)
		.child(div().pt(PEEK).px(INSET).children(card));
	deck.child(stack)
}

/// `card` at a glance, as a spread deck shows it, which brings it to the front of the deck of
/// `state` when it is tapped.
fn glance(
	card: Highlight, is_front: bool, state: &Entity<DeckState>, window: &Window, cx: &App,
) -> Stateful<Div> {
	let Highlight { key, card, .. } = card;
	let state = state.clone();
	let picked = key.clone();
	let pick = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
		state.update(cx, |state, cx| {
			state.bring_to_front(picked.clone());
			state.is_spread = false;
			cx.notify();
		});
	};
	card.at_a_glance(key, window, cx)
		.accessibility(|glance| {
			let glance = glance.role(Role::Button).merge_descendants();
			let glance = glance.click_label("Bring to the front");
			if is_front {
				glance.state_description("In front")
			} else {
				glance
			}
		})
		.ripple(Hsla::from(color_scheme(window, cx).on_surface).alpha(0.1))
		.on_click(pick)
}

#[cfg(test)]
mod tests {
	use gpui::WindowAppearance;
	use gpui_android_wire::PropId;

	use super::*;
	use crate::ui::tests::screen::Screen;

	/// The cards on the table, each a title and when it began, if it says.
	type Dealt = Vec<(&'static str, Option<Timestamp>)>;

	fn at(second: i64) -> Timestamp {
		Timestamp::from_second(second).unwrap()
	}

	/// A deck of the cards `dealt`, and what deals them anew.
	fn table(dealt: Dealt) -> (Screen, Entity<Dealt>) {
		let mut dealing = None;
		let screen = Screen::with_state(
			WindowAppearance::Dark,
			|cx| {
				let dealt = cx.new(|_| dealt);
				dealing = Some(dealt.clone());
				(cx.new(DeckState::new), dealt)
			},
			|(deck, dealt), _, cx| {
				let cards = dealt.read(cx).iter().map(|&(title, since)| Highlight {
					key: title.into(),
					since,
					card: HighlightCard::new("card", title)
						.on_close("Close", |_, _, _| {})
						.summary("At a glance")
						.body(format!("All of {title}")),
				});
				let deck = HighlightDeck::new(deck, cards.collect());
				div().flex().flex_col().size_full().child(deck)
			},
		);
		(screen, dealing.unwrap())
	}

	fn deal(screen: &mut Screen, dealt: &Entity<Dealt>, change: impl FnOnce(&mut Dealt)) {
		screen.app.update(|cx| {
			dealt.update(cx, |dealt, cx| {
				change(dealt);
				cx.notify();
			});
		});
		screen.sync();
	}

	fn spreads(screen: &Screen) -> bool {
		screen.has(|view| view.label == "Show all highlights" && view.is(PropId::Clickable))
	}

	#[test]
	fn a_card_alone_lies_whole_with_none_behind_it() {
		let (screen, _) = table(vec![("Poll", Some(at(1)))]);
		assert_eq!(screen.texts(), ["Poll", "All of Poll"]);
		assert!(!spreads(&screen));
	}

	#[test]
	fn the_newest_card_lies_in_front_of_the_others_until_another_is_picked() {
		let (mut screen, _) = table(vec![
			("Poll", Some(at(1))),
			("Prediction", Some(at(3))),
			("Raid", Some(at(2))),
		]);
		assert_eq!(screen.texts(), ["Prediction", "All of Prediction"]);
		assert!(spreads(&screen));

		screen.tap("Show all highlights");
		let glances = [
			"Prediction",
			"At a glance",
			"Raid",
			"At a glance",
			"Poll",
			"At a glance",
		];
		assert_eq!(screen.texts(), glances, "from the newest");
		let glance = screen.taps("Prediction").unwrap();
		assert_eq!(screen.view(glance).role, Some(Role::Button));

		screen.tap("Poll");
		assert_eq!(screen.texts(), ["Poll", "All of Poll"]);
		assert!(spreads(&screen));
	}

	#[test]
	fn a_card_that_arrives_comes_to_the_front_unless_it_is_older() {
		let (mut screen, dealt) = table(vec![("Poll", Some(at(1))), ("Prediction", Some(at(3)))]);
		screen.tap("Show all highlights");
		screen.tap("Poll");
		deal(&mut screen, &dealt, |dealt| {
			dealt.push(("Old", Some(at(2))));
		});
		assert_eq!(
			screen.texts(),
			["Poll", "All of Poll"],
			"it is older than the newest"
		);

		deal(&mut screen, &dealt, |dealt| dealt.push(("Pin", None)));
		assert_eq!(
			screen.texts(),
			["Pin", "All of Pin"],
			"it begins as the deck has it"
		);
		deal(&mut screen, &dealt, |dealt| dealt.push(("Raid", None)));
		assert_eq!(screen.texts(), ["Raid", "All of Raid"]);
		deal(&mut screen, &dealt, |dealt| {
			dealt.retain(|&(title, _)| title != "Raid");
		});
		assert_eq!(
			screen.texts(),
			["Pin", "All of Pin"],
			"the newest left takes its place"
		);
	}

	#[test]
	fn the_deck_lies_together_again_once_one_card_is_left() {
		let (mut screen, dealt) = table(vec![("Poll", Some(at(1))), ("Prediction", Some(at(2)))]);
		screen.tap("Show all highlights");
		deal(&mut screen, &dealt, |dealt| dealt.truncate(1));
		assert_eq!(screen.texts(), ["Poll", "All of Poll"]);
		deal(&mut screen, &dealt, |dealt| dealt.push(("Pin", None)));
		assert_eq!(screen.texts(), ["Pin", "All of Pin"], "not spread");
		assert!(spreads(&screen));
	}

	/// The spread deck of three cards.
	fn spread() -> Screen {
		let (mut screen, _) = table(vec![
			("Poll", Some(at(1))),
			("Raid", Some(at(2))),
			("Prediction", Some(at(3))),
		]);
		screen.tap("Show all highlights");
		screen
	}

	#[test]
	fn cards_fade_out_where_there_is_no_room_until_the_user_has_scrolled_to_their_end() {
		let mut screen = spread();
		let phone = screen.move_to_phone(360., 640., 1.);
		screen.report_sizes(&phone);
		assert_eq!(screen.app.find_tag("highlights-fade"), None, "all fit");

		let phone = screen.move_to_phone(360., 120., 1.);
		screen.report_sizes(&phone);
		let fade = screen.app.find_tag("highlights-fade").unwrap();
		let measured = screen.all(|view| view.is(PropId::ReportsLayout));
		let [room, cards] = measured[..] else {
			panic!("the room and the cards in it are measured");
		};
		let (room, cards) = (screen.area(&phone, room), screen.area(&phone, cards));
		assert!(room.bottom <= 120. && cards.bottom > 120.);
		assert!((screen.area(&phone, fade).bottom - room.bottom).abs() < 0.01);
		assert_eq!(screen.moved(fade, PropId::Opacity), Some(1.));

		let (scrolled, _) = screen.view(fade).moved[&PropId::Opacity];
		let end = cards.bottom - room.bottom;
		screen.move_value(scrolled, end - 1.);
		let shown = screen.moved(fade, PropId::Opacity).unwrap();
		assert!(shown > 0. && shown < 0.1, "{shown} just before the end");
		screen.move_value(scrolled, end);
		assert_eq!(screen.moved(fade, PropId::Opacity), Some(0.));
	}

	#[test]
	fn a_card_picked_from_a_deck_that_was_scrolled_shows_from_its_top() {
		let mut screen = spread();
		let deck = screen.app.find_tag("highlights").unwrap();
		screen.scroll_down(deck, 80.);
		screen.tap("Poll");
		assert_eq!(screen.view(deck).scrolled.to_bits(), 0_f32.to_bits());
	}

	#[test]
	fn the_spread_deck_fits_a_phone_and_the_chat_beside_a_video() {
		let (mut screen, _) = table(vec![("Next game?", Some(at(1))), ("Win?", Some(at(2)))]);
		screen.tap("Show all highlights");
		for (width, height) in [(360., 640.), (280., 360.)] {
			let phone = screen.move_to_phone(width, height, 2.);
			assert_eq!(screen.misfits(&phone), [""; 0], "{width} wide");
		}
	}
}
