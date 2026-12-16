use std::collections::HashSet;

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::super::page::{Connection, Edge};
use super::super::{ApiError, Auth, GraphQlError, Operation, Page, Paginated};
use super::channels::User;
use super::data::{ChannelData, SelfEdge, UserData, nullable_list};
use super::messages::BadgeKey;

/// The rules of a channel's chat and what the signed-in user may do there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatAccess {
	pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRoom {
	pub channel_id: String,
	pub channel_name: String,
	pub rules: Vec<String>,
	/// Is `None` if the user is not signed in.
	pub own: Option<ChatSelf>,
}

/// The signed-in user's standing in a chat.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSelf {
	/// Is `None` if the user does not follow the channel.
	pub follower: Option<ChatFollow>,
	pub is_moderator: Option<bool>,
	#[serde(rename = "isVIP")]
	pub is_vip: Option<bool>,
	/// Why the user cannot chat right now, such as `SLOW_MODE`.
	#[serde(rename = "chatRestrictedReasons")]
	pub restrictions: Option<Vec<String>>,
	#[serde(rename = "lastRecentChatMessageAt")]
	pub last_message_at: Option<Timestamp>,
	#[serde(rename = "banStatus")]
	pub ban: Option<ChatBan>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatFollow {
	pub followed_at: Option<Timestamp>,
}

/// A ban or, if it is not permanent, a timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatBan {
	pub is_permanent: bool,
	pub expires_at: Option<Timestamp>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatAccessFields {
	id: String,
	display_name: String,
	chat_settings: Option<ChatSettings>,
	#[serde(rename = "self")]
	own: Option<ChatSelf>,
}

#[derive(Debug, Deserialize)]
struct ChatSettings {
	#[serde(deserialize_with = "nullable_list")]
	rules: Vec<String>,
}

impl Operation for ChatAccess {
	type Data = UserData<ChatAccessFields>;
	type Output = ChatRoom;

	const DOCUMENT: &'static str = include_str!("graphql/ChatAccess.graphql");
	const NAME: &'static str = "ChatAccess";

	fn auth(&self) -> Auth {
		Auth::Optional
	}

	fn variables(&self) -> Value {
		json!({"login": self.login})
	}

