use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use super::super::page::{Connection, CursorEdge, Edge};
use super::super::{ApiError, Auth, Cacheable, Operation, Page, Paginated};
use super::data::{CurrentUserData, Id, MutationError, SelfEdge, UserData, nullable_list};

/// The most entries that Twitch puts on a page of the user's own lists.
const LIST_PAGE_SIZE: u32 = 100;
const VIDEO_PAGE_SIZE: u32 = 30;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
	pub id: String,
	pub login: String,
	pub display_name: String,
	#[serde(deserialize_with = "null_as_false")]
	pub is_partner: bool,
	#[serde(rename = "profileImageURL")]
	pub profile_image_url: Option<String>,
}

fn null_as_false<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
	Ok(Option::deserialize(deserializer)?.unwrap_or(false))
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Game {
	pub id: String,
	#[serde(rename = "displayName")]
	pub name: String,
}

/// A live stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
	pub id: String,
	pub broadcaster: User,
	pub title: Option<String>,
	pub game: Option<Game>,
	pub tags: Vec<String>,
	pub viewers_count: Option<u64>,
	pub started_at: Option<Timestamp>,
	/// Has `{width}` and `{height}` in place of the size.
	pub preview_image_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamFields {
	id: String,
	created_at: Option<Timestamp>,
	viewers_count: Option<u64>,
	#[serde(rename = "previewImageURL")]
	preview_image_url: Option<String>,
	#[serde(deserialize_with = "nullable_list")]
	freeform_tags: Vec<Tag>,
	game: Option<Game>,
	broadcaster: Option<Broadcaster>,
}

#[derive(Debug, Deserialize)]
struct Tag {
	name: String,
}

#[derive(Debug, Deserialize)]
struct Broadcaster {
	#[serde(flatten)]
	user: User,
	#[serde(rename = "broadcastSettings")]
	settings: Option<BroadcastTitle>,
}

#[derive(Debug, Deserialize)]
struct BroadcastTitle {
	title: String,
}

impl Stream {
	/// Returns `None` if Twitch does not say whose stream it is, as there is no way to open it.
	pub(super) fn from_fields(fields: StreamFields) -> Option<Self> {
		let broadcaster = fields.broadcaster?;
		Some(Self {
			id: fields.id,
			broadcaster: broadcaster.user,
			title: broadcaster.settings.map(|settings| settings.title),
			game: fields.game,
			tags: fields
				.freeform_tags
				.into_iter()
				.map(|tag| tag.name)
				.collect(),
			viewers_count: fields.viewers_count,
			started_at: fields.created_at,
			preview_image_url: fields.preview_image_url,
		})
	}
}

/// The signed-in user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrentUser;

impl Operation for CurrentUser {
	type Data = CurrentUserData<User>;
	type Output = User;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/CurrentUser.graphql"),
		include_str!("graphql/UserFields.graphql"),
	);
	const NAME: &'static str = "CurrentUser";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({})
	}

	fn output(&self, data: Self::Data) -> Result<User, ApiError> {
		data.current_user.ok_or(ApiError::Incomplete(Self::NAME))
	}
}

