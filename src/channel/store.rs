//! What the page of a channel knows, and the requests that it makes for it.

use std::collections::HashSet;
use std::time::{Duration, SystemTime};

use gpui::{Context, EventEmitter, SharedString, Task};
use tokio::sync::oneshot;

use crate::api::{
	ApiError, Channel, ChannelDetails, ChannelSubscription, ChatAccess, ChatRoom, FollowUser,
	TwitchClient, UnfollowUser, User, Video, VideoStatus,
};
use crate::ui::LoadState;

/// What the user of the app is to a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viewer {
	Loading,
	SignedOut,
	/// The user is signed in as the channel, which is not for them to follow.
	Owner,
	SignedIn {
		follows: bool,
		is_subscribed: bool,
	},
	/// The user is signed in, but what they are to the channel did not load.
	Unknown,
}

/// Why something that the user asked for did not happen, while the page stays as it is.
#[derive(Debug)]
pub struct Problem(pub SharedString);

/// The past broadcast that the channel's stream is still recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
	pub video_id: String,
	/// When it started by the phone's clock, which its length grows from.
	pub since: SystemTime,
}

/// One channel. Dropping it aborts the requests for what it would show.
pub struct ChannelStore {
	twitch: TwitchClient,
	login: String,
	/// Whether the user is signed in as the channel.
	is_own: bool,
	channel: Option<Channel>,
	recording: Option<Recording>,
	channel_state: LoadState,
	more_videos_state: LoadState,
	/// What the pages after the first were asked for with, so that none is loaded twice.
	used_cursors: HashSet<String>,
	viewer: Viewer,
	is_changing_follow: bool,
	channel_request: Option<Task<()>>,
	videos_request: Option<Task<()>>,
	viewer_request: Option<Task<()>>,
}

impl EventEmitter<Problem> for ChannelStore {}

impl ChannelStore {
	/// Starts to load the channel whose login is `login`, and what `account`, who the user is signed
	/// in as, or nobody, is to it.
	pub fn new(
		twitch: TwitchClient, login: String, account: Option<&User>, cx: &mut Context<Self>,
	) -> Self {
		let mut this = Self {
			twitch,
			is_own: is_owner(account, &login),
			login,
			channel: None,
			recording: None,
			channel_state: LoadState::Loading,
			more_videos_state: LoadState::Loaded,
			used_cursors: HashSet::new(),
			viewer: Viewer::Loading,
			is_changing_follow: false,
			channel_request: None,
			videos_request: None,
			viewer_request: None,
		};
		drop(this.load(cx));
		this.load_viewer(cx);
		this
	}

	/// The channel with the videos of every page that is loaded, once the first one is.
	pub fn channel(&self) -> Option<&Channel> {
		self.channel.as_ref()
	}

	/// The video that the channel's stream was recording when the channel last loaded.
	pub fn recording(&self) -> Option<&Recording> {
		self.recording.as_ref()
	}

	pub fn videos(&self) -> &[Video] {
		self.channel
			.as_ref()
			.map_or(&[], |channel| &channel.videos.items)
	}

	/// How the last load of the list of videos went: of the channel with the first page if there
	/// is no channel yet, and otherwise of a later page.
	pub fn videos_state(&self) -> &LoadState {
		if self.channel.is_some() {
			&self.more_videos_state
		} else {
			&self.channel_state
		}
	}

	pub fn viewer(&self) -> Viewer {
		self.viewer
	}

	/// Whether Twitch has yet to confirm that the user follows the channel or no longer does.
	pub fn is_changing_follow(&self) -> bool {
		self.is_changing_follow
	}

	/// Loads the channel and the first page of its videos in place of what is loaded, which stays
	/// if that fails. The future ends once this load does or another one takes its place.
	pub fn load(&mut self, cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
		let twitch = self.twitch.clone();
		let first_page = ChannelDetails {
			login: self.login.clone(),
			videos_cursor: None,
		};
		let (running, ended) = oneshot::channel::<()>();
		self.channel_state = LoadState::Loading;
		self.more_videos_state = LoadState::Loaded;
		self.videos_request = None;
		self.channel_request = Some(cx.spawn(async move |this, cx| {
			let result = twitch.send(first_page).await;
			// Nothing is left to show the channel once the store is gone.
			let _ = this.update(cx, |this, cx| this.channel_loaded(result, cx));
			drop(running);
		}));
		cx.notify();
		async move {
			// Nothing is ever sent: the sender goes with the request, however that ends.
			let _ = ended.await;
		}
	}

