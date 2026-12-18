use std::fmt;
use std::rc::Rc;

use gpui::android::AccessibleElement;
use gpui::prelude::*;
use gpui::{Entity, Window, div};

use super::BrowseCallbacks;
use super::feed::Feed;
use super::feed_list::{
	PulledFeed, card_row, feed_list, sort_selector, stream_card, stream_skeletons,
};
use super::listings::CategoryStreams;
use crate::api::TwitchClient;
use crate::settings::PreferencesStore;
use crate::ui::{BrowseCategory, PageHeader, StreamCardSkeleton, header_room};

/// The screen of one category: the channels that stream in it.
pub struct CategoryStreamsScreen {
	category: BrowseCategory,
	streams: PulledFeed<CategoryStreams>,
	preferences: Entity<PreferencesStore>,
	callbacks: BrowseCallbacks,
}

impl fmt::Debug for CategoryStreamsScreen {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("CategoryStreamsScreen")
			.field("category", &self.category)
			.finish_non_exhaustive()
	}
}

impl CategoryStreamsScreen {
	/// The screen of `category`, of which only the id and the name are needed, which starts to load
	/// its streams in the order that `preferences` has and keeps the one that the user chooses
	/// there.
	pub fn new(
		client: TwitchClient, preferences: Entity<PreferencesStore>, category: BrowseCategory,
		callbacks: BrowseCallbacks, cx: &mut Context<Self>,
	) -> Self {
		let streams = CategoryStreams {
			category_id: category.id.clone(),
			sort: (preferences.read(cx).preferences().browse).category_stream_sort,
		};
		Self {
			category,
			streams: PulledFeed::new(client, streams, cx),
			preferences,
			callbacks,
		}
	}

	/// Loads the streams again if they depend on who is signed in, which has changed.
	pub fn account_changed(&mut self, cx: &mut Context<Self>) {
		self.streams.feed.update(cx, Feed::account_changed);
	}
}

impl Render for CategoryStreamsScreen {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let on_back = Rc::clone(&self.callbacks.on_back);
		let name = &self.category.name;
		let header =
			PageHeader::new(name.clone()).on_back(move |_, window, cx| on_back(window, cx));
		let header = div().test_tag("category-title").child(header);
		let feed = self.streams.feed.clone();
		let preferences = self.preferences.clone();
		let callbacks = self.callbacks.clone();
		let rows = feed_list(
			&self.streams.feed,
			move |_, cx| {
				let scroll = feed.read(cx).scroll().read(cx);
				div()
					.child(header_room(scroll, PageHeader::BACK_GAP))
					.child(sort_selector(&feed, &preferences, cx))
					.into_any_element()
			},
			|| stream_skeletons(|| StreamCardSkeleton::new().without_category()),
			format!("No live channels streaming {name}."),
			move |channels| {
				let cards = channels
					.iter()
					.map(|channel| card_row(stream_card(channel, &callbacks).without_category()));
				div().children(cards).into_any_element()
			},
			cx,
		);
		self.streams.screen(header, rows, window, cx)
	}
}
