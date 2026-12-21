use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, pending, ready};
use jiff::{SignedDuration, Timestamp};
use serde_json::json;
use tokio::time::{Instant, sleep, timeout};

use super::super::ChatStatus;
use super::super::message::{CalloutLink, InlineMedia, Media, MessageBody, PrivateNotice, Reply};
use super::super::mock_twitch::{MockSocket, MockTwitch, message};
use super::super::source::{FetchError, PinnedMessage};
use super::state::HISTORY_LIMIT;
use super::*;

type Answers<T> = Mutex<VecDeque<BoxFuture<'static, Result<T, FetchError>>>>;

/// Gives each answer once, and then says that there is nothing.
#[derive(Default)]
struct FakeSource {
	recent_messages: Answers<Vec<ChatMessage>>,
	pins: Answers<Option<PinnedMessage>>,
}

fn answer<T: Default + Send + 'static>(
	answers: &Answers<T>,
) -> BoxFuture<'static, Result<T, FetchError>> {
	let answer = answers.lock().unwrap().pop_front();
	answer.unwrap_or_else(|| ready(Ok(T::default())).boxed())
}

impl LiveChatSource for FakeSource {
	fn recent_messages(
		&self, channel_id: &str,
	) -> BoxFuture<'static, Result<Vec<ChatMessage>, FetchError>> {
		assert_eq!(channel_id, "1");
		answer(&self.recent_messages)
	}

	fn pinned_message(
		&self, channel_id: &str,
	) -> BoxFuture<'static, Result<Option<PinnedMessage>, FetchError>> {
		assert_eq!(channel_id, "1");
		answer(&self.pins)
	}
}

impl FakeSource {
	fn with_recent(answers: Vec<Vec<ChatMessage>>) -> Self {
		let answers = answers.into_iter().map(|answer| ready(Ok(answer)).boxed());
		Self {
			recent_messages: Mutex::new(answers.collect()),
			..Self::default()
		}
	}
}

/// Starts a chat that runs along with the test.
fn start(account: Option<ChatAccount>, source: Arc<FakeSource>) -> (LiveChat, MockTwitch) {
	let (twitch, dial) = MockTwitch::new();
	let channel = Channel::new("1", "Channel").unwrap();
	let (chat, work) = LiveChat::prepare(dial, channel, account, source);
	tokio::spawn(work);
	(chat, twitch)
}

fn account() -> ChatAccount {
	ChatAccount::new("77", "Viewer", "Viewer", "s3cret").unwrap()
}

async fn until(chat: &LiveChat, condition: impl FnMut(&LiveChatState) -> bool) {
	let mut state = chat.state();
	let reached = timeout(Duration::from_secs(600), state.wait_for(condition)).await;
	reached.expect("the state is reached").unwrap();
}

fn ids(chat: &LiveChat) -> Vec<String> {
	let state = chat.state();
	let state = state.borrow();
	state
		.history
		.iter()
		.map(|message| message.id.clone())
		.collect()
}

fn private_notices(chat: &LiveChat) -> Vec<PrivateNotice> {
	let state = chat.state();
	let state = state.borrow();
	let notices = state
		.history
		.iter()
		.filter_map(|message| match &message.kind {
			MessageKind::Private(notice) => Some(notice.clone()),
			_ => None,
		});
	notices.collect()
}

fn line(id: &str, second: i64) -> String {
	format!(
		"@id={id};user-id=5;tmi-sent-ts={second}000 :bob!b@b PRIVMSG #channel :text of {id}\r\n"
	)
}

