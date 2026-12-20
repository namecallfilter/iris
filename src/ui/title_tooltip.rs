//! The tooltip that shows a title whole where its line cuts it short.

use std::time::Duration;

use gpui::components::TooltipState;

/// How long a title's tooltip stays after a long press shows it: long enough to read a long title.
pub const TITLE_TOOLTIP_STAYS: Duration = Duration::from_secs(4);

/// The state of a tooltip that shows a title whole, which hides itself once it has stayed for
/// [`TITLE_TOOLTIP_STAYS`].
#[must_use]
pub fn title_tooltip() -> TooltipState {
	TooltipState::new(/* persistent= */ false).duration(TITLE_TOOLTIP_STAYS)
}
