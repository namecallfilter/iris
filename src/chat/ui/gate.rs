//! Whether the signed-in user may write in a room that only followers or subscribers can, and the
//! sheets that tell them why not and what to do about it.

use std::time::Duration;

use gpui::android::{AccessibleElement, LiveRegion, Role};
use gpui::components::{Button, ModalBottomSheet, SheetState, Theme, TypeStyleExt};
use gpui::material_symbols::{FAVORITE, STAR};
use gpui::prelude::*;
use gpui::{AnyElement, Entity, ReadGlobal, SharedString, Task, Window, div};
use jiff::Timestamp;

use super::super::ChatStatus;
use super::super::account::Channel;
use super::super::live::AccountStatus;
use super::composer::Room;
use super::handlers::TextHandler;
use super::notice_text::duration_text;
use crate::api::{ApiError, ChatAccess, ChatRoom, FollowUser, TwitchClient};
use crate::ui::{color_scheme, spacing};

/// A room mode that keeps the user from writing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
	Followers,
	Subscribers,
}

/// Whether the signed-in user follows the channel, as far as Twitch has said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Following {
	Unknown,
	Loading,
	No,
	/// Since when, if Twitch said.
	Yes(Option<Timestamp>),
}

/// Finds out whether the user may write in the room of a channel, and opens the sheet that tells
/// them why not.
pub struct ChatGate {
	client: TwitchClient,
	channel: Channel,
	room: Room,
	/// What Twitch calls the channel, once it has said.
	channel_name: Option<String>,
	following: Following,
	is_following: bool,
	error: Option<SharedString>,
	sheet: Option<(Gate, Entity<SheetState>)>,
	on_open_url: Option<TextHandler>,
	request: Task<()>,
	/// Tells the time until the user has followed long enough.
	ticker: Task<()>,
}

impl ChatGate {
	pub fn new(client: TwitchClient, channel: Channel, room: Room, cx: &mut Context<Self>) -> Self {
		let mut gate = Self {
			client,
			channel,
			room,
			channel_name: None,
			following: Following::Unknown,
			is_following: false,
			error: None,
			sheet: None,
			on_open_url: None,
			request: Task::ready(()),
			ticker: Task::ready(()),
		};
		gate.take_in(cx);
		gate
	}

	pub fn set_on_open_url(&mut self, handler: TextHandler) {
		self.on_open_url = Some(handler);
	}

	/// Takes in the room as it is now, and finds out what the user is to the channel once the room
	/// asks for that.
	pub fn refresh(&mut self, room: Room, cx: &mut Context<Self>) {
		if self.room != room {
			self.room = room;
			self.take_in(cx);
			cx.notify();
		}
	}

	fn take_in(&mut self, cx: &mut Context<Self>) {
		let modes = self.room.modes;
		let is_gated = modes.followers_only.is_some() || modes.is_subscribers_only;
		if is_gated && self.following == Following::Unknown && self.applies() {
			self.load(cx);
		}
		self.tick(cx);
	}

	/// The room mode that keeps the user from writing at `now`, if one does. A user whose standing
	/// is not known yet may try.
	pub fn blocks(&self, now: Timestamp) -> Option<Gate> {
		if !self.applies() {
			return None;
		}
		let modes = self.room.modes;
		if modes.is_subscribers_only && !self.room.standing.is_subscriber {
			return Some(Gate::Subscribers);
		}
		let follow_age = modes.followers_only?;
		match self.following {
			Following::Unknown | Following::Loading => None,
			Following::No => Some(Gate::Followers),
			Following::Yes(since) => {
				let wait = since.and_then(|since| left(since, follow_age, now));
				wait.map(|_| Gate::Followers)
			}
		}
	}

	/// Shows why `gate` keeps the user from writing.
	pub fn open(&mut self, gate: Gate, cx: &mut Context<Self>) {
		let sheet = cx.new(|cx| SheetState::new(cx).skip_partially_expanded());
		self.sheet = Some((gate, sheet));
		self.error = None;
		self.tick(cx);
		cx.notify();
	}

