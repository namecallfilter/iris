//! The headers of screens and of their sections.

use std::fmt;
use std::time::Duration;

use gpui::android::{
	AccessibleElement, Animated, CubicBezier, RippleElement, Role, StyledExt, Timing,
	TouchTargetElement, TransitionElement, WindowExt,
};
use gpui::components::{IconButton, TypeStyleExt};
use gpui::material_symbols::{ARROW_BACK, CHEVRON_RIGHT, EXPAND_MORE};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, ElementId, Pixels, SharedString, Window, div, px};

use super::{color_scheme, spacing, typography};

const TOGGLE: Duration = Duration::from_millis(180);
/// The space above and below a [`PageHeader`]'s title.
const VERTICAL_PADDING: Pixels = spacing::MD;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Where what is under a [`PageHeader`] goes, from the bottom of the safe area at the top of the
/// screen.
///
/// The header's title takes more room as the window's font scale grows, so what is under it moves
/// down by as much.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageHeaderLayout {
	content_top: Pixels,
	refresh_top: Pixels,
}

impl PageHeaderLayout {
	/// The layout that starts the content at `content_top` and the indicator of a
	/// [`PullToRefresh`](super::PullToRefresh) at `refresh_top` while the title is at its own size.
	#[must_use]
	pub const fn new(content_top: Pixels, refresh_top: Pixels) -> Self {
		Self {
			content_top,
			refresh_top,
		}
	}

	/// Where the content starts while it is not scrolled.
	pub fn content_top(self, window: &Window) -> Pixels {
		self.content_top + title_growth(window)
	}

	/// Where the indicator of a [`PullToRefresh`](super::PullToRefresh) comes out.
	pub fn refresh_top(self, window: &Window) -> Pixels {
		self.refresh_top + title_growth(window)
	}
}

/// How much taller a header's title is at the window's font scale than at its own size. The title
/// takes one line.
fn title_growth(window: &Window) -> Pixels {
	typography::PAGE_TITLE.line_height * (window.font_scale() - 1.)
}

/// The title at the top of a screen, with a way back if it is not one of the app's main screens.
#[derive(IntoElement)]
#[must_use]
pub struct PageHeader {
	title: SharedString,
	on_back: Option<ClickHandler>,
	trailing: Option<AnyElement>,
}

impl fmt::Debug for PageHeader {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("PageHeader")
			.field("title", &self.title)
			.finish_non_exhaustive()
	}
}

impl PageHeader {
	/// The layout under a header with a [back button](Self::on_back).
	pub const BACK_LAYOUT: PageHeaderLayout = PageHeaderLayout::new(px(76.), px(52.));
	/// The layout under a header of one of the app's main screens.
	pub const MAIN_LAYOUT: PageHeaderLayout = PageHeaderLayout::new(px(92.), px(64.));

	/// A header that says `title`.
	pub fn new(title: impl Into<SharedString>) -> Self {
		Self {
			title: title.into(),
			on_back: None,
			trailing: None,
		}
	}

	/// Puts a back button before the title, which calls `handler`.
	pub fn on_back(
		mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	) -> Self {
		self.on_back = Some(Box::new(handler));
		self
	}

	/// Puts `trailing`, such as an icon button or the user's picture, at the end of the header,
	/// centered on the title. It takes no more height than the title, so one up to the header's
	/// height leaves the header, and the [layout](PageHeaderLayout) under it, as they are.
	pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
		self.trailing = Some(trailing.into_any_element());
		self
	}
}

