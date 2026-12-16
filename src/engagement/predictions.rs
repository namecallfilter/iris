//! The state of a channel's predictions.

use std::collections::HashMap;

use gpui::SharedString;
use jiff::Timestamp;
use uuid::Uuid;

use super::format::failure;
use super::timing::{TimeFrame, result_leaves_at};
use crate::api::{
	ApiError, MakePrediction, PlacedPrediction, Prediction, PredictionSelf, PredictionState,
	PredictionStatus,
};

/// The most points that Twitch lets a user spend on one prediction.
pub(super) const MAX_POINTS: u64 = 250_000;

/// The predictions of a channel. They have the user's points as soon as the user spends them, and
/// lose them again if Twitch does not take them.
#[derive(Debug, Default)]
pub(super) struct Predictions {
	state: Option<PredictionState>,
	/// The state without the points that Twitch has yet to confirm.
	before_wager: Option<PredictionState>,
	is_accepting_terms: bool,
	/// The wagers that failed, though Twitch may have taken them.
	unconfirmed: Vec<MakePrediction>,
	/// The IDs of the predictions that the user closed, and whether each was over by then.
	dismissed: HashMap<String, IsOver>,
	error: Option<SharedString>,
}

type IsOver = bool;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
	/// Viewers can predict.
	Open,
	/// Viewers wait for the outcome.
	Locked,
	Resolved,
	/// Viewers got their points back.
	Canceled,
}

impl Phase {
	pub fn is_over(self) -> IsOver {
		matches!(self, Self::Resolved | Self::Canceled)
	}
}

/// What the user can do in a prediction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wagering {
	/// The user has to accept Twitch's terms first.
	NeedsTerms,
	/// The user can spend up to `max` points.
	Points { max: u64 },
	/// The user's region allows no points, so the user can only say what they predict.
	WithoutPoints,
	/// The user cannot predict, for the reason that this gives them.
	Unavailable(&'static str),
}

/// When viewers can predict, unless the channel locks `prediction` before that.
pub(super) fn time_frame(prediction: &Prediction) -> TimeFrame {
	TimeFrame::new(prediction.created_at, prediction.window_seconds)
}

pub(super) fn phase(prediction: &Prediction, now: Timestamp) -> Phase {
	match prediction.status {
		PredictionStatus::Active if time_frame(prediction).is_open(now) => Phase::Open,
		PredictionStatus::Active | PredictionStatus::Locked | PredictionStatus::Unknown => {
			Phase::Locked
		}
		PredictionStatus::ResolvePending | PredictionStatus::Resolved => Phase::Resolved,
		PredictionStatus::CancelPending | PredictionStatus::Canceled => Phase::Canceled,
	}
}

impl Predictions {
	pub fn loaded(&mut self, state: PredictionState) {
		let before = self.state.as_ref();
		if before.is_none_or(|before| !own(before).eq(own(&state))) {
			self.error = None;
		}
		if let Some(before) = before {
			// Once Twitch has taken a wager after all, the same one again is a new one.
			self.unconfirmed
				.retain(|wager| placed(before, &wager.event_id) == placed(&state, &wager.event_id));
		}
		self.state = Some(state);
	}

	/// The prediction that runs, or the one that has just ended, unless the user has closed it.
	pub fn shown(&self, now: Timestamp) -> Option<&Prediction> {
		let mut predictions = self.state.iter().flat_map(|state| &state.events);
		predictions.find(|prediction| {
			let is_over = phase(prediction, now).is_over();
			let is_news = match prediction.ended_at {
				_ if !is_over => true,
				Some(ended_at) => now < result_leaves_at(ended_at),
				// Twitch is still at it.
				None => matches!(
					prediction.status,
					PredictionStatus::ResolvePending | PredictionStatus::CancelPending
				),
			};
			is_news && self.dismissed.get(&prediction.id) != Some(&is_over)
		})
	}

	pub fn find(&self, id: &str) -> Option<&Prediction> {
		let mut predictions = self.state.iter().flat_map(|state| &state.events);
		predictions.find(|prediction| prediction.id == id)
	}

	/// The user's channel points.
	pub fn balance(&self) -> Option<u64> {
		self.state.as_ref()?.balance
	}

	/// Whether Twitch has yet to confirm the points or the user's consent to the terms.
	pub fn is_waiting(&self) -> bool {
		self.before_wager.is_some() || self.is_accepting_terms
	}

