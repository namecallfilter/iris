//! Iris's type scale, and the styles of text that is outside it.

use gpui::components::{TypeStyle, Typography};
use gpui::{FontWeight, px};

/// The title at the top of a screen.
pub const PAGE_TITLE: TypeStyle = style(32., 40., FontWeight::EXTRA_BOLD, -0.6);
/// The title of a section of a screen.
pub const SECTION_TITLE: TypeStyle = style(24., 32., FontWeight::EXTRA_BOLD, -0.3);
/// The action beside a section's title.
pub const SECTION_ACTION: TypeStyle = style(16., 24., FontWeight::BOLD, 0.);
/// A message in the place of content, such as that there is none or that it did not load.
pub const STATUS: TypeStyle = style(14., 20., FontWeight::SEMIBOLD, 0.);
/// The name of the channel that a card is about.
pub const CARD_NAME: TypeStyle = style(16., 20., FontWeight::BOLD, -0.1);
/// The title of the stream that a card is about.
pub const CARD_TITLE: TypeStyle = style(14., 18., FontWeight::MEDIUM, 0.);
/// The least prominent line of a card.
pub const CARD_DETAIL: TypeStyle = style(13., 16., FontWeight::SEMIBOLD, 0.);
/// Text under a small tile.
pub const TILE_LABEL: TypeStyle = style(12., 16., FontWeight::BOLD, 0.);
/// Text on a badge over an image.
pub const BADGE: TypeStyle = style(11., 13., FontWeight::BOLD, 0.2);

/// Material's type scale with Iris's heavier titles, whose larger sizes are set a little tighter.
pub(super) fn type_scale() -> Typography {
	Typography {
		headline_small: style(18., 24., FontWeight::SEMIBOLD, -0.2),
		title_large: style(24., 30.5, FontWeight::SEMIBOLD, -0.3),
		title_medium: style(16., 24., FontWeight::SEMIBOLD, -0.1),
		title_small: style(16., 23., FontWeight::SEMIBOLD, -0.1),
		body_large: style(16., 24., FontWeight::MEDIUM, 0.),
		body_medium: style(14., 20., FontWeight::NORMAL, 0.),
		body_small: style(12., 16., FontWeight::NORMAL, 0.),
		label_large: style(14., 20., FontWeight::MEDIUM, 0.),
		label_medium: style(12., 16., FontWeight::MEDIUM, 0.),
		label_small: style(11., 16., FontWeight::MEDIUM, 0.1),
		..Typography::default()
	}
}

const fn style(size: f32, line_height: f32, weight: FontWeight, tracking: f32) -> TypeStyle {
	TypeStyle {
		size: px(size),
		line_height: px(line_height),
		weight,
		tracking: px(tracking),
		font_family: None,
	}
}
