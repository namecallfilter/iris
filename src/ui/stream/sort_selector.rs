//! The button that says what order a list is in, and its menu of the others.

use std::fmt;
use std::rc::Rc;

use gpui::components::{DropdownMenu, Theme, TypeStyleExt};
use gpui::material_symbols::{ARROW_DROP_DOWN, CHECK, SCHEDULE, SORT};
use gpui::native::{
	AccessibleElement, AppExt, HapticFeedback, RippleElement, Role, StyledExt, TouchTargetElement,
};
use gpui::prelude::*;
use gpui::{App, ElementId, Pixels, ReadGlobal, Svg, Window, div, px, svg};

use super::StreamSort;
use crate::ui::{color_scheme, spacing};

const ICON: Pixels = px(20.);
const MENU_WIDTH: Pixels = px(240.);

type SelectHandler = Rc<dyn Fn(StreamSort, &mut Window, &mut App)>;

/// A button that says what order a list is in, and opens a menu to choose another from.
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
		let text = Theme::global(cx).typography.body_medium;
		let Self {
			id,
			selected,
			options,
			on_select,
		} = self;
		let open = window.use_keyed_state(id.clone(), cx, |_, _| false);
		let ripple = scheme.on_surface.alpha(0.1);

		let option = |sort: StreamSort| {
			let open = open.clone();
			let on_select = Rc::clone(&on_select);
			let check = CHECK.svg().size(ICON).text_color(scheme.on_surface);
			div()
				.id(sort.label())
				.flex()
				.items_center()
				.gap(spacing::MD)
				.w(MENU_WIDTH)
				.min_h(px(48.))
				.px(spacing::MD)
				.type_style(text)
				.text_color(scheme.on_surface)
				.ripple(ripple)
				.accessibility(|option| option.role(Role::Button).selected(sort == selected))
				.on_click(move |_, window, cx| {
					open.write(cx, false);
					if sort != selected {
						cx.perform_haptic_feedback(HapticFeedback::SegmentTick);
						on_select(sort, window, cx);
					}
				})
				.child(icon(sort).text_color(scheme.on_surface))
				.child(div().flex_1().min_w_0().child(sort.label()))
				.child(
					div()
						.flex_none()
						.size(ICON)
						.when(sort == selected, |place| place.child(check)),
				)
		};
		let menu = open.read(cx).then(|| {
			let open = open.clone();
			DropdownMenu::new("sort-menu", move |_, _, cx| open.write(cx, false))
				.children(options.iter().copied().map(option))
		});

		div()
			.child(
				div()
					.id(id)
					.flex()
					.items_center()
					.gap(spacing::SM)
					.py(spacing::MD)
					.touch_target(px(48.))
					.type_style(text)
					.text_color(scheme.on_surface)
					.ripple(ripple)
					.accessibility(|button| {
						button
							.role(Role::Button)
							.click_label("Change the order")
							.expanded(menu.is_some())
					})
					.on_click(move |_, _, cx| open.write(cx, true))
					.child(icon(selected).text_color(scheme.on_surface))
					.child(div().min_w_0().truncate().child(selected.label()))
					.child(
						ARROW_DROP_DOWN
							.svg()
							.size(px(24.))
							.text_color(scheme.on_surface),
					),
			)
			.children(menu)
	}
}

fn icon(sort: StreamSort) -> Svg {
	let icon = match sort {
		StreamSort::RecommendedForYou => svg().data(include_bytes!("../icons/auto_awesome.svg")),
		StreamSort::ViewersHighToLow => SORT.svg(),
		StreamSort::ViewersLowToHigh => SORT.svg().scale_y(-1.),
		StreamSort::RecentlyStarted => SCHEDULE.svg(),
	};
	icon.flex_none().size(ICON)
}
