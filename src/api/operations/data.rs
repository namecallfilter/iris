//! The wrappers that Twitch's answers have in common.

use serde::{Deserialize, Deserializer};

use super::super::ApiError;

#[derive(Debug, Deserialize)]
pub struct UserData<T> {
	pub user: Option<T>,
}

#[derive(Debug, Deserialize)]
pub struct ChannelData<T> {
	pub channel: Option<T>,
}

#[derive(Debug, Deserialize)]
pub struct VideoData<T> {
	pub video: Option<T>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentUserData<T> {
	/// Is `None` without credentials.
	pub current_user: Option<T>,
}

/// What only the signed-in user can see of something.
#[derive(Debug, Deserialize)]
pub struct SelfEdge<T> {
	/// Is `None` without credentials.
	#[serde(rename = "self")]
	pub own: Option<T>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityPoints<T> {
	pub community_points: Option<T>,
}

#[derive(Debug, Deserialize)]
pub struct Balance {
	pub balance: u64,
}

#[derive(Debug, Deserialize)]
pub struct Id {
	pub id: String,
}

#[derive(Debug, Deserialize)]
pub struct MutationError {
	code: Option<String>,
}

impl MutationError {
	pub fn check(error: Option<Self>, operation: &'static str) -> Result<(), ApiError> {
		match error {
			None => Ok(()),
			Some(Self { code }) => Err(ApiError::Rejected { operation, code }),
		}
	}
}

/// Reads a list that can be null and have nulls in it.
pub fn nullable_list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
	deserializer: D,
) -> Result<Vec<T>, D::Error> {
	let items = Option::<Vec<Option<T>>>::deserialize(deserializer)?;
	Ok(items.into_iter().flatten().flatten().collect())
}