	/// Why what the user last did here failed.
	pub fn error(&self) -> Option<&SharedString> {
		self.error.as_ref()
	}

	/// What the user can do in the prediction `id`.
	pub fn wagering(&self, id: &str, now: Timestamp) -> Wagering {
		let (Some(state), Some(prediction)) = (&self.state, self.find(id)) else {
			return Wagering::Unavailable("This prediction is gone.");
		};
		if phase(prediction, now) != Phase::Open {
			return Wagering::Unavailable("Predictions are closed.");
		}
		let Some(viewer_id) = &state.viewer_id else {
			return Wagering::Unavailable("Sign in to predict.");
		};
		if *viewer_id == state.channel_id {
			return Wagering::Unavailable("You cannot predict on your own channel.");
		}
		let Some(own) = &prediction.own else {
			return Wagering::Unavailable("Your prediction details are unavailable.");
		};
		let is_without_points = match own.restriction.as_deref() {
			None => false,
			Some("REGION_LOCKED" | "CATEGORY_REGION_LOCKED") => true,
			Some(_) => {
				return Wagering::Unavailable("Twitch restricts who can predict here.");
			}
		};
		let wagering = if is_without_points {
			if own.placed.is_some() {
				return Wagering::Unavailable("You have predicted.");
			}
			Wagering::WithoutPoints
		} else {
			let Some(balance) = state.balance else {
				return Wagering::Unavailable("Your Channel Points are unavailable.");
			};
			let spent = own.placed.as_ref().map_or(0, |placed| placed.points);
			let left = MAX_POINTS.saturating_sub(spent);
			if left == 0 {
				return Wagering::Unavailable("You have spent the most points that Twitch allows.");
			}
			if balance == 0 {
				return Wagering::Unavailable("You have no Channel Points to predict with.");
			}
			Wagering::Points {
				max: balance.min(left),
			}
		};
		if state.has_accepted_terms {
			wagering
		} else {
			Wagering::NeedsTerms
		}
	}

	/// Starts to accept Twitch's terms, and returns whether they have to be.
	pub fn accept_terms(&mut self) -> bool {
		let state = self.state.as_ref();
		let is_needed = state.is_some_and(|state| !state.has_accepted_terms) && !self.is_waiting();
		if is_needed {
			self.is_accepting_terms = true;
			self.error = None;
		}
		is_needed
	}

	pub fn terms_settled(&mut self, result: Result<(), ApiError>) {
		self.is_accepting_terms = false;
		match (result, &mut self.state) {
			(Ok(()), Some(state)) => state.has_accepted_terms = true,
			(Ok(()), None) => {}
			(Err(error), _) => {
				self.error = Some(failure("Could not accept the terms.", &error));
			}
		}
	}

	/// Spends `points` on the outcome `outcome_id` of the prediction `id`, and returns that for
	/// Twitch to confirm. Returns `None` if the user cannot.
	pub fn wager(
		&mut self, id: &str, outcome_id: &str, points: u64, now: Timestamp,
	) -> Option<MakePrediction> {
		let is_allowed = match self.wagering(id, now) {
			Wagering::Points { max } => (1..=max).contains(&points),
			Wagering::WithoutPoints => points == 0,
			Wagering::NeedsTerms | Wagering::Unavailable(_) => false,
		};
		if !is_allowed || self.is_waiting() {
			return None;
		}
		let mut state = self.state.clone()?;
		let prediction = (state.events.iter_mut()).find(|prediction| prediction.id == id)?;
		let placed = &mut prediction.own.as_mut()?.placed;
		if !can_choose(placed.as_ref(), outcome_id) {
			return None;
		}
		let outcome = (prediction.outcomes.iter_mut()).find(|outcome| outcome.id == outcome_id)?;
		outcome.total_points += points;
		if let Some(placed) = placed {
			placed.points += points;
		} else {
			outcome.total_users += 1;
			*placed = Some(PlacedPrediction {
				outcome_id: Some(outcome_id.to_owned()),
				points,
				points_won: None,
			});
		}
		state.balance = state.balance.map(|balance| balance - points);
		let repeated = self.unconfirmed.iter().find(|wager| {
			wager.event_id == id && wager.outcome_id == outcome_id && wager.points == points
		});
		let wager = MakePrediction {
			event_id: id.to_owned(),
			outcome_id: outcome_id.to_owned(),
			points,
			transaction_id: repeated.map_or_else(
				|| Uuid::new_v4().to_string(),
				|wager| wager.transaction_id.clone(),
			),
		};
		self.before_wager = self.state.replace(state);
		self.error = None;
		Some(wager)
	}

