use std::fmt::{self, Debug, Formatter};
use std::time::Duration;

use gpui::{Context, SharedString, Task};

use super::operations::VideoDetails;
use crate::api::{ApiError, Game, TwitchClient, User, UserKeys, Users, Video};
use crate::player::{Program, ProgramSource};
use crate::ui::StreamChannel;

/// How long what Twitch said of a stream is shown before it is asked again.
const STREAM_PERIOD: Duration = Duration::from_secs(30);

/// What the user chose to watch, as far as the screen that they chose it on knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Show {
	Live(StreamChannel),
	Video {
		id: SharedString,
		/// The channel, with the title and the category of the video in the place of a stream's.
		/// Is `None` until Twitch has told whose video it is.
		channel: Option<StreamChannel>,
	},
}

impl Show {
	/// `video` of the channel of `user`.
	#[must_use]
	pub fn video(user: &User, video: &Video) -> Self {
		Self::Video {
			id: SharedString::from(&video.id),
			channel: Some(video_channel(
				user,
				video.title.as_deref(),
				video.game.as_ref(),
			)),
		}
	}

	/// The video with this ID, of which nothing else is known.
	#[must_use]
	pub fn linked_video(id: impl Into<SharedString>) -> Self {
		Self::Video {
			id: id.into(),
			channel: None,
		}
	}

	#[must_use]
	pub const fn channel(&self) -> Option<&StreamChannel> {
		match self {
			Self::Live(channel) => Some(channel),
			Self::Video { channel, .. } => channel.as_ref(),
		}
	}

	#[must_use]
	pub const fn is_live(&self) -> bool {
		matches!(self, Self::Live(_))
	}

	pub(super) fn title(&self) -> SharedString {
		let title = self.channel().map(|channel| &channel.title);
		match (title.filter(|title| !title.is_empty()), self) {
			(Some(title), _) => title.clone(),
			(None, Self::Live(channel)) => channel.name().clone(),
			(None, Self::Video { id, .. }) => format!("Video {id}").into(),
		}
	}

	/// What the player plays for it, a video from `start`.
	pub(super) fn program(&self, start: Duration) -> Program {
		Program {
			source: match self {
				Self::Live(channel) => ProgramSource::Live {
					login: channel.login.to_string(),
				},
				Self::Video { id, .. } => ProgramSource::Video {
					id: id.to_string(),
					start,
				},
			},
			title: self.title(),
			channel: self
				.channel()
				.map_or_default(|channel| channel.name().clone()),
			artwork: self
				.channel()
				.and_then(|channel| channel.avatar_url.clone()),
		}
	}

	/// Whether it is the same stream or video as `other`, whatever is known of them.
	pub(super) fn is_same(&self, other: &Self) -> bool {
		match (self, other) {
			(Self::Live(one), Self::Live(other)) => one.login == other.login,
			(Self::Video { id, .. }, Self::Video { id: other, .. }) => id == other,
			_ => false,
		}
	}
}

fn video_channel(user: &User, title: Option<&str>, game: Option<&Game>) -> StreamChannel {
	let text = |text: Option<&str>| text.map_or_default(SharedString::new);
	StreamChannel {
		title: text(title),
		category_id: text(game.map(|game| game.id.as_str())),
		category: text(game.map(|game| game.name.as_str())),
		..StreamChannel::from(user)
	}
}

/// Keeps what is known of the [`Show`] that the user watches up to date.
pub(super) struct Watching {
	show: Show,
	_updates: Task<()>,
}

impl Debug for Watching {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("Watching")
			.field("show", &self.show)
			.finish_non_exhaustive()
	}
}

impl Watching {
	pub fn new(show: Show, client: TwitchClient, cx: &Context<Self>) -> Self {
		let updates = match &show {
			Show::Live(channel) => follow_stream(client, channel.login.to_string(), cx),
			Show::Video { id, channel: None } => load_video(client, id.to_string(), cx),
			Show::Video { .. } => Task::ready(()),
		};
		Self {
			show,
			_updates: updates,
		}
	}

	pub const fn show(&self) -> &Show {
		&self.show
	}
}

fn follow_stream(client: TwitchClient, login: String, cx: &Context<Watching>) -> Task<()> {
	cx.spawn(async move |this, cx| {
		loop {
			let asked = Users(UserKeys::Logins(vec![login.clone()]));
			let channel = client.send(asked).await;
			let stream = match channel {
				Ok(channels) => channels.into_iter().find_map(|channel| channel.stream),
				Err(error) => {
					log::debug!("updating the stream's details failed: {error}");
					None
				}
			};
			let updated = this.update(cx, |this, cx| {
				if let Some(stream) = stream {
					this.show = Show::Live(StreamChannel::from(&stream));
					cx.notify();
				}
			});
			if updated.is_err() {
				return;
			}
			cx.background_executor().timer(STREAM_PERIOD).await;
		}
	})
}

fn load_video(client: TwitchClient, id: String, cx: &Context<Watching>) -> Task<()> {
	cx.spawn(async move |this, cx| {
		let mut wait = Duration::from_secs(1);
		let video = loop {
			let asked = VideoDetails {
				video_id: id.clone(),
			};
			match client.cached(asked).await {
				Ok(video) => break video,
				Err(error) if error.is_transient() => {
					cx.background_executor().timer(wait).await;
					wait = (wait * 2).min(STREAM_PERIOD);
				}
				Err(ApiError::NotFound(_)) => return,
				Err(error) => return log::warn!("loading a video's details failed: {error}"),
			}
		};
		// The task ends with what it updates.
		let _ = this.update(cx, |this, cx| {
			let owner = video.owner.as_ref();
			this.show = Show::Video {
				id: id.into(),
				channel: owner
					.map(|owner| video_channel(owner, video.title.as_deref(), video.game.as_ref())),
			};
			cx.notify();
		});
	})
}