	/// Whether the room modes hold back the user as they are in the chat.
	fn applies(&self) -> bool {
		let Room {
			status,
			account,
			standing,
			..
		} = self.room;
		status == ChatStatus::Connected && account == AccountStatus::SignedIn && !standing.is_exempt
	}

	fn load(&mut self, cx: &mut Context<Self>) {
		self.following = Following::Loading;
		let (client, login) = (self.client.clone(), self.channel.login.clone());
		self.request = cx.spawn(async move |this, cx| {
			let loaded = client.send(ChatAccess { login }).await;
			// The request goes with the gate.
			let _ = this.update(cx, |this, cx| this.loaded(loaded, cx));
		});
	}

	fn loaded(&mut self, loaded: Result<ChatRoom, ApiError>, cx: &mut Context<Self>) {
		self.following = match loaded {
			Ok(ChatRoom {
				channel_name,
				own: Some(own),
				..
			}) => {
				self.channel_name = Some(channel_name);
				own.follower
					.map_or(Following::No, |follow| Following::Yes(follow.followed_at))
			}
			Ok(ChatRoom { own: None, .. }) => Following::Unknown,
			Err(error) => {
				log::warn!("loading whether the user follows the channel failed: {error}");
				Following::Unknown
			}
		};
		self.tick(cx);
		cx.notify();
	}

	fn follow(&mut self, cx: &mut Context<Self>) {
		if self.is_following {
			return;
		}
		self.is_following = true;
		self.error = None;
		let client = self.client.clone();
		let channel_id = self.channel.id.clone();
		self.request = cx.spawn(async move |this, cx| {
			let followed = client.send(FollowUser { channel_id }).await;
			// The request goes with the gate.
			let _ = this.update(cx, |this, cx| this.followed(followed, cx));
		});
		cx.notify();
	}

	fn followed(&mut self, followed: Result<Timestamp, ApiError>, cx: &mut Context<Self>) {
		self.is_following = false;
		match followed {
			Ok(since) => self.following = Following::Yes(Some(since)),
			Err(error) => {
				log::warn!("following the channel failed: {error}");
				self.error = Some("Could not follow the channel. Try again.".into());
			}
		}
		self.tick(cx);
		cx.notify();
	}

	/// Has the gate tell when the user has followed long enough, every second while the sheet shows
	/// the wait, and closes the sheet once nothing holds them back.
	fn tick(&mut self, cx: &mut Context<Self>) {
		let now = Timestamp::now();
		let gate = self.blocks(now);
		if gate.is_none() {
			self.sheet = None;
		}
		let remaining = match (self.following, self.room.modes.followers_only) {
			(Following::Yes(Some(since)), Some(follow_age)) if gate == Some(Gate::Followers) => {
				left(since, follow_age, now)
			}
			_ => None,
		};
		let Some(left) = remaining else {
			self.ticker = Task::ready(());
			return;
		};
		let wait = if self.sheet.is_some() {
			left.min(Duration::from_secs(1))
		} else {
			left
		};
		self.ticker = cx.spawn(async move |this, cx| {
			cx.background_executor().timer(wait).await;
			// The ticker goes with the gate.
			let _ = this.update(cx, |this, cx| {
				this.tick(cx);
				cx.notify();
			});
		});
	}

	fn channel_name(&self) -> &str {
		self.channel_name.as_deref().unwrap_or(&self.channel.login)
	}

