//! The Following tab: the channels that the signed-in user follows, or an offer to sign in.
//!
//! The app keeps one [`FollowingStore`] and tells it when the session of its
//! [`TwitchClient`](crate::api::TwitchClient) changes. It shows the store in a
//! [`FollowingScreen`], whose handlers open the app's other screens.

mod channel_row;
mod live_card;
mod login_offer;
mod screen;
mod store;
#[cfg(test)]
mod tests;

pub use login_offer::LoginOfferView;
pub use screen::FollowingScreen;
pub use store::FollowingStore;