	fn channel_loaded(&mut self, result: Result<Channel, ApiError>, cx: &mut Context<Self>) {
		self.channel_state = match result {
			Ok(channel) => {
				self.recording = recording(&channel, SystemTime::now());
				self.channel = Some(channel);
				self.used_cursors.clear();
				LoadState::Loaded
			}
			Err(error) => {
				let message = match error {
					ApiError::NotFound(_) => format!("There is no channel {}.", self.login).into(),
					error => failure("Could not load the channel.", &error),
				};
				if self.channel.is_some() {
					cx.emit(Problem(message.clone()));
				}
				LoadState::Failed(message)
			}
		};
		cx.notify();
	}

	/// Loads the page after the last one, if there is one and nothing else loads the list.
	pub fn load_more_videos(&mut self, cx: &mut Context<Self>) {
		let is_loading = [&self.channel_state, &self.more_videos_state]
			.into_iter()
			.any(|state| *state == LoadState::Loading);
		let cursor = self
			.channel
			.as_ref()
			.and_then(|channel| channel.videos.next_cursor.clone());
		let Some(cursor) = cursor.filter(|_| !is_loading) else {
			return;
		};
		let twitch = self.twitch.clone();
		let next_page = ChannelDetails {
			login: self.login.clone(),
			videos_cursor: Some(cursor.clone()),
		};
		self.more_videos_state = LoadState::Loading;
		self.videos_request = Some(cx.spawn(async move |this, cx| {
			let result = twitch.send(next_page).await;
			// Nothing is left to show the videos once the store is gone.
			let _ = this.update(cx, |this, cx| this.more_videos_loaded(cursor, result, cx));
		}));
		cx.notify();
	}

	fn more_videos_loaded(
		&mut self, cursor: String, result: Result<Channel, ApiError>, cx: &mut Context<Self>,
	) {
		let Some(channel) = &mut self.channel else {
			return;
		};
		self.more_videos_state = match result {
			Ok(Channel { videos: page, .. }) => {
				let videos = &mut channel.videos;
				// A broadcast that started since the last page was loaded moves the others down.
				let mut known: HashSet<String> =
					videos.items.iter().map(|video| video.id.clone()).collect();
				let new = page.items.into_iter();
				videos
					.items
					.extend(new.filter(|video| known.insert(video.id.clone())));
				self.used_cursors.insert(cursor);
				videos.next_cursor = page
					.next_cursor
					.filter(|next| !self.used_cursors.contains(next));
				LoadState::Loaded
			}
			Err(error) => LoadState::Failed(failure("Could not load more broadcasts.", &error)),
		};
		cx.notify();
	}

	/// Loads what `account`, who the user has just signed in as, or nobody, is to the channel.
	pub fn set_account(&mut self, account: Option<&User>, cx: &mut Context<Self>) {
		self.is_own = is_owner(account, &self.login);
		self.load_viewer(cx);
	}

	/// Loads what the user is to the channel, unless that is changing. What another user was to it
	/// is forgotten at once.
	pub fn load_viewer(&mut self, cx: &mut Context<Self>) {
		if !self.is_changing_follow {
			self.viewer = Viewer::Loading;
			self.refresh_viewer(cx);
		}
	}

