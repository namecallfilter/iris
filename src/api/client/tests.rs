pub mod server;

use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Waker};
use std::thread;

use serde_json::{Value, json};
use server::{Reply, Server};
use tokio::runtime::Builder;
use tokio::task;

use super::super::{
	ApiError, CategorySort, CurrentUser, FollowUser, FollowedUsers, IntegrityGrant,
	IntegrityLoader, PlaybackAccessToken, PlaybackTarget, SearchCategories, Session, TopGames,
	TwitchClient, WEB_CLIENT_ID,
};
use super::ANONYMOUS_CLIENT_ID;

const TOKEN: &str = "gql-token-secret";
const INTEGRITY_TOKEN: &str = "integrity-secret";

fn wait<T>(future: impl Future<Output = T>) -> T {
	Builder::new_current_thread()
		.build()
		.unwrap()
		.block_on(future)
}

fn client(server: &Server) -> TwitchClient {
	TwitchClient::with_endpoint(&server.endpoint).unwrap()
}

fn no_grant() -> IntegrityLoader {
	Arc::new(|| Box::pin(async { None }))
}

fn session(load_integrity: IntegrityLoader) -> Session {
	Session::new(TOKEN, Some("web-device"), load_integrity).unwrap()
}

fn grant() -> IntegrityGrant {
	IntegrityGrant::from_web_headers([
		("Client-Id", WEB_CLIENT_ID),
		("Client-Integrity", INTEGRITY_TOKEN),
		("X-Device-ID", "web-device"),
		("Client-Session-Id", "session"),
		("Client-Version", "version"),
		("User-Agent", "browser"),
		("Cookie", "auth-token=cookie-secret"),
	])
	.unwrap()
}

fn user() -> Value {
	json!({
		"id": "1",
		"login": "viewer",
		"displayName": "Viewer",
		"isPartner": null,
		"profileImageURL": null,
	})
}

fn current_user() -> Reply {
	Reply::data(&json!({"currentUser": user()}))
}

fn search(query: &str) -> SearchCategories {
	SearchCategories {
		query: query.to_owned(),
		cursor: None,
	}
}

fn search_result(name: &str) -> Reply {
	let node = json!({"id": "1", "displayName": name, "boxArtURL": null, "viewersCount": null});
	Reply::data(&json!({
		"searchCategories": {
			"edges": [{"cursor": "a", "node": node}],
			"pageInfo": {"hasNextPage": false},
		},
	}))
}

fn games(name: &str) -> Reply {
	let node = json!({"id": "1", "displayName": name, "boxArtURL": null, "viewersCount": 5});
	Reply::data(&json!({
		"games": {
			"edges": [{"cursor": "a", "node": node}],
			"pageInfo": {"hasNextPage": false},
		},
	}))
}

fn follows(ids: &[&str], cursor: Option<&str>, has_next_page: bool) -> Reply {
	let edges = ids.iter().map(|id| {
		let mut node = user();
		node["id"] = json!(id);
		json!({"cursor": cursor, "followedAt": "2026-01-01T00:00:00Z", "node": node})
	});
	Reply::data(&json!({
		"currentUser": {
			"follows": {
				"edges": edges.collect::<Vec<_>>(),
				"pageInfo": {"hasNextPage": has_next_page},
			},
		},
	}))
}

#[test]
fn anonymous_operations_never_carry_credentials() {
	let server = Server::script([search_result("Rust")]);
	let client = client(&server);
	client.sign_in(session(no_grant()));

	let page = wait(client.send(search("rust"))).unwrap();

	assert_eq!(page.items[0].name, "Rust");
	let request = server.received();
	assert_eq!(request.header("client-id"), Some(ANONYMOUS_CLIENT_ID));
	assert_eq!(request.header("authorization"), None);
	assert_ne!(request.header("x-device-id"), Some("web-device"));
	assert_eq!(request.body["operationName"], "SearchCategories");
	assert_eq!(request.body["variables"]["query"], "rust");
	let query = request.body["query"].as_str().unwrap();
	assert!(query.contains("query SearchCategories("), "{query}");
}

