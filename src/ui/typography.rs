//! Iris's type scale, and the styles of text that is outside it.

use gpui::components::{TypeStyle, Typography};
use gpui::{FontWeight, px};

/// The title at the top of a screen.
pub const PAGE_TITLE: TypeStyle = style(32., 40., FontWeight::EXTRA_BOLD);
/// The title of a section of a screen.
pub const SECTION_TITLE: TypeStyle = style(24., 32., FontWeight::EXTRA_BOLD);
/// The action beside a section's title.
pub const SECTION_ACTION: TypeStyle = style(17., 24., FontWeight::BOLD);
/// A message in the place of content, such as that there is none or that it did not load.
pub const STATUS: TypeStyle = style(14., 20., FontWeight::BOLD);
/// The name of the channel that a card is about.
pub const CARD_NAME: TypeStyle = style(16., 19., FontWeight::EXTRA_BOLD);
/// The title of the stream that a card is about.
pub const CARD_TITLE: TypeStyle = style(14., 16.5, FontWeight::MEDIUM);
/// The least prominent line of a card.
pub const CARD_DETAIL: TypeStyle = style(13., 16., FontWeight::MEDIUM);
/// Text under a small tile.
pub const TILE_LABEL: TypeStyle = style(12., 16., FontWeight::EXTRA_BOLD);
/// Text on a badge over an image.
pub const BADGE: TypeStyle = style(11., 13., FontWeight::BOLD);

/// Material's type scale with Iris's heavier titles, and letters set as the typeface spaces them.
pub(super) fn type_scale() -> Typography {
	Typography {
		headline_small: style(18., 24., FontWeight::SEMIBOLD),
		title_large: style(24., 30.5, FontWeight::SEMIBOLD),
		title_medium: style(16., 24., FontWeight::SEMIBOLD),
		title_small: style(16., 23., FontWeight::SEMIBOLD),
		body_large: style(16., 24., FontWeight::MEDIUM),
		body_medium: style(14., 20., FontWeight::NORMAL),
		body_small: style(12., 16., FontWeight::NORMAL),
		label_large: style(14., 20., FontWeight::MEDIUM),
		label_medium: style(12., 16., FontWeight::MEDIUM),
		label_small: style(11., 16., FontWeight::MEDIUM),
		..Typography::default()
	}
}

const fn style(size: f32, line_height: f32, weight: FontWeight) -> TypeStyle {
	TypeStyle {
		size: px(size),
		line_height: px(line_height),
		weight,
		tracking: px(0.),
	}
}
