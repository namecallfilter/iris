use serde::Deserialize;
use serde_json::{Value, json};

use super::super::{ApiError, Auth, Operation};
use super::data::{ChannelData, CommunityPoints, Id, MutationError, SelfEdge, UserData};

/// The channel points bonus that the user can claim, or `None` if there is none right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableChannelPoints {
	pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelPointsClaim {
	pub channel_id: String,
	pub claim_id: String,
}

#[derive(Debug, Deserialize)]
pub struct PointsChannel {
	id: String,
	#[serde(flatten)]
	own: SelfEdge<CommunityPoints<AvailableClaim>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AvailableClaim {
	available_claim: Option<Id>,
}

impl Operation for AvailableChannelPoints {
	type Data = UserData<ChannelData<PointsChannel>>;
	type Output = Option<ChannelPointsClaim>;

	const DOCUMENT: &'static str = include_str!("graphql/AvailableChannelPoints.graphql");
	const NAME: &'static str = "AvailableChannelPoints";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"login": self.login})
	}

	fn output(&self, data: Self::Data) -> Result<Option<ChannelPointsClaim>, ApiError> {
		let user = data.user.ok_or(ApiError::NotFound(Self::NAME))?;
		let channel = user.channel.ok_or(ApiError::Incomplete(Self::NAME))?;
		let points = channel.own.own.and_then(|own| own.community_points);
		let claim = points.and_then(|points| points.available_claim);
		Ok(claim.map(|claim| ChannelPointsClaim {
			channel_id: channel.id,
			claim_id: claim.id,
		}))
	}
}

/// Claims a bonus, and returns how many channel points it was worth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimChannelPoints(pub ChannelPointsClaim);

#[derive(Debug, Deserialize)]
pub struct ClaimChannelPointsData {
	#[serde(rename = "claimCommunityPoints")]
	payload: Option<ClaimPayload>,
}

#[derive(Debug, Deserialize)]
struct ClaimPayload {
	claim: Option<EarnedPoints>,
	error: Option<MutationError>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EarnedPoints {
	points_earned_total: u64,
}

impl Operation for ClaimChannelPoints {
	type Data = ClaimChannelPointsData;
	type Output = u64;

	const DOCUMENT: &'static str = include_str!("graphql/ClaimChannelPoints.graphql");
	const NAME: &'static str = "ClaimChannelPoints";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"channelID": self.0.channel_id, "claimID": self.0.claim_id})
	}

	fn output(&self, data: ClaimChannelPointsData) -> Result<u64, ApiError> {
		let payload = data.payload.ok_or(ApiError::Incomplete(Self::NAME))?;
		MutationError::check(payload.error, Self::NAME)?;
		let claim = payload.claim.ok_or(ApiError::Incomplete(Self::NAME))?;
		Ok(claim.points_earned_total)
	}
}

/// How many streams of a channel in a row the user watched, or `None` if there is no streak.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchStreak {
	pub channel_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchStreakMilestone {
	pub id: String,
	pub streams: u64,
	/// Whether [`ShareWatchStreak`] can post it.
	pub can_share: bool,
}

#[derive(Debug, Deserialize)]
pub struct OwnWatchStreak {
	#[serde(rename = "watchStreakMilestone")]
	streak: Option<CurrentMilestone>,
}

#[derive(Debug, Deserialize)]
struct CurrentMilestone {
	#[serde(rename = "watchStreakMilestone")]
	milestone: MilestoneFields,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MilestoneFields {
	id: String,
	value: String,
	share_status: String,
}

impl Operation for WatchStreak {
	type Data = ChannelData<SelfEdge<OwnWatchStreak>>;
	type Output = Option<WatchStreakMilestone>;

	const DOCUMENT: &'static str = include_str!("graphql/WatchStreak.graphql");
	const NAME: &'static str = "WatchStreak";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"channelID": self.channel_id})
	}

