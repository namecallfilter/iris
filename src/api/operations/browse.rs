use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::super::page::{Connection, Edge};
use super::super::{ApiError, Auth, Cacheable, Operation, Page};
use super::channels::{Stream, StreamFields, User};

const PAGE_SIZE: u32 = 30;
const TTL: Duration = Duration::from_mins(1);

/// How many results each page of Twitch's recommendations repeats from the page before it.
const RECOMMENDATION_OVERLAP: usize = 4;

/// The size of a page of recommendations, which Twitch's mobile site makes smaller for the first.
fn recommendation_page_size(cursor: Option<&String>, first: u32, later: u32) -> u32 {
	if cursor.is_none() { first } else { later }
}

fn recommendations_context() -> Value {
	json!({"platform": "mobile_web"})
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StreamSort {
	/// What Twitch recommends to the user, or to everyone if they are not signed in.
	#[default]
	Recommended,
	MostViewers,
	FewestViewers,
	RecentlyStarted,
}

impl StreamSort {
	const fn value(self) -> &'static str {
		match self {
			Self::Recommended => "RELEVANCE",
			Self::MostViewers => "VIEWER_COUNT",
			Self::FewestViewers => "VIEWER_COUNT_ASC",
			Self::RecentlyStarted => "RECENT",
		}
	}

	const fn auth(self) -> Auth {
		match self {
			Self::Recommended => Auth::Optional,
			Self::MostViewers | Self::FewestViewers | Self::RecentlyStarted => Auth::Anonymous,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CategorySort {
	/// What Twitch recommends to the user, or to everyone if they are not signed in.
	#[default]
	Recommended,
	MostViewers,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
	pub id: String,
	#[serde(rename = "displayName")]
	pub name: String,
	/// Has `{width}` and `{height}` in place of the size.
	#[serde(rename = "boxArtURL")]
	pub box_art_url: Option<String>,
	/// Twitch leaves it out of search results.
	pub viewers_count: Option<u64>,
}

/// The categories with live streams.
///
/// A page of recommendations repeats some results of the page before it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TopGames {
	pub sort: CategorySort,
	pub cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TopGamesData {
	games: Option<Connection<Edge<Category>>>,
}

impl Operation for TopGames {
	type Data = TopGamesData;
	type Output = Page<Category>;

	const DOCUMENT: &'static str = include_str!("graphql/TopGames.graphql");
	const NAME: &'static str = "TopGames";

	fn auth(&self) -> Auth {
		match self.sort {
			CategorySort::Recommended => Auth::Optional,
			CategorySort::MostViewers => Auth::Anonymous,
		}
	}

	fn variables(&self) -> Value {
		match self.sort {
			CategorySort::Recommended => json!({
				"first": recommendation_page_size(self.cursor.as_ref(), 12, 36),
				"after": self.cursor,
				"options": {
					"sort": "RELEVANCE",
					"recommendationsContext": recommendations_context(),
				},
			}),
			CategorySort::MostViewers => json!({
				"first": PAGE_SIZE,
				"after": self.cursor,
				"options": {"sort": "VIEWER_COUNT"},
			}),
		}
	}

	fn output(&self, data: TopGamesData) -> Result<Page<Category>, ApiError> {
		let games = data.games.ok_or(ApiError::Incomplete(Self::NAME))?;
		let overlap = match self.sort {
			CategorySort::Recommended => RECOMMENDATION_OVERLAP,
			CategorySort::MostViewers => 0,
		};
		games.into_nodes(Self::NAME, overlap)
	}
}

impl Cacheable for TopGames {
	const TTL: Duration = TTL;
}

/// The live streams of every category.
///
/// A page of recommendations repeats some results of the page before it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TopStreams {
	pub sort: StreamSort,
	/// Whether recommendations include streams that only subscribers can watch, as they do for
	/// signed-in users on Twitch's website.
	pub include_sub_only: bool,
	pub cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StreamsData {
	streams: Option<Connection<Edge<StreamFields>>>,
}

impl StreamsData {
	fn into_page(self, operation: &'static str, overlap: usize) -> Result<Page<Stream>, ApiError> {
		let streams = self.streams.ok_or(ApiError::Incomplete(operation))?;
		let page = streams.into_nodes(operation, overlap)?;
		Ok(page.flat_map(Stream::from_fields))
	}
}

impl Operation for TopStreams {
	type Data = StreamsData;
	type Output = Page<Stream>;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/TopStreams.graphql"),
		include_str!("graphql/StreamFields.graphql"),
		include_str!("graphql/UserFields.graphql"),
	);
	const NAME: &'static str = "TopStreams";

	fn auth(&self) -> Auth {
		self.sort.auth()
	}

	fn variables(&self) -> Value {
		if self.sort == StreamSort::Recommended {
			json!({
				"first": recommendation_page_size(self.cursor.as_ref(), 8, 24),
				"after": self.cursor,
				"options": {
					"sort": self.sort.value(),
					"broadcasterLanguages": [],
					"includeRestricted": self.include_sub_only.then_some(["SUB_ONLY_LIVE"]),
					"recommendationsContext": recommendations_context(),
				},
			})
		} else {
			json!({
				"first": PAGE_SIZE,
				"after": self.cursor,
				"options": {"sort": self.sort.value()},
			})
		}
	}

	fn output(&self, data: StreamsData) -> Result<Page<Stream>, ApiError> {
		let is_recommended = self.sort == StreamSort::Recommended;
		let overlap = if is_recommended {
			RECOMMENDATION_OVERLAP
		} else {
			0
		};
		data.into_page(Self::NAME, overlap)
	}
}

impl Cacheable for TopStreams {
	const TTL: Duration = TTL;
}

/// The live streams of a category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameStreams {
	pub game_id: String,
	pub sort: StreamSort,
	pub cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GameStreamsData {
	game: Option<StreamsData>,
}

impl Operation for GameStreams {
	type Data = GameStreamsData;
	type Output = Page<Stream>;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/GameStreams.graphql"),
		include_str!("graphql/StreamFields.graphql"),
		include_str!("graphql/UserFields.graphql"),
	);
	const NAME: &'static str = "GameStreams";

	fn auth(&self) -> Auth {
		self.sort.auth()
	}

	fn variables(&self) -> Value {
		let is_recommended = self.sort == StreamSort::Recommended;
		json!({
			"id": self.game_id,
			"first": PAGE_SIZE,
			"after": self.cursor,
			"options": {
				"sort": self.sort.value(),
				"recommendationsContext": is_recommended.then(recommendations_context),
			},
		})
	}

	fn output(&self, data: GameStreamsData) -> Result<Page<Stream>, ApiError> {
		let game = data.game.ok_or(ApiError::NotFound(Self::NAME))?;
		game.into_page(Self::NAME, 0)
	}
}

impl Cacheable for GameStreams {
	const TTL: Duration = TTL;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchCategories {
	/// Twitch answers a blank query with an error.
	pub query: String,
	pub cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchCategoriesData {
	search_categories: Option<Connection<Edge<Category>>>,
}

impl Operation for SearchCategories {
	type Data = SearchCategoriesData;
	type Output = Page<Category>;

	const DOCUMENT: &'static str = include_str!("graphql/SearchCategories.graphql");
	const NAME: &'static str = "SearchCategories";

	fn auth(&self) -> Auth {
		Auth::Anonymous
	}

	fn variables(&self) -> Value {
		json!({"query": self.query, "first": PAGE_SIZE, "after": self.cursor})
	}

	fn output(&self, data: SearchCategoriesData) -> Result<Page<Category>, ApiError> {
		let categories = data.search_categories;
		let categories = categories.ok_or(ApiError::Incomplete(Self::NAME))?;
		categories.into_nodes(Self::NAME, 0)
	}
}

impl Cacheable for SearchCategories {
	const TTL: Duration = TTL;
}

/// The channels that Twitch suggests for a query, all at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchChannels {
	/// Twitch answers a blank query with an error.
	pub query: String,
	pub live_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelMatch {
	pub user: User,
	pub is_live: bool,
	pub stream: Option<Stream>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchChannelsData {
	search_suggestions: Option<Suggestions>,
}

#[derive(Debug, Deserialize)]
struct Suggestions {
	edges: Option<Vec<SuggestionEdge>>,
}

#[derive(Debug, Deserialize)]
struct SuggestionEdge {
	node: Suggestion,
}

#[derive(Debug, Deserialize)]
struct Suggestion {
	content: Option<SuggestionContent>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "__typename")]
enum SuggestionContent {
	SearchSuggestionChannel(Box<SuggestedChannel>),
	#[serde(other)]
	Other,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SuggestedChannel {
	is_live: bool,
	user: Option<SuggestedUser>,
}

#[derive(Debug, Deserialize)]
struct SuggestedUser {
	#[serde(flatten)]
	user: User,
	stream: Option<StreamFields>,
}

impl Operation for SearchChannels {
	type Data = SearchChannelsData;
	type Output = Vec<ChannelMatch>;

	const DOCUMENT: &'static str = concat!(
		include_str!("graphql/SearchChannels.graphql"),
		include_str!("graphql/StreamFields.graphql"),
		include_str!("graphql/UserFields.graphql"),
	);
	const NAME: &'static str = "SearchChannels";

	fn auth(&self) -> Auth {
		Auth::Anonymous
	}

	fn variables(&self) -> Value {
		json!({
			"queryFragment": self.query,
			"withOfflineChannelContent": !self.live_only,
		})
	}

	fn output(&self, data: SearchChannelsData) -> Result<Vec<ChannelMatch>, ApiError> {
		let suggestions = data.search_suggestions;
		let edges = suggestions
			.and_then(|suggestions| suggestions.edges)
			.ok_or(ApiError::Incomplete(Self::NAME))?;
		let channels = edges.into_iter().filter_map(|edge| {
			let SuggestionContent::SearchSuggestionChannel(channel) = edge.node.content? else {
				return None;
			};
			let SuggestedUser { user, stream } = channel.user?;
			let stream = stream.and_then(Stream::from_fields);
			Some(ChannelMatch {
				user,
				is_live: channel.is_live || stream.is_some(),
				stream,
			})
		});
		Ok(channels
			.filter(|channel| channel.is_live || !self.live_only)
			.collect())
	}
}

impl Cacheable for SearchChannels {
	const TTL: Duration = TTL;
}
