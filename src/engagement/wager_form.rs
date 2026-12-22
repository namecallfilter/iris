use gpui::android::{AccessibleElement, InputType, Role, TextInputState};
use gpui::components::{Button, TextField, Theme, TypeStyleExt};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Empty, Entity, ReadGlobal, SharedString, Window, div};
use jiff::Timestamp;

use super::EngagementController;
use super::outcomes::{OutcomeTile, facts, outcome_tiles, outcomes, status};
use super::parts::{ErrorText, Note, action};
use super::predictions::{Phase, Predictions, Wagering, can_choose, phase};
use crate::api::Prediction;
use crate::ui::{grouped, spacing};

const TERMS_URL: &str = "https://www.twitch.tv/p/legal/predictions-terms-and-conditions/";

/// All about one prediction, with what the user needs to spend points on it.
#[derive(Debug)]
pub(super) struct WagerForm {
	controller: Entity<EngagementController>,
	prediction_id: String,
	/// The ID of the outcome that the user would spend points on.
	selected: Option<String>,
	points: Entity<TextInputState>,
}

impl WagerForm {
	pub fn new(
		controller: Entity<EngagementController>, prediction_id: String, cx: &mut Context<Self>,
	) -> Self {
		Self {
			controller,
			prediction_id,
			selected: None,
			points: cx.new(TextInputState::new),
		}
	}

	fn controls(
		&self, predictions: &Predictions, prediction: &Prediction, now: Timestamp,
		cx: &Context<Self>,
	) -> AnyElement {
		let is_waiting = predictions.is_waiting();
		let has_placed = (prediction.own.as_ref()).is_some_and(|own| own.placed.is_some());
		let selected = self.selected(prediction);
		let controls = div().flex().flex_col().gap(spacing::SM);
		let wager = |label: SharedString, points: Option<u64>| {
			let label = if is_waiting {
				"Predicting…".into()
			} else {
				label
			};
			let points = points.filter(|_| !is_waiting);
			let wager = selected.zip(points).map(|(outcome_id, points)| {
				let outcome_id = outcome_id.to_owned();
				Box::new(cx.listener(move |this, _, _, cx| {
					// What is typed is spent, so a second tap must not spend it again.
					(this.points).update(cx, |input, cx| input.set_text("", cx));
					this.controller.update(cx, |controller, cx| {
						controller.wager(&this.prediction_id, &outcome_id, points, cx);
					});
				})) as _
			});
			action("wager", label, wager)
		};
		match predictions.wagering(&self.prediction_id, now) {
			Wagering::NeedsTerms => {
				let label = if is_waiting {
					"Accepting…"
				} else {
					"Accept terms"
				};
				let accept = (!is_waiting).then(|| {
					Box::new(cx.listener(|this, _, _, cx| {
						(this.controller).update(cx, EngagementController::accept_terms);
					})) as _
				});
				let read = Button::text("read-terms", "Read the terms")
					.on_click(|_, _, cx| cx.open_url(TERMS_URL));
				controls
					.child(Note(
						"To predict with Channel Points, accept Twitch's terms for predictions."
							.into(),
					))
					.child(
						div()
							.flex()
							.flex_wrap()
							.justify_end()
							.gap(spacing::SM)
							.child(read)
							.child(action("accept-terms", label, accept)),
					)
			}
			Wagering::Points { max } => {
				let typed = self.points.read(cx).text().trim().to_owned();
				let points = (typed.parse().ok()).filter(|points| (1..=max).contains(points));
				let label = match points.map(grouped) {
					None if has_placed => "Add points".into(),
					None => "Predict".into(),
					Some(points) if has_placed => format!("Add {points} points").into(),
					Some(points) => format!("Predict with {points} points").into(),
				};
				controls
					.child(
						TextField::outlined("points", &self.points)
							.label("Channel Points")
							.supporting_text(format!("1 to {} points", grouped(max)))
							.error(!typed.is_empty() && points.is_none())
							.single_line()
							.input_type(InputType::Number)
							.w_full(),
					)
					.child(wager(label, points).w_full())
			}
			Wagering::WithoutPoints => controls
				.child(Note(
					"Points cannot be spent on predictions in your region, but you can still predict."
						.into(),
				))
				.child(wager("Predict without points".into(), Some(0)).w_full()),
			Wagering::Unavailable(_) if is_waiting => controls.child(Note("Predicting…".into())),
			Wagering::Unavailable(why) => controls.child(Note(why.into())),
		}
		.into_any_element()
	}

