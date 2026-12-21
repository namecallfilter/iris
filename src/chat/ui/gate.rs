//! Whether the signed-in user may write in a room that only followers or subscribers can, or whose
//! rules they have yet to accept, and the sheets that tell them why not and what to do about it.

use std::time::Duration;

use gpui::android::{AccessibleElement, LiveRegion, Role};
use gpui::components::{Button, ModalBottomSheet, SheetState, Theme, TypeStyleExt};
use gpui::material_symbols::{FAVORITE, STAR};
use gpui::prelude::*;
use gpui::{AnyElement, App, Entity, ReadGlobal, SharedString, Subscription, Task, Window, div};
use jiff::Timestamp;

use super::super::ChatStatus;
use super::super::account::Channel;
use super::super::live::AccountStatus;
use super::composer::Room;
use super::handlers::TextHandler;
use super::notice_text::duration_text;
use super::rules_sheet::rules_sheet;
use crate::api::{ApiError, ChatAccess, ChatRoom, FollowUser, TwitchClient};
use crate::settings::PreferencesStore;
use crate::ui::{color_scheme, spacing};

/// What keeps the user from writing: a room mode, or the rules of the chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
	Followers,
	Subscribers,
	Rules,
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
	/// The signed-in user, by whose ID their acceptance of the rules is kept.
	viewer_id: Option<String>,
	/// Keeps the rules that the user accepted.
	preferences: Entity<PreferencesStore>,
	_preferences: Subscription,
	/// What Twitch calls the channel, once it has said.
	channel_name: Option<String>,
	following: Following,
	/// The rules of the chat, once Twitch has said.
	rules: Vec<String>,
	is_following: bool,
	error: Option<SharedString>,
	sheet: Option<(Gate, Entity<SheetState>)>,
	on_open_url: Option<TextHandler>,
	request: Task<()>,
	/// Tells the time until the user has followed long enough.
	ticker: Task<()>,
}

