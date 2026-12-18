use std::collections::HashMap;
use std::mem;
use std::time::Duration;

use gpui::android::{ContextExt, WindowExt};
use gpui::{Context, Entity, Subscription, Task, Window};
use jiff::Timestamp;

use super::bonus::Bonus;
use super::milestones::{Milestone, Milestones};
use super::polls::Polls;
use super::predictions::Predictions;
use crate::api::{
	self, AcceptPredictionTerms, ApiError, AvailableChannelPoints, Operation,
	ShareSubscriptionAnniversary, ShareWatchStreak, SubscriptionAnniversary, TwitchClient,
	ViewablePoll, WatchStreak,
};
use crate::settings::PreferencesStore;

/// A channel whose stream the user watches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngagementChannel {
	pub id: String,
	pub login: String,
}

/// Keeps what the user can do in the channel they watch up to date, and does it for them.
///
/// It asks Twitch only while the Activity is resumed. What the user does shows at once, and is
/// taken back if Twitch does not confirm it.
#[derive(Debug)]
pub struct EngagementController {
	client: TwitchClient,
	preferences: Entity<PreferencesStore>,
	is_resumed: bool,
	watched: Option<Watched>,
	_subscriptions: [Subscription; 2],
}

/// What the user can do in a channel. Dropping it cancels every request for it.
#[derive(Debug)]
pub(super) struct Watched {
	channel: EngagementChannel,
	pub polls: Polls,
	pub predictions: Predictions,
	pub bonus: Bonus,
	pub milestones: Milestones,
	work: HashMap<Topic, Work>,
	clock: Option<Task<()>>,
}

/// What the controller asks Twitch about, each on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Topic {
	Poll,
	Predictions,
	Bonus,
	WatchStreak,
	SubscriptionAnniversary,
}

#[derive(Debug)]
enum Work {
	/// Loads the topic again and again.
	Refreshing { _refresh: Task<()> },
	/// Sends what the user did. What loads meanwhile would not have it yet.
	Sending { _request: Task<()> },
}

impl Topic {
	const ALL: [Self; 5] = [
		Self::Poll,
		Self::Predictions,
		Self::Bonus,
		Self::WatchStreak,
		Self::SubscriptionAnniversary,
	];

	/// The time between an answer and the next request.
	fn period(self) -> Duration {
		match self {
			Self::Poll | Self::Predictions => Duration::from_secs(5),
			Self::Bonus | Self::WatchStreak | Self::SubscriptionAnniversary => {
				Duration::from_mins(1)
			}
		}
	}
}

impl EngagementController {
	/// A controller that watches no channel yet, and asks Twitch with `client`. It claims the
	/// bonus by itself and offers watch streaks if the user prefers so.
	#[must_use]
	pub fn new(
		client: TwitchClient, preferences: Entity<PreferencesStore>, window: &mut Window,
		cx: &mut Context<Self>,
	) -> Self {
		Self {
			client,
			is_resumed: window.is_activity_resumed(),
			watched: None,
			_subscriptions: [
				cx.observe_activity_resumption(window, |this, window, cx| {
					this.is_resumed = window.is_activity_resumed();
					if this.is_resumed {
						this.start(cx);
					} else if let Some(watched) = &mut this.watched {
						watched.clock = None;
						(watched.work).retain(|_, work| matches!(work, Work::Sending { .. }));
					}
				}),
				cx.observe(&preferences, |this, _, cx| this.follow_preferences(cx)),
			],
			preferences,
		}
	}

	/// Switches to `channel`, or to none as the user stops watching. This cancels every request
	/// for the channel before and forgets what the user could do there.
	pub fn set_channel(&mut self, channel: Option<EngagementChannel>, cx: &mut Context<Self>) {
		if self.watched.as_ref().map(|watched| &watched.channel) != channel.as_ref() {
			self.watch(channel, cx);
		}
	}

	/// Starts over for another user, or for none. The app calls this once it has signed the user
	/// [in](TwitchClient::sign_in) or [out](TwitchClient::sign_out).
	pub fn session_changed(&mut self, cx: &mut Context<Self>) {
		let channel = self.watched.take().map(|watched| watched.channel);
		self.watch(channel, cx);
	}

	/// What the user can do in the channel they watch, as far as it has loaded.
	pub(super) fn watched(&self) -> Option<&Watched> {
		self.watched.as_ref()
	}

	/// Votes for the choice `id` of the poll.
	pub(super) fn vote(&mut self, id: &str, cx: &mut Context<Self>) {
		let watched = self.watched.as_mut();
		let vote = watched.and_then(|watched| watched.polls.vote(id, Timestamp::now()));
		if let Some(vote) = vote {
			let settled = |watched: &mut Watched, vote, result| watched.polls.settled(vote, result);
			self.send(Topic::Poll, vote, settled, cx);
		}
	}

