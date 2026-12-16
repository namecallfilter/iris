mod channels;
mod chat;
mod engagement;
mod playback;

use std::collections::HashSet;

use serde_json::{Value, json};

use super::super::{ApiError, GraphQlError, Operation};
use super::*;

/// Returns the output for an answer with `data`, as the client does.
fn answer<O: Operation>(operation: &O, data: &Value) -> Result<O::Output, ApiError> {
	let data = serde_json::from_str(&data.to_string()).unwrap();
	operation.output(data)
}

fn id(id: &str) -> String {
	id.to_owned()
}

fn user(id: &str) -> Value {
	json!({
		"id": id,
		"login": format!("login{id}"),
		"displayName": format!("Name{id}"),
		"isPartner": true,
		"profileImageURL": "https://images.test/user.png",
	})
}

fn last_page(nodes: &[Value]) -> Value {
	let edges = nodes
		.iter()
		.map(|node| json!({"cursor": "c", "node": node}));
	json!({"edges": edges.collect::<Vec<_>>(), "pageInfo": {"hasNextPage": false}})
}

/// Returns the words in `text` that follow `prefix`.
fn names_after<'a>(text: &'a str, prefix: &str) -> HashSet<&'a str> {
	text.split(prefix)
		.skip(1)
		.map(|rest| {
			let end = rest.find(|c: char| !c.is_alphanumeric());
			&rest[..end.unwrap_or(rest.len())]
		})
		.filter(|name| !name.is_empty())
		.collect()
}

/// Checks that the document of `operation` is complete and fits its name and variables.
fn check_document<O: Operation>(operation: &O, names: &mut HashSet<&'static str>) {
	let name = O::NAME;
	assert!(names.insert(name), "{name} is used twice");
	let (kind, rest) = O::DOCUMENT.split_once(' ').unwrap();
	assert!(["query", "mutation"].contains(&kind), "{name}");
	let (header, body) = rest.split_once('{').unwrap();
	assert_eq!(header.split(['(', ' ']).next(), Some(name));

	let declared = names_after(header, "$");
	assert_eq!(declared, names_after(body, "$"), "{name}");
	let variables = operation.variables();
	for variable in variables.as_object().unwrap().keys() {
		assert!(declared.contains(variable.as_str()), "{name}: ${variable}");
	}
	for variable in declared {
		let (_, kind) = header.split_once(&format!("${variable}: ")).unwrap();
		let kind = kind.split([',', ')', '\n']).next().unwrap();
		if kind.ends_with('!') {
			assert!(!variables[variable].is_null(), "{name} needs ${variable}");
		}
	}

	let spread = names_after(body, "...");
	assert_eq!(spread, names_after(body, "fragment "), "{name}");
}

#[test]
fn documents_fit_their_operations() {
	let mut names = HashSet::new();
	let names = &mut names;
	check_document(&AcceptPredictionTerms, names);
	check_document(&AvailableChannelPoints { login: id("a") }, names);
	check_document(&BlockUser { user_id: id("1") }, names);
	let details = ChannelDetails {
		login: id("a"),
		videos_cursor: None,
	};
	check_document(&details, names);
	check_document(&ChannelSubscription { login: id("a") }, names);
	check_document(&ChatAccess { login: id("a") }, names);
	check_document(&ChatAssets { login: id("a") }, names);
	let replies = ChatReplies {
		message_id: id("1"),
	};
	check_document(&replies, names);
	check_document(&chat_user(), names);
	check_document(&Chatters { login: id("a") }, names);
	let claim = ChannelPointsClaim {
		channel_id: id("1"),
		claim_id: id("2"),
	};
	check_document(&ClaimChannelPoints(claim), names);
	check_document(&CurrentUser, names);
	let follow = FollowUser {
		channel_id: id("1"),
	};
	check_document(&follow, names);
	check_document(&FollowedLiveUsers::default(), names);
	check_document(&FollowedUsers::default(), names);
	let streams = GameStreams {
		game_id: id("1"),
		sort: StreamSort::default(),
		cursor: None,
	};
	check_document(&streams, names);
	let prediction = MakePrediction {
		event_id: id("1"),
		outcome_id: id("2"),
		points: 10,
		transaction_id: id("3"),
	};
	check_document(&prediction, names);
	let pinned = PinnedChat {
		channel_id: id("1"),
	};
	check_document(&pinned, names);
	let target = PlaybackTarget::Live(id("a"));
	check_document(&PlaybackAccessToken(target), names);
	check_document(&Predictions { login: id("a") }, names);
	let recent = RecentChat {
		channel_id: id("1"),
	};
	check_document(&recent, names);
	let categories = SearchCategories {
		query: id("a"),
		cursor: None,
	};
	check_document(&categories, names);
	check_document(&search_channels(/* live_only= */ false), names);
	let anniversary = ShareSubscriptionAnniversary {
		login: id("a"),
		notification_id: id("1"),
		message: String::new(),
	};
	check_document(&anniversary, names);
	let streak = ShareWatchStreak {
		channel_id: id("1"),
		milestone_id: id("2"),
		message: String::new(),
	};
	check_document(&streak, names);
	check_document(&SubscribedChannels::default(), names);
	check_document(&SubscriptionAnniversary { login: id("a") }, names);
	check_document(&TopGames::default(), names);
	check_document(&TopStreams::default(), names);
	let unfollow = UnfollowUser {
		channel_id: id("1"),
	};
	check_document(&unfollow, names);
	let emotes = UnlockedChatEmotes {
		channel_id: id("1"),
		cursor: None,
	};
	check_document(&emotes, names);
	check_document(&Users(UserKeys::Ids(vec![id("1")])), names);
	check_document(&ViewablePoll { login: id("a") }, names);
	let chat = VodChat {
		video_id: id("1"),
		position: VodPosition::Seconds(0),
	};
	check_document(&chat, names);
	check_document(&VodSeekMetadata { video_id: id("1") }, names);
	check_document(&vote(), names);
	let streak = WatchStreak {
		channel_id: id("1"),
	};
	check_document(&streak, names);
	assert_eq!(names.len(), 37);
}

fn chat_user() -> ChatUser {
	ChatUser {
		login: id("login1"),
		channel_id: id("2"),
		channel_login: id("login2"),
	}
}

fn search_channels(live_only: bool) -> SearchChannels {
	SearchChannels {
		query: id("a"),
		live_only,
	}
}

fn vote() -> VoteInPoll {
	VoteInPoll {
		poll_id: id("poll"),
		choice_id: id("choice"),
		viewer_id: id("1"),
		vote_id: id("vote"),
		points: None,
	}
}
