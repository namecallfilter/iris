use gpui::components::Button;
use gpui::prelude::*;
use gpui::{Context, Entity, Window, div, svg};

use super::EngagementController;
use super::parts::ErrorText;
use crate::ui::spacing;

/// A button that claims the channel points bonus, which is there only while there is one.
#[derive(Debug)]
pub struct ChannelPointsBonusButton {
	controller: Entity<EngagementController>,
}

impl ChannelPointsBonusButton {
	#[must_use]
	pub fn new(controller: Entity<EngagementController>) -> Self {
		Self { controller }
	}
}

impl Render for ChannelPointsBonusButton {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let watched = self.controller.read(cx).watched();
		let bonus = watched.map(|watched| &watched.bonus);
		let bonus = bonus.filter(|bonus| bonus.available().is_some());
		let error = bonus.and_then(|bonus| bonus.error()).cloned();
		let claim = bonus.map(|_| {
			Button::tonal("claim-bonus", "Claim bonus")
				.icon(svg().data(include_bytes!("icons/redeem.svg")))
				.on_click(cx.listener(|this, _, _, cx| {
					(this.controller).update(cx, EngagementController::claim_bonus);
				}))
		});
		div()
			.flex()
			.flex_col()
			.items_start()
			.gap(spacing::XS)
			.children(claim)
			.children(error.map(ErrorText))
	}
}
