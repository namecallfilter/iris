//! The pinned message and the raid above a chat.

use std::time::Duration;

use futures_util::future::OptionFuture;
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use tokio::select;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use super::super::account::Channel;
use super::super::backoff::Backoff;
use super::super::message::{
	Badge, ChatMessage, Chatter, Media, MessageBody, MessageKind, Reply, Sender, parse_color,
};
use super::super::socket::{ConnectionLost, Dial};
use super::super::source::{FetchError, LiveChatSource, PinnedMessage};
use super::hermes::Hermes;
use super::state::{LiveChatState, Raid, RaidPhase};

const PIN_LIMIT: Duration = Duration::from_secs(15);
/// The longest countdown of a raid, and how long it stays visible after that.
const RAID_COUNTDOWN_LIMIT: u64 = 120;
const RAID_AFTERMATH: u64 = 120;

const PINS: usize = 0;
const RAIDS: usize = 1;

/// Keeps the pin and the raid in `state` up to date for as long as it is polled.
pub async fn follow(
	dial: &Dial, channel: &Channel, source: &dyn LiveChatSource,
	state: &watch::Sender<LiveChatState>,
) {
	let mut backoff = Backoff::default();
	loop {
		// Every connection ends with an error.
		let _ = follow_once(dial, channel, source, state, &mut backoff).await;
		sleep(backoff.next_delay()).await;
	}
}

async fn follow_once(
	dial: &Dial, channel: &Channel, source: &dyn LiveChatSource,
	state: &watch::Sender<LiveChatState>, backoff: &mut Backoff,
) -> Result<(), ConnectionLost> {
	let id = &channel.id;
	let mut topics = [const { String::new() }; 2];
	topics[PINS] = format!("pinned-chat-updates-v1.{id}");
	topics[RAIDS] = format!("raid.{id}");
	let mut hermes = Hermes::subscribe(dial, None, &topics).await?;
	// Events that arrive meanwhile wait, and then bring the pin up to date.
	match timeout(PIN_LIMIT, source.pinned_message(id)).await {
		Ok(Ok(pin)) => set_pin(state, pin),
		Ok(Err(FetchError::Permanent)) => {}
		Ok(Err(FetchError::Transient)) | Err(_) => return Err(ConnectionLost),
	}
	backoff.reset();
	loop {
		let event = hermes.next().await?;
		if event.topic == PINS {
			if let Ok(event) = serde_json::from_str::<PinEvent>(&event.payload) {
				update_pin(state, event);
			}
		} else if let Ok(event) = serde_json::from_str::<RaidEvent>(&event.payload) {
			state.send_if_modified(|state| update_raid(&mut state.raid, event, channel));
		}
	}
}

/// Removes the pin and the raid once their time is over, whether connected or not.
pub async fn expire(state: &watch::Sender<LiveChatState>) {
	let mut changes = state.subscribe();
	loop {
		let (pin, raid) = {
			let state = changes.borrow_and_update();
			let ends_at = state.pin.as_ref().and_then(|pin| pin.ends_at);
			let left = ends_at.map(|ends_at| ends_at.duration_since(Timestamp::now()));
			let left = left.map(|left| Duration::try_from(left).unwrap_or_default());
			(left, state.raid.as_ref().map(|raid| raid.expires_at))
		};
		select! {
			biased;
			_ = changes.changed() => {}
			Some(()) = OptionFuture::from(pin.map(sleep)) => set_pin(state, None),
			Some(()) = OptionFuture::from(raid.map(sleep_until)) => {
				state.send_modify(|state| state.raid = None);
			}
		}
	}
}

