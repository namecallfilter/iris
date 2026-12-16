use super::*;

fn poll(status: &str, own: &Value) -> Value {
	json!({
		"id": "poll",
		"title": "Title",
		"status": status,
		"startedAt": "2026-01-01T00:00:00Z",
		"durationSeconds": 60,
		"ownedBy": null,
		"votes": {"total": 3},
		"choices": [{"id": "choice", "title": "Choice", "votes": {"total": 3}}],
		"settings": {
			"multichoice": {"isEnabled": true},
			"communityPointsVotes": {"isEnabled": false, "cost": 50},
		},
		"self": own,
	})
}

#[test]
fn polls_tell_how_the_user_voted() {
	let operation = ViewablePoll {
		login: id("login1"),
	};
	let state = |poll: &Value, is_signed_in: bool| {
		let own = is_signed_in.then(|| json!({"banStatus": null}));
		let points = is_signed_in.then(|| json!({"communityPoints": {"balance": 100}}));
		let data = json!({
			"user": {
				"id": "1",
				"self": own,
				"channel": {"self": points},
				"viewablePoll": poll,
			},
			"currentUser": is_signed_in.then(|| json!({"id": "2"})),
		});
		answer(&operation, &data).unwrap()
	};

	let voter = json!({"voter": {
		"votes": {"base": 1},
		"choices": [{"pollChoice": {"id": "choice"}}, {"pollChoice": null}],
	}});
	let signed_in = state(&poll("ACTIVE", &voter), /* is_signed_in= */ true);
	assert_eq!(signed_in.balance, Some(100));
	assert_eq!(signed_in.viewer_id.as_deref(), Some("2"));
	let poll_state = signed_in.poll.unwrap();
	assert_eq!(poll_state.status, PollStatus::Active);
	assert_eq!(poll_state.extra_vote_cost, None);
	assert_eq!(
		poll_state.voter,
		Some(PollVoter {
			free_votes: 1,
			choice_ids: vec![id("choice")],
		})
	);

	let not_voted = poll("ARCHIVED", &json!({"voter": null}));
	let not_voted = state(&not_voted, /* is_signed_in= */ true).poll.unwrap();
	assert_eq!(not_voted.status, PollStatus::Hidden);
	assert_eq!(not_voted.voter, Some(PollVoter::default()));

	let anonymous = state(
		&poll("ACTIVE", &json!(null)),
		// is_signed_in=
		false,
	);
	assert_eq!(anonymous.balance, None);
	assert_eq!(anonymous.poll.unwrap().voter, None);
	let none = state(&json!(null), /* is_signed_in= */ false);
	assert_eq!(none.poll, None);
}

#[test]
fn a_vote_must_be_confirmed_for_the_choice() {
	let data = |error: &Value, choice: &str| {
		let voter = json!({"choices": [{"pollChoice": {"id": choice}}]});
		json!({"voteInPoll": {"error": error, "voter": voter}})
	};
	answer(&vote(), &data(&json!(null), "choice")).unwrap();
	let error = answer(&vote(), &data(&json!(null), "other")).unwrap_err();
	assert!(
		matches!(error, ApiError::Rejected { code: None, .. }),
		"{error:?}"
	);
	let refused = data(&json!({"code": "POLL_NOT_ACTIVE"}), "choice");
	let error = answer(&vote(), &refused).unwrap_err();
	assert!(
		matches!(error, ApiError::Rejected { code: Some(_), .. }),
		"{error:?}"
	);
	let free = vote().variables();
	assert_eq!(free["input"]["tokens"], json!(null));
	let paid = VoteInPoll {
		points: Some(50),
		..vote()
	};
	let tokens = &paid.variables()["input"]["tokens"];
	assert_eq!(tokens, &json!({"channelPoints": 50}));
}

fn prediction(id: &str, status: &str, own: &Value) -> Value {
	json!({
		"id": id,
		"title": "Title",
		"status": status,
		"createdAt": "2026-01-01T00:00:00Z",
		"endedAt": null,
		"predictionWindowSeconds": 120,
		"winningOutcome": null,
		"self": own,
		"outcomes": [{
			"id": "outcome",
			"title": "Yes",
			"color": "BLUE",
			"totalPoints": 10,
			"totalUsers": 1,
			"topPredictors": [{"points": 10, "user": null}],
		}],
	})
}

