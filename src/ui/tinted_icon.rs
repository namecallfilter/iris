//! An icon on a tinted square, which leads a row or a message.

use gpui::prelude::*;
use gpui::{App, Pixels, Svg, Window, div, px};

use super::{color_scheme, radius};

const SIZE: Pixels = px(40.);
const ICON: Pixels = px(24.);

/// An icon on a square with round corners in a tint of the theme, as settings, options and empty
/// states lead their rows and messages with.
#[derive(Debug, IntoElement)]
#[must_use]
pub struct TintedIcon {
	icon: Svg,
	tint: Tint,
}

#[derive(Debug, Clone, Copy)]
enum Tint {
	Primary,
	Secondary,
}

impl TintedIcon {
	/// `icon` on the theme's primary container, for what stands out, such as the way to sign in.
	pub fn primary(icon: Svg) -> Self {
		Self {
			icon,
			tint: Tint::Primary,
		}
	}

	/// `icon` on the theme's secondary container, for the rows of a list of settings or options.
	pub fn secondary(icon: Svg) -> Self {
		Self {
			icon,
			tint: Tint::Secondary,
		}
	}
}

impl RenderOnce for TintedIcon {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let (container, content) = match self.tint {
			Tint::Primary => (scheme.primary_container, scheme.on_primary_container),
			Tint::Secondary => (scheme.secondary_container, scheme.on_secondary_container),
		};
		div()
			.flex()
			.flex_none()
			.items_center()
			.justify_center()
			.size(SIZE)
			.rounded(radius::SM)
			.bg(container)
			.child(self.icon.flex_none().size(ICON).text_color(content))
	}
}
