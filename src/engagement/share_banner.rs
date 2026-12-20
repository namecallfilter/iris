use gpui::android::TextInputState;
use gpui::components::{Button, TextField, Theme, TypeStyleExt};
use gpui::material_symbols::{LOCAL_FIRE_DEPARTMENT, STARS};
use gpui::prelude::*;
use gpui::{Context, Div, Entity, FontWeight, ReadGlobal, SharedString, Window, div};

use super::EngagementController;
use super::milestones::{MAX_MESSAGE_CHARACTERS, Milestone};
use super::parts::ErrorText;
use crate::ui::{Highlight, TintedIcon, color_scheme, highlight_card, spacing};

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
		let (icon, title): (_, SharedString) = match milestone {
			Milestone::WatchStreak { streams, .. } => (
				LOCAL_FIRE_DEPARTMENT,
				format!("You have watched {streams} streams in a row!").into(),
			),
			Milestone::SubscriptionAnniversary { months, .. } => (STARS, match months {
				1 => "You have subscribed for 1 month!".into(),
				months => format!("You have subscribed for {months} months!").into(),
			}),
		};
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let heading = div()
			.flex()
			.items_center()
			.gap(spacing::MD)
			.child(TintedIcon::primary(icon.svg()))
			.child(
				div()
					.flex_1()
					.min_w_0()
					.child(
						div()
							.type_style(typography.title_small)
							.font_weight(FontWeight::BOLD)
							.child(title.clone()),
					)
					.child(
						div()
							.type_style(typography.body_small)
							.text_color(scheme.on_surface_variant)
							.child(INVITATION),
					),
			);

		let id = milestone.id();
		let composer = self.composer.as_ref();
		let body = match composer.filter(|composer| composer.milestone_id == id) {
			Some(composer) => composer.form(cx),
			None => offer(id.to_owned(), cx),
		};
		let card = highlight_card("milestone", &scheme)
			.flex()
			.flex_col()
			.gap(spacing::SM)
			.p(spacing::LG)
			.child(heading)
			.children(milestones.error().cloned().map(ErrorText))
			.child(body);
		Some(Highlight {
			key: format!("milestone-{id}").into(),
			since: None,
			icon,
			title,
			detail: INVITATION.into_any_element(),
			card: card.into_any_element(),
		})
	}
}

/// What a milestone's card asks of the user.
const INVITATION: &str = "Share it in the chat.";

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
