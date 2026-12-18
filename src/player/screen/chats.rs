use gpui::android::{AppExt, ToastDuration};
use gpui::prelude::*;
use gpui::{App, Entity, Window};

use crate::api::TwitchClient;
use crate::auth::AuthStore;
use crate::chat::{ChatAssetStore, ChatConnector};
use crate::engagement::EngagementController;
use crate::moderation::{BlockFailed, BlockedUsersSet};
use crate::settings::PreferencesStore;

/// What the chats of all channels share.
pub(super) struct Chats {
	pub client: TwitchClient,
	pub auth: Entity<AuthStore>,
	pub preferences: Entity<PreferencesStore>,
	pub connector: ChatConnector,
	pub assets: ChatAssetStore,
	pub blocked: Entity<BlockedUsersSet>,
	pub engagement: Entity<EngagementController>,
}

impl Chats {
	pub fn new(
		client: TwitchClient, auth: Entity<AuthStore>, preferences: Entity<PreferencesStore>,
		connector: ChatConnector, window: &mut Window, cx: &mut App,
	) -> Self {
		Self {
			assets: ChatAssetStore::new(client.clone(), connector.providers().clone()),
			blocked: cx.new(|_| BlockedUsersSet::new(client.clone())),
			engagement: cx.new(|cx| {
				EngagementController::new(client.clone(), preferences.clone(), window, cx)
			}),
			client,
			auth,
			preferences,
			connector,
		}
	}

	/// Stops what goes on for the stream that was watched, whose chat the caller drops.
	pub fn close(&self, cx: &mut App) {
		(self.engagement).update(cx, |engagement, cx| engagement.set_channel(None, cx));
	}

	/// Forgets what belongs to the user who was signed in.
	pub fn account_changed(&self, cx: &mut App) {
		self.blocked.update(cx, BlockedUsersSet::forget);
		(self.engagement).update(cx, EngagementController::session_changed);
	}
}

/// Tells the user that somebody was not blocked after all, whose messages are shown again.
pub(super) fn tell_block_failed(failed: &BlockFailed, cx: &App) {
	let name = &failed.user.display_name;
	let text = if failed.needs_login {
		format!("Sign in to block {name}.")
	} else {
		format!("{name} could not be blocked.")
	};
	cx.show_toast(&text, ToastDuration::Long);
}
