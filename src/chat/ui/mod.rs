//! What chats look like.

mod banners;
mod composer;
mod emote_picker;
mod handlers;
mod links;
mod message_row;
mod name_color;
mod notice_text;
mod panel;
mod rich_text;
mod timeline;
mod tokens;

pub use panel::ChatPanel;

#[cfg(test)]
pub(crate) mod tests;