/// Up to 100 channels. The output leaves out those that do not exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Users(pub UserKeys);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserKeys {
	Ids(Vec<String>),
	Logins(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSummary {
	pub user: User,
	/// The title that the channel is set to, also while it is offline.
	pub title: Option<String>,
	/// The category that the channel is set to, also while it is offline.
	pub game: Option<Game>,
	pub last_broadcast_at: Option<Timestamp>,
	pub stream: Option<Stream>,
}

#[derive(Debug, Deserialize)]
pub struct UsersData {
	users: Option<Vec<Option<SummaryFields>>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SummaryFields {
	#[serde(flatten)]
	user: User,
	last_broadcast: Option<LastBroadcast>,
	broadcast_settings: Option<BroadcastSettings>,
	stream: Option<StreamFields>,
}

#[derive(Debug, Deserialize)]
struct LastBroadcast {
	#[serde(rename = "startedAt")]
	started_at: Option<Timestamp>,
}

#[derive(Debug, Deserialize)]
struct BroadcastSettings {
	title: String,
	game: Option<Game>,
}

impl Operation for Users {
	type Data = UsersData;
	type Output = Vec<ChannelSummary>;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/Users.graphql"),
		include_str!("graphql/StreamFields.graphql"),
		include_str!("graphql/UserFields.graphql"),
	);
	const NAME: &'static str = "Users";

	fn auth(&self) -> Auth {
		Auth::Anonymous
	}

	fn variables(&self) -> Value {
		match &self.0 {
			UserKeys::Ids(ids) => json!({"ids": ids}),
			UserKeys::Logins(logins) => json!({"logins": logins}),
		}
	}

	fn output(&self, data: UsersData) -> Result<Vec<ChannelSummary>, ApiError> {
		let users = data.users.ok_or(ApiError::Incomplete(Self::NAME))?;
		let channels = users.into_iter().flatten().map(|fields| {
			let (title, game) = match fields.broadcast_settings {
				Some(settings) => (Some(settings.title), settings.game),
				None => (None, None),
			};
			ChannelSummary {
				user: fields.user,
				title,
				game,
				last_broadcast_at: fields.last_broadcast.and_then(|last| last.started_at),
				stream: fields.stream.and_then(Stream::from_fields),
			}
		});
		Ok(channels.collect())
	}
}

impl Cacheable for Users {}

/// A channel with a page of its past broadcasts, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelDetails {
	pub login: String,
	pub videos_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
	pub user: User,
	pub description: Option<String>,
	pub title: Option<String>,
	pub followers_count: Option<u64>,
	pub stream: Option<Stream>,
	pub videos: Page<Video>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Video {
	pub id: String,
	pub title: Option<String>,
	pub game: Option<Game>,
	pub length_seconds: Option<u64>,
	#[serde(rename = "previewThumbnailURL")]
	pub preview_thumbnail_url: String,
	pub published_at: Option<Timestamp>,
	pub created_at: Option<Timestamp>,
	pub view_count: Option<u64>,
	pub status: Option<VideoStatus>,
}

/// How far along Twitch is with a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VideoStatus {
	/// The video is the broadcast of a stream that is live, and grows until the stream ends.
	Recording,
	/// Recorded, uploaded or being processed.
	#[serde(other)]
	Other,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelFields {
	#[serde(flatten)]
	user: User,
	description: Option<String>,
	broadcast_settings: Option<BroadcastTitle>,
	followers: Option<Followers>,
	stream: Option<StreamFields>,
	videos: Option<Connection<Edge<Video>>>,
}

#[derive(Debug, Deserialize)]
struct Followers {
	#[serde(rename = "totalCount")]
	total_count: Option<u64>,
}

impl Operation for ChannelDetails {
	type Data = UserData<ChannelFields>;
	type Output = Channel;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/ChannelDetails.graphql"),
		include_str!("graphql/StreamFields.graphql"),
		include_str!("graphql/UserFields.graphql"),
	);
	const NAME: &'static str = "ChannelDetails";

	fn auth(&self) -> Auth {
		Auth::Anonymous
	}

	fn variables(&self) -> Value {
		json!({
			"login": self.login,
			"videosFirst": VIDEO_PAGE_SIZE,
			"videosAfter": self.videos_cursor,
		})
	}

	fn output(&self, data: Self::Data) -> Result<Channel, ApiError> {
		let fields = data.user.ok_or(ApiError::NotFound(Self::NAME))?;
		let videos = fields.videos.ok_or(ApiError::Incomplete(Self::NAME))?;
		Ok(Channel {
			user: fields.user,
			description: fields.description,
			title: fields.broadcast_settings.map(|settings| settings.title),
			followers_count: fields.followers.and_then(|followers| followers.total_count),
			stream: fields.stream.and_then(Stream::from_fields),
			videos: videos.into_nodes(Self::NAME, 0)?,
		})
	}
}

impl Cacheable for ChannelDetails {}

/// The live streams of the channels that the user follows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FollowedLiveUsers {
	pub cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct FollowedLiveUsersFields {
	#[serde(rename = "followedLiveUsers")]
	users: Option<Connection<Edge<LiveUser>>>,
}

#[derive(Debug, Deserialize)]
struct LiveUser {
	stream: Option<StreamFields>,
}

