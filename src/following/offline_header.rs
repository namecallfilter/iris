use std::time::Duration;

use gpui::android::{
	AccessibleElement, Animated, CubicBezier, RippleElement, Role, StyledExt, Timing,
	TransitionElement,
};
use gpui::components::{Theme, TypeStyleExt};
use gpui::material_symbols::EXPAND_MORE;
use gpui::prelude::*;
use gpui::{App, ClickEvent, Hsla, ReadGlobal, SharedString, Window, div, px};

use crate::ui::{SegmentedItem, color_scheme, spacing, typography};

const TOGGLE: Duration = Duration::from_millis(200);

type ToggleHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The header of the followed channels that are not live, at the top of their grouped list: how
/// many there are, and a chevron that turns as a tap folds or opens the list.
#[derive(IntoElement)]
pub(super) struct OfflineHeader {
	/// How many channels have loaded, and a `+` if more follow.
	pub count: SharedString,
	pub expanded: bool,
	/// How many items the group has, the header's included.
	pub group: usize,
	pub on_toggle: ToggleHandler,
}

impl RenderOnce for OfflineHeader {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let on_surface = Hsla::from(scheme.on_surface);
		let expanded = self.expanded;
		let chevron = EXPAND_MORE
			.svg()
			.flex_none()
			.size(px(24.))
			.text_color(scheme.on_surface_variant)
			.rotate(if expanded { 0. } else { -90. })
			.transition(
				Animated::Rotation,
				Timing::tween(TOGGLE, CubicBezier::EASE_IN_OUT),
			);
		let count = div()
			.flex_none()
			.px(spacing::SM)
			.py(px(2.))
			.rounded_full()
			.bg(scheme.secondary_container)
			.type_style(Theme::global(cx).typography.label_large)
			.text_color(scheme.on_secondary_container)
			.child(self.count);
		SegmentedItem::new(0, self.group).child(
			div()
				.id("offline")
				.flex()
				.items_center()
				.gap(spacing::MD)
				.min_h(px(72.))
				.px(spacing::XL)
				.py(spacing::LG)
				.ripple(on_surface.alpha(0.1))
				.accessibility(|header| {
					let verb = if expanded { "Collapse" } else { "Expand" };
					header
						.role(Role::Button)
						.expanded(expanded)
						.click_label(verb)
				})
				.on_click(self.on_toggle)
				.child(
					div()
						.min_w_0()
						.type_style(typography::SECTION_TITLE)
						.text_color(on_surface)
						.child("Offline"),
				)
				.child(count)
				.child(div().flex_1())
				.child(chevron),
		)
	}
}
