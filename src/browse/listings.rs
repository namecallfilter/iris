//! The lists on Twitch that Browse shows.

use gpui::SharedString;

use super::feed::{Listing, SortedListing};
use super::mappers::browse_category;
use crate::api::{
	self, Category, CategorySort, GameStreams, SearchCategories, Stream, TopGames, TopStreams,
	TwitchClient,
};
use crate::settings::BrowsePreferences;
use crate::ui::{BrowseCategory, StreamChannel, StreamSort};

const STREAM_SORTS: &[StreamSort] = &[
	StreamSort::RecommendedForYou,
	StreamSort::ViewersHighToLow,
	StreamSort::ViewersLowToHigh,
	StreamSort::RecentlyStarted,
];

fn api_sort(sort: StreamSort) -> api::StreamSort {
	match sort {
		StreamSort::RecommendedForYou => api::StreamSort::Recommended,
		StreamSort::ViewersHighToLow => api::StreamSort::MostViewers,
		StreamSort::ViewersLowToHigh => api::StreamSort::FewestViewers,
		StreamSort::RecentlyStarted => api::StreamSort::RecentlyStarted,
	}
}

/// The categories with live streams.
#[derive(Debug, Default)]
pub(super) struct Categories {
	pub sort: CategorySort,
}

impl Listing for Categories {
	type Entry = Category;
	type Item = BrowseCategory;
	type Operation = TopGames;

	const COLUMNS: usize = 3;

	fn page(&self, cursor: Option<String>) -> TopGames {
		TopGames {
			sort: self.sort,
			cursor,
		}
	}

	fn item(category: &Category) -> BrowseCategory {
		browse_category(category)
	}

	fn key(category: &BrowseCategory) -> &SharedString {
		&category.id
	}
}

impl SortedListing for Categories {
	const SORTS: &'static [StreamSort] =
		&[StreamSort::RecommendedForYou, StreamSort::ViewersHighToLow];

	fn preference(preferences: &mut BrowsePreferences) -> &mut StreamSort {
		&mut preferences.category_sort
	}

	fn sort(&self) -> StreamSort {
		match self.sort {
			CategorySort::Recommended => StreamSort::RecommendedForYou,
			CategorySort::MostViewers => StreamSort::ViewersHighToLow,
		}
	}

	fn sorted(&self, sort: StreamSort) -> Self {
		let sort = if sort == StreamSort::RecommendedForYou {
			CategorySort::Recommended
		} else {
			CategorySort::MostViewers
		};
		Self { sort }
	}
}

/// The live streams of every category.
#[derive(Debug)]
pub(super) struct LiveStreams {
	pub sort: StreamSort,
	/// The client that the list loads with.
	pub client: TwitchClient,
}

impl Listing for LiveStreams {
	type Entry = Stream;
	type Item = StreamChannel;
	type Operation = TopStreams;

	fn page(&self, cursor: Option<String>) -> TopStreams {
		TopStreams {
			sort: api_sort(self.sort),
			include_sub_only: self.client.is_signed_in(),
			cursor,
		}
	}

	fn item(stream: &Stream) -> StreamChannel {
		stream.into()
	}

	fn key(channel: &StreamChannel) -> &SharedString {
		&channel.id
	}

	fn arrange(&self, channels: &mut [StreamChannel]) {
		self.sort.sort(channels);
	}
}

impl SortedListing for LiveStreams {
	const SORTS: &'static [StreamSort] = STREAM_SORTS;

	fn preference(preferences: &mut BrowsePreferences) -> &mut StreamSort {
		&mut preferences.live_channel_sort
	}

	fn sort(&self) -> StreamSort {
		self.sort
	}

	fn sorted(&self, sort: StreamSort) -> Self {
		Self {
			sort,
			client: self.client.clone(),
		}
	}
}

/// The live streams of one category.
#[derive(Debug)]
pub(super) struct CategoryStreams {
	pub category_id: SharedString,
	pub sort: StreamSort,
}

impl Listing for CategoryStreams {
	type Entry = Stream;
	type Item = StreamChannel;
	type Operation = GameStreams;

	fn page(&self, cursor: Option<String>) -> GameStreams {
		GameStreams {
			game_id: self.category_id.to_string(),
			sort: api_sort(self.sort),
			cursor,
		}
	}

	fn item(stream: &Stream) -> StreamChannel {
		stream.into()
	}

	fn key(channel: &StreamChannel) -> &SharedString {
		&channel.id
	}

	fn arrange(&self, channels: &mut [StreamChannel]) {
		self.sort.sort(channels);
	}
}

impl SortedListing for CategoryStreams {
	const SORTS: &'static [StreamSort] = STREAM_SORTS;

	fn preference(preferences: &mut BrowsePreferences) -> &mut StreamSort {
		&mut preferences.category_stream_sort
	}

	fn sort(&self) -> StreamSort {
		self.sort
	}

	fn sorted(&self, sort: StreamSort) -> Self {
		Self {
			category_id: self.category_id.clone(),
			sort,
		}
	}
}

/// The categories that a query finds, the best match first.
#[derive(Debug, Default)]
pub(super) struct CategorySearch {
	pub query: SharedString,
}

impl Listing for CategorySearch {
	type Entry = Category;
	type Item = BrowseCategory;
	type Operation = SearchCategories;

	fn page(&self, cursor: Option<String>) -> SearchCategories {
		SearchCategories {
			query: self.query.to_string(),
			cursor,
		}
	}

	fn item(category: &Category) -> BrowseCategory {
		browse_category(category)
	}

	fn key(category: &BrowseCategory) -> &SharedString {
		&category.id
	}
}
