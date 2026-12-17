use gpui::components::{Button, TextField, Theme, TypeStyleExt};
use gpui::native::{Accessibility, AccessibleElement, TextInputState};
use gpui::prelude::*;
use gpui::{Context, Div, Empty, Entity, ReadGlobal, Window, div, px, svg};

use super::EngagementController;
use super::milestones::{MAX_MESSAGE_CHARACTERS, Milestone};
use super::parts::ErrorText;
use crate::ui::{color_scheme, radius, spacing};

/// Offers to share a watch streak or a subscription anniversary in the chat, with a message if the
/// user likes.
#[derive(Debug)]
pub struct MilestoneShareBanner {
	controller: Entity<EngagementController>,
	composer: Option<Composer>,
}

/// The message that the user writes to go with a milestone.
#[derive(Debug)]
struct Composer {
	milestone_id: String,
	message: Entity<TextInputState>,
}

impl MilestoneShareBanner {
	#[must_use]
	pub fn new(controller: Entity<EngagementController>) -> Self {
		Self {
			controller,
			composer: None,
		}
	}
}

impl Render for MilestoneShareBanner {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let watched = self.controller.read(cx).watched();
		let Some((milestones, milestone)) = watched.and_then(|watched| {
			let milestones = &watched.milestones;
			Some((milestones, milestones.offered()?))
		}) else {
			return Empty.into_any_element();
		};
		let (icon, title) = match milestone {
			Milestone::WatchStreak { streams, .. } => (
				svg().data(include_bytes!("icons/local_fire_department.svg")),
				format!("You have watched {streams} streams in a row!"),
			),
			Milestone::SubscriptionAnniversary { months, .. } => (
				svg().data(include_bytes!("icons/stars.svg")),
				match months {
					1 => "You have subscribed for 1 month!".to_owned(),
					months => format!("You have subscribed for {months} months!"),
				},
			),
		};
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let heading = div()
			.flex()
			.items_center()
			.gap(spacing::MD)
			.child(
				div()
					.flex_none()
					.accessibility(Accessibility::hidden)
					.child(icon.size(px(24.)).text_color(scheme.on_primary_container)),
			)
			.child(
				div()
					.flex_1()
					.min_w_0()
					.child(div().type_style(typography.title_small).child(title))
					.child(
						div()
							.type_style(typography.body_small)
							.child("Share it in the chat."),
					),
			);

		let id = milestone.id();
		let composer = self.composer.as_ref();
		let body = match composer.filter(|composer| composer.milestone_id == id) {
			Some(composer) => composer.form(cx),
			None => offer(id.to_owned(), cx),
		};
		div()
			.id("milestone")
			.flex()
			.flex_col()
			.gap(spacing::SM)
			.w_full()
			.p(spacing::LG)
			.rounded(radius::MD)
			.bg(scheme.primary_container)
			.text_color(scheme.on_primary_container)
			.child(heading)
			.children(milestones.error().cloned().map(ErrorText))
			.child(body)
			.into_any_element()
	}
}

impl Composer {
	fn form(&self, cx: &Context<MilestoneShareBanner>) -> Div {
		let message = self.message.read(cx).text().trim().to_owned();
		let is_too_long = message.chars().count() > MAX_MESSAGE_CHARACTERS;
		let field = TextField::outlined("message", &self.message)
			.label("Message (optional)")
			.error(is_too_long)
			.w_full();
		let field = if is_too_long {
			let limit = format!("A message has at most {MAX_MESSAGE_CHARACTERS} characters.");
			field.supporting_text(limit)
		} else {
			field
		};
		let cancel = Button::text("cancel", "Cancel").on_click(cx.listener(|this, _, _, cx| {
			this.composer = None;
			cx.notify();
		}));
		let send = Button::filled("send", "Share")
			.disabled(is_too_long)
			.on_click(cx.listener(move |this, _, _, cx| {
				(this.controller).update(cx, |controller, cx| controller.share(&message, cx));
			}));
		div()
			.flex()
			.flex_col()
			.gap(spacing::SM)
			.child(field)
			.child(buttons(cancel, send))
	}
}

/// The buttons that dismiss the milestone `id` or start to share it.
fn offer(id: String, cx: &Context<MilestoneShareBanner>) -> Div {
	let dismissed = id.clone();
	let dismiss =
		Button::text("dismiss", "Dismiss").on_click(cx.listener(move |this, _, _, cx| {
			this.controller.update(cx, |controller, cx| {
				controller.dismiss_milestone(&dismissed, cx);
			});
		}));
	let share = Button::filled("share", "Share").on_click(cx.listener(move |this, _, _, cx| {
		this.composer = Some(Composer {
			milestone_id: id.clone(),
			message: cx.new(TextInputState::new),
		});
		cx.notify();
	}));
	buttons(dismiss, share)
}

fn buttons(first: Button, second: Button) -> Div {
	div()
		.flex()
		.justify_end()
		.gap(spacing::SM)
		.child(first)
		.child(second)
}
