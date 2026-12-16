use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::super::{ApiError, Auth, Operation};
use super::data::{
	Balance, ChannelData, CommunityPoints, CurrentUserData, Id, MutationError, SelfEdge, UserData,
};

/// A channel's predictions, and what the signed-in user can do in them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Predictions {
	pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PredictionState {
	pub channel_id: String,
	/// The predictions that are open, then the locked ones, then the last one that ended.
	pub events: Vec<Prediction>,
	/// The signed-in user.
	pub viewer_id: Option<String>,
	/// The user's channel points.
	pub balance: Option<u64>,
	/// Whether the user accepted the terms of predictions, which Twitch requires to take part.
	pub has_accepted_terms: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prediction {
	pub id: String,
	pub title: String,
	pub status: PredictionStatus,
	pub created_at: Timestamp,
	/// For how long after `created_at` viewers can predict.
	pub window_seconds: u64,
	pub ended_at: Option<Timestamp>,
	pub outcomes: Vec<PredictionOutcome>,
	pub winning_outcome_id: Option<String>,
	/// Is `None` if Twitch does not say how the user takes part.
	pub own: Option<PredictionSelf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PredictionStatus {
	Active,
	Locked,
	ResolvePending,
	Resolved,
	CancelPending,
	Canceled,
	#[serde(other)]
	Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PredictionOutcome {
	pub id: String,
	pub title: String,
	/// `BLUE` or `PINK`.
	pub color: String,
	pub total_points: u64,
	pub total_users: u64,
	/// The users who spent the most, highest first.
	pub top_predictors: Vec<TopPredictor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "TopPredictorFields")]
pub struct TopPredictor {
	pub name: Option<String>,
	pub points: u64,
}

#[derive(Deserialize)]
struct TopPredictorFields {
	user: Option<PredictorName>,
	points: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PredictorName {
	display_name: String,
}

impl From<TopPredictorFields> for TopPredictor {
	fn from(fields: TopPredictorFields) -> Self {
		Self {
			name: fields.user.map(|user| user.display_name),
			points: fields.points,
		}
	}
}

/// How the signed-in user takes part in a prediction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PredictionSelf {
	/// Why the user cannot spend points on it, such as `REGION_LOCKED`.
	pub restriction: Option<String>,
	pub placed: Option<PlacedPrediction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedPrediction {
	pub outcome_id: Option<String>,
	pub points: u64,
	/// Is `None` until the prediction ended.
	pub points_won: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct PredictionsData {
	#[serde(flatten)]
	user: UserData<ChannelData<PredictionChannel>>,
	#[serde(flatten)]
	viewer: CurrentUserData<PredictionViewer>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PredictionChannel {
	id: String,
	active_prediction_events: Option<Vec<EventFields>>,
	locked_prediction_events: Option<Vec<EventFields>>,
	resolved_prediction_events: Option<ResolvedEvents>,
	#[serde(flatten)]
	own: SelfEdge<OwnPredictions>,
}

#[derive(Debug, Deserialize)]
struct ResolvedEvents {
	edges: Vec<ResolvedEvent>,
}

#[derive(Debug, Deserialize)]
struct ResolvedEvent {
	node: EventFields,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventFields {
	id: String,
	title: String,
	status: PredictionStatus,
	created_at: Timestamp,
	ended_at: Option<Timestamp>,
	prediction_window_seconds: u64,
	winning_outcome: Option<Id>,
	outcomes: Vec<PredictionOutcome>,
	#[serde(flatten)]
	own: SelfEdge<OwnEvent>,
}

#[derive(Debug, Deserialize)]
struct OwnEvent {
	restriction: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnPredictions {
	#[serde(flatten)]
	points: CommunityPoints<Balance>,
	recent_predictions: Option<Vec<PlacedFields>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlacedFields {
	event: Option<Id>,
	outcome: Option<Id>,
	points: u64,
	points_won: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PredictionViewer {
	id: String,
	predictions_settings: Option<TermsSettings>,
}

#[derive(Debug, Deserialize)]
struct TermsSettings {
	#[serde(rename = "hasAcceptedTOS")]
	has_accepted_terms: bool,
}

impl EventFields {
	/// Joins the event with what the user predicted in it, if `placed` is known.
	fn into_prediction(self, placed: Option<&[PlacedFields]>) -> Prediction {
		let own = self.own.own.zip(placed).map(|(own, placed)| {
			let placed = placed.iter().find(|placed| {
				let event = placed.event.as_ref();
				event.is_some_and(|event| event.id == self.id)
			});
			PredictionSelf {
				restriction: own.restriction,
				placed: placed.map(|placed| PlacedPrediction {
					outcome_id: placed.outcome.as_ref().map(|outcome| outcome.id.clone()),
					points: placed.points,
					points_won: placed.points_won,
				}),
			}
		});
		Prediction {
			id: self.id,
			title: self.title,
			status: self.status,
			created_at: self.created_at,
			window_seconds: self.prediction_window_seconds,
			ended_at: self.ended_at,
			outcomes: self.outcomes,
			winning_outcome_id: self.winning_outcome.map(|outcome| outcome.id),
			own,
		}
	}
}

impl Operation for Predictions {
	type Data = PredictionsData;
	type Output = PredictionState;

	const DOCUMENT: &'static str = include_str!("graphql/Predictions.graphql");
	const NAME: &'static str = "Predictions";

	fn auth(&self) -> Auth {
		Auth::Optional
	}

	fn variables(&self) -> Value {
		json!({"login": self.login})
	}

	fn output(&self, data: PredictionsData) -> Result<PredictionState, ApiError> {
		let user = data.user.user.ok_or(ApiError::NotFound(Self::NAME))?;
		let channel = user.channel.ok_or(ApiError::Incomplete(Self::NAME))?;
		let (Some(active), Some(locked)) = (
			channel.active_prediction_events,
			channel.locked_prediction_events,
		) else {
			return Err(ApiError::Incomplete(Self::NAME));
		};
		let resolved = channel.resolved_prediction_events;
		let resolved = resolved.into_iter().flat_map(|events| events.edges);
		let (points, placed) = match channel.own.own {
			Some(own) => (own.points.community_points, own.recent_predictions),
			None => (None, None),
		};
		let events = active
			.into_iter()
			.chain(locked)
			.chain(resolved.map(|edge| edge.node))
			.map(|event| event.into_prediction(placed.as_deref()));
		let viewer = data.viewer.current_user;
		let terms = viewer
			.as_ref()
			.and_then(|viewer| viewer.predictions_settings.as_ref());
		Ok(PredictionState {
			channel_id: channel.id,
			events: events.collect(),
			balance: points.map(|points| points.balance),
			has_accepted_terms: terms.is_some_and(|terms| terms.has_accepted_terms),
			viewer_id: viewer.map(|viewer| viewer.id),
		})
	}
}

/// Accepts Twitch's terms of predictions for the user, who must have agreed to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcceptPredictionTerms;

#[derive(Debug, Deserialize)]
pub struct AcceptPredictionTermsData {
	#[serde(rename = "updateUserPredictionSettings")]
	payload: Option<TermsPayload>,
}

#[derive(Debug, Deserialize)]
struct TermsPayload {
	error: Option<MutationError>,
	settings: Option<TermsSettings>,
}

impl Operation for AcceptPredictionTerms {
	type Data = AcceptPredictionTermsData;
	type Output = ();

	const DOCUMENT: &'static str = include_str!("graphql/AcceptPredictionTerms.graphql");
	const NAME: &'static str = "AcceptPredictionTerms";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({})
	}

	fn output(&self, data: AcceptPredictionTermsData) -> Result<(), ApiError> {
		let payload = data.payload.ok_or(ApiError::Incomplete(Self::NAME))?;
		MutationError::check(payload.error, Self::NAME)?;
		if payload
			.settings
			.is_some_and(|settings| settings.has_accepted_terms)
		{
			Ok(())
		} else {
			Err(ApiError::Rejected {
				operation: Self::NAME,
				code: None,
			})
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MakePrediction {
	pub event_id: String,
	pub outcome_id: String,
	/// What to spend on top of what the user already spent on the outcome.
	pub points: u64,
	/// A new ID. Twitch spends points with the same one once, so a retry must reuse it.
	pub transaction_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MakePredictionData {
	make_prediction: Option<PredictionPayload>,
}

#[derive(Debug, Deserialize)]
struct PredictionPayload {
	error: Option<MutationError>,
}

impl Operation for MakePrediction {
	type Data = MakePredictionData;
	type Output = ();

	const DOCUMENT: &'static str = include_str!("graphql/MakePrediction.graphql");
	const NAME: &'static str = "MakePrediction";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({
			"input": {
				"eventID": self.event_id,
				"outcomeID": self.outcome_id,
				"points": self.points,
				"transactionID": self.transaction_id,
			},
		})
	}

	fn output(&self, data: MakePredictionData) -> Result<(), ApiError> {
		let payload = data.make_prediction;
		let payload = payload.ok_or(ApiError::Incomplete(Self::NAME))?;
		MutationError::check(payload.error, Self::NAME)
	}
}
