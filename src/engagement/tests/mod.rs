mod phone;
#[path = "../../ui/tests/screen.rs"]
#[expect(
	dead_code,
	clippy::duplicate_mod,
	reason = "it is private to the tests of the widgets, which use the rest of it"
)]
mod screen;
#[path = "../../browse/tests/twitch.rs"]
#[expect(clippy::duplicate_mod, reason = "it is private to the tests of Browse")]
mod twitch;

use gpui::android::HostRequest;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use self::phone::{Phone, session};

/// Why Twitch refuses a mutation.
fn refusal() -> Value {
	json!({"code": "NOT_NOW"})
}

/// A poll in which the user voted for `choice`, if any.
pub(crate) fn poll(status: &str, votes: [u64; 2], choice: Option<&str>) -> Value {
	let own =
		choice.map(|id| json!({"votes": {"base": 1}, "choices": [{"pollChoice": {"id": id}}]}));
	json!({
		"user": {
			"id": "1",
			"self": {"banStatus": null},
			"channel": {"self": {"communityPoints": {"balance": 1000}}},
			"viewablePoll": {
				"id": "poll",
				"title": "Next game?",
				"status": status,
				"startedAt": Timestamp::now().to_string(),
				"durationSeconds": 120,
				"ownedBy": null,
				"votes": {"total": votes[0] + votes[1]},
				"choices": [
					{"id": "chess", "title": "Chess", "votes": {"total": votes[0]}},
					{"id": "go", "title": "Go", "votes": {"total": votes[1]}},
				],
				"settings": {
					"multichoice": {"isEnabled": false},
					"communityPointsVotes": {"isEnabled": false, "cost": 0},
				},
				"self": {"voter": own},
			},
		},
		"currentUser": {"id": "2"},
	})
}

fn no_poll() -> Value {
	let mut data = poll("ACTIVE", [0, 0], None);
	data["user"]["viewablePoll"] = Value::Null;
	data
}

#[derive(Clone, Copy)]
struct PredictionFixture {
	has_accepted_terms: bool,
	balance: u64,
	/// What the user spent on the outcome `yes`.
	spent: Option<u64>,
	status: &'static str,
}

const PREDICTION: PredictionFixture = PredictionFixture {
	has_accepted_terms: true,
	balance: 1_000,
	spent: None,
	status: "ACTIVE",
};

/// A prediction with the outcomes Yes and No.
pub(crate) fn prediction() -> Value {
	PREDICTION.data()
}

impl PredictionFixture {
	fn data(self) -> Value {
		let now = Timestamp::now();
		let is_over = self.status == "RESOLVED";
		let outcome = |id: &str, title: &str, points: u64| {
			json!({
				"id": id,
				"title": title,
				"color": "BLUE",
				"totalPoints": points,
				"totalUsers": 1,
				"topPredictors": [{"points": points, "user": {"displayName": "Someone"}}],
			})
		};
		let spent = self.spent.unwrap_or(0);
		let event = json!({
			"id": "prediction",
			"title": "Win?",
			"status": self.status,
			"createdAt": now.to_string(),
			"endedAt": is_over.then(|| now.to_string()),
			"predictionWindowSeconds": 120,
			"winningOutcome": is_over.then(|| json!({"id": "yes"})),
			"self": {"restriction": null},
			"outcomes": [outcome("yes", "Yes", 100 + spent), outcome("no", "No", 300)],
		});
		let placed = self.spent.map(|points| {
			json!({
				"event": {"id": "prediction"},
				"outcome": {"id": "yes"},
				"points": points,
				"pointsWon": is_over.then_some(points * 2),
			})
		});
		let (active, resolved) = if is_over {
			(vec![], vec![json!({"node": event})])
		} else {
			(vec![event], vec![])
		};
		json!({
			"user": {"channel": {
				"id": "1",
				"activePredictionEvents": active,
				"lockedPredictionEvents": [],
				"resolvedPredictionEvents": {"edges": resolved},
				"self": {
					"communityPoints": {"balance": self.balance},
					"recentPredictions": placed.into_iter().collect::<Vec<_>>(),
				},
			}},
			"currentUser": {
				"id": "2",
				"predictionsSettings": {"hasAcceptedTOS": self.has_accepted_terms},
			},
		})
	}
}

