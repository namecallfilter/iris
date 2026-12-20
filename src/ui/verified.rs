//! The badge of a channel that Twitch has verified.

use gpui::Svg;
use gpui::material_symbols::VERIFIED;
use gpui::prelude::*;

/// The badge beside the name of a Twitch partner, which the app sizes and colors.
#[must_use]
pub fn verified_icon() -> Svg {
	VERIFIED.svg_filled().flex_none()
}