#[tokio::test(start_paused = true)]
async fn joins_anonymously_to_read() {
	let (chat, mut twitch) = start(None, Arc::default());
	assert_eq!(chat.state().borrow().status, ChatStatus::Connecting);
	let mut irc = twitch.accept_irc().await;
	assert_eq!(
		irc.receive().await.unwrap(),
		"CAP REQ :twitch.tv/tags twitch.tv/commands twitch.tv/membership\r\n"
	);
	let nick = irc.receive().await.unwrap();
	let number = nick.strip_prefix("NICK justinfan").unwrap().trim_end();
	assert!(number.len() == 6 && number.parse::<u32>().is_ok(), "{nick}");
	assert_eq!(irc.receive().await.unwrap(), "JOIN #channel\r\n");

	irc.send(
		"@emote-only=0;followers-only=10;r9k=0;room-id=1;slow=5;subs-only=0 :t ROOMSTATE #channel\r\n",
	)
	.await;
	irc.send("@room-id=1;subs-only=1;r9k=1 :t ROOMSTATE #channel\r\n")
		.await;
	irc.send(&(line("a", 1) + &line("b", 2))).await;
	until(&chat, |state| state.history.len() == 2).await;
	assert_eq!(ids(&chat), ["a", "b"]);
	let state = chat.state();
	let state = state.borrow();
	assert_eq!(state.status, ChatStatus::Connected);
	assert_eq!(state.account, AccountStatus::SignedOut);
	let modes = RoomModes {
		is_emote_only: false,
		is_subscribers_only: true,
		followers_only: Some(Duration::from_mins(10)),
		slow: Some(Duration::from_secs(5)),
		is_unique: true,
	};
	assert_eq!(state.modes, modes);
}

#[tokio::test(start_paused = true)]
async fn a_refused_token_leaves_an_anonymous_chat() {
	let (chat, mut twitch) = start(Some(account()), Arc::default());
	let mut irc = twitch.accept_irc().await;
	let mut login = Vec::new();
	for _ in 0..4 {
		login.push(irc.receive().await.unwrap());
	}
	assert_eq!(login[1..], [
		"PASS oauth:s3cret\r\n",
		"NICK viewer\r\n",
		"JOIN #channel\r\n"
	]);
	irc.send(":tmi.twitch.tv NOTICE * :Login authentication failed\r\n")
		.await;
	assert_eq!(irc.receive().await, None);

	let mut irc = twitch.accept_irc().await;
	irc.receive().await.unwrap();
	assert!(irc.receive().await.unwrap().starts_with("NICK justinfan"));
	irc.send(":tmi.twitch.tv 366 justinfan1 #channel :End of /NAMES list\r\n")
		.await;
	until(&chat, |state| state.status == ChatStatus::Connected).await;
	assert_eq!(chat.state().borrow().account, AccountStatus::Refused);
	assert_eq!(chat.send("hello", None).await, Err(SendError::SignedOut));
}

#[tokio::test(start_paused = true)]
async fn answers_pings_and_notices_silence() {
	let (_chat, mut twitch) = start(None, Arc::default());
	let mut irc = twitch.join().await;
	irc.send("PING :tmi.twitch.tv\r\n").await;
	assert_eq!(irc.receive().await.unwrap(), "PONG :tmi.twitch.tv\r\n");

	let silent_since = Instant::now();
	assert_eq!(irc.receive().await.unwrap(), "PING :iris\r\n");
	irc.send(":tmi.twitch.tv PONG tmi.twitch.tv :iris\r\n")
		.await;
	assert_eq!(irc.receive().await.unwrap(), "PING :iris\r\n");
	assert_eq!(silent_since.elapsed().as_secs(), 60);
	assert_eq!(irc.receive().await, None);
	assert_eq!(silent_since.elapsed().as_secs(), 70);
	twitch.join().await;
}

#[tokio::test(start_paused = true)]
async fn reconnecting_brings_missed_messages_without_repetitions() {
	let source = FakeSource::with_recent(vec![vec![message("before", 1), message("a", 2)], vec![
		message("a", 2),
		message("b", 3),
		message("missed", 4),
		message("c", 5),
	]]);
	let (chat, mut twitch) = start(None, Arc::new(source));
	let mut irc = twitch.join().await;
	irc.send(&(line("a", 2) + &line("b", 3))).await;
	until(&chat, |state| state.history.len() == 3).await;

	irc.send(":tmi.twitch.tv RECONNECT\r\n").await;
	assert_eq!(irc.receive().await, None);
	until(&chat, |state| state.status == ChatStatus::Reconnecting).await;
	let mut irc = twitch.join().await;
	irc.send(&(line("b", 3) + &line("c", 5) + &line("d", 6)))
		.await;
	until(&chat, |state| state.history.len() == 6).await;
	assert_eq!(ids(&chat), ["before", "a", "b", "missed", "c", "d"]);
	assert_eq!(chat.state().borrow().status, ChatStatus::Connected);
}

