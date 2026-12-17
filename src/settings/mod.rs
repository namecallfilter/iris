//! The user's preferences, the store that keeps them across restarts, and the screen that changes
//! them.

mod preferences;
mod proxy_url;
mod screen;
mod search_history;
mod store;

pub use preferences::{
	AdProxyPreferences, BrowsePreferences, ChatPreferences, PlaybackPreferences, Preferences,
	TimestampFormat,
};
pub use proxy_url::{InvalidProxyUrl, ProxyUrl};
pub use screen::{SettingsEvent, SettingsScreen};
pub use search_history::SearchHistory;
pub use store::PreferencesStore;