#[test]
fn signed_in_operations_renew_the_grant_that_twitch_refuses() {
	let server = Server::script([Reply::error("failed integrity check"), current_user()]);
	let client = client(&server);
	client.sign_in(session(Arc::new(|| Box::pin(async { Some(grant()) }))));

	let user = wait(client.send(CurrentUser)).unwrap();

	assert_eq!(user.login, "viewer");
	let refused = server.received();
	assert_eq!(refused.header("client-id"), Some(WEB_CLIENT_ID));
	assert_eq!(
		refused.header("authorization"),
		Some("OAuth gql-token-secret")
	);
	assert_eq!(refused.header("x-device-id"), Some("web-device"));
	assert_eq!(refused.header("client-integrity"), None);
	let accepted = server.received();
	assert_eq!(
		accepted.header("authorization"),
		Some("OAuth gql-token-secret")
	);
	assert_eq!(accepted.header("client-integrity"), Some(INTEGRITY_TOKEN));
	assert_eq!(accepted.header("client-session-id"), Some("session"));
	assert_eq!(accepted.header("user-agent"), Some("browser"));
	assert_eq!(accepted.header("cookie"), None);
	assert_eq!(accepted.body, refused.body);
}

#[test]
fn a_grant_that_the_session_came_with_is_sent_at_once() {
	let server = Server::script([current_user()]);
	let client = client(&server);
	client.sign_in(session(no_grant()).with_integrity(Some(grant())));

	wait(client.send(CurrentUser)).unwrap();

	let request = server.received();
	assert_eq!(request.header("client-integrity"), Some(INTEGRITY_TOKEN));
}

#[test]
fn only_a_refusal_of_the_credentials_rejects_the_session() {
	let server = Server::script([Reply::Status(403), Reply::Status(401)]);
	let client = client(&server);
	let is_rejected = |client: &TwitchClient| {
		let mut rejected = pin!(client.rejected());
		let mut context = Context::from_waker(Waker::noop());
		rejected.as_mut().poll(&mut context).is_ready()
	};
	assert!(!is_rejected(&client));
	client.sign_in(session(no_grant()));
	let rejected = client.rejected();

	wait(client.send(CurrentUser)).unwrap_err();
	assert!(!is_rejected(&client));
	wait(client.send(CurrentUser)).unwrap_err();
	assert!(is_rejected(&client));
	wait(rejected);

	client.sign_in(session(no_grant()));
	assert!(!is_rejected(&client));
}

#[test]
fn another_session_is_tried_without_signing_in() {
	let server = Server::script([current_user(), Reply::Status(401)]);
	let client = client(&server);

	let user = wait(client.send_with(session(no_grant()), CurrentUser)).unwrap();

	assert_eq!(user.login, "viewer");
	let authorization = format!("OAuth {TOKEN}");
	let request = server.received();
	assert_eq!(request.header("authorization"), Some(&*authorization));
	assert!(!client.is_signed_in());

	client.sign_in(session(no_grant()));
	let mut rejected = pin!(client.rejected());
	wait(client.send_with(session(no_grant()), CurrentUser)).unwrap_err();
	let mut context = Context::from_waker(Waker::noop());
	assert!(rejected.as_mut().poll(&mut context).is_pending());
	assert!(client.is_signed_in());
}

#[test]
fn operations_fail_once_if_the_grant_cannot_be_renewed() {
	let server = Server::script([Reply::error("failed integrity check")]);
	let client = client(&server);
	client.sign_in(session(no_grant()));

	let error = wait(client.send(CurrentUser)).unwrap_err();

	assert!(
		matches!(&error, ApiError::GraphQl { operation: "CurrentUser", errors }
			if errors[0].message == "failed integrity check"),
		"{error:?}"
	);
	assert_eq!(server.unseen(), 1);
}

#[test]
fn operations_that_are_refused_together_share_one_renewal() {
	const OPERATIONS: usize = 4;
	let (refused, all_refused) = mpsc::channel();
	let server = Server::start(move |request| {
		if request.header("client-integrity") == Some(INTEGRITY_TOKEN) {
			current_user()
		} else {
			refused.send(()).unwrap();
			Reply::error("failed integrity check")
		}
	});
	let client = client(&server);
	let renewals = Arc::new(AtomicUsize::new(0));
	let count = Arc::clone(&renewals);
	let all_refused = Arc::new(Mutex::new(all_refused));
	client.sign_in(session(Arc::new(move || {
		count.fetch_add(1, Ordering::SeqCst);
		let all_refused = Arc::clone(&all_refused);
		Box::pin(async move {
			// Leaves the network thread free while the other operations are refused.
			let wait_for_all = task::spawn_blocking(move || {
				let all_refused = all_refused.lock().unwrap();
				all_refused.iter().take(OPERATIONS).count()
			});
			assert_eq!(wait_for_all.await.unwrap(), OPERATIONS);
			Some(grant())
		})
	})));

	thread::scope(|scope| {
		for _ in 0..OPERATIONS {
			scope.spawn(|| wait(client.send(CurrentUser)).unwrap());
		}
	});

	assert_eq!(renewals.load(Ordering::SeqCst), 1);
}

