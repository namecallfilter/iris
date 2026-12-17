//! The Following tab: the channels that the signed-in user follows, or the channels that are live
//! on Twitch and an offer to sign in.
//!
//! The app keeps one [`FollowingStore`] and tells it when the session of its
//! [`TwitchClient`](crate::api::TwitchClient) changes. It shows the store in a
//! [`FollowingScreen`], whose handlers open the app's other screens, among them the
//! [`LoginOfferScreen`].

mod channel_row;
mod login_offer;
mod offline_header;
mod screen;
mod store;
#[cfg(test)]
pub(crate) mod tests;
mod welcome_card;

pub use login_offer::LoginOfferScreen;
pub use screen::FollowingScreen;
pub use store::FollowingStore;