	pub(super) fn dismiss_poll(&mut self, cx: &mut Context<Self>) {
		if let Some(watched) = &mut self.watched {
			watched.polls.dismiss();
			cx.notify();
		}
	}

	/// Accepts Twitch's terms of predictions for the user, who has agreed to them.
	pub(super) fn accept_terms(&mut self, cx: &mut Context<Self>) {
		let watched = self.watched.as_mut();
		if watched.is_some_and(|watched| watched.predictions.accept_terms()) {
			let settled = |watched: &mut Watched, _, result| {
				watched.predictions.terms_settled(result);
			};
			self.send(Topic::Predictions, AcceptPredictionTerms, settled, cx);
		}
	}

	/// Spends `points` on the outcome `outcome_id` of the prediction `id`.
	pub(super) fn wager(
		&mut self, id: &str, outcome_id: &str, points: u64, cx: &mut Context<Self>,
	) {
		let watched = self.watched.as_mut();
		let wager = watched.and_then(|watched| {
			(watched.predictions).wager(id, outcome_id, points, Timestamp::now())
		});
		if let Some(wager) = wager {
			let settled = |watched: &mut Watched, wager, result| {
				watched.predictions.wager_settled(wager, result);
			};
			self.send(Topic::Predictions, wager, settled, cx);
		}
	}

	pub(super) fn dismiss_prediction(&mut self, id: &str, cx: &mut Context<Self>) {
		if let Some(watched) = &mut self.watched {
			watched.predictions.dismiss(id, Timestamp::now());
			cx.notify();
		}
	}

	pub(super) fn claim_bonus(&mut self, cx: &mut Context<Self>) {
		let watched = self.watched.as_mut();
		if let Some(claim) = watched.and_then(|watched| watched.bonus.claim()) {
			let settled = |watched: &mut Watched, _, result| watched.bonus.settled(result);
			self.send(Topic::Bonus, claim, settled, cx);
		}
	}

	/// Shares the milestone that is offered in the chat, with `message`.
	pub(super) fn share(&mut self, message: &str, cx: &mut Context<Self>) {
		let Some(Watched {
			channel,
			milestones,
			..
		}) = &mut self.watched
		else {
			return;
		};
		let message = message.to_owned();
		match milestones.offered() {
			None => {}
			Some(Milestone::WatchStreak { id, .. }) => {
				let share = ShareWatchStreak {
					channel_id: channel.id.clone(),
					milestone_id: id.to_owned(),
					message,
				};
				milestones.share();
				let settled = |watched: &mut Watched, share: ShareWatchStreak, result| {
					watched.milestones.settled(share.milestone_id, result);
				};
				self.send(Topic::WatchStreak, share, settled, cx);
			}
			Some(Milestone::SubscriptionAnniversary { id, .. }) => {
				let share = ShareSubscriptionAnniversary {
					login: channel.login.clone(),
					notification_id: id.to_owned(),
					message,
				};
				milestones.share();
				let settled =
					|watched: &mut Watched, share: ShareSubscriptionAnniversary, result| {
						watched.milestones.settled(share.notification_id, result);
					};
				self.send(Topic::SubscriptionAnniversary, share, settled, cx);
			}
		}
	}

	pub(super) fn dismiss_milestone(&mut self, id: &str, cx: &mut Context<Self>) {
		if let Some(watched) = &mut self.watched {
			watched.milestones.dismiss(id);
			cx.notify();
		}
	}

	fn follow_preferences(&mut self, cx: &mut Context<Self>) {
		let preferences = self.preferences.read(cx).preferences().chat;
		let Some(watched) = &mut self.watched else {
			return;
		};
		watched.milestones.offers_streaks = preferences.show_watch_streak_popups;
		// The user claims one that Twitch refused by hand.
		if preferences.auto_claim_channel_points && watched.bonus.error().is_none() {
			self.claim_bonus(cx);
		}
		cx.notify();
	}

	fn watch(&mut self, channel: Option<EngagementChannel>, cx: &mut Context<Self>) {
		self.watched = channel.map(|channel| Watched {
			channel,
			polls: Polls::default(),
			predictions: Predictions::default(),
			bonus: Bonus::default(),
			milestones: Milestones::default(),
			work: HashMap::new(),
			clock: None,
		});
		self.follow_preferences(cx);
		self.start(cx);
		cx.notify();
	}