#[tokio::test(start_paused = true)]
async fn the_user_can_have_the_chat_connect_anew_at_once() {
	let source = FakeSource::with_recent(vec![vec![], vec![message("missed", 2)]]);
	let (chat, mut twitch) = start(None, Arc::new(source));
	let mut irc = twitch.join().await;
	irc.send(&line("a", 1)).await;
	until(&chat, |state| state.history.len() == 1).await;

	let asked_at = Instant::now();
	chat.reconnect();
	assert_eq!(irc.receive().await, None);
	let irc = twitch.join().await;
	assert_eq!(asked_at.elapsed(), Duration::ZERO, "it does not back off");
	until(&chat, |state| state.history.len() == 2).await;
	assert_eq!(ids(&chat), ["a", "missed"]);

	drop(irc);
	let lost_at = Instant::now();
	until(&chat, |state| state.status == ChatStatus::Reconnecting).await;
	chat.reconnect();
	twitch.join().await;
	assert_eq!(
		lost_at.elapsed(),
		Duration::ZERO,
		"nor waits after a failure"
	);
}

#[tokio::test(start_paused = true)]
async fn waits_longer_after_each_failure_until_it_joins() {
	let (_chat, mut twitch) = start(None, Arc::default());
	twitch.refuse_irc().await;
	let mut delays = Vec::new();
	for _ in 0..6 {
		let failed_at = Instant::now();
		twitch.refuse_irc().await;
		delays.push(failed_at.elapsed().as_secs());
	}
	assert_eq!(delays, [1, 2, 4, 8, 16, 30]);

	drop(twitch.join().await);
	let failed_at = Instant::now();
	let mut never_joined = twitch.accept_irc().await;
	assert_eq!(failed_at.elapsed().as_secs(), 1);
	while never_joined.receive().await.is_some() {}
	assert_eq!(failed_at.elapsed().as_secs(), 1 + 15);
}

#[tokio::test(start_paused = true)]
async fn the_history_is_bounded() {
	let (chat, mut twitch) = start(None, Arc::default());
	let mut irc = twitch.join().await;
	let extra = 7;
	for number in 0..HISTORY_LIMIT + extra {
		irc.send(&line(&number.to_string(), 1)).await;
	}
	let last = (HISTORY_LIMIT + extra - 1).to_string();
	until(&chat, |state| state.history.find(&last).is_some()).await;
	let ids = ids(&chat);
	assert_eq!(ids.len(), HISTORY_LIMIT);
	assert_eq!(ids[0], extra.to_string());
}

#[tokio::test(start_paused = true)]
async fn messages_that_are_deleted_while_the_backfill_loads_stay_deleted() {
	let source = FakeSource::default();
	let loading = async {
		sleep(Duration::from_secs(5)).await;
		Ok(vec![message("deleted", 1), message("kept", 2)])
	};
	source
		.recent_messages
		.lock()
		.unwrap()
		.push_back(loading.boxed());
	let (chat, mut twitch) = start(None, Arc::new(source));
	let mut irc = twitch.join().await;
	irc.send("@login=bob;target-msg-id=deleted;tmi-sent-ts=3000 :t CLEARMSG #channel :text\r\n")
		.await;
	until(&chat, |state| state.history.find("kept").is_some()).await;
	let state = chat.state();
	let state = state.borrow();
	assert!(state.history.find("deleted").unwrap().moderation.is_some());
	assert!(state.history.find("kept").unwrap().moderation.is_none());
}

