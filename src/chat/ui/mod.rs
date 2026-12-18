//! What chats look like.

mod autocomplete;
mod banners;
mod composer;
mod delay;
mod emote_picker;
mod gate;
mod handlers;
mod links;
mod message_row;
mod name_color;
mod notice_text;
mod panel;
mod rich_text;
mod room_modes;
mod rules_sheet;
mod thread_sheet;
mod timeline;
mod tokens;

pub use delay::ChatVideo;
pub use panel::ChatPanel;
pub use room_modes::{StatusChip, room_mode_chips};

#[cfg(test)]
pub(crate) mod tests;