	fn output(&self, data: Self::Data) -> Result<Option<WatchStreakMilestone>, ApiError> {
		let channel = data.channel.ok_or(ApiError::NotFound(Self::NAME))?;
		let Some(streak) = channel.own.and_then(|own| own.streak) else {
			return Ok(None);
		};
		let milestone = streak.milestone;
		let streams = milestone.value.parse();
		let streams = streams.map_err(|_| ApiError::Incomplete(Self::NAME))?;
		Ok((streams > 0).then(|| WatchStreakMilestone {
			id: milestone.id,
			streams,
			can_share: milestone.share_status == "CAN_SHARE",
		}))
	}
}

/// Posts the user's watch streak in the channel's chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareWatchStreak {
	pub channel_id: String,
	pub milestone_id: String,
	/// What the user writes about it. Twitch allows 500 characters.
	pub message: String,
}

#[derive(Debug, Deserialize)]
pub struct ShareWatchStreakData {
	#[serde(rename = "shareViewerMilestone")]
	payload: Option<SharePayload>,
}

#[derive(Debug, Deserialize)]
struct SharePayload {
	error: Option<MutationError>,
}

impl Operation for ShareWatchStreak {
	type Data = ShareWatchStreakData;
	type Output = ();

	const DOCUMENT: &'static str = include_str!("graphql/ShareWatchStreak.graphql");
	const NAME: &'static str = "ShareWatchStreak";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({
			"input": {
				"channelID": self.channel_id,
				"milestoneID": self.milestone_id,
				"messageBody": self.message,
			},
		})
	}

	fn output(&self, data: ShareWatchStreakData) -> Result<(), ApiError> {
		let payload = data.payload.ok_or(ApiError::Incomplete(Self::NAME))?;
		MutationError::check(payload.error, Self::NAME)
	}
}

/// The subscription anniversary that the user can share in a channel's chat, or `None` if there
/// is none right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionAnniversary {
	pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ResubNotification {
	pub id: String,
	#[serde(rename = "cumulativeTenureMonths")]
	pub months: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnResubNotification {
	resub_notification: Option<ResubNotification>,
}

impl Operation for SubscriptionAnniversary {
	type Data = UserData<SelfEdge<OwnResubNotification>>;
	type Output = Option<ResubNotification>;

	const DOCUMENT: &'static str = include_str!("graphql/SubscriptionAnniversary.graphql");
	const NAME: &'static str = "SubscriptionAnniversary";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"login": self.login})
	}

	fn output(&self, data: Self::Data) -> Result<Option<ResubNotification>, ApiError> {
		let channel = data.user.ok_or(ApiError::NotFound(Self::NAME))?;
		Ok(channel.own.and_then(|own| own.resub_notification))
	}
}

/// Posts the user's subscription anniversary in the channel's chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareSubscriptionAnniversary {
	pub login: String,
	pub notification_id: String,
	/// What the user writes about it. Twitch allows 500 characters.
	pub message: String,
}

#[derive(Debug, Deserialize)]
pub struct ShareSubscriptionAnniversaryData {
	#[serde(rename = "useChatNotificationToken")]
	payload: Option<NotificationPayload>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotificationPayload {
	is_success: bool,
}

impl Operation for ShareSubscriptionAnniversary {
	type Data = ShareSubscriptionAnniversaryData;
	type Output = ();

	const DOCUMENT: &'static str = include_str!("graphql/ShareSubscriptionAnniversary.graphql");
	const NAME: &'static str = "ShareSubscriptionAnniversary";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({
			"input": {
				"channelLogin": self.login,
				"tokenID": self.notification_id,
				"message": self.message,
				"includeStreak": false,
			},
		})
	}

	fn output(&self, data: ShareSubscriptionAnniversaryData) -> Result<(), ApiError> {
		if data.payload.is_some_and(|payload| payload.is_success) {
			Ok(())
		} else {
			Err(ApiError::Rejected {
				operation: Self::NAME,
				code: None,
			})
		}
	}
}