	/// Like [`Self::load_viewer`], for the same user: what they were to the channel stays until
	/// the answer comes.
	pub fn refresh_viewer(&mut self, cx: &mut Context<Self>) {
		if self.is_changing_follow {
			return;
		}
		if self.is_own {
			self.viewer = Viewer::Owner;
			self.viewer_request = None;
			cx.notify();
			return;
		}
		let twitch = self.twitch.clone();
		let subscription = ChannelSubscription {
			login: self.login.clone(),
		};
		let access = ChatAccess {
			login: self.login.clone(),
		};
		self.viewer_request = Some(cx.spawn(async move |this, cx| {
			// The subscription fails at once if the user is signed out, before the other is sent.
			let result = tokio::try_join!(
				biased;
				twitch.send(subscription),
				twitch.send(access),
			);
			// Nothing is left to show it once the store is gone.
			let _ = this.update(cx, |this, cx| this.viewer_loaded(result, cx));
		}));
		cx.notify();
	}

	fn viewer_loaded(
		&mut self, result: Result<(bool, ChatRoom), ApiError>, cx: &mut Context<Self>,
	) {
		self.viewer = match result {
			Ok((is_subscribed, ChatRoom { own: Some(own), .. })) => Viewer::SignedIn {
				follows: own.follower.is_some(),
				is_subscribed,
			},
			Ok((_, ChatRoom { own: None, .. })) => Viewer::Unknown,
			Err(ApiError::SignedOut(_)) => Viewer::SignedOut,
			Err(error) => {
				log::warn!("loading whether the user follows a channel failed: {error}");
				Viewer::Unknown
			}
		};
		cx.notify();
	}

	/// Follows the channel if `follow`, and otherwise stops following it. The store says so at
	/// once, and takes it back if Twitch does not do it.
	///
	/// The request goes on if the store is dropped: the user asked for the change, not to see it.
	pub fn set_follows(&mut self, follow: bool, cx: &mut Context<Self>) {
		let (Some(channel), Viewer::SignedIn { follows, .. }) = (&self.channel, &mut self.viewer)
		else {
			return;
		};
		if self.is_changing_follow || *follows == follow {
			return;
		}
		*follows = follow;
		self.is_changing_follow = true;
		// Its answer may be from before the change.
		self.viewer_request = None;
		let twitch = self.twitch.clone();
		let channel_id = channel.user.id.clone();
		cx.spawn(async move |this, cx| {
			let result = if follow {
				twitch.send(FollowUser { channel_id }).await.map(drop)
			} else {
				twitch.send(UnfollowUser { channel_id }).await
			};
			// Nothing is left to show it once the store is gone.
			let _ = this.update(cx, |this, cx| this.follow_changed(follow, result, cx));
		})
		.detach();
		cx.notify();
	}

	fn follow_changed(
		&mut self, follow: bool, result: Result<(), ApiError>, cx: &mut Context<Self>,
	) {
		self.is_changing_follow = false;
		match result {
			Ok(()) => {}
			Err(ApiError::SignedOut(_) | ApiError::SessionEnded) => {
				self.load_viewer(cx);
			}
			Err(error) => {
				if let Viewer::SignedIn { follows, .. } = &mut self.viewer {
					*follows = !follow;
				}
				let what = if follow {
					"Could not follow the channel."
				} else {
					"Could not unfollow the channel."
				};
				cx.emit(Problem(failure(what, &error)));
			}
		}
		cx.notify();
	}
}

/// The video of `channel` that its stream records, which Twitch said at `now` was as long as it
/// says.
fn recording(channel: &Channel, now: SystemTime) -> Option<Recording> {
	channel.stream.as_ref()?;
	let video =
		(channel.videos.items.iter()).find(|video| video.status == Some(VideoStatus::Recording))?;
	let length = Duration::from_secs(video.length_seconds?);
	Some(Recording {
		video_id: video.id.clone(),
		since: now.checked_sub(length)?,
	})
}

fn is_owner(account: Option<&User>, login: &str) -> bool {
	account.is_some_and(|account| account.login.eq_ignore_ascii_case(login))
}

/// Says `what` failed and, as far as that helps the user, why. The log has the rest of `error`.
fn failure(what: &str, error: &ApiError) -> SharedString {
	log::warn!("{what} {error}");
	let why = match error {
		ApiError::Transport(_) => "Twitch could not be reached.",
		_ => "Twitch answered with an error.",
	};
	format!("{what} {why}").into()
}