#[tokio::test(start_paused = true)]
async fn replies_show_the_emotes_of_a_parent_with_the_same_text() {
	let (chat, mut twitch) = start(None, Arc::default());
	let mut irc = twitch.join().await;
	irc.send("@id=p;user-id=5;emotes=25:3-7 :bob!b@b PRIVMSG #channel :hi Kappa\r\n")
		.await;
	for (id, text) in [("same", "hi\\sKappa"), ("other", "hi\\sthere")] {
		irc.send(&format!(
			"@id={id};user-id=6;reply-parent-msg-id=p;reply-parent-msg-body={text} \
			 :eve!e@e PRIVMSG #channel :@bob yes\r\n"
		))
		.await;
	}
	until(&chat, |state| state.history.len() == 3).await;
	let state = chat.state();
	let state = state.borrow();
	let parent_body = |id| {
		&state
			.history
			.find(id)
			.unwrap()
			.reply
			.as_ref()
			.unwrap()
			.parent_body
	};
	assert_eq!(*parent_body("same"), state.history.find("p").unwrap().body);
	assert_eq!(parent_body("same").media().len(), 1);
	assert_eq!(parent_body("other").media(), []);
}

#[tokio::test(start_paused = true)]
async fn sent_messages_appear_once_twitch_confirms_them() {
	let (chat, mut twitch) = start(Some(account()), Arc::default());
	let mut irc = twitch.join().await;
	irc.send(&line("parent", 1)).await;
	until(&chat, |state| state.history.len() == 1).await;
	let parent = chat.state().borrow().history.iter().next().cloned();

	let sending = tokio::spawn(chat.send(" hello ", parent.clone()));
	assert_eq!(
		irc.receive().await.unwrap(),
		"@reply-parent-msg-id=parent PRIVMSG #channel :hello\r\n"
	);
	assert_eq!(ids(&chat), ["parent"]);
	irc.send("@badges=vip/1;color=#FF0000;id=mine :tmi.twitch.tv USERSTATE #channel\r\n")
		.await;
	assert_eq!(sending.await.unwrap(), Ok(()));
	let state = chat.state();
	let state = state.borrow();
	let sent = state.history.find("mine").unwrap();
	let sender = sent.sender.as_ref().unwrap();
	assert_eq!(sent.body.text(), "hello");
	assert_eq!(sender.chatter.id, "77");
	assert_eq!(sender.color, Some(0xff_0000));
	assert_eq!(sender.badges.len(), 1);
	assert_eq!(sent.reply, parent.as_deref().map(Reply::to));
	assert_eq!(state.standing, Standing {
		is_exempt: true,
		is_subscriber: false,
	});
}

#[tokio::test(start_paused = true)]
async fn the_badges_of_the_user_tell_whom_the_room_modes_hold_back() {
	let (chat, mut twitch) = start(Some(account()), Arc::default());
	let mut irc = twitch.join().await;
	for (badges, is_exempt, is_subscriber) in [
		("subscriber/12,premium/1", false, true),
		("founder/0", false, true),
		("broadcaster/1", true, false),
		("moderator/1,subscriber/3", true, true),
		("", false, false),
	] {
		irc.send(&format!(
			"@badges={badges} :tmi.twitch.tv USERSTATE #channel\r\n"
		))
		.await;
		let standing = Standing {
			is_exempt,
			is_subscriber,
		};
		until(&chat, |state| state.standing == standing).await;
	}
}

#[tokio::test(start_paused = true)]
async fn own_actions_look_like_those_of_others() {
	let (chat, mut twitch) = start(Some(account()), Arc::default());
	let mut irc = twitch.join().await;
	until(&chat, |state| state.status == ChatStatus::Connected).await;
	let sending = tokio::spawn(chat.send("/me waves", None));
	let line = irc.receive().await.unwrap();
	assert_eq!(line, "PRIVMSG #channel :/me waves\r\n");
	irc.send("@id=mine :tmi.twitch.tv USERSTATE #channel\r\n")
		.await;
	assert_eq!(sending.await.unwrap(), Ok(()));
	let state = chat.state();
	let state = state.borrow();
	let sent = state.history.find("mine").unwrap();
	assert_eq!(sent.kind, MessageKind::Action);
	assert_eq!(sent.body.text(), "waves");
}

