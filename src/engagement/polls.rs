//! The state of a channel's poll.

use gpui::SharedString;
use jiff::Timestamp;
use uuid::Uuid;

use super::format::failure;
use super::timing::{TimeFrame, result_leaves_at};
use crate::api::{ApiError, Poll, PollState, PollStatus, VoteInPoll};

/// The poll of a channel. It has the user's vote as soon as they cast it, and loses it again if
/// Twitch does not take it.
#[derive(Debug, Default)]
pub(super) struct Polls {
	state: Option<PollState>,
	/// The state without the vote that Twitch has yet to confirm.
	before_vote: Option<PollState>,
	/// The votes that failed, though Twitch may have counted them.
	unconfirmed: Vec<VoteInPoll>,
	/// The ID of the last poll that ended, and when that was first seen.
	ended: Option<(String, Timestamp)>,
	/// The ID of the last poll that the user closed.
	dismissed: Option<String>,
	error: Option<SharedString>,
}

/// What the user can do in a poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Voting {
	Free,
	/// The user has voted, and can buy another vote.
	Extra {
		points: u64,
	},
	Voted,
	/// The user cannot vote, for the reason that this gives them.
	Unavailable(&'static str),
}

/// When `poll` takes votes, unless its channel ends it before that.
pub(super) fn time_frame(poll: &Poll) -> TimeFrame {
	TimeFrame::new(poll.started_at, poll.duration_seconds)
}

pub(super) fn is_open(poll: &Poll, now: Timestamp) -> bool {
	poll.status == PollStatus::Active && time_frame(poll).is_open(now)
}

/// The IDs of the choices that the user voted for.
pub(super) fn chosen(poll: &Poll) -> &[String] {
	poll.voter.as_ref().map_or(&[], |voter| &voter.choice_ids)
}

impl Polls {
	pub fn loaded(&mut self, state: PollState, now: Timestamp) {
		let before = self.poll().map(|(_, poll)| (&poll.id, &poll.voter));
		let after = state.poll.as_ref().map(|poll| (&poll.id, &poll.voter));
		if before != after {
			self.error = None;
		}
		if let Some(poll) = &state.poll
			&& poll.status != PollStatus::Active
			&& self.ended.as_ref().is_none_or(|(id, _)| *id != poll.id)
		{
			self.ended = Some((poll.id.clone(), now));
		}
		self.state = Some(state);
	}

	/// The channel's own poll, if it is open or has just ended and the user has not closed it.
	pub fn shown(&self, now: Timestamp) -> Option<&Poll> {
		let (state, poll) = self.poll()?;
		let closes_at = time_frame(poll).closes_at;
		let ended_at = match &self.ended {
			Some((id, seen_at)) if *id == poll.id => closes_at.min(*seen_at),
			_ => closes_at,
		};
		// In a shared chat, Twitch can return the poll of another channel, where the user has other
		// points and can be banned.
		let is_own = poll
			.owner_id
			.as_ref()
			.is_none_or(|id| *id == state.channel_id);
		let is_wanted =
			poll.status != PollStatus::Hidden && self.dismissed.as_ref() != Some(&poll.id);
		(is_own && is_wanted && now < result_leaves_at(ended_at)).then_some(poll)
	}

	pub fn is_voting(&self) -> bool {
		self.before_vote.is_some()
	}

	/// Why the user's last vote did not count.
	pub fn error(&self) -> Option<&SharedString> {
		self.error.as_ref()
	}

	pub fn voting(&self, now: Timestamp) -> Voting {
		let Some((state, poll)) = self.poll() else {
			return Voting::Unavailable("There is no poll.");
		};
		if !is_open(poll, now) {
			return Voting::Unavailable("This poll is closed.");
		}
		let Some(viewer_id) = &state.viewer_id else {
			return Voting::Unavailable("Sign in to vote.");
		};
		if state.ban.is_some() {
			return Voting::Unavailable("You cannot vote in this channel.");
		}
		let Some(voter) = &poll.voter else {
			return Voting::Unavailable("Voting details are unavailable.");
		};
		if voter.free_votes == 0 && voter.choice_ids.is_empty() {
			return Voting::Free;
		}
		match poll.extra_vote_cost {
			Some(points) if *viewer_id != state.channel_id => {
				if state.balance.is_some_and(|balance| balance >= points) {
					Voting::Extra { points }
				} else {
					Voting::Unavailable("Not enough Channel Points.")
				}
			}
			_ => Voting::Voted,
		}
	}

