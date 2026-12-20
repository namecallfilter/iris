use super::*;

fn stream(id: &str) -> Value {
	let mut broadcaster = user(id);
	broadcaster["broadcastSettings"] = json!({"title": "Title"});
	json!({
		"id": format!("stream{id}"),
		"createdAt": "2026-01-01T00:00:00Z",
		"viewersCount": 7,
		"previewImageURL": "https://images.test/{width}x{height}.jpg",
		"freeformTags": [{"name": "English"}, null],
		"game": {"id": "9", "displayName": "Game"},
		"broadcaster": broadcaster,
	})
}

/// A stream with null wherever Twitch's schema allows it.
fn bare_stream(broadcaster: &Value) -> Value {
	json!({
		"id": "bare",
		"createdAt": null,
		"viewersCount": null,
		"previewImageURL": null,
		"freeformTags": null,
		"game": null,
		"broadcaster": broadcaster,
	})
}

#[test]
fn streams_are_read_with_and_without_optional_fields() {
	let mut broadcaster = user("2");
	broadcaster["isPartner"] = json!(null);
	broadcaster["profileImageURL"] = json!(null);
	broadcaster["broadcastSettings"] = json!(null);
	let nodes = [
		stream("1"),
		bare_stream(&broadcaster),
		bare_stream(&json!(null)),
		json!(null),
	];
	let page = answer(
		&TopStreams::default(),
		&json!({"streams": last_page(&nodes)}),
	)
	.unwrap();

	let [full, bare] = &page.items[..] else {
		panic!("streams without a broadcaster are left out: {page:?}");
	};
	assert_eq!(full.broadcaster.login, "login1");
	assert!(full.broadcaster.is_partner);
	assert_eq!(full.title.as_deref(), Some("Title"));
	assert_eq!(full.game.as_ref().unwrap().name, "Game");
	assert_eq!(full.tags, ["English"]);
	assert_eq!(full.viewers_count, Some(7));
	assert_eq!(full.started_at.unwrap().to_string(), "2026-01-01T00:00:00Z");
	assert!(!bare.broadcaster.is_partner);
	assert_eq!(bare.title, None);
	assert_eq!(bare.game, None);
	assert_eq!(bare.tags.len(), 0);
	assert_eq!(bare.started_at, None);
}

#[test]
fn streams_of_an_unknown_category_are_not_found() {
	let operation = GameStreams {
		game_id: id("1"),
		sort: StreamSort::MostViewers,
		cursor: None,
	};
	let error = answer(&operation, &json!({"game": null})).unwrap_err();
	assert!(
		matches!(error, ApiError::NotFound("GameStreams")),
		"{error:?}"
	);
	let error = answer(&operation, &json!({"game": {"streams": null}})).unwrap_err();
	assert!(
		matches!(error, ApiError::Incomplete("GameStreams")),
		"{error:?}"
	);
}

#[test]
fn channel_search_keeps_only_channels() {
	let channel = |id: &str, is_live: bool, stream: &Value| {
		let mut user = user(id);
		user["stream"] = stream.clone();
		let kind = "SearchSuggestionChannel";
		json!({"node": {"content": {"__typename": kind, "isLive": is_live, "user": user}}})
	};
	let category = json!({"__typename": "SearchSuggestionCategory"});
	let deleted = json!({"__typename": "SearchSuggestionChannel", "isLive": false, "user": null});
	let data = json!({"searchSuggestions": {"edges": [
		channel("1", true, &stream("1")),
		channel("2", false, &json!(null)),
		{"node": {"content": category}},
		{"node": {"content": deleted}},
		{"node": {"content": null}},
	]}});

	let logins = |live_only| {
		let channels = answer(&search_channels(live_only), &data).unwrap();
		let channels = channels.into_iter();
		channels.map(|c| c.user.login).collect::<Vec<_>>()
	};
	assert_eq!(logins(false), ["login1", "login2"]);
	assert_eq!(logins(true), ["login1"]);
}

