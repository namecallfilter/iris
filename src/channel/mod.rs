//! The page of a channel: who it is, whether it is live, whether the user follows it or is
//! subscribed to it, and its past broadcasts.

mod header;
mod screen;
mod store;
#[cfg(test)]
pub(crate) mod tests;
mod video_card;

pub use screen::ChannelScreen;