#[test]
fn operations_that_require_a_session_are_not_sent_without_one() {
	let server = Server::script([]);
	let error = wait(client(&server).send(CurrentUser)).unwrap_err();
	assert!(
		matches!(error, ApiError::SignedOut("CurrentUser")),
		"{error:?}"
	);
	assert_eq!(server.unseen(), 0);
}

#[test]
fn playback_falls_back_to_an_anonymous_request() {
	let token = json!({"value": "token", "signature": "signature"});
	let server = Server::script([
		Reply::Status(401),
		Reply::data(&json!({"videoPlaybackAccessToken": token})),
	]);
	let client = client(&server);
	client.sign_in(session(no_grant()));

	let target = PlaybackTarget::Vod("1".to_owned());
	let token = wait(client.send(PlaybackAccessToken(target))).unwrap();

	assert_eq!(token.value.expose(), "token");
	assert!(server.received().header("authorization").is_some());
	assert!(server.received().header("authorization").is_none());
}

#[test]
fn dropping_a_future_aborts_its_request() {
	let server = Server::script([Reply::Never]);
	let client = client(&server);
	{
		let mut request = pin!(client.send(search("rust")));
		let mut context = Context::from_waker(Waker::noop());
		assert!(request.as_mut().poll(&mut context).is_pending());
		server.received();
	}
	server.aborted();
}

#[test]
fn ending_a_session_aborts_its_requests() {
	let end_session: [fn(&TwitchClient); 2] = [TwitchClient::sign_out, |client| {
		client.sign_in(session(no_grant()));
	}];
	for end_session in end_session {
		let server = Server::script([Reply::Never]);
		let client = client(&server);
		client.sign_in(session(no_grant()));
		thread::scope(|scope| {
			let request = scope.spawn(|| wait(client.all_pages(FollowedUsers::default())));
			server.received();
			end_session(&client);
			let error = request.join().unwrap().unwrap_err();
			assert!(matches!(error, ApiError::SessionEnded), "{error:?}");
		});
		server.aborted();
	}
}

#[test]
fn signing_out_leaves_anonymous_requests_alone() {
	let (finish, finished) = mpsc::channel();
	let server = Server::start(move |_| {
		finished.recv().unwrap();
		search_result("Rust")
	});
	let client = client(&server);
	client.sign_in(session(no_grant()));
	thread::scope(|scope| {
		let request = scope.spawn(|| wait(client.send(search("rust"))));
		server.received();
		client.sign_out();
		finish.send(()).unwrap();
		assert_eq!(request.join().unwrap().unwrap().items[0].name, "Rust");
	});
}

#[test]
fn cached_outputs_are_reused_until_refreshed() {
	let server = Server::script([
		search_result("old"),
		search_result("other"),
		search_result("new"),
	]);
	let client = client(&server);
	let cached = |query| {
		wait(client.cached(search(query))).unwrap().items[0]
			.name
			.clone()
	};

	assert_eq!(cached("rust"), "old");
	assert_eq!(cached("rust"), "old");
	assert_eq!(cached("go"), "other");
	let refreshed = wait(client.refresh(search("rust"))).unwrap();
	assert_eq!(refreshed.items[0].name, "new");
	assert_eq!(cached("rust"), "new");
	assert_eq!(server.unseen(), 3);
}

#[test]
fn failures_are_not_cached() {
	let server = Server::script([Reply::Status(503), search_result("Rust")]);
	let client = client(&server);
	wait(client.cached(search("rust"))).unwrap_err();
	assert!(wait(client.cached(search("rust"))).is_ok());
}

#[test]
fn the_cache_does_not_outlive_the_session() {
	let server = Server::script([games("anonymous"), games("personal"), games("anonymous")]);
	let client = client(&server);
	let cached = || {
		let page = wait(client.cached(TopGames::default())).unwrap();
		page.items[0].name.clone()
	};

	assert_eq!(cached(), "anonymous");
	client.sign_in(session(no_grant()));
	assert_eq!(cached(), "personal");
	assert_eq!(cached(), "personal");
	client.sign_out();
	assert_eq!(cached(), "anonymous");
}

