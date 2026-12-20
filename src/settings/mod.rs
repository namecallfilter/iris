//! The user's preferences, the store that keeps them across restarts, and the screen that changes
//! them.

mod accepted_chat_rules;
mod preferences;
mod proxy_url;
mod recent_emotes;
mod screen;
mod search_history;
mod store;

pub use accepted_chat_rules::AcceptedChatRules;
pub use preferences::{
	AdProxyPreferences, BrowsePreferences, ChatPreferences, PlaybackPreferences, Preferences,
	TimestampFormat,
};
pub use proxy_url::{InvalidProxyUrl, ProxyUrl};
pub use recent_emotes::RecentEmotes;
pub use screen::{SettingsEvent, SettingsScreen};
pub use search_history::SearchHistory;
pub use store::PreferencesStore;
