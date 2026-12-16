//! The user's preferences, and the store that keeps them across restarts.

mod preferences;
mod store;

pub use preferences::{
	AdProxyPreferences, ChatPreferences, PlaybackPreferences, Preferences, ThemeMode,
	TimestampFormat,
};
pub use store::PreferencesStore;
