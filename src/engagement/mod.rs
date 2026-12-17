//! What viewers do in a live channel beside chatting: vote in its polls, predict for channel
//! points, claim the bonus for watching, and share watch streaks and subscription anniversaries.
//!
//! The player keeps one [`EngagementController`], tells it which channel is watched and when the
//! session of its [`TwitchClient`](crate::api::TwitchClient) changes, and places the views, each of
//! which shows nothing while there is nothing to do:
//! - [`PollCard`] and [`PredictionCard`] above the chat,
//! - [`MilestoneShareBanner`] above the message field,
//! - [`ChannelPointsBonusButton`] beside it.

mod bonus;
mod bonus_button;
mod controller;
mod format;
mod milestones;
mod parts;
mod poll_card;
mod polls;
mod prediction_card;
mod predictions;
mod share_banner;
#[cfg(test)]
mod tests;
mod timing;
mod wager_form;

pub use bonus_button::ChannelPointsBonusButton;
pub use controller::{EngagementChannel, EngagementController};
pub use poll_card::PollCard;
pub use prediction_card::PredictionCard;
pub use share_banner::MilestoneShareBanner;
