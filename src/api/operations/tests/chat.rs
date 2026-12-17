use super::*;

fn sender(id: &str) -> Value {
	json!({"id": id, "login": format!("login{id}"), "displayName": format!("Name{id}")})
}

fn message(id: &str) -> Value {
	json!({
		"id": id,
		"sentAt": "2026-01-01T00:00:00Z",
		"deletedAt": null,
		"sender": null,
		"senderChatColor": null,
		"senderBadges": null,
		"sourceChannel": null,
		"content": {"text": "Hello", "fragments": []},
		"parentMessage": null,
		"threadParentMessage": null,
	})
}

#[test]
fn chat_access_tells_why_the_user_cannot_chat() {
	let operation = ChatAccess {
		login: id("login1"),
	};
	let data = |own: &Value| {
		json!({"user": {
			"id": "1",
			"displayName": "Name1",
			"chatSettings": {"rules": ["Be nice", null]},
			"self": own,
		}})
	};
	let room = answer(
		&operation,
		&data(&json!({
			"follower": {"followedAt": null},
			"isModerator": false,
			"isVIP": null,
			"chatRestrictedReasons": ["SLOW_MODE"],
			"lastRecentChatMessageAt": null,
			"banStatus": {"isPermanent": false, "expiresAt": "2026-01-01T00:00:00Z"},
		})),
	)
	.unwrap();
	assert_eq!(room.rules, ["Be nice"]);
	let own = room.own.unwrap();
	assert!(own.follower.is_some());
	assert_eq!(own.restrictions.unwrap(), ["SLOW_MODE"]);
	assert!(own.ban.unwrap().expires_at.is_some());

	let anonymous = answer(&operation, &data(&json!(null))).unwrap();
	assert_eq!(anonymous.own, None);
}

fn badge(set_id: &str) -> Value {
	json!({
		"setID": set_id,
		"version": "1",
		"title": set_id,
		"imageURL": "https://images.test/badge.png",
	})
}

#[test]
fn chat_assets_join_the_emotes_of_a_channel() {
	let emotes = |token: &str| json!({"emotes": [{"id": token, "token": token}, null]});
	let mut channel = user("1");
	channel["chatColor"] = json!(null);
	channel["broadcastBadges"] = json!([badge("subscriber"), null]);
	channel["subscriptionProducts"] = json!([emotes("subscribed"), {"emotes": null}]);
	channel["channel"] = json!({"localEmoteSets": [emotes("followed")]});
	let data = json!({
		"badges": [badge("moderator"), null],
		"emoteSet": {"emotes": [{"id": "1", "token": "Global"}, {"id": "2", "token": null}]},
		"user": channel,
	});

	let operation = ChatAssets {
		login: id("login1"),
	};
	let assets = answer(&operation, &data).unwrap();

	assert_eq!(assets.global_badges[0].key.set_id, "moderator");
	assert_eq!(assets.channel_badges[0].key.set_id, "subscriber");
	let tokens = |emotes: &[Emote]| emotes.iter().map(|e| e.token.clone()).collect::<Vec<_>>();
	assert_eq!(tokens(&assets.global_emotes), ["Global"]);
	assert_eq!(tokens(&assets.channel_emotes), ["subscribed", "followed"]);
}

#[test]
fn unlocked_emotes_join_the_sets_of_a_page() {
	let sets = [
		json!({"emotes": [{"id": "1", "token": "One"}]}),
		json!({"emotes": [{"id": "2", "token": "Two"}]}),
	];
	let operation = UnlockedChatEmotes {
		channel_id: id("1"),
		cursor: None,
	};
	let sets = json!({"availableEmoteSetsPaginated": last_page(&sets)});
	let page = answer(&operation, &json!({"channel": {"self": sets}})).unwrap();
	assert_eq!(page.items.len(), 2);

	let error = answer(&operation, &json!({"channel": {"self": null}})).unwrap_err();
	assert!(matches!(error, ApiError::Incomplete(_)), "{error:?}");
}

fn chat_user_data(relationship: &Value) -> Value {
	let mut target = user("1");
	target["createdAt"] = json!("2020-01-01T00:00:00Z");
	target["chatColor"] = json!(null);
	target["displayBadges"] = json!([badge("subscriber")]);
	target["relationship"] = relationship.clone();
	json!({
		"targetUser": target,
		"channelViewer": {"earnedBadges": [badge("subscriber"), badge("bits")]},
	})
}

#[test]
fn chat_users_have_each_badge_once() {
	let relationship = json!({
		"followedAt": "2021-01-01T00:00:00Z",
		"cumulativeTenure": {"months": 5},
		"subscriptionBenefit": {"tier": "1000", "purchasedWithPrime": true},
	});
	let card = answer(&chat_user(), &chat_user_data(&relationship)).unwrap();
	let badges: Vec<&str> = card.badges.iter().map(|b| b.key.set_id.as_str()).collect();
	assert_eq!(badges, ["subscriber", "bits"]);
	assert_eq!(card.subscribed_months, Some(5));
	assert!(card.subscription.unwrap().is_prime);
	assert!(card.is_complete);

	let anonymous = answer(&chat_user(), &chat_user_data(&json!(null))).unwrap();
	assert_eq!(anonymous.subscription, None);
	assert!(!anonymous.is_complete);
}