#[test]
fn users_leave_out_those_that_do_not_exist() {
	let mut offline = user("1");
	offline["lastBroadcast"] = json!({"startedAt": "2026-01-01T00:00:00Z"});
	offline["broadcastSettings"] = json!({"title": "Title", "game": null});
	offline["stream"] = json!(null);
	let mut bare = user("2");
	bare["lastBroadcast"] = json!(null);
	bare["broadcastSettings"] = json!(null);
	bare["stream"] = json!(null);

	let operation = Users(UserKeys::Logins(vec![
		id("login1"),
		id("gone"),
		id("login2"),
	]));
	let channels = answer(&operation, &json!({"users": [offline, null, bare]})).unwrap();

	assert_eq!(channels.len(), 2);
	assert_eq!(channels[0].title.as_deref(), Some("Title"));
	assert!(channels[0].last_broadcast_at.is_some());
	assert_eq!(channels[0].stream, None);
	assert_eq!(channels[1].title, None);
}

#[test]
fn channel_details_include_a_page_of_videos() {
	let mut channel = user("1");
	channel["description"] = json!(null);
	channel["broadcastSettings"] = json!({"title": "Title"});
	channel["followers"] = json!({"totalCount": 3});
	channel["stream"] = stream("1");
	let video = |id: &str, status: Value| {
		json!({
			"id": id,
			"title": null,
			"game": null,
			"lengthSeconds": 60,
			"previewThumbnailURL": "https://images.test/video.jpg",
			"publishedAt": null,
			"createdAt": null,
			"viewCount": null,
			"status": status,
		})
	};
	let videos = [
		video("v1", json!("RECORDING")),
		video("v2", json!("RECORDED")),
		video("v3", json!(null)),
	];
	let edges = videos.map(|node| json!({"cursor": "next", "node": node}));
	channel["videos"] = json!({"edges": edges, "pageInfo": {"hasNextPage": true}});
	let operation = ChannelDetails {
		login: id("login1"),
		videos_cursor: None,
	};

	let channel = answer(&operation, &json!({"user": channel})).unwrap();
	assert_eq!(channel.followers_count, Some(3));
	assert!(channel.stream.is_some());
	assert_eq!(channel.videos.items[0].length_seconds, Some(60));
	let statuses = channel.videos.items.iter().map(|video| video.status);
	assert_eq!(statuses.collect::<Vec<_>>(), [
		Some(VideoStatus::Recording),
		Some(VideoStatus::Other),
		None,
	]);
	assert_eq!(channel.videos.next_cursor.as_deref(), Some("next"));

	let error = answer(&operation, &json!({"user": null})).unwrap_err();
	assert!(matches!(error, ApiError::NotFound(_)), "{error:?}");
}

#[test]
fn subscriptions_that_ended_are_left_out() {
	let benefit = |id: &str, own: &Value| json!({"user": {"login": id, "self": own}});
	let operation = SubscribedChannels::default();
	let data = |nodes: &[Value]| {
		json!({
			"currentUser": {"subscriptionBenefits": last_page(nodes)},
		})
	};
	let page = answer(
		&operation,
		&data(&[
			benefit("current", &json!({"subscriptionBenefit": {"id": "1"}})),
			benefit("ended", &json!({"subscriptionBenefit": null})),
			json!({"user": null}),
		]),
	)
	.unwrap();
	assert_eq!(page.items, ["current"]);

	let unknown = data(&[benefit("unknown", &json!(null))]);
	let error = answer(&operation, &unknown).unwrap_err();
	assert!(matches!(error, ApiError::Incomplete(_)), "{error:?}");
}

#[test]
fn unfollowing_and_blocking_must_be_confirmed_for_the_right_user() {
	let unfollow = UnfollowUser {
		channel_id: id("1"),
	};
	let data = |user: &Value| json!({"unfollowUser": {"follow": {"user": user}}});
	answer(&unfollow, &data(&json!({"id": "1"}))).unwrap();
	for user in [json!({"id": "2"}), json!(null)] {
		let error = answer(&unfollow, &data(&user)).unwrap_err();
		assert!(matches!(error, ApiError::Rejected { .. }), "{error:?}");
	}

	let block = BlockUser { user_id: id("1") };
	let data = json!({"blockUser": {"targetUser": {"id": "1"}}});
	answer(&block, &data).unwrap();
	let error = answer(&block, &json!({"blockUser": null})).unwrap_err();
	assert!(matches!(error, ApiError::Rejected { .. }), "{error:?}");
}