	/// Whether the user's next vote can be for the choice `id`.
	pub fn can_choose(&self, id: &str, now: Timestamp) -> bool {
		let can_vote = matches!(self.voting(now), Voting::Free | Voting::Extra { .. });
		can_vote
			&& !self.is_voting()
			&& self.poll().is_some_and(|(_, poll)| {
				let chosen = chosen(poll);
				poll.allows_several_choices
					|| chosen.is_empty()
					|| chosen.iter().any(|chosen| chosen == id)
			})
	}

	/// Counts the user's vote for the choice `id`, and returns it for Twitch to confirm. Returns
	/// `None` if the user cannot cast it.
	pub fn vote(&mut self, id: &str, now: Timestamp) -> Option<VoteInPoll> {
		if !self.can_choose(id, now) {
			return None;
		}
		let points = match self.voting(now) {
			Voting::Extra { points } => Some(points),
			_ => None,
		};
		let mut state = self.state.clone()?;
		let viewer_id = state.viewer_id.clone()?;
		let poll = state.poll.as_mut()?;
		let choice = poll.choices.iter_mut().find(|choice| choice.id == id)?;
		let voter = poll.voter.as_mut()?;
		choice.votes += 1;
		poll.votes += 1;
		if !voter.choice_ids.contains(&choice.id) {
			voter.choice_ids.push(choice.id.clone());
		}
		match points {
			None => voter.free_votes += 1,
			Some(points) => state.balance = state.balance.map(|balance| balance - points),
		}
		let repeated = self
			.unconfirmed
			.iter()
			.find(|vote| vote.poll_id == poll.id && vote.choice_id == id && vote.points == points);
		let vote = VoteInPoll {
			poll_id: poll.id.clone(),
			choice_id: id.to_owned(),
			viewer_id,
			vote_id: repeated.map_or_else(
				|| Uuid::new_v4().simple().to_string(),
				|vote| vote.vote_id.clone(),
			),
			points,
		};
		self.before_vote = self.state.replace(state);
		self.error = None;
		Some(vote)
	}

	/// Keeps `vote` if Twitch confirmed it, and takes it back otherwise.
	pub fn settled(&mut self, vote: VoteInPoll, result: Result<(), ApiError>) {
		let before_vote = self.before_vote.take();
		self.unconfirmed.retain(|failed| *failed != vote);
		if let Err(error) = result {
			self.state = before_vote;
			self.unconfirmed.push(vote);
			self.error = Some(failure("Could not confirm your vote.", &error));
		}
	}

	pub fn dismiss(&mut self) {
		let poll = self.poll().map(|(_, poll)| poll.id.clone());
		self.dismissed = poll;
	}

	fn poll(&self) -> Option<(&PollState, &Poll)> {
		let state = self.state.as_ref()?;
		Some((state, state.poll.as_ref()?))
	}
}

#[cfg(test)]
mod tests {
	use jiff::SignedDuration;

	use super::*;
	use crate::api::{ChatBan, PollChoice, PollVoter};
	use crate::engagement::timing::RESULT_TIME;

	const SECOND: SignedDuration = SignedDuration::from_secs(1);

	fn start() -> Timestamp {
		Timestamp::from_second(1_000_000).unwrap()
	}

	/// A poll of 60 seconds that the user has not voted in.
	fn state() -> PollState {
		let choice = |id: &str, votes| PollChoice {
			id: id.to_owned(),
			title: id.to_uppercase(),
			votes,
		};
		PollState {
			channel_id: "1".to_owned(),
			poll: Some(Poll {
				id: "poll".to_owned(),
				title: "Title".to_owned(),
				status: PollStatus::Active,
				started_at: start(),
				duration_seconds: 60,
				owner_id: None,
				votes: 3,
				choices: vec![choice("a", 1), choice("b", 2)],
				allows_several_choices: false,
				extra_vote_cost: None,
				voter: Some(PollVoter::default()),
			}),
			viewer_id: Some("2".to_owned()),
			balance: Some(120),
			ban: None,
		}
	}

