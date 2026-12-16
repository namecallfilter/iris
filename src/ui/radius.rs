//! The corner radii of what the theme's shape scale does not cover.

use gpui::{Pixels, px};

/// 7 dp, for thumbnails, box art and loading placeholders.
pub const SM: Pixels = px(7.);
/// 18 dp, for banners and panels.
pub const MD: Pixels = px(18.);
/// 22 dp, for large surfaces.
pub const LG: Pixels = px(22.);
/// Fully round ends at any height.
pub const PILL: Pixels = px(999.);
