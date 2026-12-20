use gpui::material_symbols::HOW_TO_VOTE;
use gpui::prelude::*;
use gpui::{AnyElement, Entity, SharedString, Window, div};
use jiff::Timestamp;

use super::EngagementController;
use super::format::percent;
use super::parts::{ErrorText, EventCard, Note, OptionRow, action};
use super::polls::{Polls, Voting, chosen, is_open, time_frame};
use crate::api::Poll;
use crate::ui::{Highlight, color_scheme, grouped, spacing};

/// The poll of the channel, in which the user can vote, as a card in the deck above the chat. It
/// shows the result for a while once the poll has ended.
#[derive(Debug)]
pub struct PollCard {
	controller: Entity<EngagementController>,
	/// The ID of the choice that the user would vote for.
	selected: Option<String>,
	/// The ID of the poll that the user minimized.
	minimized: Option<String>,
}

impl PollCard {
	#[must_use]
	pub fn new(controller: Entity<EngagementController>) -> Self {
		Self {
			controller,
			selected: None,
			minimized: None,
		}
	}

	/// The card of the poll that is shown, if there is one, for the deck above the chat.
	pub fn highlight(&self, window: &Window, cx: &Context<Self>) -> Option<Highlight> {
		let now = Timestamp::now();
		let watched = self.controller.read(cx).watched()?;
		let poll = watched.polls.shown(now)?;
		let is_minimized = self.minimized.as_ref() == Some(&poll.id);
		let body = if is_minimized {
			None
		} else {
			self.body(poll, now, window, cx)
		};
		let frame = time_frame(poll);
		let is_open = is_open(poll, now);
		let status: SharedString = if is_open {
			format!("{} · {}", frame.countdown(now), votes(poll.votes)).into()
		} else {
			format!("Poll ended · {}", votes(poll.votes)).into()
		};
		let id = poll.id.clone();
		let card = EventCard {
			kind: "poll",
			title: poll.title.clone().into(),
			status: status.clone(),
			time_left: is_open.then(|| frame.part_left(now)),
			on_minimize: Box::new(cx.listener(move |this, _, _, cx| {
				this.minimized = (!is_minimized).then(|| id.clone());
				cx.notify();
			})),
			on_close: Box::new(cx.listener(|this, _, _, cx| {
				(this.controller).update(cx, EngagementController::dismiss_poll);
			})),
			body: body.map(IntoElement::into_any_element),
		};
		Some(Highlight {
			key: format!("poll-{}", poll.id).into(),
			since: Some(poll.started_at),
			icon: HOW_TO_VOTE,
			title: poll.title.clone().into(),
			detail: status.into_any_element(),
			card: card.into_any_element(),
		})
	}

	fn body(
		&self, poll: &Poll, now: Timestamp, window: &Window, cx: &Context<Self>,
	) -> Option<impl IntoElement + use<>> {
		let polls = &self.controller.read(cx).watched()?.polls;
		let color = color_scheme(window, cx).primary;
		let chosen = chosen(poll);
		let is_open = is_open(poll, now);
		let most_votes = poll.choices.iter().map(|choice| choice.votes).max();
		let selected = self
			.selected
			.as_ref()
			.filter(|id| polls.can_choose(id, now));

		let choices = poll.choices.iter().enumerate().map(|(at, choice)| {
			let can_choose = polls.can_choose(&choice.id, now);
			let id = choice.id.clone();
			OptionRow {
				id: ("choice", at).into(),
				title: choice.title.clone().into(),
				percent: percent(choice.votes, poll.votes),
				detail: votes(choice.votes),
				color: color.into(),
				number: None,
				is_own: chosen.contains(&choice.id),
				has_won: !is_open && choice.votes > 0 && Some(choice.votes) == most_votes,
				is_selected: selected == Some(&choice.id),
				on_click: can_choose.then(|| {
					Box::new(cx.listener(move |this, _, _, cx| {
						this.selected = Some(id.clone());
						cx.notify();
					})) as _
				}),
			}
		});

		Some(
			div()
				.flex()
				.flex_col()
				.gap(spacing::SM)
				.children(choices)
				.children(polls.error().cloned().map(ErrorText))
				.children(is_open.then(|| {
					let vote = vote_button(polls, selected, now, cx);
					div().flex().justify_end().child(vote)
				})),
		)
	}
}

/// The button that votes for the choice `selected`, or why there is none.
fn vote_button(
	polls: &Polls, selected: Option<&String>, now: Timestamp, cx: &Context<PollCard>,
) -> AnyElement {
	let label: SharedString = match polls.voting(now) {
		_ if polls.is_voting() => "Voting…".into(),
		Voting::Free => "Vote".into(),
		Voting::Extra { points } => format!("Vote again · {} points", grouped(points)).into(),
		Voting::Voted => return Note("You have voted.".into()).into_any_element(),
		Voting::Unavailable(why) => return Note(why.into()).into_any_element(),
	};
	let vote = selected.cloned().map(|id| {
		Box::new(cx.listener(move |this, _, _, cx| {
			// Another vote costs points, so a second tap must not cast it.
			this.selected = None;
			(this.controller).update(cx, |controller, cx| controller.vote(&id, cx));
		})) as _
	});
	action("vote", label, vote).into_any_element()
}

fn votes(votes: u64) -> SharedString {
	let unit = if votes == 1 { "vote" } else { "votes" };
	format!("{} {unit}", grouped(votes)).into()
}