fn bonus(id: Option<&str>) -> Value {
	let claim = id.map(|id| json!({"id": id}));
	json!({"user": {"channel": {
		"id": "1",
		"self": {"communityPoints": {"availableClaim": claim}},
	}}})
}

fn streak(status: &str) -> Value {
	let milestone = json!({"id": "streak", "value": "5", "shareStatus": status});
	json!({"channel": {"self": {"watchStreakMilestone": {"watchStreakMilestone": milestone}}}})
}

fn anniversary(id: Option<&str>) -> Value {
	let notification = id.map(|id| json!({"id": id, "cumulativeTenureMonths": 14}));
	json!({"user": {"self": {"resubNotification": notification}}})
}

const POLL_ERROR: &str = "Could not confirm your vote. Twitch refused it (NOT_NOW).";

#[test]
fn a_vote_shows_at_once_and_is_taken_back_if_twitch_refuses_it() {
	let mut phone = Phone::watching();
	let asked = phone.request("ViewablePoll");
	assert_eq!(asked.variables, json!({"login": "login1"}));
	asked.answer(&poll("ACTIVE", [1, 3], None));
	phone.wait_for("Next game?");
	assert_eq!(phone.state("Chess"), "25%, 1 vote");
	assert!(phone.shows("25%") && phone.shows("1"));
	assert!(!phone.can_tap("Vote"), "nothing is chosen");

	phone.choose("Chess");
	phone.screen.tap("Vote");
	let vote = phone.request("VoteInPoll");
	let input = vote.variables["input"].clone();
	assert_eq!(input["pollID"], "poll");
	assert_eq!(input["choiceID"], "chess");
	assert_eq!(input["userID"], "2");
	assert_eq!(phone.state("Chess"), "40%, 2 votes · Your choice");
	assert!(phone.shows("40%") && phone.shows("Your choice") && phone.shows("Voting…"));
	assert!(!phone.can_tap("Voting…"));

	vote.answer(&json!({"voteInPoll": {"error": refusal(), "voter": null}}));
	phone.wait_for(POLL_ERROR);
	assert_eq!(phone.state("Chess"), "25%, 1 vote");
	phone.answer("ViewablePoll", &poll("ACTIVE", [1, 3], None));

	phone.choose("Chess");
	phone.screen.tap("Vote");
	let vote = phone.request("VoteInPoll");
	assert_eq!(vote.variables["input"]["voteID"], input["voteID"]);
	let voter = json!({"choices": [{"pollChoice": {"id": "chess"}}]});
	vote.answer(&json!({"voteInPoll": {"error": null, "voter": voter}}));
	phone.wait_for("You have voted.");
	assert_eq!(phone.state("Chess"), "40%, 2 votes · Your choice");
	assert!(!phone.shows(POLL_ERROR));
	phone.assert_does_not_send("ViewablePoll");

	phone.refresh();
	phone.answer("ViewablePoll", &poll("ACTIVE", [2, 8], Some("chess")));
	phone.wait_for("8");
	assert!(phone.shows("You have voted."));
}

#[test]
fn a_poll_shows_its_result_until_it_is_gone() {
	let mut phone = Phone::watching();
	phone.answer("ViewablePoll", &poll("ACTIVE", [3, 1], Some("go")));
	phone.wait_for("Next game?");
	phone.refresh();
	phone.answer("ViewablePoll", &poll("COMPLETED", [3, 1], Some("go")));
	phone.wait_for("Poll ended · 4 votes");
	assert_eq!(phone.state("Chess"), "75%, 3 votes, the winner");
	assert_eq!(phone.state("Go"), "25%, 1 vote · Your choice");
	assert!(!phone.shows("You have voted."));
	phone.refresh();
	phone.answer("ViewablePoll", &no_poll());
	phone.wait_until_gone("Next game?");
	assert!(phone.is_empty());
}

