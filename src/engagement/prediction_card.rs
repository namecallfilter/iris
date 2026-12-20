use gpui::components::{Button, ButtonSize, ModalBottomSheet, SheetState};
use gpui::material_symbols::ONLINE_PREDICTION;
use gpui::prelude::*;
use gpui::{Context, Entity, Subscription, Window, div};
use jiff::Timestamp;

use super::EngagementController;
use super::parts::{ErrorText, EventCard};
use super::predictions::{Phase, phase, time_frame};
use super::wager_form::{WagerForm, outcome_rows, status};
use crate::ui::{Highlight, spacing};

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
		let body = (!is_minimized).then(|| {
			let id = prediction.id.clone();
			let has_placed = (prediction.own.as_ref()).is_some_and(|own| own.placed.is_some());
			let open = if is_open && !has_placed {
				Button::filled("open", "Predict")
			} else {
				Button::tonal("open", "See details")
			};
			div()
				.flex()
				.flex_col()
				.gap(spacing::SM)
				.children(outcome_rows(prediction, now))
				.children(predictions.error().cloned().map(ErrorText))
				.child(
					div()
						.flex()
						.justify_end()
						.child(open.button_size(ButtonSize::Small).on_click(
							cx.listener(move |this, _, _, cx| this.open(id.clone(), cx)),
						)),
				)
				.into_any_element()
		});
		let minimized = (!is_minimized).then(|| prediction.id.clone());
		let closed = prediction.id.clone();
		let status = status(prediction, now);
		let card = EventCard {
			kind: "prediction",
			title: prediction.title.clone().into(),
			status: status.clone(),
			time_left: is_open.then(|| time_frame(prediction).part_left(now)),
			on_minimize: Box::new(cx.listener(move |this, _, _, cx| {
				this.minimized.clone_from(&minimized);
				cx.notify();
			})),
			on_close: Box::new(cx.listener(move |this, _, _, cx| {
				(this.controller).update(cx, |controller, cx| {
					controller.dismiss_prediction(&closed, cx);
				});
			})),
			body,
		};
		// A result is news of its own, which comes to the front of the deck.
		let ended_at = prediction.ended_at.filter(|_| phase.is_over());
		Some(Highlight {
			key: format!("prediction-{}", prediction.id).into(),
			since: Some(ended_at.unwrap_or(prediction.created_at)),
			icon: ONLINE_PREDICTION,
			title: prediction.title.clone().into(),
			detail: status.into_any_element(),
			card: card.into_any_element(),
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
