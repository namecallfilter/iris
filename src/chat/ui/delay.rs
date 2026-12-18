//! How long a live chat holds its messages back, so that they come along with the video, which is
//! behind the broadcast.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};

use super::super::message::{ChatMessage, Chatter, MessageKind, PrivateNotice};
use crate::settings::ChatPreferences;

/// The ID of the notice that says when the chat is in sync with the video.
const SYNC_NOTICE: &str = "chat-sync";

/// The video that plays along with a live chat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChatVideo {
	/// None does, so the chat holds nothing back.
	#[default]
	None,
	/// It is `latency` behind the broadcast, if that is known. Twitch's clock, which the messages
	/// are sent by, is `clock_offset` ahead of this device's, if the video told.
	Playing {
		latency: Option<Duration>,
		clock_offset: Option<SignedDuration>,
	},
}

impl ChatVideo {
	/// A video that plays `latency` behind the broadcast, to the tenth of a second, so that the chat
	/// does not change each time the latency does a little.
	#[must_use]
	pub fn playing(latency: Option<Duration>, clock_offset: Option<SignedDuration>) -> Self {
		let latency = latency.map(|latency| {
			let tenths = (latency.subsec_millis() + 50) / 100;
			Duration::from_secs(latency.as_secs()) + Duration::from_millis(u64::from(tenths * 100))
		});
		Self::Playing {
			latency,
			clock_offset,
		}
	}

	/// The time now by Twitch's clock, or by this device's if the video does not tell.
	pub(super) fn now(self) -> Timestamp {
		let now = Timestamp::now();
		match self {
			Self::Playing {
				clock_offset: Some(offset),
				..
			} => now
				.saturating_add(offset)
				.expect("a signed duration has no calendar units"),
			_ => now,
		}
	}
}

/// How long the messages of a live chat are held back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delay {
	pub length: Duration,
	/// Whether the chat keeps up with the video by itself, rather than as long as the user chose.
	pub is_auto: bool,
}

impl Delay {
	/// How long `preferences` have a chat held back along `video`, if at all.
	pub fn of(video: ChatVideo, preferences: &ChatPreferences) -> Option<Self> {
		let ChatVideo::Playing { latency, .. } = video else {
			return None;
		};
		let delay = if preferences.auto_sync {
			Self {
				length: latency?,
				is_auto: true,
			}
		} else {
			Self {
				length: Duration::try_from_secs_f32(preferences.manual_delay_seconds).ok()?,
				is_auto: false,
			}
		};
		(!delay.length.is_zero()).then_some(delay)
	}
}

/// What the user set the delay to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Setting {
	#[default]
	Off,
	Auto,
	Manual(Duration),
}

impl Setting {
	fn of(delay: Option<Delay>) -> Self {
		match delay {
			None => Self::Off,
			Some(Delay { is_auto: true, .. }) => Self::Auto,
			Some(Delay { length, .. }) => Self::Manual(length),
		}
	}
}

/// Holds back the messages of a live chat for a [`Delay`]: each until the video is as far as when
/// it was sent. What the user sent and what only they see are shown at once, after those that were
/// shown when it came.
#[derive(Debug, Default)]
pub struct Hold {
	/// What was sent up to then is shown. It only moves on, so that nothing goes again when the
	/// delay grows.
	shown_until: Option<Timestamp>,
	/// Where each message that is shown at once is among the others: as if it was sent then.
	placed: HashMap<String, Timestamp>,
	/// The delay as the user set it, which the chat syncs anew for when it changes.
	setting: Setting,
	/// When the chat said it is in sync with the video, since it first held a message back with
	/// this setting.
	synced_at: Option<Timestamp>,
}

/// The messages that a [`Hold`] shows.
#[derive(Debug)]
pub struct Released {
	pub messages: Vec<Arc<ChatMessage>>,
	/// How soon what is shown changes by itself, if it does.
	pub next_change: Option<Duration>,
}