#[test]
fn chat_users_tolerate_errors_if_twitch_names_the_user() {
	let errors = || {
		vec![GraphQlError {
			message: id("service error"),
		}]
	};
	let relationship = json!({
		"followedAt": null,
		"cumulativeTenure": null,
		"subscriptionBenefit": null,
	});
	let data = serde_json::from_value(chat_user_data(&relationship)).unwrap();
	let card = chat_user().partial_output(data, errors()).unwrap();
	assert_eq!(card.user.login, "login1");
	assert!(!card.is_complete);

	let nobody = json!({"targetUser": null, "channelViewer": null});
	let data = serde_json::from_value(nobody.clone()).unwrap();
	let error = chat_user().partial_output(data, errors()).unwrap_err();
	assert!(matches!(error, ApiError::GraphQl { .. }), "{error:?}");
	let error = answer(&chat_user(), &nobody).unwrap_err();
	assert!(matches!(error, ApiError::NotFound(_)), "{error:?}");
}

#[test]
fn chatters_are_listed_by_role() {
	let data = json!({"user": {"channel": {"chatters": {
		"count": 2,
		"broadcasters": [{"login": "a"}],
		"moderators": [],
		"vips": [],
		"staff": [],
		"chatbots": [],
		"viewers": [{"login": "b"}],
	}}}});
	let operation = Chatters { login: id("a") };
	let chatters = answer(&operation, &data).unwrap();
	assert_eq!(chatters.broadcasters, ["a"]);
	assert_eq!(chatters.viewers, ["b"]);

	let hidden = json!({"user": {"channel": {"chatters": null}}});
	let error = answer(&operation, &hidden).unwrap_err();
	assert!(matches!(error, ApiError::Incomplete(_)), "{error:?}");
}

#[test]
fn messages_are_read_with_and_without_optional_fields() {
	let mut full = message("full");
	full["deletedAt"] = json!("2026-01-01T00:00:01Z");
	full["sender"] = sender("1");
	full["senderChatColor"] = json!("#FF0000");
	full["senderBadges"] = json!([{"setID": "vip", "version": "1"}, null]);
	full["sourceChannel"] = json!({"id": "5"});
	full["content"] = json!({
		"text": "Hi Kappa @b",
		"fragments": [
			{"text": "Hi ", "content": null},
			{"text": "Kappa", "content": {"__typename": "Emote", "emoteID": "25"}},
			{"text": "gif", "content": {
				"__typename": "GifContent",
				"gifID": "g",
				"gifURL": "https://images.test/g.gif",
			}},
			{"text": "@b", "content": {"__typename": "User"}},
		],
	});
	full["parentMessage"] = json!({
		"id": "parent",
		"deletedAt": null,
		"sender": null,
		"content": {"text": "Hello", "fragments": []},
	});
	full["threadParentMessage"] = json!({"id": "root", "sender": sender("2")});
	let operation = RecentChat {
		channel_id: id("1"),
	};
	let data = json!({"channel": {"recentChatMessages": [full, message("bare")]}});

	let messages = answer(&operation, &data).unwrap();

	let [full, bare] = &messages[..] else {
		panic!("both messages are kept: {messages:?}");
	};
	assert!(full.deleted_at.is_some());
	assert_eq!(full.sender.as_ref().unwrap().display_name, "Name1");
	assert_eq!(full.sender_badges.len(), 1);
	assert_eq!(full.source_channel_id.as_deref(), Some("5"));
	let media: Vec<_> = full.content.fragments.iter().map(|f| &f.media).collect();
	assert_eq!(media, [
		&None,
		&Some(ChatMedia::Emote { id: id("25") }),
		&Some(ChatMedia::Gif {
			id: id("g"),
			url: id("https://images.test/g.gif"),
		}),
		&Some(ChatMedia::Other),
	]);
	assert_eq!(full.parent.as_ref().unwrap().id, "parent");
	assert_eq!(full.thread_root.as_ref().unwrap().id, "root");
	assert_eq!(bare.sender, None);
	assert_eq!(bare.sender_badges.len(), 0);
}

#[test]
fn a_channel_can_have_no_pin() {
	let operation = PinnedChat {
		channel_id: id("1"),
	};
	let data = |edges: &Value| json!({"channel": {"pinnedChatMessages": {"edges": edges}}});
	let pin = json!({"node": {
		"id": "pin",
		"startsAt": "2026-01-01T00:00:00Z",
		"endsAt": null,
		"pinnedBy": sender("1"),
		"pinnedMessage": message("message"),
	}});
	let pinned = answer(&operation, &data(&json!([pin]))).unwrap().unwrap();
	assert_eq!(pinned.id, "pin");
	assert_eq!(pinned.message.id, "message");
	assert_eq!(answer(&operation, &data(&json!([]))).unwrap(), None);

	let unknown = json!({"channel": {"pinnedChatMessages": null}});
	let error = answer(&operation, &unknown).unwrap_err();
	assert!(matches!(error, ApiError::Incomplete(_)), "{error:?}");
}

#[test]
fn threads_have_their_replies() {
	let operation = ChatReplies {
		message_id: id("root"),
	};
	let mut root = message("root");
	root["replies"] = json!({"nodes": [message("reply")], "totalCount": 4});
	let thread = answer(&operation, &json!({"message": root}))
		.unwrap()
		.unwrap();
	assert_eq!(thread.root.id, "root");
	assert_eq!(thread.replies[0].id, "reply");
	assert_eq!(thread.replies_count, 4);
	assert_eq!(answer(&operation, &json!({"message": null})).unwrap(), None);
}
