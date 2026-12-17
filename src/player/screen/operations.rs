use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{ApiError, Auth, Cacheable, Game, Operation, User};

/// Whose video it is and what it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoDetails {
	pub video_id: String,
}

#[derive(Debug, Deserialize)]
pub struct VideoDetailsData {
	video: Option<DetailedVideo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DetailedVideo {
	pub title: Option<String>,
	/// Is `None` if the channel is gone.
	pub owner: Option<User>,
	pub game: Option<Game>,
}

impl Operation for VideoDetails {
	type Data = VideoDetailsData;
	type Output = DetailedVideo;

	const DOCUMENT: &'static str = include_str!("graphql/VideoDetails.graphql");
	const NAME: &'static str = "VideoDetails";

	fn auth(&self) -> Auth {
		Auth::Anonymous
	}

	fn variables(&self) -> Value {
		json!({"videoID": self.video_id})
	}

	fn output(&self, data: VideoDetailsData) -> Result<DetailedVideo, ApiError> {
		data.video.ok_or(ApiError::NotFound(Self::NAME))
	}
}

impl Cacheable for VideoDetails {}