impl Hold {
	/// Those of `messages`, which come in the order they arrived, that `delay` lets the user see
	/// at `now`, with a notice that counts down to when the chat is in sync with the video, from
	/// when the chat is connected and holds a message back for the first time.
	pub fn release(
		&mut self, messages: Vec<Arc<ChatMessage>>, viewer: Option<&Chatter>, delay: Option<Delay>,
		is_connected: bool, now: Timestamp,
	) -> Released {
		let setting = Setting::of(delay);
		if self.setting != setting {
			self.setting = setting;
			self.synced_at = None;
		}
		let Some(delay) = delay else {
			let sent = messages
				.iter()
				.filter(|message| !is_shown_at_once(message, viewer))
				.map(|message| message.sent_at)
				.max();
			self.shown_until = self.shown_until.max(sent);
			self.placed.clear();
			return Released {
				messages,
				next_change: None,
			};
		};
		let until = now.saturating_sub(delay.length).expect("a delay is short");
		let shown_until = self.shown_until.map_or(until, |shown| shown.max(until));
		self.shown_until = Some(shown_until);
		let mut placed = HashMap::new();
		let mut first_held: Option<Timestamp> = None;
		let mut shown = Vec::with_capacity(messages.len());
		for message in messages {
			if is_shown_at_once(&message, viewer) {
				let at = self.placed.get(&message.id).copied();
				let at = at.unwrap_or_else(|| message.sent_at.min(shown_until));
				placed.insert(message.id.clone(), at);
				shown.push((at, message));
			} else if message.sent_at <= shown_until {
				shown.push((message.sent_at, message));
			} else {
				first_held =
					Some(first_held.map_or(message.sent_at, |held| held.min(message.sent_at)));
			}
		}
		self.placed = placed;
		shown.sort_by_key(|(at, _)| *at);
		let mut messages: Vec<_> = shown.into_iter().map(|(_, message)| message).collect();
		let released_at = first_held.map(|sent_at| {
			sent_at
				.saturating_add(delay.length)
				.expect("a delay is short")
		});
		if self.synced_at.is_none() && is_connected {
			self.synced_at = released_at;
		}
		let mut next_change = released_at.map(|at| until_then(now, at));
		if let Some(synced_at) = self.synced_at.filter(|synced_at| *synced_at > now) {
			let left = until_then(now, synced_at);
			let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
			messages.push(Arc::new(sync_notice(seconds, now)));
			let tick = left.saturating_sub(Duration::from_secs(seconds - 1));
			next_change = Some(next_change.map_or(tick, |next| next.min(tick)));
		}
		Released {
			messages,
			next_change,
		}
	}
}

/// Whether `message` is shown as soon as it comes: the user wrote it, or only they see it.
fn is_shown_at_once(message: &ChatMessage, viewer: Option<&Chatter>) -> bool {
	let is_own = message.sender.as_ref().zip(viewer);
	matches!(message.kind, MessageKind::Private(_))
		|| is_own.is_some_and(|(sender, viewer)| sender.chatter.id == viewer.id)
}

fn until_then(now: Timestamp, then: Timestamp) -> Duration {
	Duration::try_from(then.duration_since(now)).unwrap_or_default()
}

fn sync_notice(seconds: u64, now: Timestamp) -> ChatMessage {
	let text = format!("Chat will sync in {seconds}s…");
	let kind = MessageKind::Private(PrivateNotice::Server { text });
	ChatMessage::new(SYNC_NOTICE.to_owned(), now, kind)
}

#[cfg(test)]
mod tests {
	use jiff::SignedDuration;

	use super::*;
	use crate::chat::{MessageBody, Sender};

	const VIEWER: &str = "77";

	fn at(seconds: f64) -> Timestamp {
		let since = SignedDuration::try_from_secs_f64(seconds).unwrap();
		Timestamp::from_second(1_000).unwrap() + since
	}

	fn message(id: &str, sent_at: f64, sender: &str) -> Arc<ChatMessage> {
		let sender = Chatter {
			id: sender.to_owned(),
			login: sender.to_owned(),
			display_name: sender.to_owned(),
		};
		Arc::new(ChatMessage {
			sender: Some(Sender {
				chatter: sender,
				color: None,
				badges: Vec::new(),
			}),
			body: MessageBody::new(id.to_owned(), Vec::new()),
			..ChatMessage::new(id.to_owned(), at(sent_at), MessageKind::Text)
		})
	}

	fn viewer() -> Chatter {
		Chatter {
			id: VIEWER.to_owned(),
			login: "viewer".to_owned(),
			display_name: "Viewer".to_owned(),
		}
	}

	fn delay(seconds: u64) -> Delay {
		Delay {
			length: Duration::from_secs(seconds),
			is_auto: true,
		}
	}

	/// The IDs of what `hold` shows of `messages` at `now`, in a chat that is still connecting, so
	/// it does not count down yet.
	fn shown(
		hold: &mut Hold, messages: &[Arc<ChatMessage>], delay: Option<Delay>, now: f64,
	) -> Vec<String> {
		let viewer = viewer();
		ids(&hold.release(messages.to_vec(), Some(&viewer), delay, false, at(now)))
	}

	fn ids(released: &Released) -> Vec<String> {
		released
			.messages
			.iter()
			.map(|message| message.id.clone())
			.collect()
	}

	#[test]
	fn the_latency_counts_to_the_tenth_of_a_second() {
		let playing = |millis| ChatVideo::playing(Some(Duration::from_millis(millis)), None);
		assert_eq!(playing(3_240), playing(3_160));
		assert_eq!(playing(3_240), ChatVideo::Playing {
			latency: Some(Duration::from_millis(3_200)),
			clock_offset: None,
		});
		assert_ne!(playing(3_240), playing(3_260));
		assert_eq!(playing(2_960), playing(3_000));
	}

