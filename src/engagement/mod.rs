//! What viewers do in a live channel beside chatting: vote in its polls, predict for channel
//! points, claim the bonus for watching, and share watch streaks and subscription anniversaries.
//!
//! The player keeps one [`EngagementController`], tells it which channel is watched and when the
//! session of its [`TwitchClient`](crate::api::TwitchClient) changes, and places what there is to
//! do, which is nothing while there is nothing to do:
//! - the [highlights](crate::ui::Highlight) of [`PollCard`], [`PredictionCard`] and
//!   [`MilestoneShareBanner`] in the deck above the chat, along with the view of [`PredictionCard`],
//!   which is the sheet in which the user predicts,
//! - [`ChannelPointsBonusButton`] above the chat.

mod bonus;
mod bonus_button;
mod controller;
mod format;
mod milestones;
mod outcomes;
mod parts;
mod poll_card;
mod polls;
mod prediction_card;
mod predictions;
mod share_banner;
#[cfg(test)]
pub(crate) mod tests;
mod timing;
mod wager_form;

pub use bonus_button::ChannelPointsBonusButton;
pub use controller::{EngagementChannel, EngagementController};
pub use poll_card::PollCard;
pub use prediction_card::PredictionCard;
pub use share_banner::MilestoneShareBanner;
