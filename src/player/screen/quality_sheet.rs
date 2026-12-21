use std::rc::Rc;

use gpui::android::{Accessibility, AccessibleElement, RippleElement, Role};
use gpui::components::{ModalBottomSheet, SheetState, Theme, TypeStyleExt};
use gpui::material_symbols::CHECK;
use gpui::prelude::*;
use gpui::{App, Entity, FontWeight, Hsla, ReadGlobal, SharedString, Window, div, px};

use crate::player::hls::{Quality, QualitySelection};
use crate::ui::{color_scheme, radius, spacing, typography};

/// A sheet that offers `qualities`, of which the user has chosen `selected`, which stands out on a
/// tonal pill.
pub(super) fn quality_sheet(
	state: &Entity<SheetState>, qualities: &[Quality], selected: QualitySelection,
	on_select: impl Fn(&QualitySelection, &mut Window, &mut App) + 'static,
	on_dismiss: impl Fn(&(), &mut Window, &mut App) + 'static, window: &Window, cx: &App,
) -> ModalBottomSheet {
	let scheme = color_scheme(window, cx);
	let body_large = Theme::global(cx).typography.body_large;
	let on_select = Rc::new(on_select);
	let fixed = qualities.iter().copied().map(QualitySelection::Fixed);
	let choices = [QualitySelection::Auto]
		.into_iter()
		.chain(fixed)
		.chain([QualitySelection::AudioOnly]);
	let rows = choices.map(|quality| {
		let on_select = Rc::clone(&on_select);
		let name = name(quality);
		let is_selected = quality == selected;
		let (background, color) = if is_selected {
			(scheme.primary_container, scheme.on_primary_container)
		} else {
			(scheme.surface_container_low, scheme.on_surface)
		};
		let check = is_selected.then(|| {
			div()
				.flex_none()
				.accessibility(Accessibility::hidden)
				.child(CHECK.svg().size(px(24.)).text_color(color))
		});
		div()
			.id(name.clone())
			.flex()
			.items_center()
			.gap(spacing::MD)
			.min_h(px(56.))
			.px(spacing::XL)
			.rounded(radius::MD)
			.bg(background)
			.type_style(body_large)
			.when(is_selected, |row| row.font_weight(FontWeight::BOLD))
			.text_color(color)
			.ripple(Hsla::from(color).alpha(0.1))
			.accessibility(|row| row.role(Role::RadioButton).selected(is_selected))
			.on_click(move |_, window, cx| on_select(&quality, window, cx))
			.child(div().flex_1().min_w_0().child(name))
			.children(check)
	});
	ModalBottomSheet::new(state, move |_, window, cx| on_dismiss(&(), window, cx))
		.pane_title("Video quality")
		.child(
			div()
				.test_tag("quality-sheet")
				.flex()
				.flex_col()
				.min_h_0()
				.px(spacing::LG)
				.child(
					div()
						.px(spacing::SM)
						.pb(spacing::LG)
						.type_style(typography::SECTION_TITLE)
						.text_color(scheme.on_surface)
						.accessibility(|title| title.role(Role::Heading))
						.child("Quality"),
				)
				.child(
					div().id("qualities").min_h_0().overflow_y_scroll().child(
						div()
							.flex()
							.flex_col()
							.gap(spacing::XS)
							.pb(spacing::LG)
							.children(rows),
					),
				),
		)
}

fn name(quality: QualitySelection) -> SharedString {
	match quality {
		QualitySelection::Auto => "Auto".into(),
		QualitySelection::Fixed(quality) => quality.to_string().into(),
		QualitySelection::AudioOnly => "Audio only".into(),
	}
}
