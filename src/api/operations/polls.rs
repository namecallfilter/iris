use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::super::{ApiError, Auth, Operation};
use super::chat::ChatBan;
use super::data::{
	Balance, ChannelData, CommunityPoints, CurrentUserData, Id, MutationError, SelfEdge, UserData,
};

/// The poll that a channel shows, and what the signed-in user can do in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewablePoll {
	pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollState {
	pub channel_id: String,
	pub poll: Option<Poll>,
	/// The signed-in user.
	pub viewer_id: Option<String>,
	/// The user's channel points.
	pub balance: Option<u64>,
	pub ban: Option<ChatBan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Poll {
	pub id: String,
	pub title: String,
	pub status: PollStatus,
	pub started_at: Timestamp,
	pub duration_seconds: u64,
	/// The channel that started the poll, which can be another one in a shared chat.
	pub owner_id: Option<String>,
	pub votes: u64,
	pub choices: Vec<PollChoice>,
	pub allows_several_choices: bool,
	/// The price of an additional vote in channel points, if the channel sells them.
	pub extra_vote_cost: Option<u64>,
	/// Is `None` if Twitch does not say how the user voted.
	pub voter: Option<PollVoter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PollStatus {
	Active,
	Completed,
	Terminated,
	/// One that viewers do not see, such as `ARCHIVED` or `MODERATED`.
	#[serde(other)]
	Hidden,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollChoice {
	pub id: String,
	pub title: String,
	pub votes: u64,
}

/// How the signed-in user voted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PollVoter {
	/// The votes that did not cost anything.
	pub free_votes: u64,
	pub choice_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewablePollData {
	#[serde(flatten)]
	channel: UserData<PollChannel>,
	#[serde(flatten)]
	viewer: CurrentUserData<Id>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PollChannel {
	id: String,
	#[serde(flatten)]
	standing: SelfEdge<Standing>,
	#[serde(flatten)]
	points: ChannelData<SelfEdge<CommunityPoints<Balance>>>,
	viewable_poll: Option<PollFields>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Standing {
	ban_status: Option<ChatBan>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PollFields {
	id: String,
	title: String,
	status: PollStatus,
	started_at: Timestamp,
	duration_seconds: u64,
	owned_by: Option<Id>,
	votes: Votes,
	choices: Vec<ChoiceFields>,
	settings: PollSettings,
	#[serde(flatten)]
	own: SelfEdge<OwnVotes>,
}

#[derive(Debug, Deserialize)]
struct Votes {
	total: u64,
}

#[derive(Debug, Deserialize)]
struct ChoiceFields {
	id: String,
	title: String,
	votes: Votes,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PollSettings {
	multichoice: Multichoice,
	community_points_votes: PointsVotes,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Multichoice {
	is_enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PointsVotes {
	is_enabled: bool,
	cost: u64,
}

#[derive(Debug, Deserialize)]
struct OwnVotes {
	/// Is `None` if the user has not voted.
	voter: Option<VoterFields>,
}

#[derive(Debug, Deserialize)]
struct VoterFields {
	votes: BaseVotes,
	choices: Vec<VotedChoice>,
}

#[derive(Debug, Deserialize)]
struct BaseVotes {
	base: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VotedChoice {
	poll_choice: Option<Id>,
}

impl From<PollFields> for Poll {
	fn from(fields: PollFields) -> Self {
		let choices = fields.choices.into_iter().map(|choice| PollChoice {
			id: choice.id,
			title: choice.title,
			votes: choice.votes.total,
		});
		let voter = fields.own.own.map(|own| match own.voter {
			None => PollVoter::default(),
			Some(voter) => PollVoter {
				free_votes: voter.votes.base,
				choice_ids: voted_ids(voter.choices).collect(),
			},
		});
		let points_votes = fields.settings.community_points_votes;
		Self {
			id: fields.id,
			title: fields.title,
			status: fields.status,
			started_at: fields.started_at,
			duration_seconds: fields.duration_seconds,
			owner_id: fields.owned_by.map(|owner| owner.id),
			votes: fields.votes.total,
			choices: choices.collect(),
			allows_several_choices: fields.settings.multichoice.is_enabled,
			extra_vote_cost: points_votes.is_enabled.then_some(points_votes.cost),
			voter,
		}
	}
}

fn voted_ids(choices: Vec<VotedChoice>) -> impl Iterator<Item = String> {
	let choices = choices.into_iter();
	choices.filter_map(|choice| choice.poll_choice.map(|choice| choice.id))
}

impl Operation for ViewablePoll {
	type Data = ViewablePollData;
	type Output = PollState;

	const DOCUMENT: &'static str = include_str!("graphql/ViewablePoll.graphql");
	const NAME: &'static str = "ViewablePoll";

	fn auth(&self) -> Auth {
		Auth::Optional
	}

	fn variables(&self) -> Value {
		json!({"login": self.login})
	}

	fn output(&self, data: ViewablePollData) -> Result<PollState, ApiError> {
		let channel = data.channel.user.ok_or(ApiError::NotFound(Self::NAME))?;
		let own = channel.points.channel.and_then(|channel| channel.own);
		let points = own.and_then(|own| own.community_points);
		Ok(PollState {
			channel_id: channel.id,
			poll: channel.viewable_poll.map(Poll::from),
			viewer_id: data.viewer.current_user.map(|viewer| viewer.id),
			balance: points.map(|points| points.balance),
			ban: channel.standing.own.and_then(|own| own.ban_status),
		})
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoteInPoll {
	pub poll_id: String,
	pub choice_id: String,
	/// The signed-in user.
	pub viewer_id: String,
	/// A new ID. Twitch counts votes with the same one once, so a retry must reuse it.
	pub vote_id: String,
	/// What the vote costs in channel points, or `None` for the free vote.
	pub points: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoteInPollData {
	vote_in_poll: Option<VotePayload>,
}

#[derive(Debug, Deserialize)]
struct VotePayload {
	error: Option<MutationError>,
	voter: Option<ConfirmedVoter>,
}

#[derive(Debug, Deserialize)]
struct ConfirmedVoter {
	choices: Vec<VotedChoice>,
}

impl Operation for VoteInPoll {
	type Data = VoteInPollData;
	type Output = ();

	const DOCUMENT: &'static str = include_str!("graphql/VoteInPoll.graphql");
	const NAME: &'static str = "VoteInPoll";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({
			"input": {
				"pollID": self.poll_id,
				"choiceID": self.choice_id,
				"userID": self.viewer_id,
				"voteID": self.vote_id,
				"tokens": self.points.map(|points| json!({"channelPoints": points})),
			},
		})
	}

	fn output(&self, data: VoteInPollData) -> Result<(), ApiError> {
		let payload = data.vote_in_poll.ok_or(ApiError::Incomplete(Self::NAME))?;
		MutationError::check(payload.error, Self::NAME)?;
		let choices = payload.voter.map_or_else(Vec::new, |voter| voter.choices);
		if voted_ids(choices).any(|id| id == self.choice_id) {
			Ok(())
		} else {
			Err(ApiError::Rejected {
				operation: Self::NAME,
				code: None,
			})
		}
	}
}
