use gpui::android::{AccessibleElement, InputType, Role, TextInputState};
use gpui::components::{Button, TextField, Theme, TypeStyleExt};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Empty, Entity, ReadGlobal, Rgba, SharedString, Window, div, rgb};
use jiff::Timestamp;

use super::EngagementController;
use super::format::{percent, return_ratio};
use super::parts::{ErrorText, Note, OptionRow, action};
use super::predictions::{Phase, Predictions, Wagering, can_choose, phase, time_frame};
use crate::api::{Prediction, PredictionOutcome};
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
					.child(div().flex().justify_end().child(wager(label, points)))
			}
			Wagering::WithoutPoints => controls
				.child(Note(
					"Points cannot be spent on predictions in your region, but you can still predict."
						.into(),
				))
				.child(div().flex().justify_end().child(wager("Predict without points".into(), Some(0)))),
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
		let total = total_points(prediction);
		let can_wager = matches!(
			predictions.wagering(&prediction.id, now),
			Wagering::Points { .. } | Wagering::WithoutPoints
		) && !predictions.is_waiting();
		let placed = prediction.own.as_ref().and_then(|own| own.placed.as_ref());
		let rows =
			outcome_rows(prediction, now)
				.zip(&prediction.outcomes)
				.map(|(mut row, outcome)| {
					let id = outcome.id.clone();
					row.detail = detail(outcome, total);
					row.is_selected = can_wager && self.selected(prediction) == Some(&outcome.id);
					if can_wager && can_choose(placed, &outcome.id) {
						row.on_click = Some(Box::new(cx.listener(move |this, _, _, cx| {
							this.selected = Some(id.clone());
							cx.notify();
						})));
					}
					row
				});
		let balance = predictions.balance();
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
			.child(Note(status(prediction, now)))
			.children(rows)
			.children(
				own_prediction(prediction, now)
					.map(|own| div().type_style(typography.body_medium).child(own)),
			)
			.children(balance.map(|balance| {
				Note(format!("You have {} Channel Points.", grouped(balance)).into())
			}))
			.children(predictions.error().cloned().map(ErrorText))
			.child(self.controls(predictions, prediction, now, cx))
			.into_any_element()
	}
}

/// The outcomes of `prediction`, which the user can only look at.
pub(super) fn outcome_rows(
	prediction: &Prediction, now: Timestamp,
) -> impl Iterator<Item = OptionRow> {
	let total = total_points(prediction);
	let placed = prediction.own.as_ref().and_then(|own| own.placed.as_ref());
	let own = placed.and_then(|placed| placed.outcome_id.as_ref());
	let is_resolved = phase(prediction, now) == Phase::Resolved;
	let winner = (prediction.winning_outcome_id.as_ref()).filter(|_| is_resolved);
	prediction
		.outcomes
		.iter()
		.enumerate()
		.map(move |(at, outcome)| OptionRow {
			id: ("outcome", at).into(),
			title: outcome.title.clone().into(),
			percent: percent(outcome.total_points, total),
			detail: format!("{} points", grouped(outcome.total_points)).into(),
			color: outcome_color(&outcome.color).into(),
			number: Some(at + 1),
			is_own: own == Some(&outcome.id),
			has_won: winner == Some(&outcome.id),
			is_selected: false,
			on_click: None,
		})
}

/// Says how `prediction` stands.
pub(super) fn status(prediction: &Prediction, now: Timestamp) -> SharedString {
	match phase(prediction, now) {
		Phase::Open => time_frame(prediction).countdown(now),
		Phase::Locked => "Closed, waiting for the result".into(),
		Phase::Canceled => "Canceled, all points are returned".into(),
		Phase::Resolved => {
			let mut outcomes = prediction.outcomes.iter();
			let winner = prediction.winning_outcome_id.as_ref();
			match outcomes.find(|outcome| Some(&outcome.id) == winner) {
				Some(winner) => format!("Winner: {}", winner.title).into(),
				None => "Ended".into(),
			}
		}
	}
}

/// The color that Twitch gives to an outcome that it calls `color`.
fn outcome_color(color: &str) -> Rgba {
	match color {
		"PINK" => rgb(0xe4_6b_d4),
		_ => rgb(0x55_af_ff),
	}
}

/// The points spent on all outcomes of `prediction`.
fn total_points(prediction: &Prediction) -> u64 {
	let points = prediction
		.outcomes
		.iter()
		.map(|outcome| outcome.total_points);
	points.fold(0, u64::saturating_add)
}

/// Says how many are for `outcome` with how much of the `total`, and what it pays.
fn detail(outcome: &PredictionOutcome, total: u64) -> SharedString {
	let people = match outcome.total_users {
		1 => "1 person".to_owned(),
		users => format!("{} people", grouped(users)),
	};
	let points = grouped(outcome.total_points);
	let ratio = return_ratio(outcome.total_points, total);
	let top = outcome.top_predictors.iter().max_by_key(|top| top.points);
	let top = top.and_then(|top| {
		let name = top.name.as_ref()?;
		Some(format!(" · Top: {name} with {}", grouped(top.points)))
	});
	let top = top.unwrap_or_default();
	format!("{points} points · {people} · Pays {ratio}{top}").into()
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