#[tokio::test(start_paused = true)]
async fn refused_and_unconfirmed_messages_are_reported() {
	let (chat, mut twitch) = start(Some(account()), Arc::default());
	assert_eq!(chat.send("early", None).await, Err(SendError::NotConnected));
	let mut irc = twitch.join().await;
	until(&chat, |state| state.status == ChatStatus::Connected).await;

	let sending = tokio::spawn(chat.send("first", None));
	irc.receive().await.unwrap();
	let next = tokio::spawn(chat.send("second", None));
	irc.send("@msg-id=msg_slowmode :tmi.twitch.tv NOTICE #channel :Wait 5 seconds.\r\n")
		.await;
	let refusal = SendError::Refused {
		id: "msg_slowmode".to_owned(),
		text: "Wait 5 seconds.".to_owned(),
	};
	assert_eq!(sending.await.unwrap(), Err(refusal));
	assert_eq!(irc.receive().await.unwrap(), "PRIVMSG #channel :second\r\n");
	let sent_at = Instant::now();
	assert_eq!(next.await.unwrap(), Err(SendError::Unconfirmed));
	assert_eq!(sent_at.elapsed().as_secs(), 10);
	assert_eq!(irc.receive().await, None);
	assert_eq!(ids(&chat).len(), 0);
}

#[tokio::test(start_paused = true)]
async fn messages_that_twitch_would_not_take_are_not_sent() {
	let (chat, _twitch) = start(Some(account()), Arc::default());
	for text in ["", "  ", "a\r\nJOIN #b", &"a".repeat(501)] {
		assert_eq!(chat.send(text, None).await, Err(SendError::InvalidText));
	}
	let notice = MessageKind::Private(PrivateNotice::WatchStreak { streams: 3 });
	let private = ChatMessage::new("id".to_owned(), Timestamp::UNIX_EPOCH, notice);
	for parent in [private, message("a b", 1)] {
		let sending = chat.send("hello", Some(Arc::new(parent)));
		assert_eq!(sending.await, Err(SendError::InvalidReply));
	}
}

#[tokio::test(start_paused = true)]
async fn a_suspended_channel_ends_the_chat() {
	let (chat, mut twitch) = start(None, Arc::default());
	let mut irc = twitch.accept_irc().await;
	let mut hermes = twitch.accept_hermes().await;
	irc.send("@msg-id=msg_channel_suspended :tmi.twitch.tv NOTICE #channel :Gone.\r\n")
		.await;
	until(&chat, |state| state.status == ChatStatus::Unavailable).await;
	while irc.receive().await.is_some() {}
	assert_eq!(hermes.receive().await, None);
	assert_eq!(chat.send("hello", None).await, Err(SendError::NotConnected));
	let notice = PrivateNotice::Server {
		text: "Gone.".to_owned(),
	};
	assert_eq!(private_notices(&chat), [notice]);
}

fn pin(id: &str, ends_at: Option<Timestamp>) -> PinnedMessage {
	PinnedMessage {
		id: id.to_owned(),
		message: message("pinned", 1),
		pinned_by: None,
		starts_at: Timestamp::UNIX_EPOCH,
		ends_at,
	}
}

fn pin_id(state: &LiveChatState) -> Option<&str> {
	state.pin.as_ref().map(|pin| pin.id.as_str())
}

