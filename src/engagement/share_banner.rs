use gpui::android::TextInputState;
use gpui::components::{Button, TextField};
use gpui::material_symbols::{LOCAL_FIRE_DEPARTMENT, STARS};
use gpui::prelude::*;
use gpui::{Context, Div, Entity, SharedString, Window, div, px};

use super::EngagementController;
use super::milestones::{MAX_MESSAGE_CHARACTERS, Milestone};
use super::parts::ErrorText;
use crate::ui::{Highlight, HighlightCard, color_scheme, spacing};

/// Offers to share a watch streak or a subscription anniversary in the chat, with a message if the
/// user likes, as a card in the deck above the chat.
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

	/// The card of the milestone that the user can share, if there is one, for the deck above the
	/// chat.
	pub fn highlight(&self, window: &Window, cx: &Context<Self>) -> Option<Highlight> {
		let milestones = &self.controller.read(cx).watched()?.milestones;
		let milestone = milestones.offered()?;
		let (icon, title, invitation): (_, SharedString, _) = match milestone {
			Milestone::WatchStreak { streams, .. } => (
				LOCAL_FIRE_DEPARTMENT,
				format!("{streams} streams in a row!").into(),
				"Share your watch streak in the chat.",
			),
			Milestone::SubscriptionAnniversary { months, .. } => (
				STARS,
				match months {
					1 => "Subscribed for 1 month!".into(),
					months => format!("Subscribed for {months} months!").into(),
				},
				"Share your anniversary in the chat.",
			),
		};
		let id = milestone.id();
		let composer = self.composer.as_ref();
		let composer = composer.filter(|composer| composer.milestone_id == id);
		let error = || milestones.error().cloned().map(ErrorText);
		let dismissed = id.to_owned();
		let card = HighlightCard::new("milestone", title)
			.leading(
				icon.svg()
					.size(px(20.))
					.text_color(color_scheme(window, cx).primary),
			)
			.on_close(
				"Dismiss",
				cx.listener(move |this, _, _, cx| {
					this.controller.update(cx, |controller, cx| {
						controller.dismiss_milestone(&dismissed, cx);
					});
				}),
			)
			.status(invitation)
			.when_some(error(), HighlightCard::summary);
		let card = match composer {
			Some(composer) => card.body(composer.form(cx).children(error())),
			None => card.action(share(id.to_owned(), cx)),
		};
		Some(Highlight {
			key: format!("milestone-{id}").into(),
			since: None,
			card,
		})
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
		div().flex().flex_col().gap(spacing::SM).child(field).child(
			div()
				.flex()
				.justify_end()
				.gap(spacing::SM)
				.child(cancel)
				.child(send),
		)
	}
}

/// The button that starts to share the milestone `id`.
fn share(id: String, cx: &Context<MilestoneShareBanner>) -> Button {
	Button::filled("share", "Share").on_click(cx.listener(move |this, _, _, cx| {
		this.composer = Some(Composer {
			milestone_id: id.clone(),
			message: cx.new(TextInputState::new),
		});
		cx.notify();
	}))
}
