//! The screen that shows what the [`PlayerController`](super::PlayerController) plays.
//!
//! The app keeps one [`PlayerScreen`], which is over its other screens: it fills the window, or is a
//! bar under them that plays on while the user looks around. It draws the video at the same place in
//! its tree in each of its layouts, as Android would otherwise make a new view for it.

mod chat_drawer;
mod chat_options;
mod chat_side;
mod chats;
mod format;
mod mini_player;
mod operations;
mod overlay;
mod player_screen;
mod problem;
mod quality_sheet;
mod seek_bar;
mod storyboard;
mod watching;

#[cfg(test)]
mod tests;

use gpui::Window;
pub use player_screen::{PlayerScreen, PlayerScreenEvent};
pub use watching::Show;

/// Whether the video takes the window's height, with the chat beside it rather than below.
fn is_landscape(window: &Window) -> bool {
	let size = window.viewport_size();
	size.width > size.height
}
