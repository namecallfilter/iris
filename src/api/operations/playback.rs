use std::fmt::{self, Debug, Formatter};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::page::{Connection, Edge};
use super::super::{ApiError, Auth, Cacheable, Operation, Page};
use super::data::{VideoData, nullable_list};
use super::messages::{BadgeKey, ChatSender};

/// Permission to fetch the HLS playlist of a stream or video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackAccessToken(pub PlaybackTarget);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackTarget {
	/// The stream of the channel with this login.
	Live(String),
	/// The past broadcast with this ID.
	Vod(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PlaybackToken {
	/// The token, which names the user and their IP address.
	pub value: Secret,
	pub signature: Secret,
}

/// Text that must not be logged, which its `Debug` output leaves out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Secret(String);

impl From<String> for Secret {
	fn from(text: String) -> Self {
		Self(text)
	}
}

impl Secret {
	#[must_use]
	pub fn expose(&self) -> &str {
		&self.0
	}
}

impl Debug for Secret {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.write_str("[redacted]")
	}
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackAccessTokenData {
	stream_playback_access_token: Option<StreamToken>,
	video_playback_access_token: Option<PlaybackToken>,
}

#[derive(Debug, Deserialize)]
struct StreamToken {
	#[serde(flatten)]
	token: PlaybackToken,
	authorization: StreamAuthorization,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StreamAuthorization {
	is_forbidden: bool,
	forbidden_reason_code: String,
}

impl Operation for PlaybackAccessToken {
	type Data = PlaybackAccessTokenData;
	type Output = PlaybackToken;

	const DOCUMENT: &'static str = include_str!("graphql/PlaybackAccessToken.graphql");
	const NAME: &'static str = "PlaybackAccessToken";

	fn auth(&self) -> Auth {
		Auth::Preferred
	}

	fn variables(&self) -> Value {
		let (login, video_id) = match &self.0 {
			PlaybackTarget::Live(login) => (Some(login), None),
			PlaybackTarget::Vod(id) => (None, Some(id)),
		};
		json!({
			"login": login.map_or("", String::as_str),
			"isLive": login.is_some(),
			"vodID": video_id.map_or("", String::as_str),
			"isVod": video_id.is_some(),
		})
	}

	fn output(&self, data: PlaybackAccessTokenData) -> Result<PlaybackToken, ApiError> {
		let token = match self.0 {
			PlaybackTarget::Live(_) => {
				let stream = data.stream_playback_access_token;
				let stream = stream.ok_or(ApiError::NotFound(Self::NAME))?;
				if stream.authorization.is_forbidden {
					return Err(ApiError::Rejected {
						operation: Self::NAME,
						code: Some(stream.authorization.forbidden_reason_code),
					});
				}
				Some(stream.token)
			}
			PlaybackTarget::Vod(_) => data.video_playback_access_token,
		};
		token.ok_or(ApiError::NotFound(Self::NAME))
	}
}

/// The chat that was recorded with a video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VodChat {
	pub video_id: String,
	pub position: VodPosition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VodPosition {
	/// The page with the messages around this many seconds into the video.
	Seconds(u64),
	/// The page after the one that had this cursor.
	Cursor(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VodComment {
	pub id: String,
	pub offset_seconds: u64,
	pub sent_at: Option<Timestamp>,
	/// Is `None` if the account no longer exists.
	pub sender: Option<ChatSender>,
	pub sender_color: Option<String>,
	pub sender_badges: Vec<BadgeKey>,
	pub fragments: Vec<EmoteFragment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmoteFragment {
	pub text: String,
	/// The emote to show in place of the text.
	pub emote_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct VodChatFields {
	comments: Option<Connection<Edge<CommentFields>>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentFields {
	id: String,
	created_at: Option<Timestamp>,
	content_offset_seconds: u64,
	commenter: Option<ChatSender>,
	message: Option<CommentMessage>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentMessage {
	#[serde(deserialize_with = "nullable_list")]
	fragments: Vec<CommentFragment>,
	#[serde(deserialize_with = "nullable_list")]
	user_badges: Vec<BadgeKey>,
	user_color: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CommentFragment {
	text: Option<String>,
	emote: Option<CommentEmote>,
}

#[derive(Debug, Deserialize)]
struct CommentEmote {
	#[serde(rename = "emoteID")]
	id: Option<String>,
}

impl Operation for VodChat {
	type Data = VideoData<VodChatFields>;
	type Output = Page<VodComment>;

	const DOCUMENT: &'static str = include_str!("graphql/VodChat.graphql");
	const NAME: &'static str = "VodChat";

	fn auth(&self) -> Auth {
		Auth::Anonymous
	}

	fn variables(&self) -> Value {
		match &self.position {
			VodPosition::Seconds(seconds) => {
				json!({"videoID": self.video_id, "offsetSeconds": seconds})
			}
			VodPosition::Cursor(cursor) => json!({"videoID": self.video_id, "cursor": cursor}),
		}
	}

	fn output(&self, data: Self::Data) -> Result<Page<VodComment>, ApiError> {
		let video = data.video.ok_or(ApiError::NotFound(Self::NAME))?;
		let comments = video.comments.ok_or(ApiError::Incomplete(Self::NAME))?;
		let page = comments.into_nodes(Self::NAME, 0)?;
		Ok(page.flat_map(|comment| {
			let message = comment.message?;
			let fragments = message.fragments.into_iter();
			Some(VodComment {
				id: comment.id,
				offset_seconds: comment.content_offset_seconds,
				sent_at: comment.created_at,
				sender: comment.commenter,
				sender_color: message.user_color,
				sender_badges: message.user_badges,
				fragments: fragments
					.filter_map(|fragment| {
						Some(EmoteFragment {
							text: fragment.text?,
							emote_id: fragment.emote.and_then(|emote| emote.id),
						})
					})
					.collect(),
			})
		}))
	}
}

/// What a video's seek bar shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VodSeekMetadata {
	pub video_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeekMetadata {
	/// The URL of the description of the preview images. Is `None` until Twitch has made them.
	pub previews_url: Option<String>,
	/// The parts without sound because of copyright claims.
	pub muted_segments: Vec<MutedSegment>,
}

/// A part of a video, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct MutedSegment {
	pub offset: u64,
	pub duration: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VodSeekMetadataFields {
	#[serde(rename = "seekPreviewsURL")]
	seek_previews_url: Option<String>,
	mute_info: Option<MuteInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MuteInfo {
	muted_segment_connection: Option<MutedSegments>,
}

#[derive(Debug, Deserialize)]
struct MutedSegments {
	#[serde(deserialize_with = "nullable_list")]
	nodes: Vec<MutedSegment>,
}

impl Operation for VodSeekMetadata {
	type Data = VideoData<VodSeekMetadataFields>;
	type Output = SeekMetadata;

	const DOCUMENT: &'static str = include_str!("graphql/VodSeekMetadata.graphql");
	const NAME: &'static str = "VodSeekMetadata";

	fn auth(&self) -> Auth {
		Auth::Anonymous
	}

	fn variables(&self) -> Value {
		json!({"videoID": self.video_id})
	}

	fn output(&self, data: Self::Data) -> Result<SeekMetadata, ApiError> {
		let video = data.video.ok_or(ApiError::NotFound(Self::NAME))?;
		let segments = video
			.mute_info
			.and_then(|info| info.muted_segment_connection);
		Ok(SeekMetadata {
			previews_url: video.seek_previews_url,
			muted_segments: segments.map_or_else(Vec::new, |segments| segments.nodes),
		})
	}
}

impl Cacheable for VodSeekMetadata {}
