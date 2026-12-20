//! The cards that stand out above a list, as a poll and a pinned message do above the chat, in one
//! deck: the newest lies in front with the card behind it peeking out, and the user spreads the
//! deck to bring another to the front.

use std::collections::HashMap;

use gpui::android::{Accessibility, AccessibleElement, RippleElement, Role, TouchTargetElement};
use gpui::components::{ColorScheme, Theme, TypeStyleExt};
use gpui::material_symbols::Symbol;
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ClickEvent, Div, Edges, ElementId, Empty, Entity, Hsla, Pixels, ReadGlobal,
	SharedString, Stateful, Window, div, px,
};
use jiff::Timestamp;

use super::{color_scheme, radius, spacing};

/// How far the card behind the one in front peeks out above it.
const PEEK: Pixels = px(12.);
/// How far the card in front is in from the sides of the one behind it.
const INSET: Pixels = px(6.);
/// How far above the bottom of the card in front the one behind it ends, out of sight.
const TUCK: Pixels = px(8.);

/// A card in a [`HighlightDeck`].
pub struct Highlight {
	/// What tells the card from the others in the deck, the same for as long as it is there.
	pub key: SharedString,
	/// When what the card tells of began, which puts the newest in front. A card that does not say
	/// begins when the deck first has it.
	pub since: Option<Timestamp>,
	/// What the card is about at a glance, as the spread deck shows it.
	pub icon: Symbol,
	pub title: SharedString,
	pub detail: AnyElement,
	/// The whole card, as it lies in front.
	pub card: AnyElement,
}

/// Which card of a [`HighlightDeck`] is in front, and whether the user spread the deck.
#[derive(Debug, Default)]
pub struct DeckState {
	front: Option<SharedString>,
	/// When the newest card that the deck has had began, which a card that arrives has to be newer
	/// than to come to the front.
	newest: Option<Timestamp>,
	is_spread: bool,
	/// When the deck first had each card that does not say when it began.
	first_had: HashMap<SharedString, Timestamp>,
}

impl DeckState {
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
				self.front = Some(newest.key.clone());
			}
			self.newest = Some(self.newest.map_or(*since, |newest| newest.max(*since)));
		}
		let front = self.front.as_ref();
		let at = cards.iter().position(|(_, card)| Some(&card.key) == front);
		let cards = cards.into_iter().map(|(_, card)| card).collect();
		(cards, at.unwrap_or_default())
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
		let scheme = color_scheme(window, cx);
		let deck = div()
			.id("highlights")
			.flex()
			.flex_col()
			.w_full()
			.pt(spacing::SM);
		if cards.len() == 1 {
			let card = cards.into_iter().next().map(|card| card.card);
			return deck.children(card).into_any_element();
		}
		if state.read(cx).is_spread {
			let glances = cards
				.into_iter()
				.enumerate()
				.map(|(at, card)| glance(card, at == front, &state, &scheme, cx));
			return deck.gap(spacing::SM).children(glances).into_any_element();
		}
		let card = cards.into_iter().nth(front);
		let card = card.map(|card| div().occlude().child(card.card));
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
			.bg(scheme.surface_container_high)
			.border_1()
			.border_color(scheme.outline_variant)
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
		deck.child(stack).into_any_element()
	}
}

/// `card` at a glance, as a spread deck shows it, which brings it to the front of the deck of
/// `state` when it is tapped.
fn glance(
	card: Highlight, is_front: bool, state: &Entity<DeckState>, scheme: &ColorScheme, cx: &App,
) -> Stateful<Div> {
	let typography = &Theme::global(cx).typography;
	let Highlight {
		key,
		icon,
		title,
		detail,
		..
	} = card;
	let (background, color, tint) = if is_front {
		let color = scheme.on_secondary_container;
		(scheme.secondary_container, color, color)
	} else {
		(
			scheme.surface_container_low,
			scheme.on_surface,
			scheme.primary,
		)
	};
	let state = state.clone();
	let picked = key.clone();
	let pick = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
		state.update(cx, |state, cx| {
			state.front = Some(picked.clone());
			state.is_spread = false;
			cx.notify();
		});
	};
	div()
		.id(ElementId::Name(key))
		.test_tag("highlight")
		.flex()
		.items_center()
		.gap(spacing::MD)
		.min_h(px(56.))
		.px(spacing::LG)
		.py(spacing::SM)
		.rounded(radius::LG)
		.bg(background)
		.border_1()
		.border_color(scheme.outline_variant)
		.text_color(color)
		.accessibility(|glance| {
			let glance = glance.role(Role::Button).merge_descendants();
			let glance = glance.click_label("Bring to the front");
			if is_front {
				glance.state_description("In front")
			} else {
				glance
			}
		})
		.ripple(Hsla::from(scheme.on_surface).alpha(0.1))
		.on_click(pick)
		.child(
			div()
				.flex_none()
				.accessibility(Accessibility::hidden)
				.child(icon.svg().size(px(20.)).text_color(tint)),
		)
		.child(
			div()
				.flex_1()
				.min_w_0()
				.child(
					div()
						.type_style(typography.title_small)
						.truncate()
						.child(title),
				)
				.child(
					div()
						.type_style(typography.body_small)
						.text_color(scheme.on_surface_variant)
						.truncate()
						.child(detail),
				),
		)
}

