//! Iris's corner radii, which are also the steps of its theme's shape scale, so that its own
//! surfaces and Material's components round alike.

use gpui::{Pixels, px};

/// 8 dp, for small controls and the menus of the theme's components.
pub const XS: Pixels = px(8.);
/// 12 dp, for thumbnails, tinted icons and loading placeholders.
pub const SM: Pixels = px(12.);
/// 16 dp, for box art and small panels.
pub const MD: Pixels = px(16.);
/// 20 dp, for cards, banners and panels.
pub const LG: Pixels = px(20.);
/// 28 dp, for large surfaces such as sheets and dialogs.
pub const XL: Pixels = px(28.);
/// Fully round ends at any height.
pub const PILL: Pixels = px(999.);
