//! The button that says what order a list is in, and its menu of the others.

use std::fmt;
use std::rc::Rc;

use gpui::android::{
	AccessibleElement, AnchorAlign, AppExt, HapticFeedback, RippleElement, Role, StyledExt,
	TouchTargetElement,
};
use gpui::components::{DropdownMenu, DropdownMenuItem, Theme, TypeStyleExt};
use gpui::material_symbols::{ARROW_DROP_DOWN, AUTO_AWESOME, CHECK, SCHEDULE, SORT};
use gpui::prelude::*;
use gpui::{App, ElementId, Hsla, Pixels, ReadGlobal, Svg, Window, div, px};

use super::StreamSort;
use crate::ui::{color_scheme, spacing};

const ICON: Pixels = px(20.);

type SelectHandler = Rc<dyn Fn(StreamSort, &mut Window, &mut App)>;

/// A tonal pill at the end of its row that says what order a list is in, and opens a menu under it
/// to choose another from.
#[derive(IntoElement)]
#[must_use]
pub struct StreamSortSelector {
	id: ElementId,
	selected: StreamSort,
	options: &'static [StreamSort],
	on_select: SelectHandler,
}

impl fmt::Debug for StreamSortSelector {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("StreamSortSelector")
			.field("id", &self.id)
			.field("selected", &self.selected)
			.field("options", &self.options)
			.finish_non_exhaustive()
	}
}

impl StreamSortSelector {
	/// A button for a list in the order `selected`, which calls `on_select` with another of the
	/// `options` when the user chooses it. Its `id` keeps whether its menu is open.
	pub fn new(
		id: impl Into<ElementId>, selected: StreamSort, options: &'static [StreamSort],
		on_select: impl Fn(StreamSort, &mut Window, &mut App) + 'static,
	) -> Self {
		Self {
			id: id.into(),
			selected,
			options,
			on_select: Rc::new(on_select),
		}
	}
}

impl RenderOnce for StreamSortSelector {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let text = Theme::global(cx).typography.label_large;
		let Self {
			id,
			selected,
			options,
			on_select,
		} = self;
		let open = window.use_keyed_state(id.clone(), cx, |_, _| false);
		let on_trigger = Hsla::from(scheme.on_secondary_container);

		let option = |sort: StreamSort| {
			let open = open.clone();
			let on_select = Rc::clone(&on_select);
			let is_selected = sort == selected;
			DropdownMenuItem::new(sort.label(), sort.label())
				.leading_icon(icon(sort))
				.when(is_selected, |option| option.trailing_icon(CHECK.svg()))
				.selected(is_selected)
				.on_click(move |_, window, cx| {
					open.write(cx, false);
					if !is_selected {
						cx.perform_haptic_feedback(HapticFeedback::SegmentTick);
						on_select(sort, window, cx);
					}
				})
		};
		let menu = open.read(cx).then(|| {
			let open = open.clone();
			DropdownMenu::new("sort-menu", move |_, _, cx| open.write(cx, false))
				.align(AnchorAlign::End)
				.children(options.iter().copied().map(option))
		});

		let trigger = div()
			.id(id)
			.flex()
			.items_center()
			.gap(spacing::SM)
			.min_h(px(40.))
			.pl(spacing::LG)
			.pr(spacing::MD)
			.rounded_full()
			.bg(scheme.secondary_container)
			.touch_target(px(48.))
			.type_style(text)
			.text_color(on_trigger)
			.ripple(on_trigger.alpha(0.1))
			.accessibility(|button| {
				button
					.role(Role::Button)
					.click_label("Change the order")
					.expanded(menu.is_some())
			})
			.on_click(move |_, _, cx| open.write(cx, true))
			.child(icon(selected))
			.child(div().min_w_0().truncate().child(selected.label()))
			.child(ARROW_DROP_DOWN.svg().flex_none().size(px(24.)));

		// A row of a list cuts a touch target where the row ends, so the pill leaves room for its
		// own in the rows it is in.
		div()
			.flex()
			.justify_end()
			.pt(spacing::XS)
			.pb(spacing::SM)
			.child(div().child(trigger).children(menu))
	}
}

fn icon(sort: StreamSort) -> Svg {
	let icon = match sort {
		StreamSort::RecommendedForYou => AUTO_AWESOME.svg(),
		StreamSort::ViewersHighToLow => SORT.svg(),
		StreamSort::ViewersLowToHigh => SORT.svg().scale_y(-1.),
		StreamSort::RecentlyStarted => SCHEDULE.svg(),
	};
	icon.flex_none().size(ICON)
}
