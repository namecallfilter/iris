//! Iris's look: its theme, the measures and text styles of its layouts, and the widgets that its
//! screens share.
//!
//! The app gives [`theme`] to [`Theme::set`](gpui::components::Theme::set) and serves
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
mod skeleton;
pub mod spacing;
mod stream;
#[cfg(test)]
mod tests;
mod theme;
pub mod typography;
mod viewers;

pub use avatar::AvatarRing;
pub use category::{BrowseCategory, CategoryCard, CategoryCardSkeleton};
pub use header::{PageHeader, PageHeaderLayout, SectionHeader};
pub use list_scroll::ListScroll;
pub use pull_to_refresh::{PullToRefresh, PullToRefreshArea};
pub use scroll_chrome::ScrollChrome;
pub use section_body::{EmptyMessage, ErrorBanner, LoadState, SectionBody};
pub use skeleton::Skeleton;
pub use stream::{StreamCard, StreamCardSkeleton, StreamChannel, StreamSort, StreamSortSelector};
pub use theme::{color_scheme, live_red, theme};
pub use viewers::compact_count;