#[tokio::test(start_paused = true)]
async fn pins_follow_the_moderators() {
	let source = FakeSource::default();
	let loading = async {
		sleep(Duration::from_secs(5)).await;
		Ok(Some(pin("first", None)))
	};
	source.pins.lock().unwrap().push_back(loading.boxed());
	let (chat, mut twitch) = start(None, Arc::new(source));
	let mut hermes = twitch.accept_hermes().await;
	let [pins, raids] = hermes.subscribe().await;
	assert_eq!(pins.topic, "pinned-chat-updates-v1.1");
	assert_eq!(raids.topic, "raid.1");
	let unpin = |id: &str| json!({"type": "unpin-message", "data": {"id": id}});
	hermes.notify(&pins, "1", &unpin("other")).await;
	until(&chat, |state| pin_id(state) == Some("first")).await;

	let content = json!({
		"text": "😀 Kappa",
		"fragments": [{"text": "😀 "}, {"text": "Kappa", "emoticon": {"emoticonID": "25"}}],
	});
	let mut event = json!({"type": "pin-message", "data": {
		"id": "second",
		"pinned_by": {"id": "99", "login": "mod", "display_name": "Mod"},
		"message": {
			"id": "m", "type": "CHEER", "starts_at": 1, "ends_at": null, "sent_at": 1_642_719_320,
			"sender": {
				"id": "5", "login": "bob", "display_name": "Bob", "chat_color": "#123456",
				"badges": [{"id": "vip", "version": "1"}],
			},
			"content": content,
		},
		"parent_message": {"id": "p", "sender": {"id": "6", "login": "eve"}, "content": content},
		"thread_parent_message": {"id": "root", "sender": {"login": "carol"}},
	}});
	hermes.notify(&pins, "2", &event).await;
	event["data"]["message"]["type"] = "MOD".into();
	hermes.notify(&pins, "3", &event).await;
	until(&chat, |state| pin_id(state) != Some("first")).await;
	let second = chat.state().borrow().pin.clone().unwrap();
	assert_eq!(second.id, "second");
	assert_eq!(second.pinned_by.unwrap().login, "mod");
	assert_eq!(second.starts_at.as_second(), 1);
	let sender = second.message.sender.unwrap();
	assert_eq!((sender.color, sender.badges.len()), (Some(0x12_3456), 1));
	let kappa = InlineMedia {
		range: 5..10,
		content: Media::Emote {
			id: "25".to_owned(),
		},
	};
	let body = MessageBody::new("😀 Kappa".to_owned(), vec![kappa]);
	assert_eq!(second.message.sent_at.as_second(), 1_642_719_320);
	assert_eq!(second.message.body, body);
	let reply = second.message.reply.unwrap();
	assert_eq!(reply.parent_body, body);
	assert_eq!(reply.parent_sender.unwrap().display_name, "eve");
	assert_eq!(
		(reply.thread_id.as_str(), reply.thread_login.as_deref()),
		("root", Some("carol"))
	);

	hermes.notify(&pins, "4", &unpin("first")).await;
	hermes.notify(&pins, "5", &unpin("second")).await;
	until(&chat, |state| state.pin.is_none()).await;
}

#[tokio::test(start_paused = true)]
async fn pins_expire_even_without_a_connection() {
	let in_an_hour = Timestamp::now() + SignedDuration::from_hours(1);
	let source = FakeSource::default();
	let loaded = ready(Ok(Some(pin("first", Some(in_an_hour)))));
	source.pins.lock().unwrap().push_back(loaded.boxed());
	let (chat, mut twitch) = start(None, Arc::new(source));
	let mut hermes = twitch.accept_hermes().await;
	let [pins, _] = hermes.subscribe().await;
	until(&chat, |state| state.pin.is_some()).await;
	let ends_at = in_an_hour.as_second() - 1800;
	let update = json!({"type": "update-message", "data": {"id": "first", "ends_at": ends_at}});
	hermes.notify(&pins, "1", &update).await;
	let ends_at = Timestamp::from_second(ends_at).unwrap();
	let is_updated = |state: &LiveChatState| state.pin.as_ref().unwrap().ends_at == Some(ends_at);
	until(&chat, is_updated).await;
	drop((hermes, twitch));

	let pinned_at = Instant::now();
	let mut state = chat.state();
	state.wait_for(|state| state.pin.is_none()).await.unwrap();
	let minutes = pinned_at.elapsed().as_secs_f64() / 60.0;
	assert!((29.0..=30.1).contains(&minutes), "{minutes}");
}

#[tokio::test(start_paused = true)]
async fn pins_are_loaded_again_after_reconnecting() {
	let source = FakeSource::default();
	source.pins.lock().unwrap().extend([
		ready(Ok(Some(pin("first", None)))).boxed(),
		ready(Err(FetchError::Transient)).boxed(),
		ready(Ok(Some(pin("second", None)))).boxed(),
	]);
	let (chat, mut twitch) = start(None, Arc::new(source));
	let mut hermes = twitch.accept_hermes().await;
	hermes.subscribe().await;
	until(&chat, |state| pin_id(state) == Some("first")).await;
	// Says nothing for longer than the announced 10 seconds.
	assert_eq!(hermes.receive().await, None);
	assert_eq!(pin_id(&chat.state().borrow()), Some("first"));
	twitch.accept_hermes().await.subscribe().await;
	twitch.accept_hermes().await.subscribe().await;
	until(&chat, |state| pin_id(state) == Some("second")).await;
}

