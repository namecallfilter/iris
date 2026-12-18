use gpui::android::{
	AccessibleElement, Animated, RippleElement, Role, StyledExt, TransitionElement,
};
use gpui::components::{Switch, Theme, TypeStyleExt};
use gpui::material_symbols::{CHEVRON_RIGHT, EXPAND_MORE};
use gpui::prelude::*;
use gpui::{
	AnyElement, App, ClickEvent, FontWeight, Hsla, ReadGlobal, SharedString, Svg, Window, div, px,
};

use crate::ui::{color_scheme, radius, spacing};

const DISABLED_OPACITY: f32 = 0.38;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What a click on a row does, which the row's end shows.
enum Action {
	Press,
	Toggle { checked: bool },
	Expand { expanded: bool },
}

/// A row of a [`SegmentedGroup`](crate::ui::SegmentedGroup), whose title tells it apart from the
/// others.
#[derive(IntoElement)]
pub(super) struct Row {
	title: SharedString,
	subtitle: Option<SharedString>,
	leading: Option<AnyElement>,
	trailing: Option<AnyElement>,
	below: Option<AnyElement>,
	disabled: bool,
	action: Option<(Action, ClickHandler)>,
}

impl Row {
	pub fn new(title: impl Into<SharedString>) -> Self {
		Self {
			title: title.into(),
			subtitle: None,
			leading: None,
			trailing: None,
			below: None,
			disabled: false,
			action: None,
		}
	}

	pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
		self.subtitle = Some(subtitle.into());
		self
	}

	/// Puts `leading`, such as a [`TintedIcon`](crate::ui::TintedIcon), before the title.
	pub fn leading(mut self, leading: impl IntoElement) -> Self {
		self.leading = Some(leading.into_any_element());
		self
	}

	/// Puts `trailing` at the end of the row.
	pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
		self.trailing = Some(trailing.into_any_element());
		self
	}

	/// Puts `below` under the title, as wide as the row.
	pub fn below(mut self, below: impl IntoElement) -> Self {
		self.below = Some(below.into_any_element());
		self
	}

	pub fn disabled(mut self, disabled: bool) -> Self {
		self.disabled = disabled;
		self
	}

	/// Has a click on the row call `handler`, and ends the row in a chevron if nothing else ends
	/// it.
	pub fn on_click(
		mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	) -> Self {
		self.action = Some((Action::Press, Box::new(handler)));
		self
	}

	/// Ends the row in a switch, which a click anywhere on the row turns.
	pub fn toggle(mut self, checked: bool, on_change: impl Fn(bool, &mut App) + 'static) -> Self {
		self.action = Some((
			Action::Toggle { checked },
			Box::new(move |_, _, cx| on_change(!checked, cx)),
		));
		self
	}

	/// Has a click on the row call `on_click` to expand what it opens, such as the rows after it or
	/// a menu, or to collapse it again. A row that nothing else ends ends in a chevron, which turns
	/// as it expands.
	pub fn expands(
		mut self, expanded: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
	) -> Self {
		self.action = Some((Action::Expand { expanded }, Box::new(on_click)));
		self
	}
}

impl RenderOnce for Row {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let theme = Theme::global(cx);
		let opacity = if self.disabled { DISABLED_OPACITY } else { 1. };
		let on_surface = Hsla::from(scheme.on_surface);
		let muted = Hsla::from(scheme.on_surface_variant);
		let shown = self.action.as_ref().map(|(action, _)| match action {
			Action::Press => CHEVRON_RIGHT
				.svg()
				.auto_mirrored()
				.size(px(24.))
				.text_color(muted)
				.into_any_element(),
			Action::Toggle { checked } => Switch::new("switch", self.title.clone(), *checked)
				.disabled(self.disabled)
				.into_any_element(),
			Action::Expand { expanded } => {
				let (degrees, color) = if *expanded {
					(180., Hsla::from(scheme.primary))
				} else {
					(0., muted)
				};
				EXPAND_MORE
					.svg()
					.size(px(24.))
					.text_color(color)
					.rotate(degrees)
					.transition(Animated::Rotation, theme.motion.fast_spatial)
					.into_any_element()
			}
		});
		let trailing = match self.trailing {
			Some(trailing) => Some(
				div()
					.when(self.disabled, |trailing| trailing.opacity(DISABLED_OPACITY))
					.child(trailing)
					.into_any_element(),
			),
			None => shown,
		};
		let text = div()
			.flex()
			.flex_col()
			.flex_1()
			.min_w_0()
			.child(
				div()
					.type_style(theme.typography.title_medium)
					.font_weight(FontWeight::EXTRA_BOLD)
					.text_color(on_surface.alpha(opacity))
					.child(self.title.clone()),
			)
			.children(self.subtitle.map(|subtitle| {
				div()
					.type_style(theme.typography.body_medium)
					.text_color(muted.alpha(opacity))
					.child(subtitle)
			}));
		div()
			.id(self.title)
			.flex()
			.flex_col()
			.px(spacing::LG)
			.py(spacing::MD)
			.accessibility(|row| match &self.action {
				None => row,
				Some((action, _)) => {
					let row = row.disabled(self.disabled);
					match action {
						Action::Press => row.role(Role::Button),
						Action::Toggle { checked } => row.role(Role::Switch).checked(*checked),
						Action::Expand { expanded } => row.role(Role::Button).expanded(*expanded),
					}
				}
			})
			.when_some(
				self.action.filter(|_| !self.disabled),
				|row, (_, on_click)| row.ripple(on_surface.alpha(0.1)).on_click(on_click),
			)
			.child(
				div()
					.flex()
					.items_center()
					.gap(spacing::MD)
					.min_h(px(40.))
					.children(self.leading)
					.child(text)
					.children(trailing.map(|trailing| div().flex_none().child(trailing))),
			)
			.children(self.below)
	}
}

/// A tonal pill at the end of a row, which says a value or a state.
#[derive(IntoElement)]
pub(super) struct Pill {
	text: SharedString,
	icon: Option<Svg>,
}

impl Pill {
	pub fn new(text: impl Into<SharedString>) -> Self {
		Self {
			text: text.into(),
			icon: None,
		}
	}

	/// Puts `icon` after the text, such as the arrow of a menu that the row opens.
	pub fn icon(mut self, icon: Svg) -> Self {
		self.icon = Some(icon);
		self
	}
}

impl RenderOnce for Pill {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		div()
			.flex()
			.items_center()
			.gap(spacing::XS)
			.min_h(px(32.))
			.px(spacing::MD)
			.rounded(radius::PILL)
			.bg(scheme.secondary_container)
			.type_style(Theme::global(cx).typography.label_medium)
			.text_color(scheme.on_secondary_container)
			.child(self.text)
			.children(self.icon.map(|icon| {
				icon.flex_none()
					.size(px(18.))
					.text_color(scheme.on_secondary_container)
			}))
	}
}