	/// Keeps `wager` if Twitch confirmed it, and takes it back otherwise.
	pub fn wager_settled(&mut self, wager: MakePrediction, result: Result<(), ApiError>) {
		let before_wager = self.before_wager.take();
		self.unconfirmed.retain(|failed| *failed != wager);
		if let Err(error) = result {
			self.state = before_wager;
			self.unconfirmed.push(wager);
			self.error = Some(failure("Could not confirm your prediction.", &error));
		}
	}

	pub fn dismiss(&mut self, id: &str, now: Timestamp) {
		if let Some(prediction) = self.find(id) {
			let is_over = phase(prediction, now).is_over();
			self.dismissed.insert(id.to_owned(), is_over);
		}
	}
}

/// What the user did in each prediction.
fn own(state: &PredictionState) -> impl Iterator<Item = (&String, Option<&PredictionSelf>)> {
	let predictions = state.events.iter();
	predictions.map(|prediction| (&prediction.id, prediction.own.as_ref()))
}

/// What the user spent on the prediction `id`.
fn placed<'a>(state: &'a PredictionState, id: &str) -> Option<&'a PlacedPrediction> {
	let (_, own) = own(state).find(|(event_id, _)| *event_id == id)?;
	own?.placed.as_ref()
}

/// Whether a user who has `placed` points can spend more on `outcome_id`.
pub(super) fn can_choose(placed: Option<&PlacedPrediction>, outcome_id: &str) -> bool {
	let chosen = placed.and_then(|placed| placed.outcome_id.as_deref());
	chosen.is_none_or(|chosen| chosen == outcome_id)
}

#[cfg(test)]
mod tests {
	use jiff::SignedDuration;

	use super::*;
	use crate::api::PredictionOutcome;
	use crate::engagement::timing::RESULT_TIME;

	const SECOND: SignedDuration = SignedDuration::from_secs(1);

	fn start() -> Timestamp {
		Timestamp::from_second(1_000_000).unwrap()
	}

	/// A prediction that is open for 60 seconds, and that the user has not spent points on.
	fn prediction(id: &str) -> Prediction {
		let outcome = |id: &str, total_points| PredictionOutcome {
			id: id.to_owned(),
			title: id.to_uppercase(),
			color: "BLUE".to_owned(),
			total_points,
			total_users: 1,
			top_predictors: Vec::new(),
		};
		Prediction {
			id: id.to_owned(),
			title: "Title".to_owned(),
			status: PredictionStatus::Active,
			created_at: start(),
			window_seconds: 60,
			ended_at: None,
			outcomes: vec![outcome("yes", 100), outcome("no", 300)],
			winning_outcome_id: None,
			own: Some(PredictionSelf {
				restriction: None,
				placed: None,
			}),
		}
	}

	fn state() -> PredictionState {
		PredictionState {
			channel_id: "1".to_owned(),
			events: vec![prediction("p")],
			viewer_id: Some("2".to_owned()),
			balance: Some(1_000),
			has_accepted_terms: true,
		}
	}

	fn with_prediction(change: impl FnOnce(&mut Prediction)) -> PredictionState {
		let mut state = state();
		change(&mut state.events[0]);
		state
	}

	fn spent(outcome_id: &str, points: u64) -> PredictionSelf {
		PredictionSelf {
			restriction: None,
			placed: Some(PlacedPrediction {
				outcome_id: Some(outcome_id.to_owned()),
				points,
				points_won: None,
			}),
		}
	}

	fn predictions(state: PredictionState) -> Predictions {
		let mut predictions = Predictions::default();
		predictions.loaded(state);
		predictions
	}

	fn refused() -> ApiError {
		ApiError::Rejected {
			operation: "MakePrediction",
			code: Some("NOT_ENOUGH_POINTS".to_owned()),
		}
	}