#[tokio::test(start_paused = true)]
async fn raids_gather_and_go() {
	let (chat, mut twitch) = start(None, Arc::default());
	let mut hermes = twitch.accept_hermes().await;
	let [_, raids] = hermes.subscribe().await;
	let event = |kind: &str, id: &str, source: &str, viewers: u64| {
		json!({"type": kind, "raid": {
			"id": id, "source_id": source, "target_id": "2", "target_login": "target",
			"target_display_name": "Target", "target_profile_image": "https://example.com/a.png",
			"viewer_count": viewers, "remaining_duration_seconds": 90,
			"transition_jitter_seconds": 5,
		}})
	};
	let updates = [
		event("raid_update_v2", "foreign", "3", 1),
		event("raid_update_v2", "raid", "1", 10),
		event("raid_update_v2", "raid", "1", 20),
	];
	for update in &updates {
		hermes.notify(&raids, "id", update).await;
	}
	until(&chat, |state| {
		state
			.raid
			.as_ref()
			.is_some_and(|raid| raid.viewer_count == 20)
	})
	.await;
	let raid = chat.state().borrow().raid.clone().unwrap();
	assert_eq!(
		(raid.id.as_str(), raid.phase),
		("raid", RaidPhase::Gathering)
	);
	assert_eq!(
		(raid.target.id.as_str(), raid.target.login.as_str()),
		("2", "target")
	);

	hermes
		.notify(&raids, "id", &event("raid_go_v2", "other", "1", 30))
		.await;
	hermes
		.notify(&raids, "id", &event("raid_cancel_v2", "other", "1", 30))
		.await;
	hermes
		.notify(&raids, "id", &event("raid_go_v2", "raid", "1", 40))
		.await;
	hermes.notify(&raids, "id", &updates[2]).await;
	let going = RaidPhase::Going {
		jitter: Duration::from_secs(5),
	};
	until(&chat, |state| {
		state.raid.as_ref().is_some_and(|raid| raid.phase == going)
	})
	.await;
	assert_eq!(
		chat.state().borrow().raid.as_ref().unwrap().viewer_count,
		40
	);
	let gone_at = Instant::now();
	until(&chat, |state| state.raid.is_none()).await;
	assert_eq!(gone_at.elapsed().as_secs(), 90 + 120);

	let mut hermes = twitch.accept_hermes().await;
	let [_, raids] = hermes.subscribe().await;
	hermes.notify(&raids, "id", &updates[1]).await;
	until(&chat, |state| state.raid.is_some()).await;
	hermes
		.notify(&raids, "id", &event("raid_cancel_v2", "raid", "1", 0))
		.await;
	until(&chat, |state| state.raid.is_none()).await;
}

/// Accepts the two Hermes connections of a signed-in user, and returns the private one.
async fn accept_private(twitch: &mut MockTwitch) -> (MockSocket, MockSocket) {
	let mut sockets = Vec::new();
	for _ in 0..2 {
		let mut hermes = twitch.accept_hermes().await;
		hermes.welcome().await;
		let request = hermes.receive_json().await;
		sockets.push((request["type"] == "authenticate", request, hermes));
	}
	sockets.sort_by_key(|(is_private, ..)| !is_private);
	let mut sockets = sockets.into_iter();
	let (is_private, request, mut private) = sockets.next().unwrap();
	assert!(is_private);
	assert_eq!(request["authenticate"]["token"], "s3cret");
	private.answer(&request, "authenticateResponse", "ok").await;
	let (is_private, _, public) = sockets.next().unwrap();
	assert!(!is_private);
	(private, public)
}

