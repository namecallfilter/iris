//! What Twitch tells the signed-in user in a channel, besides the answers of the chat server.

use jiff::Timestamp;
use serde_json::Value;
use tokio::sync::watch;
use tokio::time::sleep;

use super::super::account::{Channel, ChatAccount};
use super::super::backoff::Backoff;
use super::super::message::{CalloutLink, ChatMessage, MessageKind, PrivateNotice};
use super::super::socket::{ConnectionLost, Dial};
use super::hermes::{Hermes, HermesEvent};
use super::irc_event::is_web_address;
use super::state::LiveChatState;

const CALLOUTS: usize = 0;
const MILESTONES: usize = 1;

/// Adds the notices to the history in `state` for as long as it is polled.
pub async fn follow(
	dial: &Dial, channel: &Channel, account: &ChatAccount, state: &watch::Sender<LiveChatState>,
) {
	let mut backoff = Backoff::default();
	loop {
		// Every connection ends with an error.
		let _ = follow_once(dial, channel, account, state, &mut backoff).await;
		sleep(backoff.next_delay()).await;
	}
}

async fn follow_once(
	dial: &Dial, channel: &Channel, account: &ChatAccount, state: &watch::Sender<LiveChatState>,
	backoff: &mut Backoff,
) -> Result<(), ConnectionLost> {
	let user_id = &account.user_id;
	let mut topics = [const { String::new() }; 2];
	topics[CALLOUTS] = format!("private-callout.{user_id}.{}", channel.id);
	topics[MILESTONES] = format!("viewer-milestones.{user_id}");
	let mut hermes = Hermes::subscribe(dial, Some(&account.token), &topics).await?;
	backoff.reset();
	loop {
		let event = hermes.next().await?;
		if let Some((id, notice)) = decode(&event, channel) {
			let message = ChatMessage::new(id, Timestamp::now(), MessageKind::Private(notice));
			state.send_if_modified(|state| state.receive(message));
		}
	}
}

/// Returns the notice with an ID that stays the same when Twitch repeats it.
fn decode(event: &HermesEvent, channel: &Channel) -> Option<(String, PrivateNotice)> {
	let payload: Value = serde_json::from_str(&event.payload).ok()?;
	let data = &payload["data"];
	if event.topic == MILESTONES {
		let is_achievement =
			payload["type"] == "viewer-milestones-update" && data["event_type"] == "achieved";
		if !is_achievement || data["channel_id"] != channel.id.as_str() {
			return None;
		}
		let value = &data["watch_streak_value"];
		let streams = value.as_u64().or_else(|| value.as_str()?.parse().ok());
		let streams = streams.filter(|streams| *streams > 0)?;
		let id = format!("watch-streak-{}", event.id);
		return Some((id, PrivateNotice::WatchStreak { streams }));
	}
	if payload["type"] != "send-private-callout" {
		return None;
	}
	let callout = &data["private_callout"];
	let id = non_blank(&callout["id"])?;
	let text = non_blank(&callout["body"])?.to_owned();
	let link = callout_link(&callout["actions"][0]);
	Some((format!("private-callout-{id}"), PrivateNotice::Callout {
		text,
		link,
	}))
}

fn callout_link(action: &Value) -> Option<CalloutLink> {
	if action["type"] != "click" {
		return None;
	}
	let url = action["url"].as_str()?;
	is_web_address(url, &["http", "https"]).then_some(CalloutLink {
		label: non_blank(&action["body"])?.to_owned(),
		url: url.to_owned(),
	})
}

fn non_blank(value: &Value) -> Option<&str> {
	value.as_str().filter(|text| !text.trim().is_empty())
}