#[test]
fn a_card_can_be_minimized_and_closed() {
	let mut phone = Phone::watching();
	phone.answer("ViewablePoll", &poll("ACTIVE", [3, 1], None));
	phone.wait_for("Chess");
	phone.screen.tap("Minimize poll");
	assert!(phone.shows("Next game?") && phone.mentions(" · 4 votes"));
	assert!(phone.shows("Chess\u{A0}75%") && phone.shows("Go\u{A0}25%"));
	assert!(!phone.shows("Chess") && !phone.shows("Vote"));
	phone.screen.tap("Expand poll");
	assert!(phone.shows("Chess") && phone.shows("Vote"));
	phone.screen.tap("Close poll");
	assert!(phone.is_empty());

	phone.answer("Predictions", &PREDICTION.data());
	phone.wait_for("Win?");
	phone.screen.tap("Minimize prediction");
	assert!(phone.shows("Win?") && phone.mentions(" · 400 points"));
	assert!(phone.shows("Yes\u{A0}25%") && phone.shows("No\u{A0}75%"));
	assert!(!phone.shows("Yes") && phone.can_tap("Predict"));
	phone.screen.tap("Close prediction");
	assert!(phone.is_empty());

	phone.refresh();
	let resolved = PredictionFixture {
		status: "RESOLVED",
		spent: Some(50),
		..PREDICTION
	};
	phone.answer("Predictions", &resolved.data());
	phone.wait_for("Winner: Yes · 450 points");
	phone.screen.tap("See details");
	assert!(phone.shows("You spent 50 points on “Yes”. You won 100 points."));
}

#[test]
fn the_cards_fit_in_front_of_the_deck_beside_a_landscape_video() {
	let mut phone = Phone::watching();
	phone.answer("ViewablePoll", &poll("ACTIVE", [1, 3], None));
	phone.answer("Predictions", &PREDICTION.data());
	phone.answer("WatchStreak", &streak("CAN_SHARE"));
	phone.wait_for("Chess");
	phone.wait_for("Yes");
	phone.wait_for("5 streams in a row!");
	assert!(
		phone.shows("1") && phone.shows("2"),
		"the outcomes are numbered"
	);
	assert_cards_fit(&mut phone);
	phone.screen.tap("Minimize poll");
	phone.screen.tap("Minimize prediction");
	assert_cards_fit(&mut phone);
}

/// Checks the cards on a narrow phone, and in the chat beside a video, which is 280 dp wide at
/// least. The card in front of a deck is in from the sides of either.
#[track_caller]
fn assert_cards_fit(phone: &mut Phone) {
	for width in [252., 332.] {
		for font_scale in [1., 2.] {
			let screen = phone.screen.move_to_phone(width, 640., font_scale);
			let misfits = phone.screen.misfits(&screen);
			assert_eq!(misfits, [""; 0], "{width} dp at {font_scale}");
		}
	}
}

#[test]
fn the_number_of_an_outcome_is_on_a_disc_at_any_font_size() {
	let mut phone = Phone::watching();
	phone.answer("Predictions", &PREDICTION.data());
	phone.wait_for("Win?");
	let number = phone.screen.only(|view| view.text == "1");
	let disc = phone.screen.parent(number);
	for font_scale in [1., 2.] {
		let screen = phone.screen.move_to_phone(360., 640., font_scale);
		let disc = phone.screen.area(&screen, disc);
		let (width, height) = (disc.right - disc.left, disc.bottom - disc.top);
		assert!((width - height).abs() < 0.1, "{disc:?} at {font_scale}");
	}
}

#[test]
fn the_details_of_a_prediction_are_two_columns_where_there_is_room() {
	let mut phone = Phone::watching();
	phone.answer("Predictions", &PREDICTION.data());
	phone.wait_for("Win?");
	phone.screen.tap("Predict");
	let yes = "25%, Points 100, Pays 1:4.00, People 1, Top: Someone 100";
	let tile = |phone: &Phone, state: &str| phone.screen.only(|view| view.state == state);
	let yes = tile(&phone, yes);
	let no = tile(
		&phone,
		"75%, Points 300, Pays 1:1.33, People 1, Top: Someone 300",
	);
	for (width, font_scale, is_beside) in [
		(360., 1., true),
		(360., 2., false),
		(800., 1., true),
		(280., 1., true),
	] {
		let screen = phone.screen.move_to_phone(width, 640., font_scale);
		let (yes, no) = (
			phone.screen.area(&screen, yes),
			phone.screen.area(&screen, no),
		);
		assert_eq!(no.left > yes.right, is_beside, "{width} dp at {font_scale}");
		assert_eq!(
			no.top > yes.bottom,
			!is_beside,
			"{width} dp at {font_scale}"
		);
		let misfits = phone.screen.misfits(&screen);
		assert_eq!(misfits, [""; 0], "{width} dp at {font_scale}");
	}
}

