use std::rc::Rc;

use gpui::components::{ListItem, ModalBottomSheet, SheetState};
use gpui::native::AccessibleElement;
use gpui::prelude::*;
use gpui::{App, Entity, SharedString, Window, div};

use crate::player::hls::{Quality, QualitySelection};
use crate::ui::{SectionHeader, spacing};

/// A sheet that offers `qualities`, of which the user has chosen `selected`.
pub(super) fn quality_sheet(
	state: &Entity<SheetState>, qualities: &[Quality], selected: QualitySelection,
	on_select: impl Fn(&QualitySelection, &mut Window, &mut App) + 'static,
	on_dismiss: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> ModalBottomSheet {
	let on_select = Rc::new(on_select);
	let fixed = qualities.iter().copied().map(QualitySelection::Fixed);
	let choices = [QualitySelection::Auto]
		.into_iter()
		.chain(fixed)
		.chain([QualitySelection::AudioOnly]);
	let items = choices.map(|quality| {
		let on_select = Rc::clone(&on_select);
		let name = name(quality);
		ListItem::selectable(name.clone(), name, quality == selected)
			.on_click(move |_, window, cx| on_select(&quality, window, cx))
	});
	ModalBottomSheet::new(state, move |_, window, cx| on_dismiss(&(), window, cx))
		.pane_title("Video quality")
		.child(
			div()
				.test_tag("quality-sheet")
				.flex()
				.flex_col()
				.gap(spacing::XS)
				.px(spacing::LG)
				.pb(spacing::LG)
				.child(SectionHeader::new("Video quality"))
				.children(items),
		)
}

fn name(quality: QualitySelection) -> SharedString {
	match quality {
		QualitySelection::Auto => "Auto".into(),
		QualitySelection::Fixed(quality) => quality.to_string().into(),
		QualitySelection::AudioOnly => "Audio only".into(),
	}
}
