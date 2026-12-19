//! Signing in to Twitch in a web page, the session that comes of it, which the app keeps across
//! restarts, and signing out again.

mod integrity;
mod login_screen;
mod oauth;
mod saved_session;
mod store;
#[cfg(test)]
pub(crate) mod tests;

use integrity::IntegrityGranted;
pub use login_screen::{LoginClosed, LoginScreen};
pub use saved_session::SavedSession;
pub use store::{AccountChanged, AuthStore};