	/// What the sheet of `gate` says, and the button that does something about it.
	fn content(&self, gate: Gate, cx: &Context<Self>) -> (&'static str, String, Option<Button>) {
		let channel = self.channel_name();
		match gate {
			Gate::Subscribers => {
				let open_url = self.on_open_url.clone();
				let url = format!("https://www.twitch.tv/subs/{}", self.channel.login);
				let subscribe = open_url.map(|open_url| {
					Button::filled("subscribe", "Subscribe")
						.icon(STAR.svg())
						.on_click(move |_, window, cx| open_url(&url, window, cx))
				});
				let text = format!(
					"Only {channel}'s subscribers can chat right now. Subscribe to join in."
				);
				("Subscribers-Only Chat", text, subscribe)
			}
			Gate::Followers => {
				let follow_age = self.room.modes.followers_only.unwrap_or_default();
				let wait = match self.following {
					Following::Yes(Some(since)) => left(since, follow_age, Timestamp::now()),
					_ => None,
				};
				let text = match wait {
					Some(wait) => format!(
						"You need to be a follower for {} to chat, and you have {} left.",
						duration_text(follow_age),
						clock(wait)
					),
					None if follow_age.is_zero() => {
						format!("You need to be a follower of {channel} to chat.")
					}
					None => format!(
						"You need to be a follower of {channel} for {} to chat.",
						duration_text(follow_age)
					),
				};
				let label = if self.is_following {
					"Following…"
				} else {
					"Follow"
				};
				let follow = (self.following == Following::No).then(|| {
					Button::filled("follow", label)
						.icon(FAVORITE.svg())
						.disabled(self.is_following)
						.on_click(cx.listener(|this, _, _, cx| this.follow(cx)))
				});
				("Followers-Only Chat", text, follow)
			}
		}
	}

	fn sheet(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		let (gate, state) = self.sheet.as_ref()?;
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let (title, text, action) = self.content(*gate, cx);
		let error = self.error.clone().map(|error| {
			div()
				.accessibility(|error| error.live_region(LiveRegion::Polite))
				.type_style(typography.body_medium)
				.text_color(scheme.error)
				.child(error)
		});
		let close = cx.listener(|this: &mut Self, _: &_, _, cx| {
			this.sheet = None;
			cx.notify();
		});
		let sheet = ModalBottomSheet::new(state, close).pane_title(title).child(
			div()
				.test_tag("chat-gate")
				.flex()
				.flex_col()
				.gap(spacing::MD)
				.px(spacing::XXL)
				.pb(spacing::XXL)
				.child(
					div()
						.type_style(typography.title_large)
						.text_color(scheme.on_surface)
						.accessibility(|title| title.role(Role::Heading))
						.child(title),
				)
				.child(
					div()
						.accessibility(|text| text.live_region(LiveRegion::Polite))
						.type_style(typography.body_large)
						.text_color(scheme.on_surface_variant)
						.child(text),
				)
				.children(error)
				.children(action.map(|action| div().pt(spacing::SM).child(action))),
		);
		Some(sheet.into_any_element())
	}
}

/// How long until somebody who followed `since` has followed for `follow_age` at `now`, unless
/// they have.
fn left(since: Timestamp, follow_age: Duration, now: Timestamp) -> Option<Duration> {
	let followed = Duration::try_from(now.duration_since(since)).unwrap_or_default();
	follow_age
		.checked_sub(followed)
		.filter(|left| !left.is_zero())
}

/// Tells `duration` as a clock does, as in `4:05` or `1:02:03`, rounded up to the second.
fn clock(duration: Duration) -> String {
	let seconds = duration.as_secs() + u64::from(duration.subsec_nanos() > 0);
	let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
	if hours > 0 {
		format!("{hours}:{minutes:02}:{seconds:02}")
	} else {
		format!("{minutes}:{seconds:02}")
	}
}

impl Render for ChatGate {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		div().children(self.sheet(window, cx))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_wait_for_followers_is_told_on_a_clock() {
		let since = Timestamp::from_second(1_000).unwrap();
		let at = |second| Timestamp::from_second(second).unwrap();
		let ten_minutes = Duration::from_mins(10);
		assert_eq!(
			left(since, ten_minutes, at(1_000 + 355)).map(clock),
			Some("4:05".to_owned())
		);
		assert_eq!(left(since, ten_minutes, at(1_600)), None);
		assert_eq!(left(since, Duration::ZERO, at(1_000)), None);
		assert_eq!(clock(Duration::from_secs(3_723)), "1:02:03");
		assert_eq!(clock(Duration::from_millis(1_200)), "0:02");
	}
}