	fn output(&self, data: Self::Data) -> Result<ChatRoom, ApiError> {
		let channel = data.user.ok_or(ApiError::NotFound(Self::NAME))?;
		let settings = channel.chat_settings;
		let settings = settings.ok_or(ApiError::Incomplete(Self::NAME))?;
		Ok(ChatRoom {
			channel_id: channel.id,
			channel_name: channel.display_name,
			rules: settings.rules,
			own: channel.own,
		})
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Badge {
	#[serde(flatten)]
	pub key: BadgeKey,
	pub title: String,
	#[serde(rename = "imageURL")]
	pub image_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emote {
	pub id: String,
	/// The text that stands for the emote in a message.
	pub token: String,
}

#[derive(Debug, Deserialize)]
struct EmoteSet {
	#[serde(deserialize_with = "nullable_list")]
	emotes: Vec<EmoteFields>,
}

#[derive(Debug, Deserialize)]
struct EmoteFields {
	id: String,
	token: Option<String>,
}

impl EmoteSet {
	/// Returns the emotes without those that have no token, which nobody can use.
	fn into_emotes(self) -> impl Iterator<Item = Emote> {
		self.emotes.into_iter().filter_map(|emote| {
			Some(Emote {
				id: emote.id,
				token: emote.token?,
			})
		})
	}
}

/// The badges and emotes of a channel's chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatAssets {
	pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelChatAssets {
	pub broadcaster: User,
	pub broadcaster_color: Option<String>,
	pub global_badges: Vec<Badge>,
	/// The channel's own badges, which replace global ones that have the same key.
	pub channel_badges: Vec<Badge>,
	pub global_emotes: Vec<Emote>,
	/// The channel's own emotes, which replace global ones that have the same token.
	pub channel_emotes: Vec<Emote>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatAssetsData {
	badges: Option<Vec<Option<Badge>>>,
	emote_set: Option<EmoteSet>,
	user: Option<ChatAssetsFields>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatAssetsFields {
	#[serde(flatten)]
	user: User,
	chat_color: Option<String>,
	#[serde(deserialize_with = "nullable_list")]
	broadcast_badges: Vec<Badge>,
	#[serde(deserialize_with = "nullable_list")]
	subscription_products: Vec<EmoteSet>,
	channel: Option<ChannelEmoteSets>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChannelEmoteSets {
	#[serde(deserialize_with = "nullable_list")]
	local_emote_sets: Vec<EmoteSet>,
}

impl Operation for ChatAssets {
	type Data = ChatAssetsData;
	type Output = ChannelChatAssets;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/ChatAssets.graphql"),
		include_str!("graphql/UserFields.graphql"),
		include_str!("graphql/BadgeFields.graphql"),
	);
	const NAME: &'static str = "ChatAssets";

	fn auth(&self) -> Auth {
		Auth::Anonymous
	}

	fn variables(&self) -> Value {
		json!({"login": self.login})
	}

	fn output(&self, data: ChatAssetsData) -> Result<ChannelChatAssets, ApiError> {
		let channel = data.user.ok_or(ApiError::NotFound(Self::NAME))?;
		let global_badges = data.badges.ok_or(ApiError::Incomplete(Self::NAME))?;
		let local_emote_sets = channel.channel.into_iter().flat_map(|c| c.local_emote_sets);
		let channel_emote_sets = channel
			.subscription_products
			.into_iter()
			.chain(local_emote_sets);
		Ok(ChannelChatAssets {
			broadcaster: channel.user,
			broadcaster_color: channel.chat_color,
			global_badges: global_badges.into_iter().flatten().collect(),
			channel_badges: channel.broadcast_badges,
			global_emotes: data
				.emote_set
				.into_iter()
				.flat_map(EmoteSet::into_emotes)
				.collect(),
			channel_emotes: channel_emote_sets.flat_map(EmoteSet::into_emotes).collect(),
		})
	}
}

/// The emotes that the user can send in a channel's chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockedChatEmotes {
	pub channel_id: String,
	pub cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnlockedEmoteSets {
	available_emote_sets_paginated: Option<Connection<Edge<EmoteSet>>>,
}

impl Operation for UnlockedChatEmotes {
	type Data = ChannelData<SelfEdge<UnlockedEmoteSets>>;
	type Output = Page<Emote>;

	const DOCUMENT: &'static str = include_str!("graphql/UnlockedChatEmotes.graphql");
	const NAME: &'static str = "UnlockedChatEmotes";

	fn auth(&self) -> Auth {
		Auth::Required
	}

	fn variables(&self) -> Value {
		json!({"channelID": self.channel_id, "cursor": self.cursor})
	}

	fn output(&self, data: Self::Data) -> Result<Page<Emote>, ApiError> {
		let channel = data.channel.ok_or(ApiError::NotFound(Self::NAME))?;
		let sets = channel
			.own
			.and_then(|own| own.available_emote_sets_paginated)
			.ok_or(ApiError::Incomplete(Self::NAME))?;
		let sets = sets.into_nodes(Self::NAME, 0)?;
		Ok(sets.flat_map(EmoteSet::into_emotes))
	}
}

impl Paginated for UnlockedChatEmotes {
	type Item = Emote;

	fn set_cursor(&mut self, cursor: String) {
		self.cursor = Some(cursor);
	}

	fn key(emote: &Emote) -> &str {
		&emote.id
	}
}

/// What a channel's chat knows about a user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatUser {
	pub login: String,
	pub channel_id: String,
	pub channel_login: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatUserCard {
	pub user: User,
	pub created_at: Timestamp,
	pub chat_color: Option<String>,
	pub badges: Vec<Badge>,
	/// When the user followed the channel, if Twitch tells.
	pub followed_at: Option<Timestamp>,
	/// How many months the user was subscribed to the channel, if Twitch tells.
	pub subscribed_months: Option<u64>,
	/// The user's subscription to the channel, or `None` if there is none or Twitch does not tell.
	pub subscription: Option<Subscription>,
	/// Whether Twitch told everything, so that no `subscription` means that the user has none.
	pub is_complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Subscription {
	pub tier: String,
	#[serde(rename = "purchasedWithPrime")]
	pub is_prime: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatUserData {
	target_user: Option<TargetUser>,
	channel_viewer: Option<ChannelViewer>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TargetUser {
	#[serde(flatten)]
	user: User,
	created_at: Timestamp,
	chat_color: Option<String>,
	#[serde(deserialize_with = "nullable_list")]
	display_badges: Vec<Badge>,
	relationship: Option<Relationship>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Relationship {
	followed_at: Option<Timestamp>,
	cumulative_tenure: Option<Tenure>,
	subscription_benefit: Option<Subscription>,
}

#[derive(Debug, Deserialize)]
struct Tenure {
	months: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChannelViewer {
	#[serde(deserialize_with = "nullable_list")]
	earned_badges: Vec<Badge>,
}

impl ChatUserData {
	fn into_card(self, has_errors: bool) -> Option<ChatUserCard> {
		let target = self.target_user?;
		let earned_badges = self
			.channel_viewer
			.into_iter()
			.flat_map(|v| v.earned_badges);
		let mut keys = HashSet::new();
		let badges = target.display_badges.into_iter().chain(earned_badges);
		let badges = badges.filter(|badge| keys.insert(badge.key.clone()));
		let is_complete = target.relationship.is_some() && !has_errors;
		let relationship = target.relationship.unwrap_or_default();
		Some(ChatUserCard {
			user: target.user,
			created_at: target.created_at,
			chat_color: target.chat_color,
			badges: badges.collect(),
			followed_at: relationship.followed_at,
			subscribed_months: relationship.cumulative_tenure.map(|tenure| tenure.months),
			subscription: relationship.subscription_benefit,
			is_complete,
		})
	}
}

impl Operation for ChatUser {
	type Data = ChatUserData;
	type Output = ChatUserCard;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/ChatUser.graphql"),
		include_str!("graphql/UserFields.graphql"),
		include_str!("graphql/BadgeFields.graphql"),
	);
	const NAME: &'static str = "ChatUser";

	fn auth(&self) -> Auth {
		Auth::Optional
	}

	fn variables(&self) -> Value {
		json!({
			"login": self.login,
			"channelID": self.channel_id,
			"channelLogin": self.channel_login,
		})
	}

	fn output(&self, data: ChatUserData) -> Result<ChatUserCard, ApiError> {
		let card = data.into_card(/* has_errors= */ false);
		card.ok_or(ApiError::NotFound(Self::NAME))
	}

	fn partial_output(
		&self, data: ChatUserData, errors: Vec<GraphQlError>,
	) -> Result<ChatUserCard, ApiError> {
		let card = data.into_card(/* has_errors= */ true);
		card.ok_or(ApiError::GraphQl {
			operation: Self::NAME,
			errors,
		})
	}
}

/// Who is in a channel's chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chatters {
	pub login: String,
}

/// The logins of the people in a chat. Twitch lists only some `viewers` of a large one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatterList {
	pub count: u64,
	#[serde(deserialize_with = "logins")]
	pub broadcasters: Vec<String>,
	#[serde(deserialize_with = "logins")]
	pub moderators: Vec<String>,
	#[serde(deserialize_with = "logins")]
	pub vips: Vec<String>,
	#[serde(deserialize_with = "logins")]
	pub staff: Vec<String>,
	#[serde(deserialize_with = "logins")]
	pub chatbots: Vec<String>,
	#[serde(deserialize_with = "logins")]
	pub viewers: Vec<String>,
}

fn logins<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
	#[derive(Deserialize)]
	struct Chatter {
		login: String,
	}

	let chatters: Vec<Chatter> = Vec::deserialize(deserializer)?;
	Ok(chatters.into_iter().map(|chatter| chatter.login).collect())
}

#[derive(Debug, Deserialize)]
pub struct ChannelChatters {
	chatters: Option<ChatterList>,
}

impl Operation for Chatters {
	type Data = UserData<ChannelData<ChannelChatters>>;
	type Output = ChatterList;

	const DOCUMENT: &'static str = include_str!("graphql/Chatters.graphql");
	const NAME: &'static str = "Chatters";

	fn auth(&self) -> Auth {
		Auth::Optional
	}

	fn variables(&self) -> Value {
		json!({"login": self.login})
	}

	fn output(&self, data: Self::Data) -> Result<ChatterList, ApiError> {
		let user = data.user.ok_or(ApiError::NotFound(Self::NAME))?;
		let chatters = user.channel.and_then(|channel| channel.chatters);
		chatters.ok_or(ApiError::Incomplete(Self::NAME))
	}
}