	/// Starts to refresh what nothing is done about yet.
	fn start(&mut self, cx: &mut Context<Self>) {
		for topic in Topic::ALL {
			let watched = self.watched.as_ref();
			if watched.is_some_and(|watched| !watched.work.contains_key(&topic)) {
				self.refresh(topic, Duration::ZERO, cx);
			}
		}
		if let Some(watched) = &mut self.watched
			&& self.is_resumed
		{
			watched.clock = Some(cx.spawn(async move |this, cx| {
				let mut is_ticking = false;
				loop {
					cx.background_executor().timer(Duration::from_secs(1)).await;
					let ticked = this.update(cx, |this, cx| {
						let watched = this.watched.as_ref();
						let was_ticking =
							mem::replace(&mut is_ticking, watched.is_some_and(Watched::is_timed));
						if was_ticking || is_ticking {
							cx.notify();
						}
					});
					if ticked.is_err() {
						return;
					}
				}
			}));
		}
	}

	/// Loads `topic` after `delay` and then again after each period.
	fn refresh(&mut self, topic: Topic, delay: Duration, cx: &mut Context<Self>) {
		let Some(watched) = &self.watched else {
			return;
		};
		if !self.is_resumed {
			return;
		}
		let EngagementChannel { id, login } = watched.channel.clone();
		let refresh = match topic {
			Topic::Poll => self.load(
				topic,
				delay,
				ViewablePoll { login },
				cx,
				|watched, state| {
					watched.polls.loaded(state, Timestamp::now());
				},
			),
			Topic::Predictions => self.load(
				topic,
				delay,
				api::Predictions { login },
				cx,
				|watched, state| {
					watched.predictions.loaded(state);
				},
			),
			Topic::Bonus => {
				let points = AvailableChannelPoints { login };
				self.load(topic, delay, points, cx, |watched, bonus| {
					watched.bonus.loaded(bonus);
				})
			}
			Topic::WatchStreak => {
				let streak = WatchStreak { channel_id: id };
				self.load(topic, delay, streak, cx, |watched, streak| {
					watched.milestones.streak_loaded(streak);
				})
			}
			Topic::SubscriptionAnniversary => {
				let anniversary = SubscriptionAnniversary { login };
				self.load(topic, delay, anniversary, cx, |watched, anniversary| {
					watched.milestones.anniversary_loaded(anniversary);
				})
			}
		};
		if let Some(watched) = &mut self.watched {
			let refresh = Work::Refreshing { _refresh: refresh };
			watched.work.insert(topic, refresh);
		}
	}

	fn load<O: Operation + Clone>(
		&self, topic: Topic, delay: Duration, operation: O, cx: &Context<Self>,
		loaded: fn(&mut Watched, O::Output),
	) -> Task<()> {
		let client = self.client.clone();
		cx.spawn(async move |this, cx| {
			let mut wait = delay;
			loop {
				cx.background_executor().timer(wait).await;
				let result = client.send(operation.clone()).await;
				let shown = this.update(cx, |this, cx| {
					match result {
						Ok(output) => {
							if let Some(watched) = &mut this.watched {
								loaded(watched, output);
								this.follow_preferences(cx);
							}
						}
						Err(ApiError::SessionEnded) => this.session_changed(cx),
						// What needs a user has nothing to show without one.
						Err(ApiError::SignedOut(_)) => {}
						Err(error) => log::debug!("loading {topic:?} failed: {error}"),
					}
				});
				if shown.is_err() {
					return;
				}
				wait = topic.period();
			}
		})
	}

	/// Sends `operation`, which the user did about `topic`, and has `settled` show how it went.
	fn send<O: Operation + Clone>(
		&mut self, topic: Topic, operation: O,
		settled: fn(&mut Watched, O, Result<O::Output, ApiError>), cx: &mut Context<Self>,
	) {
		let Some(watched) = &mut self.watched else {
			return;
		};
		let client = self.client.clone();
		let request = cx.spawn(async move |this, cx| {
			let result = client.send(operation.clone()).await;
			// A controller that is gone has nothing to show.
			let _ = this.update(cx, |this, cx| {
				let Some(watched) = &mut this.watched else {
					return;
				};
				if let Err(ApiError::SessionEnded | ApiError::SignedOut(_)) = result {
					this.session_changed(cx);
					return;
				}
				// Twitch can take a moment to show what it has just confirmed.
				let delay = match &result {
					Ok(_) => topic.period(),
					Err(_) => Duration::ZERO,
				};
				settled(watched, operation, result);
				watched.work.remove(&topic);
				this.refresh(topic, delay, cx);
				cx.notify();
			});
		});
		(watched.work).insert(topic, Work::Sending { _request: request });
		cx.notify();
	}
}

impl Watched {
	/// Whether something is shown that changes as time passes.
	fn is_timed(&self) -> bool {
		let now = Timestamp::now();
		self.polls.shown(now).is_some() || self.predictions.shown(now).is_some()
	}
}
