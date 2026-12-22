//! Iris's look: its theme, the measures and text styles of its layouts, and the widgets that its
//! screens share.
//!
//! The app calls [`set_theme`] before it opens its window. Every widget panics without it.

mod avatar;
mod category;
mod header;
mod highlight_card;
mod highlight_deck;
mod list_scroll;
mod pull_to_refresh;
pub mod radius;
mod remote_image;
mod scroll_chrome;
mod section_body;
mod segmented_group;
mod skeleton;
pub mod spacing;
mod stream;
#[cfg(test)]
pub(crate) mod tests;
mod theme;
mod ticks;
mod tinted_icon;
mod title_tooltip;
pub mod typography;
mod verified;
mod viewers;

pub use avatar::AvatarRing;
pub use category::{BrowseCategory, CategoryCard, CategoryCardSkeleton};
pub use header::{PageHeader, SectionHeader};
pub use highlight_card::HighlightCard;
pub use highlight_deck::{DeckState, Highlight, HighlightDeck};
pub use list_scroll::ListScroll;
pub use pull_to_refresh::{PullToRefresh, refreshable};
pub use remote_image::{remote_image, sized_url, stamped_url};
pub use scroll_chrome::{FADE_HEIGHT, ScrollChrome, header_fade, header_room, veil};
pub use section_body::{EmptyMessage, ErrorBanner, LoadState, SectionBody, loading_row};
pub use segmented_group::{SegmentedGroup, SegmentedItem};
pub use skeleton::Skeleton;
pub use stream::{StreamCard, StreamCardSkeleton, StreamChannel, StreamSort, StreamSortSelector};
pub use theme::{
	ThemeMode, color_scheme, is_dark, live_red, set_theme, show_system_bar_icons, theme,
};
pub use ticks::tick_each_second;
pub use tinted_icon::TintedIcon;
pub use title_tooltip::{HoldableTitle, TITLE_TOOLTIP_STAYS, title_tooltip};
pub use verified::verified_icon;
pub use viewers::{compact_count, grouped, live_dot};