	#[test]
	fn points_are_spent_at_once_and_stay_so_once_twitch_confirms_it() {
		let mut predictions = predictions(state());
		let wager = predictions.wager("p", "yes", 250, start()).unwrap();
		assert_eq!(wager.points, 250);
		assert!(predictions.is_waiting());
		assert_eq!(predictions.wager("p", "yes", 1, start()), None);
		let expected = PredictionState {
			balance: Some(750),
			..with_prediction(|prediction| {
				prediction.outcomes[0].total_points = 350;
				prediction.outcomes[0].total_users = 2;
				prediction.own = Some(spent("yes", 250));
			})
		};
		assert_eq!(predictions.state, Some(expected));

		predictions.wager_settled(wager, Ok(()));
		assert!(!predictions.is_waiting());
		assert_eq!(predictions.wager("p", "no", 10, start()), None);
		predictions.wager("p", "yes", 10, start()).unwrap();
		let outcome = &predictions.find("p").unwrap().outcomes[0];
		assert_eq!((outcome.total_points, outcome.total_users), (360, 2));
		assert_eq!(predictions.find("p").unwrap().own, Some(spent("yes", 260)));
		assert_eq!(predictions.balance(), Some(740));
	}

	#[test]
	fn points_that_twitch_refuses_come_back_and_are_tried_again_as_the_same() {
		let mut predictions = predictions(state());
		let wager = predictions.wager("p", "yes", 250, start()).unwrap();
		predictions.wager_settled(wager.clone(), Err(refused()));
		assert_eq!(predictions.state, Some(state()));
		let error = predictions.error().unwrap().clone();
		assert!(error.contains("NOT_ENOUGH_POINTS"), "{error}");

		predictions.loaded(state());
		assert_eq!(predictions.error(), Some(&error), "nothing has changed");
		let other = predictions.wager("p", "yes", 100, start()).unwrap();
		assert_ne!(other.transaction_id, wager.transaction_id);
		assert_eq!(predictions.error(), None);
		predictions.wager_settled(other, Err(refused()));
		assert_eq!(
			predictions.wager("p", "yes", 250, start()),
			Some(wager.clone())
		);
		predictions.wager_settled(wager, Ok(()));
		predictions.loaded(with_prediction(|prediction| {
			prediction.own = Some(spent("yes", 250));
		}));
		assert_eq!(predictions.error(), None);
	}

	#[test]
	fn a_wager_that_counted_after_all_is_not_the_next_one() {
		let mut predictions = predictions(state());
		let lost = predictions.wager("p", "yes", 250, start()).unwrap();
		predictions.wager_settled(lost.clone(), Err(ApiError::Status(503)));
		predictions.loaded(with_prediction(|prediction| {
			prediction.own = Some(spent("yes", 250));
		}));
		let added = predictions.wager("p", "yes", 250, start()).unwrap();
		assert_ne!(added.transaction_id, lost.transaction_id);
	}

	#[test]
	fn nobody_predicts_before_the_terms_are_accepted() {
		let unaccepted = PredictionState {
			has_accepted_terms: false,
			..state()
		};
		let mut predictions = predictions(unaccepted);
		assert_eq!(predictions.wagering("p", start()), Wagering::NeedsTerms);
		assert_eq!(predictions.wager("p", "yes", 10, start()), None);

		assert!(predictions.accept_terms());
		assert!(predictions.is_waiting());
		assert!(!predictions.accept_terms(), "one request runs at a time");
		predictions.terms_settled(Err(refused()));
		assert!(!predictions.is_waiting());
		assert!(predictions.error().is_some());
		assert_eq!(predictions.wagering("p", start()), Wagering::NeedsTerms);

		assert!(predictions.accept_terms());
		assert_eq!(predictions.error(), None);
		predictions.terms_settled(Ok(()));
		assert!(!predictions.accept_terms());
		assert!(predictions.wager("p", "yes", 10, start()).is_some());
	}

	#[test]
	fn a_wager_is_within_what_the_user_has_and_twitch_allows() {
		let rich = PredictionState {
			balance: Some(1_000_000),
			..with_prediction(|prediction| prediction.own = Some(spent("yes", 249_000)))
		};
		for (state, max) in [(state(), 1_000), (rich, 1_000)] {
			let mut predictions = predictions(state);
			assert_eq!(predictions.wagering("p", start()), Wagering::Points { max });
			assert_eq!(predictions.wager("p", "yes", 0, start()), None);
			assert_eq!(predictions.wager("p", "yes", max + 1, start()), None);
			assert_eq!(predictions.wager("p", "maybe", 1, start()), None);
			assert!(predictions.wager("p", "yes", max, start()).is_some());
		}
	}

