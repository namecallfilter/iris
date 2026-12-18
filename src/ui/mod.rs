//! Iris's look: its theme, the measures and text styles of its layouts, and the widgets that its
//! screens share.
//!
//! The app calls [`set_theme`] and serves
//! [`MaterialSymbols`](gpui::material_symbols::MaterialSymbols) as its assets before it opens its
//! window. Every widget panics without the one, and has no icons without the other.

mod avatar;
mod category;
mod header;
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
mod tinted_icon;
pub mod typography;
mod verified;
mod viewers;

pub use avatar::AvatarRing;
pub use category::{BrowseCategory, CategoryCard, CategoryCardSkeleton};
pub use header::{PageHeader, PageHeaderLayout, SectionHeader};
pub use list_scroll::ListScroll;
pub use pull_to_refresh::{PullToRefresh, PullToRefreshArea};
pub use remote_image::{remote_image, sized_url};
pub use scroll_chrome::ScrollChrome;
pub use section_body::{EmptyMessage, ErrorBanner, LoadState, SectionBody, loading_row};
pub use segmented_group::{SegmentedGroup, SegmentedItem};
pub use skeleton::Skeleton;
pub use stream::{StreamCard, StreamCardSkeleton, StreamChannel, StreamSort, StreamSortSelector};
pub use theme::{
	ThemeMode, color_scheme, is_dark, live_red, set_theme, show_system_bar_icons, theme,
};
pub use tinted_icon::TintedIcon;
pub use verified::verified_icon;
pub use viewers::{compact_count, live_dot};
