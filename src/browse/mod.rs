//! Browse: the categories and live channels on Twitch, the streams of one category, and the
//! search for channels and categories.
//!
//! Each screen is a view that loads what it shows through a
//! [`TwitchClient`](crate::api::TwitchClient) and calls the app's [`BrowseCallbacks`] to open
//! another screen. Dropping a screen aborts its requests.

mod browse_screen;
mod callbacks;
mod category_streams_screen;
mod feed;
mod feed_list;
mod listings;
mod mappers;
mod search_results;
mod search_screen;
#[cfg(test)]
mod tests;

pub use browse_screen::BrowseScreen;
pub use callbacks::BrowseCallbacks;
pub use category_streams_screen::CategoryStreamsScreen;
pub use mappers::{browse_category, stream_channel};
pub use search_screen::SearchScreen;
