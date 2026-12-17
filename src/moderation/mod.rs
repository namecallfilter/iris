//! What the user can do about somebody in a chat: see who they are and who else is there, block
//! them, and report them to Twitch.
//!
//! The app keeps one [`BlockedUsersSet`], as a block holds in every channel, and has it
//! [forget](BlockedUsersSet::forget) the blocks when another user signs in. A chat observes it,
//! leaves out the messages that it [hides](BlockedUsersSet::hides) and the quotes in replies to
//! [those](BlockedUsersSet::hides_parent), and shows a [`ChatUserCard`] or a [`ChattersSheet`]
//! until that asks to be closed. Dropping any of them aborts what it loads.

mod blocked_users;
mod chat_user_card;
mod chatters_sheet;
mod report;
#[cfg(test)]
mod tests;

use std::rc::Rc;

pub use blocked_users::{BlockFailed, BlockedUsersSet};
pub use chat_user_card::ChatUserCard;
pub use chatters_sheet::ChattersSheet;
use gpui::{App, Window};
pub use report::ReportScreen;

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
/// Is called with the login of a user.
type LoginHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;