#[test]
fn an_anonymous_answer_is_not_cached_for_a_user_who_signed_in_meanwhile() {
	let (finish, finished) = mpsc::channel();
	let server = Server::start(move |request| {
		finished.recv().unwrap();
		if request.header("authorization").is_some() {
			games("personal")
		} else {
			games("anonymous")
		}
	});
	let client = client(&server);
	let cached = || {
		let page = wait(client.cached(TopGames::default())).unwrap();
		page.items[0].name.clone()
	};

	thread::scope(|scope| {
		let anonymous = scope.spawn(cached);
		server.received();
		client.sign_in(session(no_grant()));
		finish.send(()).unwrap();
		assert_eq!(anonymous.join().unwrap(), "anonymous");
	});
	finish.send(()).unwrap();
	assert_eq!(cached(), "personal");
}

#[test]
fn all_pages_are_collected_without_repetitions() {
	let server = Server::script([
		follows(&["1", "2"], Some("first"), true),
		follows(&["2", "3"], Some("second"), true),
		follows(&["4"], None, false),
	]);
	let client = client(&server);
	client.sign_in(session(no_grant()));

	let channels = wait(client.all_pages(FollowedUsers::default())).unwrap();

	let ids: Vec<&str> = channels.iter().map(|c| c.user.id.as_str()).collect();
	assert_eq!(ids, ["1", "2", "3", "4"]);
	let cursors = [(); 3].map(|()| server.received().body["variables"]["after"].clone());
	assert_eq!(cursors, [json!(null), json!("first"), json!("second")]);
}

#[test]
fn all_pages_fail_if_the_cursors_do_not_advance() {
	let stalls = [
		vec![
			follows(&["1"], Some("same"), true),
			follows(&["2"], Some("same"), true),
		],
		vec![follows(&["1"], None, true)],
		vec![follows(&["1"], Some(""), true)],
		vec![follows(&[], None, true)],
	];
	for replies in stalls {
		let server = Server::script(replies);
		let client = client(&server);
		client.sign_in(session(no_grant()));
		let error = wait(client.all_pages(FollowedUsers::default())).unwrap_err();
		assert!(
			matches!(error, ApiError::StalledPagination("FollowedUsers")),
			"{error:?}"
		);
	}
}

#[test]
fn only_network_and_server_failures_are_transient() {
	let cases = [
		(Reply::Status(429), "HTTP status 429", true),
		(Reply::Status(503), "HTTP status 503", true),
		(Reply::Status(401), "HTTP status 401", false),
		(Reply::error("service error"), "service error", false),
		(Reply::data(&json!(null)), "incomplete", false),
		(Reply::Body("{}".to_owned()), "incomplete", false),
		(
			Reply::data(&json!({"searchCategories": null})),
			"incomplete",
			false,
		),
		(
			Reply::Body("<html>".to_owned()),
			"malformed at line 1",
			false,
		),
		(
			Reply::data(&json!({"searchCategories": 1})),
			"malformed",
			false,
		),
	];
	for (reply, message, is_transient) in cases {
		let server = Server::script([reply]);
		let error = wait(client(&server).send(search("rust"))).unwrap_err();
		assert!(error.to_string().contains(message), "{error}");
		assert_eq!(error.is_transient(), is_transient, "{error}");
	}

	let closed = "http://127.0.0.1:1/gql";
	let client = TwitchClient::with_endpoint(closed).unwrap();
	let error = wait(client.send(search("rust"))).unwrap_err();
	assert!(matches!(error, ApiError::Transport(_)), "{error:?}");
	assert!(error.is_transient());
}

#[test]
fn a_watched_minute_is_reported_as_by_twitchs_website() {
	let game = json!({"id": "30", "displayName": "Chess"});
	for (game, name, id) in [(game, "Chess", "30"), (Value::Null, "", "")] {
		let server = Server::script([
			current_user(),
			Reply::live_channel("streamer", &game),
			Reply::Status(204),
		]);
		let client = client(&server);
		client.sign_in(session(no_grant()));

		wait(client.report_minute_watched("streamer")).unwrap();

		assert_eq!(server.received().body["operationName"], "CurrentUser");
		let logins = json!({"logins": ["streamer"]});
		assert_eq!(server.received().body["variables"], logins);
		let report = server.received();
		assert_eq!(report.header("origin"), Some("https://www.twitch.tv"));
		for credential in ["authorization", "client-integrity", "x-device-id"] {
			assert_eq!(report.header(credential), None);
		}
		let properties = json!({
			"channel_id": "20",
			"broadcast_id": "40",
			"player": "site",
			"user_id": 1,
			"live": true,
			"channel": "streamer",
			"game": name,
			"game_id": id,
		});
		let event = json!({"event": "minute-watched", "properties": properties});
		assert_eq!(report.body, json!([event]));
	}
}