#[test]
fn predictions_are_joined_with_what_the_user_placed() {
	let operation = Predictions {
		login: id("login1"),
	};
	let data = |own_event: &Value, own: &Value, viewer: &Value| {
		json!({
			"user": {"channel": {
				"id": "1",
				"activePredictionEvents": [prediction("open", "ACTIVE", own_event)],
				"lockedPredictionEvents": [prediction("locked", "NEW_STATUS", own_event)],
				"resolvedPredictionEvents": {
					"edges": [{"node": prediction("ended", "RESOLVED", own_event)}],
				},
				"self": own,
			}},
			"currentUser": viewer,
		})
	};
	let placed = json!({
		"event": {"id": "locked"},
		"outcome": {"id": "outcome"},
		"points": 10,
		"pointsWon": null,
	});
	let deleted = json!({"event": null, "outcome": null, "points": 1, "pointsWon": null});
	let signed_in = data(
		&json!({"restriction": null}),
		&json!({"communityPoints": {"balance": 90}, "recentPredictions": [deleted, placed]}),
		&json!({"id": "2", "predictionsSettings": {"hasAcceptedTOS": true}}),
	);

	let state = answer(&operation, &signed_in).unwrap();
	let ids: Vec<&str> = state.events.iter().map(|event| event.id.as_str()).collect();
	assert_eq!(ids, ["open", "locked", "ended"]);
	assert_eq!(state.events[1].status, PredictionStatus::Unknown);
	assert_eq!(state.balance, Some(90));
	assert!(state.has_accepted_terms);
	let placed: Vec<_> = state
		.events
		.iter()
		.map(|event| event.own.as_ref().unwrap().placed.as_ref())
		.collect();
	let expected = PlacedPrediction {
		outcome_id: Some(id("outcome")),
		points: 10,
		points_won: None,
	};
	assert_eq!(placed, [None, Some(&expected), None]);

	let anonymous = data(&json!(null), &json!(null), &json!(null));
	let state = answer(&operation, &anonymous).unwrap();
	assert_eq!(state.events[0].own, None);
	assert_eq!(state.viewer_id, None);
	assert!(!state.has_accepted_terms);
}

#[test]
fn terms_must_be_confirmed() {
	let data = |settings: &Value| {
		json!({
			"updateUserPredictionSettings": {"error": null, "settings": settings},
		})
	};
	answer(
		&AcceptPredictionTerms,
		&data(&json!({"hasAcceptedTOS": true})),
	)
	.unwrap();
	for settings in [json!({"hasAcceptedTOS": false}), json!(null)] {
		let error = answer(&AcceptPredictionTerms, &data(&settings)).unwrap_err();
		assert!(matches!(error, ApiError::Rejected { .. }), "{error:?}");
	}
}

#[test]
fn channel_points_are_claimed_with_what_is_available() {
	let available = AvailableChannelPoints {
		login: id("login1"),
	};
	let data = |claim: &Value| {
		let own = json!({"communityPoints": {"availableClaim": claim}});
		json!({"user": {"channel": {"id": "1", "self": own}}})
	};
	let none = answer(&available, &data(&json!(null))).unwrap();
	assert_eq!(none, None);
	let claim = answer(&available, &data(&json!({"id": "claim"}))).unwrap();

	let operation = ClaimChannelPoints(claim.unwrap());
	assert_eq!(
		operation.variables(),
		json!({"channelID": "1", "claimID": "claim"})
	);
	let claimed = json!({"claimCommunityPoints": {
		"claim": {"pointsEarnedTotal": 50},
		"error": null,
	}});
	assert_eq!(answer(&operation, &claimed).unwrap(), 50);
}

#[test]
fn only_a_running_watch_streak_is_returned() {
	let operation = WatchStreak {
		channel_id: id("1"),
	};
	let data = |value: &str| {
		let milestone = json!({"id": "m", "value": value, "shareStatus": "CAN_SHARE"});
		let own = json!({"watchStreakMilestone": {"watchStreakMilestone": milestone}});
		json!({"channel": {"self": own}})
	};
	let streak = answer(&operation, &data("3")).unwrap().unwrap();
	assert_eq!(streak.streams, 3);
	assert!(streak.can_share);
	assert_eq!(answer(&operation, &data("0")).unwrap(), None);
	let error = answer(&operation, &data("many")).unwrap_err();
	assert!(matches!(error, ApiError::Incomplete(_)), "{error:?}");
}

#[test]
fn an_anniversary_is_shared_once_twitch_confirms_it() {
	let operation = ShareSubscriptionAnniversary {
		login: id("login1"),
		notification_id: id("token"),
		message: String::new(),
	};
	let data = |is_success: bool| json!({"useChatNotificationToken": {"isSuccess": is_success}});
	answer(&operation, &data(/* is_success= */ true)).unwrap();
	let error = answer(&operation, &data(/* is_success= */ false)).unwrap_err();
	assert!(matches!(error, ApiError::Rejected { .. }), "{error:?}");
}