impl ChatGate {
	/// The gate of the chat of `channel`, as `viewer_id` writes there, which keeps whose rules they
	/// accepted in `preferences`.
	pub fn new(
		client: TwitchClient, channel: Channel, room: Room, viewer_id: Option<String>,
		preferences: Entity<PreferencesStore>, cx: &mut Context<Self>,
	) -> Self {
		let mut gate = Self {
			client,
			channel,
			room,
			viewer_id,
			_preferences: cx.observe(&preferences, |_, _, cx| cx.notify()),
			preferences,
			channel_name: None,
			following: Following::Unknown,
			rules: Vec::new(),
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
		if self.is_writing() && self.following == Following::Unknown {
			self.load(cx);
		}
		self.tick(cx);
	}

	/// What keeps the user from writing at `now`, if anything does. A user whose standing or the
	/// rules are not known yet may try.
	pub fn blocks(&self, now: Timestamp, cx: &App) -> Option<Gate> {
		if !self.is_writing() {
			return None;
		}
		let Room {
			modes, standing, ..
		} = self.room;
		if !standing.is_exempt {
			if modes.is_subscribers_only && !standing.is_subscriber {
				return Some(Gate::Subscribers);
			}
			if let Some(follow_age) = modes.followers_only
				&& self.waits_to_follow(follow_age, now)
			{
				return Some(Gate::Followers);
			}
		}
		let has_rules = !self.rules.is_empty() && !self.has_accepted_rules(cx);
		has_rules.then_some(Gate::Rules)
	}

	/// Shows why `gate` keeps the user from writing.
	pub fn open(&mut self, gate: Gate, cx: &mut Context<Self>) {
		let sheet = cx.new(|cx| SheetState::new(cx).skip_partially_expanded());
		self.sheet = Some((gate, sheet));
		self.error = None;
		self.tick(cx);
		cx.notify();
	}

	/// The rules of the chat, as far as Twitch has said.
	pub fn rules(&self) -> &[String] {
		&self.rules
	}

	/// Whether the user is in the chat to write.
	fn is_writing(&self) -> bool {
		self.room.status == ChatStatus::Connected && self.room.account == AccountStatus::SignedIn
	}

	/// Whether the user has yet to follow the channel for `follow_age` at `now`, as far as Twitch
	/// has said.
	fn waits_to_follow(&self, follow_age: Duration, now: Timestamp) -> bool {
		match self.following {
			Following::Unknown | Following::Loading => false,
			Following::No => true,
			Following::Yes(since) => {
				since.is_some_and(|since| left(since, follow_age, now).is_some())
			}
		}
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
				rules,
				own,
				..
			}) => {
				self.channel_name = Some(channel_name);
				self.rules = rules;
				own.map_or(Following::Unknown, |own| {
					own.follower
						.map_or(Following::No, |follow| Following::Yes(follow.followed_at))
				})
			}
			Err(error) => {
				log::warn!("loading what the user is in the chat failed: {error}");
				Following::Unknown
			}
		};
		self.tick(cx);
		cx.notify();
	}

	fn has_accepted_rules(&self, cx: &App) -> bool {
		let accepted = &self.preferences.read(cx).preferences().accepted_chat_rules;
		let viewer_id = self.viewer_id.as_deref();
		viewer_id.is_some_and(|viewer_id| accepted.contains(viewer_id, &self.channel.id))
	}

	fn accept_rules(&mut self, cx: &mut Context<Self>) {
		self.sheet = None;
		if let Some(viewer_id) = &self.viewer_id {
			let channel_id = &self.channel.id;
			self.preferences.update(cx, |store, cx| {
				store.update(
					|preferences| {
						preferences
							.accepted_chat_rules
							.insert(viewer_id, channel_id);
					},
					cx,
				);
			});
		}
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
	/// the wait, and closes the sheet of a room mode once that no longer holds them back. The rules
	/// stay until the user is done reading them.
	fn tick(&mut self, cx: &mut Context<Self>) {
		let now = Timestamp::now();
		let gate = self.blocks(now, cx);
		let shown = self.sheet.as_ref().map(|(shown, _)| *shown);
		if shown.is_some_and(|shown| shown != Gate::Rules && gate != Some(shown)) {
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

	/// What the sheet of a room for subscribers says, and the button that subscribes.
	fn subscribers_content(&self) -> (&'static str, String, Option<Button>) {
		let channel = self.channel_name();
		let open_url = self.on_open_url.clone();
		let url = format!("https://www.twitch.tv/subs/{}", self.channel.login);
		let subscribe = open_url.map(|open_url| {
			Button::filled("subscribe", "Subscribe")
				.icon(STAR.svg())
				.on_click(move |_, window, cx| open_url(&url, window, cx))
		});
		let text =
			format!("Only {channel}'s subscribers can chat right now. Subscribe to join in.");
		("Subscribers-Only Chat", text, subscribe)
	}

	/// What the sheet of a room for followers says, and the button that follows.
	fn followers_content(&self, cx: &Context<Self>) -> (&'static str, String, Option<Button>) {
		let channel = self.channel_name();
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

	fn sheet(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
		let (gate, state) = self.sheet.as_ref()?;
		let close = cx.listener(|this: &mut Self, (): &(), _, cx| {
			this.sheet = None;
			cx.notify();
		});
		let close = move |window: &mut Window, cx: &mut App| close(&(), window, cx);
		let (title, text, action) = match gate {
			Gate::Rules => {
				let accept = cx.listener(|this: &mut Self, (): &(), _, cx| this.accept_rules(cx));
				let accept = move |window: &mut Window, cx: &mut App| accept(&(), window, cx);
				let sheet = rules_sheet(state, &self.rules, accept, close, window, cx);
				return Some(sheet.into_any_element());
			}
			Gate::Subscribers => self.subscribers_content(),
			Gate::Followers => self.followers_content(cx),
		};
		let scheme = color_scheme(window, cx);
		let typography = &Theme::global(cx).typography;
		let error = self.error.clone().map(|error| {
			div()
				.accessibility(|error| error.live_region(LiveRegion::Polite))
				.type_style(typography.body_medium)
				.text_color(scheme.error)
				.child(error)
		});
		let sheet = ModalBottomSheet::new(state, move |_, window, cx| close(window, cx))
			.pane_title(title)
			.child(
				div()
					.id("chat-gate")
					.test_tag("chat-gate")
					.flex()
					.flex_col()
					.min_h_0()
					.overflow_y_scroll()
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