#[test]
fn an_outcome_with_a_row_to_itself_has_two_columns_of_lines() {
	let mut phone = Phone::watching();
	let mut data = PREDICTION.data();
	let outcomes = data.pointer_mut("/user/channel/activePredictionEvents/0/outcomes");
	let outcomes = outcomes.and_then(Value::as_array_mut).unwrap();
	let mut draw = outcomes[0].clone();
	draw["id"] = "draw".into();
	draw["totalUsers"] = 7.into();
	outcomes.push(draw);
	phone.answer("Predictions", &data);
	phone.wait_for("Win?");
	phone.screen.tap("Predict");
	let people = phone.screen.only(|view| view.text == "7");
	for (font_scale, is_beside) in [(1., true), (2., false)] {
		let screen = phone.screen.move_to_phone(360., 640., font_scale);
		let people = phone.screen.area(&screen, people);
		let is_left = people.right < 180.;
		assert_eq!(is_left, is_beside, "at {font_scale}");
	}
}

#[test]
fn the_terms_are_accepted_before_the_first_prediction() {
	let mut phone = Phone::watching();
	let unaccepted = PredictionFixture {
		has_accepted_terms: false,
		..PREDICTION
	};
	phone.answer("Predictions", &unaccepted.data());
	phone.wait_for("Win?");
	phone.screen.tap("Predict");
	phone.screen.app.take_host_requests();
	phone.screen.tap("Read the terms");
	let opened = phone.screen.app.take_host_requests();
	assert!(
		opened.iter().any(|request| matches!(
			request,
			HostRequest::Call { arguments, .. } if arguments.contains("predictions-terms")
		)),
		"{opened:?}"
	);

	phone.screen.tap("Accept terms");
	assert!(phone.shows("Accepting…") && !phone.can_tap("Accepting…"));
	let refused = json!({"updateUserPredictionSettings": {"error": refusal(), "settings": null}});
	phone.answer("AcceptPredictionTerms", &refused);
	phone.wait_for("Accept terms");
	assert!(!phone.shows("Channel Points"));

	phone.screen.tap("Accept terms");
	let settings = json!({"hasAcceptedTOS": true});
	let accepted = json!({"updateUserPredictionSettings": {"error": null, "settings": settings}});
	phone.answer("AcceptPredictionTerms", &accepted);
	phone.wait_until_gone("Accepting…");
	assert!(!phone.shows("Accept terms"));
	assert!(phone.shows("1 to 1,000 points"));
}

#[test]
fn spent_points_show_at_once_and_come_back_if_twitch_refuses_them() {
	let mut phone = Phone::watching();
	phone.answer("Predictions", &PREDICTION.data());
	phone.wait_for("Win?");
	phone.screen.tap("Predict");
	let before = " · You have 1,000 points";
	let after = " · You have 750 points";
	let spent = "You spent 250 points on “Yes”.";
	assert!(phone.mentions(before));

	phone.type_text(1, "1001");
	assert!(!phone.shows("Predict with 1,001 points"));
	phone.type_text(2, "250");
	let wager = "Predict with 250 points";
	assert!(!phone.can_tap(wager), "nothing is chosen");
	phone.choose("Yes");
	phone.screen.tap(wager);
	let wagered = phone.request("MakePrediction");
	let input = wagered.variables["input"].clone();
	assert_eq!(input["eventID"], "prediction");
	assert_eq!(input["outcomeID"], "yes");
	assert_eq!(input["points"], 250);
	assert!(phone.mentions(after) && phone.shows(spent));
	assert!(phone.shows("350") && phone.shows("Your choice"));

	wagered.answer(&json!({"makePrediction": {"error": refusal()}}));
	let error = "Could not confirm your prediction. Twitch refused it (NOT_NOW).";
	phone.wait_for(error);
	assert!(phone.mentions(before) && !phone.shows(spent));
	assert!(phone.shows("100") && !phone.shows("Your choice"));
	phone.answer("Predictions", &PREDICTION.data());

	phone.type_text(4, "250");
	phone.screen.tap(wager);
	let wagered = phone.request("MakePrediction");
	assert_eq!(
		wagered.variables["input"], input,
		"Twitch spends the points once"
	);
	wagered.answer(&json!({"makePrediction": {"error": null}}));
	phone.wait_for("Add points");
	assert!(phone.mentions(after) && phone.shows(spent) && !phone.shows(error));
	phone.assert_does_not_send("Predictions");
}