/// The surface of a card in a [`HighlightDeck`], which every card shares so that they look alike
/// whichever is in front.
#[must_use]
pub fn highlight_card(id: &'static str, scheme: &ColorScheme) -> Stateful<Div> {
	div()
		.id(id)
		.test_tag(id)
		.w_full()
		.rounded(radius::LG)
		.bg(scheme.surface_container_low)
		.border_1()
		.border_color(scheme.outline_variant)
		.text_color(scheme.on_surface)
}

#[cfg(test)]
mod tests {
	use gpui::WindowAppearance;
	use gpui::material_symbols::PUSH_PIN;
	use gpui_android_wire::PropId;

	use super::*;
	use crate::ui::tests::screen::{Screen, phone_screen};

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
				(cx.new(|_| DeckState::default()), dealt)
			},
			|(deck, dealt), _, cx| {
				let cards = dealt.read(cx).iter().map(|&(title, since)| Highlight {
					key: title.into(),
					since,
					icon: PUSH_PIN,
					title: title.into(),
					detail: "At a glance".into_any_element(),
					card: div().child(format!("All of {title}")).into_any_element(),
				});
				HighlightDeck::new(deck, cards.collect())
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
		assert_eq!(screen.texts(), ["All of Poll"]);
		assert!(!spreads(&screen));
	}

	#[test]
	fn the_newest_card_lies_in_front_of_the_others_until_another_is_picked() {
		let (mut screen, _) = table(vec![
			("Poll", Some(at(1))),
			("Prediction", Some(at(3))),
			("Raid", Some(at(2))),
		]);
		assert_eq!(screen.texts(), ["All of Prediction"]);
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
		assert_eq!(screen.texts(), ["All of Poll"]);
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
			["All of Poll"],
			"it is older than the newest"
		);

		deal(&mut screen, &dealt, |dealt| dealt.push(("Pin", None)));
		assert_eq!(
			screen.texts(),
			["All of Pin"],
			"it begins as the deck has it"
		);
		deal(&mut screen, &dealt, |dealt| dealt.push(("Raid", None)));
		assert_eq!(screen.texts(), ["All of Raid"]);
		deal(&mut screen, &dealt, |dealt| {
			dealt.retain(|&(title, _)| title != "Raid");
		});
		assert_eq!(
			screen.texts(),
			["All of Pin"],
			"the newest left takes its place"
		);
	}

	#[test]
	fn the_deck_lies_together_again_once_one_card_is_left() {
		let (mut screen, dealt) = table(vec![("Poll", Some(at(1))), ("Prediction", Some(at(2)))]);
		screen.tap("Show all highlights");
		deal(&mut screen, &dealt, |dealt| dealt.truncate(1));
		assert_eq!(screen.texts(), ["All of Poll"]);
		deal(&mut screen, &dealt, |dealt| dealt.push(("Pin", None)));
		assert_eq!(screen.texts(), ["All of Pin"], "not spread");
		assert!(spreads(&screen));
	}

	#[test]
	fn the_spread_deck_fits_a_phone_and_the_chat_beside_a_video() {
		let (mut screen, _) = table(vec![("Next game?", Some(at(1))), ("Win?", Some(at(2)))]);
		screen.tap("Show all highlights");
		for (width, height) in [(360., 640.), (280., 360.)] {
			let phone = phone_screen(width, height, 2.);
			assert_eq!(screen.misfits(&phone), [""; 0], "{width} wide");
		}
	}
}