	fn with_poll(change: impl FnOnce(&mut Poll)) -> PollState {
		let mut state = state();
		change(state.poll.as_mut().unwrap());
		state
	}

	fn voted_for_a() -> PollVoter {
		PollVoter {
			free_votes: 1,
			choice_ids: vec!["a".to_owned()],
		}
	}

	fn polls(state: PollState) -> Polls {
		let mut polls = Polls::default();
		polls.loaded(state, start());
		polls
	}

	/// The votes of both choices, of the poll, and the choices that the user voted for.
	fn votes(polls: &Polls) -> ([u64; 2], u64, &[String]) {
		let (_, poll) = polls.poll().unwrap();
		let choices = [poll.choices[0].votes, poll.choices[1].votes];
		(
			choices,
			poll.votes,
			&poll.voter.as_ref().unwrap().choice_ids,
		)
	}

	fn refused() -> ApiError {
		ApiError::Rejected {
			operation: "VoteInPoll",
			code: Some("POLL_NOT_ACTIVE".to_owned()),
		}
	}

	#[test]
	fn a_vote_counts_at_once_and_stays_once_twitch_confirms_it() {
		let mut polls = polls(state());
		let vote = polls.vote("a", start()).unwrap();
		assert_eq!(vote.points, None);
		assert_eq!(vote.viewer_id, "2");
		assert_eq!(votes(&polls), ([2, 2], 4, &["a".to_owned()][..]));
		assert!(polls.is_voting());
		assert_eq!(polls.vote("a", start()), None, "one vote runs at a time");

		polls.settled(vote, Ok(()));
		assert!(!polls.is_voting());
		assert_eq!(votes(&polls), ([2, 2], 4, &["a".to_owned()][..]));
		assert_eq!(polls.voting(start()), Voting::Voted);
		assert_eq!(polls.error(), None);
	}

	#[test]
	fn a_vote_that_fails_is_taken_back_and_tried_again_as_the_same() {
		let mut polls = polls(state());
		let vote = polls.vote("a", start()).unwrap();
		polls.settled(vote.clone(), Err(refused()));
		assert_eq!(votes(&polls), ([1, 2], 3, &[][..]));
		assert_eq!(polls.voting(start()), Voting::Free);
		let error = polls.error().unwrap().clone();
		assert!(error.contains("POLL_NOT_ACTIVE"), "{error}");

		polls.loaded(state(), start());
		assert_eq!(polls.error(), Some(&error), "nothing has changed");
		let other = polls.vote("b", start()).unwrap();
		assert_ne!(other.vote_id, vote.vote_id);
		assert_eq!(polls.error(), None);
		polls.settled(other, Err(refused()));
		let again = polls.vote("a", start()).unwrap();
		assert_eq!(again, vote);
		polls.settled(again, Ok(()));
		assert!(!polls.unconfirmed.contains(&vote));
	}

	#[test]
	fn a_vote_that_counted_after_all_is_no_error() {
		let mut polls = polls(state());
		let vote = polls.vote("a", start()).unwrap();
		polls.settled(vote, Err(refused()));
		let counted = with_poll(|poll| {
			poll.voter = Some(voted_for_a());
		});
		polls.loaded(counted, start());
		assert_eq!(polls.error(), None);
	}

	#[test]
	fn more_votes_cost_points_which_a_vote_that_fails_gives_back() {
		let balance = |polls: &Polls| polls.poll().unwrap().0.balance;
		let mut polls = polls(with_poll(|poll| {
			poll.extra_vote_cost = Some(50);
			poll.voter = Some(voted_for_a());
		}));
		let failing = polls.vote("a", start()).unwrap();
		assert_eq!(failing.points, Some(50));
		assert_eq!(balance(&polls), Some(70));
		polls.settled(failing, Err(refused()));
		assert_eq!(balance(&polls), Some(120));

		for left in [70, 20] {
			let vote = polls.vote("a", start()).unwrap();
			polls.settled(vote, Ok(()));
			assert_eq!(balance(&polls), Some(left));
		}
		assert_eq!(
			polls.voting(start()),
			Voting::Unavailable("Not enough Channel Points.")
		);
		assert_eq!(polls.vote("a", start()), None);
	}