#[test]
fn the_bonus_is_gone_at_once_and_back_if_twitch_refuses_the_claim() {
	let mut phone = Phone::watching();
	phone.prefer(|chat| chat.auto_claim_channel_points = false);
	phone.answer("AvailableChannelPoints", &bonus(None));
	phone.refresh();
	assert!(phone.is_empty());
	phone.answer("AvailableChannelPoints", &bonus(Some("bonus")));
	phone.wait_for("Claim bonus");

	phone.screen.tap("Claim bonus");
	assert!(phone.is_empty());
	let claim = phone.request("ClaimChannelPoints");
	assert_eq!(
		claim.variables,
		json!({"channelID": "1", "claimID": "bonus"})
	);
	claim.fail();
	phone.wait_for("Claim bonus");
	assert!(phone.shows("Could not claim the bonus. Twitch answered with an error."));
	phone.answer("AvailableChannelPoints", &bonus(Some("bonus")));

	phone.screen.tap("Claim bonus");
	let claimed = json!({"claim": {"pointsEarnedTotal": 50}, "error": null});
	phone.answer(
		"ClaimChannelPoints",
		&json!({"claimCommunityPoints": claimed}),
	);
	phone.assert_does_not_send("AvailableChannelPoints");
	phone.refresh();
	phone.answer("AvailableChannelPoints", &bonus(Some("bonus")));
	phone.run();
	assert!(phone.is_empty(), "Twitch may not know of the claim yet");
	phone.refresh();
	phone.answer("AvailableChannelPoints", &bonus(Some("next")));
	phone.wait_for("Claim bonus");
}

#[test]
fn the_bonus_claims_itself_for_a_user_who_prefers_so_unless_twitch_refuses_it() {
	let mut phone = Phone::watching();
	phone.prefer(|chat| chat.auto_claim_channel_points = true);
	phone.answer("AvailableChannelPoints", &bonus(Some("bonus")));
	phone.request("ClaimChannelPoints").fail();
	phone.wait_for("Claim bonus");
	phone.answer("AvailableChannelPoints", &bonus(Some("bonus")));
	phone.assert_does_not_send("ClaimChannelPoints");

	phone.refresh();
	phone.answer("AvailableChannelPoints", &bonus(Some("next")));
	let claim = phone.request("ClaimChannelPoints");
	assert_eq!(
		claim.variables,
		json!({"channelID": "1", "claimID": "next"})
	);
	assert!(phone.is_empty());
}

#[test]
fn a_watch_streak_is_shared_with_the_message_of_the_user() {
	let mut phone = Phone::watching();
	let asked = phone.request("WatchStreak");
	assert_eq!(asked.variables, json!({"channelID": "1"}));
	asked.answer(&streak("CAN_SHARE"));
	let banner = "5 streams in a row!";
	phone.wait_for(banner);
	phone.screen.tap("Share");
	phone.type_text(1, &"x".repeat(501));
	assert!(!phone.can_tap("Share"));
	phone.type_text(2, " Hello! ");

	phone.screen.tap("Share");
	assert!(phone.is_empty());
	let share = phone.request("ShareWatchStreak");
	let input = json!({"input": {
		"channelID": "1",
		"milestoneID": "streak",
		"messageBody": "Hello!",
	}});
	assert_eq!(share.variables, input);
	share.answer(&json!({"shareViewerMilestone": {"error": refusal()}}));
	phone.wait_for(banner);
	assert!(phone.shows("Could not share it. Twitch refused it (NOT_NOW)."));

	phone.screen.tap("Share");
	let share = phone.request("ShareWatchStreak");
	assert_eq!(share.variables, input, "the message is still there");
	share.answer(&json!({"shareViewerMilestone": {"error": null}}));
	phone.refresh();
	phone.answer("WatchStreak", &streak("CAN_SHARE"));
	phone.run();
	assert!(phone.is_empty());
}

