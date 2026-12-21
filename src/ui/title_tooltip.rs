//! The tooltip that shows a title whole where its line cuts it short.

use std::fmt;
use std::time::Duration;

use gpui::components::{RichTooltip, TooltipBox, TooltipState};
use gpui::prelude::*;
use gpui::{App, Div, ElementId, SharedString, Window};

/// How long a title's tooltip stays after a long press shows it: long enough to read a long title.
pub const TITLE_TOOLTIP_STAYS: Duration = Duration::from_secs(4);

/// The state of a tooltip that shows a title whole, which hides itself once it has stayed for
/// [`TITLE_TOOLTIP_STAYS`].
#[must_use]
pub fn title_tooltip() -> TooltipState {
	TooltipState::new(/* persistent= */ false).duration(TITLE_TOOLTIP_STAYS)
}

/// A title that a long press shows whole in a tooltip, which hides itself or which another title's
/// takes the place of.
///
/// It takes no taps of its own: one on it is a tap on what it is in.
#[derive(IntoElement)]
#[must_use]
pub struct HoldableTitle {
	id: ElementId,
	title: SharedString,
	line: Div,
}

impl fmt::Debug for HoldableTitle {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("HoldableTitle")
			.field("id", &self.id)
			.field("title", &self.title)
			.finish_non_exhaustive()
	}
}

impl HoldableTitle {
	/// `title` in `line`, which has its style and cuts it short. No other in the same element has
	/// its `id`.
	pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, line: Div) -> Self {
		Self {
			id: id.into(),
			title: title.into(),
			line,
		}
	}
}

impl RenderOnce for HoldableTitle {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let tooltip = window.use_keyed_state(self.id, cx, |_, _| title_tooltip());
		TooltipBox::new(&tooltip, RichTooltip::new().child(self.title.clone()))
			.self_start()
			.max_w_full()
			.child(self.line.child(self.title))
	}
}