impl Operation for FollowedLiveUsers {
	type Data = CurrentUserData<FollowedLiveUsersFields>;
	type Output = Page<Stream>;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/FollowedLiveUsers.graphql"),
		include_str!("graphql/StreamFields.graphql"),
		include_str!("graphql/UserFields.graphql"),
	);
	const NAME: &'static str = "FollowedLiveUsers";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"first": LIST_PAGE_SIZE, "after": self.cursor})
	}

	fn output(&self, data: Self::Data) -> Result<Page<Stream>, ApiError> {
		let users = data.current_user.and_then(|user| user.users);
		let users = users.ok_or(ApiError::Incomplete(Self::NAME))?;
		let page = users.into_nodes(Self::NAME, 0)?;
		Ok(page.flat_map(|user| user.stream.and_then(Stream::from_fields)))
	}
}

impl Paginated for FollowedLiveUsers {
	type Item = Stream;

	fn set_cursor(&mut self, cursor: String) {
		self.cursor = Some(cursor);
	}

	fn key(stream: &Stream) -> &str {
		&stream.broadcaster.id
	}
}

/// The channels that the user follows, longest followed first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FollowedUsers {
	pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowedChannel {
	pub user: User,
	pub followed_at: Option<Timestamp>,
}

#[derive(Debug, Deserialize)]
pub struct FollowedUsersFields {
	follows: Option<Connection<FollowEdge>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FollowEdge {
	cursor: Option<String>,
	followed_at: Option<Timestamp>,
	node: Option<User>,
}

impl CursorEdge for FollowEdge {
	fn cursor(&self) -> Option<&str> {
		self.cursor.as_deref()
	}
}

impl Operation for FollowedUsers {
	type Data = CurrentUserData<FollowedUsersFields>;
	type Output = Page<FollowedChannel>;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/FollowedUsers.graphql"),
		include_str!("graphql/UserFields.graphql"),
	);
	const NAME: &'static str = "FollowedUsers";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"first": LIST_PAGE_SIZE, "after": self.cursor})
	}

	fn output(&self, data: Self::Data) -> Result<Page<FollowedChannel>, ApiError> {
		let follows = data.current_user.and_then(|user| user.follows);
		let follows = follows.ok_or(ApiError::Incomplete(Self::NAME))?;
		let page = follows.into_edges(Self::NAME, 0)?;
		Ok(page.flat_map(|edge| {
			Some(FollowedChannel {
				user: edge.node?,
				followed_at: edge.followed_at,
			})
		}))
	}
}

impl Paginated for FollowedUsers {
	type Item = FollowedChannel;

	fn set_cursor(&mut self, cursor: String) {
		self.cursor = Some(cursor);
	}

	fn key(channel: &FollowedChannel) -> &str {
		&channel.user.id
	}
}

/// Follows a channel with notifications, and returns since when the user follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowUser {
	pub channel_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowUserData {
	follow_user: Option<FollowPayload>,
}

#[derive(Debug, Deserialize)]
struct FollowPayload {
	follow: Option<Follow>,
	error: Option<MutationError>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Follow {
	followed_at: Option<Timestamp>,
}

impl Operation for FollowUser {
	type Data = FollowUserData;
	type Output = Timestamp;

	const DOCUMENT: &'static str = include_str!("graphql/FollowUser.graphql");
	const NAME: &'static str = "FollowUser";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"targetID": self.channel_id})
	}