#[test]
fn a_subscription_anniversary_is_shared_or_dismissed_before_a_watch_streak() {
	let mut phone = Phone::watching();
	phone.answer("WatchStreak", &streak("CAN_SHARE"));
	let asked = phone.request("SubscriptionAnniversary");
	assert_eq!(asked.variables, json!({"login": "login1"}));
	asked.answer(&anniversary(Some("first")));
	let banner = "Subscribed for 14 months!";
	phone.wait_for(banner);
	phone.screen.tap("Share");
	phone.screen.tap("Share");
	let share = phone.request("ShareSubscriptionAnniversary");
	assert_eq!(
		share.variables,
		json!({"input": {
			"channelLogin": "login1",
			"tokenID": "first",
			"message": "",
			"includeStreak": false,
		}})
	);
	share.answer(&json!({"useChatNotificationToken": {"isSuccess": false}}));
	phone.wait_for("Could not share it. Twitch answered with an error.");
	phone.screen.tap("Share");
	let shared = json!({"useChatNotificationToken": {"isSuccess": true}});
	phone.answer("ShareSubscriptionAnniversary", &shared);
	phone.wait_for("5 streams in a row!");
	phone.screen.tap("Dismiss");
	assert!(phone.is_empty());

	phone.refresh();
	phone.answer("SubscriptionAnniversary", &anniversary(Some("second")));
	phone.wait_for(banner);
}

#[test]
fn a_streak_that_twitch_does_not_let_the_user_share_is_not_offered() {
	let mut phone = Phone::watching();
	phone.answer("WatchStreak", &streak("SHARED"));
	phone.answer("SubscriptionAnniversary", &anniversary(None));
	phone.run();
	assert!(phone.is_empty());
}

#[test]
fn a_watch_streak_is_offered_only_to_a_user_who_wants_to_see_it() {
	let mut phone = Phone::watching();
	phone.prefer(|chat| chat.show_watch_streak_popups = false);
	phone.answer("WatchStreak", &streak("CAN_SHARE"));
	phone.answer("SubscriptionAnniversary", &anniversary(None));
	phone.run();
	assert!(phone.is_empty());
	phone.prefer(|chat| chat.show_watch_streak_popups = true);
	phone.wait_for("5 streams in a row!");
}

/// Has the phone show and do a bit of everything, and returns the requests that are still running.
fn busy(phone: &mut Phone) -> Vec<twitch::Request> {
	phone.prefer(|chat| chat.auto_claim_channel_points = false);
	phone.answer("ViewablePoll", &poll("ACTIVE", [1, 3], None));
	phone.answer("Predictions", &PREDICTION.data());
	phone.answer("AvailableChannelPoints", &bonus(Some("bonus")));
	phone.answer("WatchStreak", &streak("CAN_SHARE"));
	phone.wait_for("Chess");
	phone.wait_for("Yes");
	phone.wait_for("Claim bonus");
	phone.wait_for("5 streams in a row!");
	phone.choose("Chess");
	phone.screen.tap("Vote");
	phone.screen.tap("Claim bonus");
	phone.screen.tap("Share");
	phone.screen.tap("Share");
	phone.screen.tap("Predict");
	[
		"VoteInPoll",
		"ClaimChannelPoints",
		"ShareWatchStreak",
		"SubscriptionAnniversary",
	]
	.map(|operation| phone.request(operation))
	.into()
}

#[test]
fn the_same_channel_again_changes_nothing() {
	let mut phone = Phone::watching();
	phone.answer("ViewablePoll", &poll("ACTIVE", [1, 3], None));
	phone.wait_for("Next game?");
	phone.watch(Some("1"));
	assert!(phone.shows("Next game?"));
	phone.request("Predictions").assert_still_runs();
}