	#[test]
	fn a_second_choice_needs_a_poll_that_allows_it() {
		for allows_several_choices in [false, true] {
			let polls = polls(with_poll(|poll| {
				poll.allows_several_choices = allows_several_choices;
				poll.extra_vote_cost = Some(10);
				poll.voter = Some(voted_for_a());
			}));
			assert!(polls.can_choose("a", start()));
			assert_eq!(polls.can_choose("b", start()), allows_several_choices);
		}
	}

	#[test]
	fn only_viewers_who_may_vote_can() {
		let voted = |poll: &mut Poll| {
			poll.extra_vote_cost = Some(10);
			poll.voter = Some(voted_for_a());
		};
		let ban = ChatBan {
			is_permanent: true,
			expires_at: None,
		};
		for (state, voting) in [
			(
				PollState {
					viewer_id: None,
					..state()
				},
				Voting::Unavailable("Sign in to vote."),
			),
			(
				PollState {
					ban: Some(ban),
					..state()
				},
				Voting::Unavailable("You cannot vote in this channel."),
			),
			(
				with_poll(|poll| poll.voter = None),
				Voting::Unavailable("Voting details are unavailable."),
			),
			(with_poll(voted), Voting::Extra { points: 10 }),
			(
				PollState {
					viewer_id: Some("1".to_owned()),
					..with_poll(voted)
				},
				Voting::Voted,
			),
		] {
			assert_eq!(polls(state).voting(start()), voting);
		}
	}

	#[test]
	fn a_poll_takes_no_votes_after_its_time_even_if_twitch_has_not_ended_it() {
		let mut polls = polls(state());
		let closes_at = start() + SECOND * 60;
		assert!(polls.can_choose("a", closes_at - SECOND));
		assert_eq!(polls.vote("a", closes_at), None);
		assert!(polls.shown(closes_at).is_some());
	}

	#[test]
	fn a_poll_leaves_a_while_after_it_ends() {
		let closes_at = start() + SECOND * 60;
		let mut polls = polls(state());
		assert!(polls.shown(closes_at + RESULT_TIME - SECOND).is_some());
		assert_eq!(polls.shown(closes_at + RESULT_TIME), None);

		let ended_at = start() + SECOND * 10;
		let ended = with_poll(|poll| poll.status = PollStatus::Terminated);
		polls.loaded(ended.clone(), ended_at);
		polls.loaded(ended, ended_at + SECOND * 5);
		assert!(polls.shown(ended_at + RESULT_TIME - SECOND).is_some());
		assert_eq!(polls.shown(ended_at + RESULT_TIME), None);
	}

	#[test]
	fn a_poll_of_another_channel_in_a_shared_chat_is_not_shown() {
		for (owner_id, is_shown) in [("1", true), ("3", false)] {
			let polls = polls(with_poll(|poll| poll.owner_id = Some(owner_id.to_owned())));
			assert_eq!(polls.shown(start()).is_some(), is_shown);
		}
	}

	#[test]
	fn a_poll_that_is_hidden_gone_or_closed_by_the_user_is_not_shown() {
		let mut polls = polls(with_poll(|poll| poll.status = PollStatus::Hidden));
		assert_eq!(polls.shown(start()), None);
		polls.loaded(state(), start());
		assert!(polls.shown(start()).is_some());
		polls.dismiss();
		polls.loaded(state(), start());
		assert_eq!(polls.shown(start()), None);

		polls.loaded(with_poll(|poll| poll.id = "next".to_owned()), start());
		assert!(polls.shown(start()).is_some());
		polls.loaded(
			PollState {
				poll: None,
				..state()
			},
			start(),
		);
		assert_eq!(polls.shown(start()), None);
	}
}