	fn output(&self, data: FollowUserData) -> Result<Timestamp, ApiError> {
		let payload = data.follow_user.ok_or(ApiError::Incomplete(Self::NAME))?;
		MutationError::check(payload.error, Self::NAME)?;
		let follow = payload.follow.and_then(|follow| follow.followed_at);
		follow.ok_or(ApiError::Incomplete(Self::NAME))
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnfollowUser {
	pub channel_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnfollowUserData {
	unfollow_user: Option<UnfollowPayload>,
}

#[derive(Debug, Deserialize)]
struct UnfollowPayload {
	follow: Option<UserData<Id>>,
}

impl Operation for UnfollowUser {
	type Data = UnfollowUserData;
	type Output = ();

	const DOCUMENT: &'static str = include_str!("graphql/UnfollowUser.graphql");
	const NAME: &'static str = "UnfollowUser";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"targetID": self.channel_id})
	}

	fn output(&self, data: UnfollowUserData) -> Result<(), ApiError> {
		let follow = data.unfollow_user.and_then(|payload| payload.follow);
		let unfollowed = follow.and_then(|follow| follow.user);
		confirm(unfollowed.as_ref(), &self.channel_id, Self::NAME)
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockUser {
	pub user_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockUserData {
	block_user: Option<BlockPayload>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlockPayload {
	target_user: Id,
}

impl Operation for BlockUser {
	type Data = BlockUserData;
	type Output = ();

	const DOCUMENT: &'static str = include_str!("graphql/BlockUser.graphql");
	const NAME: &'static str = "BlockUser";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"targetUserID": self.user_id})
	}

	fn output(&self, data: BlockUserData) -> Result<(), ApiError> {
		let blocked = data.block_user.map(|payload| payload.target_user);
		confirm(blocked.as_ref(), &self.user_id, Self::NAME)
	}
}

/// Checks that a mutation without an error code answered with the user that it is about.
fn confirm(user: Option<&Id>, expected: &str, operation: &'static str) -> Result<(), ApiError> {
	if user.is_some_and(|user| user.id == expected) {
		Ok(())
	} else {
		Err(ApiError::Rejected {
			operation,
			code: None,
		})
	}
}

/// Whether the user is subscribed to a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSubscription {
	pub login: String,
}

#[derive(Debug, Deserialize)]
pub struct OwnSubscription {
	#[serde(rename = "subscriptionBenefit")]
	benefit: Option<Id>,
}

impl Operation for ChannelSubscription {
	type Data = UserData<SelfEdge<OwnSubscription>>;
	type Output = bool;

	const DOCUMENT: &'static str = include_str!("graphql/ChannelSubscription.graphql");
	const NAME: &'static str = "ChannelSubscription";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"login": self.login})
	}

	fn output(&self, data: Self::Data) -> Result<bool, ApiError> {
		let channel = data.user.ok_or(ApiError::NotFound(Self::NAME))?;
		let own = channel.own.ok_or(ApiError::Incomplete(Self::NAME))?;
		Ok(own.benefit.is_some())
	}
}

/// The logins of the channels that the user is subscribed to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SubscribedChannels {
	pub cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SubscribedChannelsFields {
	#[serde(rename = "subscriptionBenefits")]
	benefits: Option<Connection<Edge<UserData<SubscribedChannel>>>>,
}

#[derive(Debug, Deserialize)]
struct SubscribedChannel {
	login: String,
	#[serde(flatten)]
	subscription: SelfEdge<OwnSubscription>,
}

impl Operation for SubscribedChannels {
	type Data = CurrentUserData<SubscribedChannelsFields>;
	type Output = Page<String>;

	const DOCUMENT: &'static str = include_str!("graphql/SubscribedChannels.graphql");
	const NAME: &'static str = "SubscribedChannels";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"first": LIST_PAGE_SIZE, "after": self.cursor})
	}

	fn output(&self, data: Self::Data) -> Result<Page<String>, ApiError> {
		let benefits = data.current_user.and_then(|user| user.benefits);
		let benefits = benefits.ok_or(ApiError::Incomplete(Self::NAME))?;
		let channels = benefits.into_nodes(Self::NAME, 0)?;
		let channels = channels.flat_map(|benefit| benefit.user);
		let is_unknown = |channel: &SubscribedChannel| channel.subscription.own.is_none();
		if channels.items.iter().any(is_unknown) {
			return Err(ApiError::Incomplete(Self::NAME));
		}
		// The list includes subscriptions that ended, whose channels have no current benefit.
		Ok(channels.flat_map(|channel| {
			let current = channel.subscription.own?.benefit;
			current.map(|_| channel.login)
		}))
	}
}

impl Paginated for SubscribedChannels {
	type Item = String;

	fn set_cursor(&mut self, cursor: String) {
		self.cursor = Some(cursor);
	}

	fn key(login: &String) -> &str {
		login
	}
}