#[test]
fn another_channel_cancels_and_forgets_everything_of_the_one_before() {
	let mut phone = Phone::watching();
	let running = busy(&mut phone);
	phone.watch(Some("3"));
	assert!(phone.is_empty(), "{:?}", phone.screen.texts());
	running
		.into_iter()
		.for_each(twitch::Request::assert_aborted);
	for operation in [
		"ViewablePoll",
		"Predictions",
		"AvailableChannelPoints",
		"SubscriptionAnniversary",
	] {
		let asked = phone.request(operation);
		assert_eq!(asked.variables, json!({"login": "login3"}));
	}
	assert_eq!(
		phone.request("WatchStreak").variables,
		json!({"channelID": "3"})
	);

	phone.watch(Some("1"));
	phone.answer("ViewablePoll", &poll("ACTIVE", [1, 3], None));
	phone.answer("Predictions", &PREDICTION.data());
	phone.wait_for("Next game?");
	phone.wait_for("Win?");
	assert!(!phone.shows("1 to 1,000 points"), "the sheet stays closed");
	assert!(phone.shows("25%"));

	let running = phone.request("AvailableChannelPoints");
	phone.watch(None);
	assert!(phone.is_empty());
	running.assert_aborted();
	phone.assert_does_not_send("ViewablePoll");
}

#[test]
fn signing_out_cancels_and_forgets_everything_of_the_user() {
	let mut phone = Phone::watching();
	let running = busy(&mut phone);
	phone.client.sign_out();
	phone.session_changed();
	assert!(phone.is_empty());
	running
		.into_iter()
		.for_each(twitch::Request::assert_aborted);

	let mut anonymous = poll("ACTIVE", [1, 3], None);
	anonymous["currentUser"] = Value::Null;
	anonymous["user"]["self"] = Value::Null;
	anonymous["user"]["channel"]["self"] = Value::Null;
	anonymous["user"]["viewablePoll"]["self"] = Value::Null;
	phone.answer("ViewablePoll", &anonymous);
	phone.wait_for("Sign in to vote.");
	phone.assert_does_not_send("AvailableChannelPoints");

	phone.client.sign_in(session());
	phone.session_changed();
	assert!(phone.is_empty());
	phone.request("AvailableChannelPoints");
}

#[test]
fn a_session_that_ended_during_a_vote_takes_everything_with_it() {
	let mut phone = Phone::watching();
	let running = busy(&mut phone);
	phone.client.sign_out();
	phone.wait_until_gone("Next game?");
	assert!(phone.is_empty());
	running
		.into_iter()
		.for_each(twitch::Request::assert_aborted);
}

#[test]
fn nothing_is_refreshed_while_the_activity_is_paused_but_a_vote_goes_on() {
	let mut phone = Phone::watching();
	let refresh = phone.request("Predictions");
	phone.answer("ViewablePoll", &poll("ACTIVE", [1, 3], None));
	phone.wait_for("Chess");
	phone.choose("Chess");
	phone.screen.tap("Vote");
	let vote = phone.request("VoteInPoll");
	phone.resume(false);
	refresh.assert_aborted();
	vote.fail();
	phone.wait_for("Could not confirm your vote. Twitch answered with an error.");
	phone.assert_does_not_send("ViewablePoll");

	phone.resume(true);
	phone.answer("ViewablePoll", &poll("ACTIVE", [2, 8], Some("chess")));
	phone.wait_for("8");
	phone.request("Predictions");
}

#[test]
fn a_refresh_that_fails_keeps_what_is_shown_and_is_tried_again() {
	let mut phone = Phone::watching();
	phone.answer("ViewablePoll", &poll("ACTIVE", [1, 3], None));
	phone.wait_for("Next game?");
	phone.refresh();
	phone.request("ViewablePoll").fail();
	let start = Timestamp::now();
	let again = phone.request("ViewablePoll");
	assert!(Timestamp::now().duration_since(start) > SignedDuration::from_secs(4));
	assert!(phone.shows("Next game?"));
	again.answer(&no_poll());
	phone.wait_until_gone("Next game?");
}