impl RenderOnce for PageHeader {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		div()
			.flex()
			.items_center()
			.gap(spacing::XS)
			.px(spacing::LG)
			.py(VERTICAL_PADDING)
			.when_some(self.on_back, |header, on_back| {
				let icon = ARROW_BACK.svg().auto_mirrored();
				header.child(
					IconButton::standard("back", "Back", icon)
						.on_click(on_back)
						.my(px(-8.))
						.ml(px(-8.)),
				)
			})
			.child(
				div()
					.flex_1()
					.min_w_0()
					.type_style(typography::PAGE_TITLE)
					.text_color(scheme.on_surface)
					.truncate()
					.accessibility(|title| title.role(Role::Heading))
					.child(self.title),
			)
			.children(self.trailing.map(|trailing| {
				// gpui-android cuts a touch target where its element's parent ends, so this reaches
				// into the header's padding to leave a button room, and takes only the title's
				// height in the layout.
				div()
					.flex()
					.flex_none()
					.items_center()
					.h(typography::PAGE_TITLE.line_height + VERTICAL_PADDING * 2.)
					.my(-VERTICAL_PADDING)
					.child(trailing)
			}))
	}
}

/// The title of a section of a screen, with a button that folds the section or one that goes to
/// all of it.
#[derive(IntoElement)]
#[must_use]
pub struct SectionHeader {
	title: SharedString,
	control: Option<(Control, ClickHandler)>,
}

#[derive(Debug)]
enum Control {
	Toggle { expanded: bool },
	Action(SharedString),
}

impl fmt::Debug for SectionHeader {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("SectionHeader")
			.field("title", &self.title)
			.field(
				"control",
				&self.control.as_ref().map(|(control, _)| control),
			)
			.finish()
	}
}

impl SectionHeader {
	/// A header that says `title`.
	pub fn new(title: impl Into<SharedString>) -> Self {
		Self {
			title: title.into(),
			control: None,
		}
	}

	/// Ends the header in a button that calls `on_toggle` to fold the section, which is open now
	/// if it is `expanded`, or to open it again. It replaces an [action](Self::action).
	pub fn collapsible(
		mut self, expanded: bool, on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	) -> Self {
		self.control = Some((Control::Toggle { expanded }, Box::new(on_toggle)));
		self
	}

	/// Ends the header in a button that says `label` and calls `on_click`. It replaces the button
	/// that [folds](Self::collapsible) the section.
	pub fn action(
		mut self, label: impl Into<SharedString>,
		on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	) -> Self {
		self.control = Some((Control::Action(label.into()), Box::new(on_click)));
		self
	}
}

impl RenderOnce for SectionHeader {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let id = ElementId::from(self.title.clone());
		let control = self.control.map(|(control, on_click)| match control {
			Control::Toggle { expanded } => {
				let verb = if expanded { "Collapse" } else { "Expand" };
				let degrees = if expanded { 0. } else { -90. };
				let icon = EXPAND_MORE.svg().rotate(degrees).transition(
					Animated::Rotation,
					Timing::tween(TOGGLE, CubicBezier::EASE_IN_OUT),
				);
				IconButton::standard(id, format!("{verb} {}", self.title), icon)
					.on_click(on_click)
					.into_any_element()
			}
			Control::Action(label) => div()
				.id(id)
				.flex()
				.flex_none()
				.items_center()
				.gap(spacing::SM)
				.px(spacing::MD)
				.py(spacing::SM)
				.rounded_full()
				.touch_target(px(48.))
				.ripple(scheme.primary.alpha(0.1))
				.accessibility(|action| action.role(Role::Button))
				.type_style(typography::SECTION_ACTION)
				.text_color(scheme.primary)
				.on_click(on_click)
				.child(label)
				.child(
					CHEVRON_RIGHT
						.svg()
						.auto_mirrored()
						.size(px(18.))
						.text_color(scheme.primary),
				)
				.into_any_element(),
		});
		div()
			.flex()
			.items_center()
			.min_h(px(48.))
			.child(
				div()
					.flex_1()
					.min_w_0()
					.type_style(typography::SECTION_TITLE)
					.text_color(scheme.on_surface)
					.accessibility(|title| title.role(Role::Heading))
					.child(self.title),
			)
			.children(control)
	}
}
