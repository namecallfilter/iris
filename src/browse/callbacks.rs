use std::fmt;
use std::rc::Rc;

use gpui::{App, SharedString, Window};

use crate::ui::{BrowseCategory, StreamChannel};

type Handler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;
type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the screens of Browse call to go to another screen. The app gives each of them the same.
#[derive(Clone)]
pub struct BrowseCallbacks {
	/// Opens the channel with this login.
	pub on_open_channel: Handler<SharedString>,
	/// Opens the player with this channel's stream.
	pub on_open_live_stream: Handler<StreamChannel>,
	/// Opens the [`CategoryStreamsScreen`](super::CategoryStreamsScreen) of this category.
	pub on_open_category: Handler<BrowseCategory>,
	/// Opens the [`SearchScreen`](super::SearchScreen).
	pub on_open_search: Action,
	/// Leaves the screen for the one it was opened from.
	pub on_back: Action,
}

impl fmt::Debug for BrowseCallbacks {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("BrowseCallbacks").finish_non_exhaustive()
	}
}

impl BrowseCallbacks {
	/// Opens the category that `channel` streams in.
	pub(super) fn open_category_of(
		&self, channel: &StreamChannel, window: &mut Window, cx: &mut App,
	) {
		let category = BrowseCategory {
			id: channel.category_id.clone(),
			name: channel.category.clone(),
			..BrowseCategory::default()
		};
		(self.on_open_category)(&category, window, cx);
	}
}
