//! What Iris shows of a channel that is live.

use std::time::SystemTime;

use gpui::SharedString;

/// A channel that is live and its stream, as Twitch gives them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamChannel {
	/// The id of the channel's user.
	pub id: SharedString,
	/// The name in the channel's address.
	pub login: SharedString,
	/// The name that the channel goes by, which is empty if Twitch gives none.
	pub display_name: SharedString,
	/// The address of the channel's picture.
	pub avatar_url: Option<SharedString>,
	/// Whether the channel is a Twitch partner.
	pub is_partner: bool,
	/// The stream's title, which can be empty.
	pub title: SharedString,
	/// The id of the stream's category, which is empty if it has none.
	pub category_id: SharedString,
	/// The name of the stream's category, which is empty if it has none.
	pub category: SharedString,
	/// How many are watching the stream.
	pub viewer_count: u32,
	/// The address of a picture of the stream, as a template or at some size.
	pub thumbnail_url: Option<SharedString>,
	/// When the stream started.
	pub started_at: Option<SystemTime>,
}

impl StreamChannel {
	/// The name to show for the channel: its display name, or else its login.
	#[must_use]
	pub fn name(&self) -> &SharedString {
		if self.display_name.is_empty() {
			&self.login
		} else {
			&self.display_name
		}
	}
}
