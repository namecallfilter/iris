use gpui::components::{Button, ModalBottomSheet, SheetState};
use gpui::prelude::*;
use gpui::{Context, Entity, Subscription, Window, div};
use jiff::Timestamp;

use super::EngagementController;
use super::outcomes::{outcomes, status, total_points};
use super::parts::{Contender, ContenderRow, ErrorText, Split, contender_rows};
use super::predictions::{Phase, phase, time_frame};
use super::wager_form::WagerForm;
use crate::ui::{Highlight, HighlightCard, compact_count, grouped, spacing};

/// The prediction of the channel, whose card in the deck above the chat opens the sheet in which the
/// user can spend points on it, which is what the view shows. The card shows the result for a while
/// once the prediction has ended.
#[derive(Debug)]
pub struct PredictionCard {
	controller: Entity<EngagementController>,
	/// The ID of the prediction that the user minimized.
	minimized: Option<String>,
	sheet: Option<Sheet>,
	_predictions: Subscription,
}

#[derive(Debug)]
struct Sheet {
	prediction_id: String,
	state: Entity<SheetState>,
	form: Entity<WagerForm>,
}

impl PredictionCard {
	#[must_use]
	pub fn new(controller: Entity<EngagementController>, cx: &mut Context<Self>) -> Self {
		let predictions = cx.observe(&controller, |this, controller, cx| {
			let watched = controller.read(cx).watched();
			let is_gone = this.sheet.as_ref().is_some_and(|sheet| {
				watched.is_none_or(|watched| {
					let prediction = watched.predictions.find(&sheet.prediction_id);
					prediction.is_none()
				})
			});
			if is_gone {
				this.sheet = None;
				cx.notify();
			}
		});
		Self {
			controller,
			minimized: None,
			sheet: None,
			_predictions: predictions,
		}
	}

	fn open(&mut self, prediction_id: String, cx: &mut Context<Self>) {
		let controller = self.controller.clone();
		self.sheet = Some(Sheet {
			state: cx.new(|cx| SheetState::new(cx).skip_partially_expanded()),
			form: cx.new(|cx| WagerForm::new(controller, prediction_id.clone(), cx)),
			prediction_id,
		});
		cx.notify();
	}

	/// The card of the prediction that is shown, if there is one, for the deck above the chat.
	#[must_use]
	pub fn highlight(&self, cx: &Context<Self>) -> Option<Highlight> {
		let now = Timestamp::now();
		let predictions = &self.controller.read(cx).watched()?.predictions;
		let prediction = predictions.shown(now)?;
		let phase = phase(prediction, now);
		let is_open = phase == Phase::Open;
		let is_minimized = self.minimized.as_ref() == Some(&prediction.id);
		let has_placed = (prediction.own.as_ref()).is_some_and(|own| own.placed.is_some());
		let open = if is_open && !has_placed {
			Button::filled("open", "Predict")
		} else {
			Button::tonal("open", "See details")
		};
		let outcomes = outcomes(prediction, now);
		let body = |outcomes: Vec<Contender>| {
			let rows = outcomes.into_iter().enumerate();
			let rows = rows.map(|(at, contender)| ContenderRow {
				id: ("outcome", at).into(),
				detail: format!("{} points", grouped(contender.amount)).into(),
				contender,
				is_selected: false,
				on_click: None,
			});
			div()
				.flex()
				.flex_col()
				.gap(spacing::SM)
				.child(contender_rows(rows))
				.children(predictions.error().cloned().map(ErrorText))
		};
		let verb = if is_minimized { "Expand" } else { "Minimize" };
		let minimized = (!is_minimized).then(|| prediction.id.clone());
		let (opened, closed) = (prediction.id.clone(), prediction.id.clone());
		let status = status(prediction, now);
		let points = compact_count(total_points(prediction));
		let card = HighlightCard::new("prediction", prediction.title.clone())
			.action(open.on_click(cx.listener(move |this, _, _, cx| this.open(opened.clone(), cx))))
			.on_toggle(
				format!("{verb} prediction"),
				cx.listener(move |this, _, _, cx| {
					this.minimized.clone_from(&minimized);
					cx.notify();
				}),
			)
			.on_close(
				"Close prediction",
				cx.listener(move |this, _, _, cx| {
					(this.controller).update(cx, |controller, cx| {
						controller.dismiss_prediction(&closed, cx);
					});
				}),
			)
			.status(format!("{status} · {points} points"))
			.summary(Split(outcomes.clone()))
			.when(!is_minimized, |card| card.body(body(outcomes)))
			.when(is_open, |card| card.time(time_frame(prediction).range()));
		// A result is news of its own, which comes to the front of the deck.
		let ended_at = prediction.ended_at.filter(|_| phase.is_over());
		Some(Highlight {
			key: format!("prediction-{}", prediction.id).into(),
			since: Some(ended_at.unwrap_or(prediction.created_at)),
			card,
		})
	}
}

impl Render for PredictionCard {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let sheet = self.sheet.as_ref().map(|sheet| {
			let closed = cx.listener(|this, _, _, cx| {
				this.sheet = None;
				cx.notify();
			});
			ModalBottomSheet::new(&sheet.state, closed)
				.pane_title("Prediction")
				.child(sheet.form.clone())
		});
		div().children(sheet)
	}
}
