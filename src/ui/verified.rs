//! The badge of a channel that Twitch has verified.

use gpui::prelude::*;
use gpui::{Svg, svg};

/// The badge beside the name of a Twitch partner, which the app sizes and colors.
#[must_use]
pub fn verified_icon() -> Svg {
	svg().data(include_bytes!("icons/verified.svg")).flex_none()
}