#[test]
fn only_a_live_stream_that_a_signed_in_user_watched_is_reported() {
	let offline = Reply::data(&json!({"users": [user()]}));
	let server = Server::script([current_user(), offline]);
	let client = client(&server);
	let error = wait(client.report_minute_watched("streamer")).unwrap_err();
	assert!(matches!(error, ApiError::SignedOut(_)), "{error:?}");
	assert_eq!(server.unseen(), 0);

	client.sign_in(session(no_grant()));
	let error = wait(client.report_minute_watched("streamer")).unwrap_err();
	assert!(matches!(error, ApiError::NotFound(_)), "{error:?}");
	assert_eq!(server.unseen(), 2);
}

#[test]
fn a_report_that_fails_is_not_sent_again() {
	let server = Server::script([
		current_user(),
		Reply::live_channel("streamer", &Value::Null),
		Reply::Status(503),
	]);
	let client = client(&server);
	client.sign_in(session(no_grant()));
	let error = wait(client.report_minute_watched("streamer")).unwrap_err();
	assert!(matches!(error, ApiError::Status(503)), "{error:?}");
	assert_eq!(server.unseen(), 3);
}

#[test]
fn redirects_are_not_followed() {
	let elsewhere = Server::script([]);
	let server = Server::script([Reply::Redirect(elsewhere.endpoint.clone())]);
	let client = client(&server);
	client.sign_in(session(no_grant()));
	let error = wait(client.send(CurrentUser)).unwrap_err();
	assert!(matches!(error, ApiError::Status(307)), "{error:?}");
	assert_eq!(elsewhere.unseen(), 0);
}

#[test]
fn a_mutation_that_twitch_rejects_fails_with_its_code() {
	let server = Server::script([Reply::data(&json!({
		"followUser": {"follow": null, "error": {"code": "FOLLOW_RATE_LIMITED"}},
	}))]);
	let client = client(&server);
	client.sign_in(session(no_grant()));
	let follow = FollowUser {
		channel_id: "1".to_owned(),
	};
	let error = wait(client.send(follow)).unwrap_err();
	assert!(
		matches!(&error, ApiError::Rejected { operation: "FollowUser", code: Some(code) }
			if code == "FOLLOW_RATE_LIMITED"),
		"{error:?}"
	);
}

#[test]
fn recommendations_come_with_a_cursor_before_the_repeated_results() {
	let edges: Vec<Value> = (1..=6)
		.map(|n| {
			let id = n.to_string();
			let node = json!({"id": id, "displayName": id, "boxArtURL": null, "viewersCount": 1});
			json!({"cursor": format!("after-{n}"), "node": node})
		})
		.collect();
	let answer = json!({"games": {"edges": edges, "pageInfo": {"hasNextPage": true}}});
	for (sort, cursor) in [
		(CategorySort::Recommended, "after-2"),
		(CategorySort::MostViewers, "after-6"),
	] {
		let server = Server::script([Reply::data(&answer)]);
		let operation = TopGames { sort, cursor: None };
		let page = wait(client(&server).send(operation)).unwrap();
		assert_eq!(page.items.len(), 6);
		assert_eq!(page.next_cursor.as_deref(), Some(cursor));
	}
}

#[test]
fn secrets_are_not_printed() {
	let token = json!({"value": "playback-secret", "signature": 12_345_678});
	let server = Server::script([
		Reply::data(&json!({"videoPlaybackAccessToken": token})),
		Reply::data(&json!({
			"videoPlaybackAccessToken": {"value": "playback-secret", "signature": "signature-secret"},
		})),
	]);
	let client = client(&server);
	let playback = || PlaybackAccessToken(PlaybackTarget::Vod("1".to_owned()));
	let malformed = wait(client.send(playback())).unwrap_err();
	let playback_token = wait(client.send(playback())).unwrap();
	let session = session(no_grant());
	let printed = format!(
		"{malformed} {malformed:?} {playback_token:?} {session:?} {:?}",
		grant()
	);
	client.sign_in(session);
	let printed = format!("{printed} {client:?}");

	assert!(
		matches!(malformed, ApiError::Malformed { .. }),
		"{malformed:?}"
	);
	for secret in ["secret", "12345678", "web-device"] {
		assert!(!printed.contains(secret), "{secret} is in {printed}");
	}
}