	#[test]
	fn a_region_without_points_can_predict_once() {
		let locked = with_prediction(|prediction| {
			prediction.own = Some(PredictionSelf {
				restriction: Some("REGION_LOCKED".to_owned()),
				placed: None,
			});
		});
		let mut predictions = predictions(locked);
		assert_eq!(predictions.wagering("p", start()), Wagering::WithoutPoints);
		assert_eq!(predictions.wager("p", "no", 10, start()), None);
		let wager = predictions.wager("p", "no", 0, start()).unwrap();
		predictions.wager_settled(wager, Ok(()));
		assert_eq!(predictions.balance(), Some(1_000));
		assert_eq!(
			predictions.wagering("p", start()),
			Wagering::Unavailable("You have predicted.")
		);
	}

	#[test]
	fn only_viewers_who_may_predict_can() {
		let restricted = with_prediction(|prediction| {
			prediction.own = Some(PredictionSelf {
				restriction: Some("SUBSCRIBERS_ONLY".to_owned()),
				placed: None,
			});
		});
		for (state, why) in [
			(
				PredictionState {
					viewer_id: None,
					..state()
				},
				"Sign in to predict.",
			),
			(
				PredictionState {
					viewer_id: Some("1".to_owned()),
					..state()
				},
				"You cannot predict on your own channel.",
			),
			(
				PredictionState {
					balance: Some(0),
					..state()
				},
				"You have no Channel Points to predict with.",
			),
			(
				with_prediction(|prediction| prediction.own = None),
				"Your prediction details are unavailable.",
			),
			(
				with_prediction(|prediction| prediction.own = Some(spent("yes", MAX_POINTS))),
				"You have spent the most points that Twitch allows.",
			),
			(restricted, "Twitch restricts who can predict here."),
			(
				with_prediction(|prediction| prediction.status = PredictionStatus::Locked),
				"Predictions are closed.",
			),
		] {
			let wagering = predictions(state).wagering("p", start());
			assert_eq!(wagering, Wagering::Unavailable(why));
		}
	}

	#[test]
	fn a_prediction_locks_at_the_end_of_its_window() {
		let mut predictions = predictions(state());
		let locks_at = start() + SECOND * 60;
		assert!(predictions.wager("p", "yes", 1, locks_at).is_none());
		let shown = predictions.shown(locks_at).unwrap();
		assert_eq!(phase(shown, locks_at), Phase::Locked);
		assert_eq!(phase(shown, locks_at - SECOND), Phase::Open);
	}

	#[test]
	fn a_prediction_that_ended_leaves_after_a_while() {
		let ended_at = start() + SECOND * 90;
		for status in [PredictionStatus::Resolved, PredictionStatus::Canceled] {
			let predictions = predictions(with_prediction(|prediction| {
				prediction.status = status;
				prediction.ended_at = Some(ended_at);
			}));
			assert!(predictions.shown(ended_at + RESULT_TIME - SECOND).is_some());
			assert_eq!(predictions.shown(ended_at + RESULT_TIME), None);
		}
	}

	#[test]
	fn a_prediction_that_the_user_closed_is_back_with_its_result() {
		let mut predictions = predictions(state());
		predictions.dismiss("p", start());
		predictions.loaded(state());
		assert_eq!(predictions.shown(start()), None);

		let resolved = with_prediction(|prediction| {
			prediction.status = PredictionStatus::Resolved;
			prediction.ended_at = Some(start());
		});
		predictions.loaded(resolved);
		assert!(predictions.shown(start()).is_some());
		predictions.dismiss("p", start());
		assert_eq!(predictions.shown(start()), None);
	}

	#[test]
	fn the_prediction_that_runs_is_shown_before_the_last_result() {
		let mut resolved = prediction("old");
		resolved.status = PredictionStatus::Resolved;
		resolved.ended_at = Some(start());
		let mut state = state();
		state.events.push(resolved);
		let mut predictions = predictions(state);
		assert_eq!(predictions.shown(start()).unwrap().id, "p");
		predictions.dismiss("p", start());
		assert_eq!(predictions.shown(start()).unwrap().id, "old");
	}
}