#[tokio::test(start_paused = true)]
async fn private_notices_are_shown_once_and_kept_out_of_logs() {
	let (chat, mut twitch) = start(Some(account()), Arc::default());
	let _irc = twitch.join().await;
	let (mut private, _public) = accept_private(&mut twitch).await;
	let [callouts, milestones] = private.subscribe_topics().await;
	assert_eq!(callouts.topic, "private-callout.77.1");
	assert_eq!(milestones.topic, "viewer-milestones.77");

	let callout = |id: &str, url: &str| {
		let actions = json!([{"type": "click", "body": "Learn more", "url": url}]);
		let callout = json!({"id": id, "body": "Hidden text", "actions": actions});
		json!({"type": "send-private-callout", "data": {"private_callout": callout}})
	};
	let url = "https://www.twitch.tv/subscriptions";
	private.notify(&callouts, "1", &callout("a", url)).await;
	private.notify(&callouts, "2", &callout("a", url)).await;
	private
		.notify(&callouts, "3", &callout("b", "javascript:alert(1)"))
		.await;
	private.notify(&callouts, "4", &json!("unexpected")).await;
	let streak = |channel: &str, streams: &str| {
		json!({"type": "viewer-milestones-update", "data": {
			"event_type": "achieved", "channel_id": channel, "watch_streak_value": streams,
		}})
	};
	private.notify(&milestones, "5", &streak("2", "7")).await;
	private.notify(&milestones, "6", &streak("1", "0")).await;
	private.notify(&milestones, "7", &streak("1", "7")).await;
	until(&chat, |state| state.history.len() == 3).await;

	let text = || "Hidden text".to_owned();
	let link = CalloutLink {
		label: "Learn more".to_owned(),
		url: url.to_owned(),
	};
	let expected = [
		PrivateNotice::Callout {
			text: text(),
			link: Some(link),
		},
		PrivateNotice::Callout {
			text: text(),
			link: None,
		},
		PrivateNotice::WatchStreak { streams: 7 },
	];
	assert_eq!(private_notices(&chat), expected);
	let logged = format!("{chat:?} {:?}", chat.state().borrow());
	for secret in ["Hidden", "Learn more", "subscriptions", "s3cret"] {
		assert!(!logged.contains(secret), "{secret} is in {logged}");
	}
}

#[tokio::test(start_paused = true)]
async fn refused_private_notices_are_tried_again() {
	let (_chat, mut twitch) = start(Some(account()), Arc::default());
	let (mut private, _public) = accept_private(&mut twitch).await;
	let request = private.receive_json().await;
	private.answer(&request, "subscribeResponse", "error").await;
	while private.receive().await.is_some() {}
	let mut hermes = twitch.accept_hermes().await;
	hermes.subscribe().await;
}

#[tokio::test(start_paused = true)]
async fn dropping_the_chat_closes_and_cancels_everything_at_once() {
	let source = Arc::new(FakeSource::default());
	let is_loading = Arc::new(());
	let held = Arc::clone(&is_loading);
	let loading = async move {
		pending::<()>().await;
		drop(held);
		Ok(Vec::new())
	};
	source
		.recent_messages
		.lock()
		.unwrap()
		.push_back(loading.boxed());
	let (chat, mut twitch) = start(Some(account()), Arc::clone(&source));
	let mut irc = twitch.join().await;
	let (mut private, mut public) = accept_private(&mut twitch).await;
	until(&chat, |state| state.status == ChatStatus::Connected).await;
	let sending = tokio::spawn(chat.send("hello", None));
	irc.receive().await.unwrap();
	assert_eq!(Arc::strong_count(&is_loading), 2);

	let mut state = chat.state();
	let dropped_at = Instant::now();
	drop(chat);
	assert_eq!(irc.receive().await, None);
	while private.receive().await.is_some() {}
	while public.receive().await.is_some() {}
	assert_eq!(sending.await.unwrap(), Err(SendError::Unconfirmed));
	assert_eq!(Arc::strong_count(&is_loading), 1);
	assert_eq!(Arc::strong_count(&source), 1);
	while state.changed().await.is_ok() {}
	assert_eq!(dropped_at.elapsed(), Duration::ZERO);
}
