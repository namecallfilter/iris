use gpui::prelude::*;
use gpui::{AnyElement, Entity, SharedString, div, rgb};
use jiff::Timestamp;

use super::EngagementController;
use super::format::percent;
use super::parts::{
	COLORS, Contender, ContenderRow, ErrorText, Note, Split, action, contender_rows,
};
use super::polls::{Polls, Voting, chosen, is_open, time_frame};
use crate::api::Poll;
use crate::ui::{Highlight, HighlightCard, grouped, spacing};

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
	#[must_use]
	pub fn highlight(&self, cx: &Context<Self>) -> Option<Highlight> {
		let now = Timestamp::now();
		let watched = self.controller.read(cx).watched()?;
		let poll = watched.polls.shown(now)?;
		let is_minimized = self.minimized.as_ref() == Some(&poll.id);
		let frame = time_frame(poll);
		let is_open = is_open(poll, now);
		let status = if is_open {
			frame.countdown(now)
		} else {
			"Poll ended".into()
		};
		let choices = choices(poll, now);
		let verb = if is_minimized { "Expand" } else { "Minimize" };
		let id = poll.id.clone();
		let card = HighlightCard::new("poll", poll.title.clone())
			.on_toggle(
				format!("{verb} poll"),
				cx.listener(move |this, _, _, cx| {
					this.minimized = (!is_minimized).then(|| id.clone());
					cx.notify();
				}),
			)
			.on_close(
				"Close poll",
				cx.listener(|this, _, _, cx| {
					(this.controller).update(cx, EngagementController::dismiss_poll);
				}),
			)
			.status(format!("{status} · {}", votes(poll.votes)))
			.summary(Split(choices.clone()))
			.when(!is_minimized, |card| {
				card.body(self.body(&watched.polls, poll, choices, now, cx))
			})
			.when(is_open, |card| card.time(frame.range()));
		Some(Highlight {
			key: format!("poll-{}", poll.id).into(),
			since: Some(poll.started_at),
			card,
		})
	}

	fn body(
		&self, polls: &Polls, poll: &Poll, choices: Vec<Contender>, now: Timestamp,
		cx: &Context<Self>,
	) -> impl IntoElement + use<> {
		let selected = self
			.selected
			.as_ref()
			.filter(|id| polls.can_choose(id, now));
		let rows = choices.into_iter().zip(&poll.choices).enumerate();
		let rows = rows.map(|(at, (contender, choice))| {
			let can_choose = polls.can_choose(&choice.id, now);
			let id = choice.id.clone();
			ContenderRow {
				id: ("choice", at).into(),
				contender,
				detail: votes(choice.votes),
				is_selected: selected == Some(&choice.id),
				on_click: can_choose.then(|| {
					Box::new(cx.listener(move |this, _, _, cx| {
						this.selected = Some(id.clone());
						cx.notify();
					})) as _
				}),
			}
		});
		div()
			.flex()
			.flex_col()
			.gap(spacing::SM)
			.child(contender_rows(rows))
			.children(polls.error().cloned().map(ErrorText))
			.children(is_open(poll, now).then(|| vote_button(polls, selected, now, cx)))
	}
}

/// How the choices of `poll` stand.
fn choices(poll: &Poll, now: Timestamp) -> Vec<Contender> {
	let chosen = chosen(poll);
	let is_open = is_open(poll, now);
	let most_votes = poll.choices.iter().map(|choice| choice.votes).max();
	let choices = poll.choices.iter().zip(COLORS.into_iter().cycle());
	choices
		.map(|(choice, color)| Contender {
			title: choice.title.clone().into(),
			amount: choice.votes,
			percent: percent(choice.votes, poll.votes),
			color: rgb(color).into(),
			number: None,
			is_own: chosen.contains(&choice.id),
			has_won: !is_open && choice.votes > 0 && Some(choice.votes) == most_votes,
		})
		.collect()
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
	action("vote", label, vote).w_full().into_any_element()
}

fn votes(votes: u64) -> SharedString {
	let unit = if votes == 1 { "vote" } else { "votes" };
	format!("{} {unit}", grouped(votes)).into()
}