	/// The ID of the outcome to spend points on: the one that the user already did, or else the one
	/// that they tapped.
	fn selected<'a>(&'a self, prediction: &'a Prediction) -> Option<&'a str> {
		let placed = prediction.own.as_ref().and_then(|own| own.placed.as_ref());
		let chosen = placed.and_then(|placed| placed.outcome_id.as_deref());
		chosen.or(self.selected.as_deref())
	}
}

impl Render for WagerForm {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let now = Timestamp::now();
		let watched = self.controller.read(cx).watched();
		let Some((predictions, prediction)) = watched.and_then(|watched| {
			let prediction = watched.predictions.find(&self.prediction_id)?;
			Some((&watched.predictions, prediction))
		}) else {
			return Empty.into_any_element();
		};
		let typography = &Theme::global(cx).typography;
		let can_wager = matches!(
			predictions.wagering(&prediction.id, now),
			Wagering::Points { .. } | Wagering::WithoutPoints
		) && !predictions.is_waiting();
		let placed = prediction.own.as_ref().and_then(|own| own.placed.as_ref());
		let tiles = outcomes(prediction, now)
			.into_iter()
			.zip(&prediction.outcomes)
			.enumerate()
			.map(|(at, (contender, outcome))| {
				let id = outcome.id.clone();
				OutcomeTile {
					id: ("outcome", at).into(),
					contender,
					facts: facts(prediction, outcome),
					is_selected: can_wager && self.selected(prediction) == Some(&outcome.id),
					on_click: (can_wager && can_choose(placed, &outcome.id)).then(|| {
						Box::new(cx.listener(move |this, _, _, cx| {
							this.selected = Some(id.clone());
							cx.notify();
						})) as _
					}),
				}
			});
		let status = status(prediction, now);
		let status = match predictions.balance() {
			Some(balance) => format!("{status} · You have {} points", grouped(balance)).into(),
			None => status,
		};
		div()
			.id("wager")
			.min_h_0()
			.overflow_y_scroll()
			.flex()
			.flex_col()
			.gap(spacing::MD)
			.px(spacing::LG)
			.pb(spacing::LG)
			.child(
				div()
					.type_style(typography.title_large)
					.accessibility(|title| title.role(Role::Heading))
					.child(prediction.title.clone()),
			)
			.child(Note(status))
			.child(outcome_tiles(tiles))
			.children(
				own_prediction(prediction, now)
					.map(|own| div().type_style(typography.body_medium).child(own)),
			)
			.children(predictions.error().cloned().map(ErrorText))
			.child(self.controls(predictions, prediction, now, cx))
			.into_any_element()
	}
}

/// Says what the user predicted and what came of it.
fn own_prediction(prediction: &Prediction, now: Timestamp) -> Option<String> {
	let placed = prediction.own.as_ref()?.placed.as_ref()?;
	let outcome_id = placed.outcome_id.as_ref()?;
	let mut outcomes = prediction.outcomes.iter();
	let title = &outcomes.find(|outcome| outcome.id == *outcome_id)?.title;
	let points = grouped(placed.points);
	let own = if placed.points == 0 {
		format!("You predicted “{title}”.")
	} else {
		format!("You spent {points} points on “{title}”.")
	};
	let result = match (phase(prediction, now), placed.points_won) {
		(Phase::Resolved, Some(won)) if won > 0 => format!(" You won {} points.", grouped(won)),
		(Phase::Canceled, _) if placed.points > 0 => " You got them back.".to_owned(),
		_ => String::new(),
	};
	Some(own + &result)
}