fn set_pin(state: &watch::Sender<LiveChatState>, pin: Option<PinnedMessage>) {
	state.send_if_modified(|state| {
		let is_new = state.pin != pin;
		state.pin = pin;
		is_new
	});
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum PinEvent {
	#[serde(rename = "pin-message")]
	Pin { data: Box<PinFields> },
	#[serde(rename = "unpin-message")]
	Unpin { data: PinId },
	#[serde(rename = "update-message")]
	Update { data: PinUpdate },
}

#[derive(Deserialize)]
struct PinId {
	id: String,
}

#[derive(Deserialize)]
struct PinUpdate {
	id: String,
	ends_at: Option<f64>,
}

#[derive(Deserialize)]
struct PinFields {
	id: String,
	pinned_by: Option<UserFields>,
	message: PinnedFields,
	parent_message: Option<ParentFields>,
	thread_parent_message: Option<ParentFields>,
}

#[derive(Deserialize)]
struct PinnedFields {
	id: String,
	/// `MOD`, or for example `CHEER` for a message that its sender paid to pin.
	#[serde(rename = "type")]
	kind: String,
	starts_at: Option<f64>,
	ends_at: Option<f64>,
	sent_at: Option<f64>,
	sender: UserFields,
	content: ContentFields,
}

#[derive(Deserialize)]
struct ParentFields {
	id: String,
	sender: Option<UserFields>,
	content: Option<ContentFields>,
}

#[derive(Deserialize)]
struct UserFields {
	id: Option<String>,
	login: Option<String>,
	display_name: Option<String>,
	chat_color: Option<String>,
	#[serde(default)]
	badges: Vec<BadgeFields>,
}

#[derive(Deserialize)]
struct BadgeFields {
	id: String,
	version: String,
}

#[derive(Deserialize)]
struct ContentFields {
	text: String,
	#[serde(default)]
	fragments: Vec<FragmentFields>,
}

#[derive(Deserialize)]
struct FragmentFields {
	#[serde(default)]
	text: String,
	emoticon: Option<EmoticonFields>,
}

#[derive(Deserialize)]
struct EmoticonFields {
	#[serde(rename = "emoticonID")]
	id: String,
}

fn update_pin(state: &watch::Sender<LiveChatState>, event: PinEvent) {
	match event {
		PinEvent::Pin { data } if data.message.kind == "MOD" => {
			set_pin(state, Some(data.into_pin()));
		}
		PinEvent::Unpin { data } => {
			state.send_if_modified(|state| state.pin.take_if(|pin| pin.id == data.id).is_some());
		}
		PinEvent::Update { data } => {
			state.send_if_modified(|state| {
				let Some(pin) = state.pin.as_mut().filter(|pin| pin.id == data.id) else {
					return false;
				};
				pin.ends_at = data.ends_at.and_then(from_unix_seconds);
				true
			});
		}
		PinEvent::Pin { .. } => {}
	}
}

impl PinFields {
	fn into_pin(self) -> PinnedMessage {
		let message = self.message;
		let color = message.sender.chat_color.as_deref().and_then(parse_color);
		let badges = message.sender.badges.iter().map(|badge| Badge {
			set_id: badge.id.clone(),
			version: badge.version.clone(),
		});
		let badges = badges.collect();
		let sender = message.sender.into_chatter();
		let sent_at = message.sent_at.and_then(from_unix_seconds);
		PinnedMessage {
			id: self.id,
			message: ChatMessage {
				sender: sender.map(|chatter| Sender {
					chatter,
					color,
					badges,
				}),
				body: message.content.into_body(),
				reply: self
					.parent_message
					.map(|parent| parent.into_reply(self.thread_parent_message.as_ref())),
				..ChatMessage::new(
					message.id,
					sent_at.unwrap_or_else(Timestamp::now),
					MessageKind::Text,
				)
			},
			pinned_by: self.pinned_by.and_then(UserFields::into_chatter),
			starts_at: (message.starts_at.and_then(from_unix_seconds))
				.unwrap_or_else(Timestamp::now),
			ends_at: message.ends_at.and_then(from_unix_seconds),
		}
	}
}

impl ParentFields {
	fn into_reply(self, thread: Option<&Self>) -> Reply {
		let thread = thread.unwrap_or(&self);
		let thread_id = thread.id.clone();
		let thread_sender = thread.sender.as_ref();
		let thread_login = thread_sender.and_then(|sender| sender.login.clone());
		Reply {
			parent_id: self.id,
			parent_sender: self.sender.and_then(UserFields::into_chatter),
			parent_body: self.content.map_or_default(ContentFields::into_body),
			is_parent_moderated: false,
			thread_id,
			thread_login,
		}
	}
}

impl UserFields {
	fn into_chatter(self) -> Option<Chatter> {
		let login = self.login?;
		Some(Chatter {
			id: self.id?,
			display_name: self.display_name.unwrap_or_else(|| login.clone()),
			login,
		})
	}
}

impl ContentFields {
	fn into_body(self) -> MessageBody {
		let fragments = self.fragments.iter().map(|fragment| {
			let emote = fragment.emoticon.as_ref();
			let emote = emote.map(|emote| Media::Emote {
				id: emote.id.clone(),
			});
			(fragment.text.as_str(), emote)
		});
		let body = MessageBody::from_fragments(fragments);
		if body.text() == self.text {
			body
		} else {
			MessageBody::new(self.text, Vec::new())
		}
	}
}

fn from_unix_seconds(seconds: f64) -> Option<Timestamp> {
	let duration = SignedDuration::try_from_secs_f64(seconds).ok()?;
	Timestamp::from_duration(duration).ok()
}

#[derive(Deserialize)]
struct RaidEvent {
	#[serde(rename = "type")]
	kind: RaidEventKind,
	raid: RaidFields,
}

#[derive(Deserialize)]
enum RaidEventKind {
	#[serde(rename = "raid_update_v2")]
	Update,
	#[serde(rename = "raid_go_v2")]
	Go,
	#[serde(rename = "raid_cancel_v2")]
	Cancel,
}

#[derive(Deserialize)]
struct RaidFields {
	id: String,
	source_id: String,
	target_id: Option<String>,
	target_login: Option<String>,
	target_display_name: Option<String>,
	target_profile_image: Option<String>,
	#[serde(default)]
	viewer_count: u64,
	#[serde(default)]
	remaining_duration_seconds: u64,
	#[serde(default)]
	transition_jitter_seconds: u64,
}

/// Returns whether `event` changed the raid.
fn update_raid(current: &mut Option<Raid>, event: RaidEvent, channel: &Channel) -> bool {
	let RaidEvent { kind, raid: fields } = event;
	if fields.source_id != channel.id {
		return false;
	}
	let known = current.as_mut().filter(|raid| raid.id == fields.id);
	match (kind, known) {
		(RaidEventKind::Update, Some(raid)) if raid.phase != RaidPhase::Gathering => return false,
		(RaidEventKind::Update, _) => {
			let Some(raid) = fields.into_raid() else {
				return false;
			};
			*current = Some(raid);
		}
		(RaidEventKind::Go, Some(raid)) => {
			let jitter = Duration::from_secs(fields.transition_jitter_seconds);
			raid.phase = RaidPhase::Going { jitter };
			raid.viewer_count = fields.viewer_count;
			raid.expires_at = fields.expires_at();
		}
		(RaidEventKind::Cancel, Some(_)) => *current = None,
		(RaidEventKind::Go | RaidEventKind::Cancel, None) => return false,
	}
	true
}

impl RaidFields {
	fn expires_at(&self) -> Instant {
		let countdown = self.remaining_duration_seconds.min(RAID_COUNTDOWN_LIMIT);
		Instant::now() + Duration::from_secs(countdown + RAID_AFTERMATH)
	}

	fn into_raid(self) -> Option<Raid> {
		let expires_at = self.expires_at();
		// The login becomes the channel to open.
		let target = Channel::new(&self.target_id?, &self.target_login?).ok()?;
		Some(Raid {
			id: self.id,
			target: Chatter {
				display_name: self
					.target_display_name
					.unwrap_or_else(|| target.login.clone()),
				id: target.id,
				login: target.login,
			},
			target_image_url: self.target_profile_image,
			viewer_count: self.viewer_count,
			phase: RaidPhase::Gathering,
			expires_at,
		})
	}
}