	#[test]
	fn the_delay_is_the_latency_of_the_video_or_what_the_user_chose() {
		let mut preferences = ChatPreferences::default();
		let playing = |latency: Option<u64>| ChatVideo::Playing {
			latency: latency.map(Duration::from_millis),
			clock_offset: None,
		};
		assert_eq!(
			Delay::of(playing(Some(3_200)), &preferences),
			Some(Delay {
				length: Duration::from_millis(3_200),
				is_auto: true,
			})
		);
		assert_eq!(Delay::of(playing(None), &preferences), None);
		assert_eq!(Delay::of(ChatVideo::None, &preferences), None);

		preferences.auto_sync = false;
		assert_eq!(Delay::of(playing(Some(3_200)), &preferences), None);
		preferences.manual_delay_seconds = 5.;
		assert_eq!(
			Delay::of(playing(None), &preferences),
			Some(Delay {
				length: Duration::from_secs(5),
				is_auto: false,
			})
		);
		assert_eq!(Delay::of(ChatVideo::None, &preferences), None);
	}

	#[test]
	fn messages_wait_for_the_video_except_those_of_the_user() {
		let mut hold = Hold::default();
		let earlier = message("earlier", 1., "5");
		assert_eq!(shown(&mut hold, &[Arc::clone(&earlier)], None, 10.), [
			"earlier"
		]);

		let mut messages = vec![
			earlier,
			message("a", 10.2, "5"),
			message("mine", 10.5, VIEWER),
		];
		assert_eq!(shown(&mut hold, &messages, Some(delay(3)), 11.), [
			"earlier", "mine"
		]);
		messages.push(message("b", 11., "6"));
		assert_eq!(shown(&mut hold, &messages, Some(delay(3)), 13.5), [
			"earlier", "mine", "a"
		]);
		assert_eq!(shown(&mut hold, &messages, Some(delay(3)), 14.), [
			"earlier", "mine", "a", "b"
		]);
	}

	#[test]
	fn what_is_shown_stays_when_the_delay_grows() {
		let mut hold = Hold::default();
		let messages = [message("a", 10., "5"), message("b", 11., "5")];
		assert_eq!(shown(&mut hold, &messages, Some(delay(2)), 12.5), ["a"]);
		assert_eq!(shown(&mut hold, &messages, Some(delay(4)), 13.), ["a"]);
		assert_eq!(shown(&mut hold, &messages, Some(delay(1)), 13.), ["a", "b"]);
		assert_eq!(shown(&mut hold, &messages, Some(delay(10)), 13.), [
			"a", "b"
		]);
	}

	#[test]
	fn the_chat_counts_down_to_when_it_is_in_sync_once() {
		let mut hold = Hold::default();
		let viewer = viewer();
		let messages = vec![message("a", 10., "5")];
		let release = |hold: &mut Hold, messages: &[Arc<ChatMessage>], delay, now| {
			hold.release(messages.to_vec(), Some(&viewer), delay, true, at(now))
		};
		let released = release(&mut hold, &messages, Some(delay(3)), 10.2);
		let notice = released.messages.last().unwrap();
		assert_eq!(notice.id, SYNC_NOTICE);
		assert!(matches!(
			&notice.kind,
			MessageKind::Private(PrivateNotice::Server { text }) if text == "Chat will sync in 3s…"
		));
		assert_eq!(released.next_change, Some(Duration::from_millis(800)));

		let released = release(&mut hold, &messages, Some(delay(3)), 11.);
		assert_eq!(released.messages.len(), 1);
		assert!(matches!(
			&released.messages[0].kind,
			MessageKind::Private(PrivateNotice::Server { text }) if text == "Chat will sync in 2s…"
		));
		assert_eq!(ids(&release(&mut hold, &messages, Some(delay(3)), 13.)), [
			"a"
		]);

		let later = [&messages[..], &[message("b", 20., "5")]].concat();
		let released = release(&mut hold, &later, Some(delay(3)), 21.);
		assert_eq!(ids(&released), ["a"], "it said so once");
		let manual = Some(Delay {
			length: Duration::from_secs(3),
			is_auto: false,
		});
		let released = release(&mut hold, &later, manual, 21.);
		assert_eq!(
			ids(&released),
			["a", SYNC_NOTICE],
			"until the user changes the delay"
		);
	}

	#[test]
	fn a_chat_without_a_delay_shows_everything_as_it_came() {
		let mut hold = Hold::default();
		let messages = [message("b", 12., "5"), message("a", 11., "5")];
		let viewer = viewer();
		let released = hold.release(messages.to_vec(), Some(&viewer), None, true, at(0.));
		assert_eq!(released.messages.len(), 2);
		assert_eq!(released.messages[0].id, "b");
		assert_eq!(released.next_change, None);
	}
}
