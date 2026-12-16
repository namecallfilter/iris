//! The chat that was recorded along with a video.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::fmt::{self, Debug, Formatter};
use std::io;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, OptionFuture};
use tokio::select;
use tokio::sync::watch;
use tokio::sync::watch::error::RecvError;
use tokio::time::{Instant, sleep_until, timeout};

use super::ChatStatus;
use super::backoff::Backoff;
use super::history::ChatHistory;
use super::source::{FetchError, VodChatSource, VodComment, VodCommentPage, VodPageStart};
use super::worker::{self, StopOnDrop};

const HISTORY_LIMIT: usize = 300;
const PAGE_LIMIT: Duration = Duration::from_secs(15);
/// How long before the loaded comments run out the next page is loaded.
const PRELOAD: Duration = Duration::from_secs(2);
/// The longest step forward that is still playback rather than a seek.
const MAX_STEP: Duration = Duration::from_secs(10);

/// What there is to show of a recorded chat at the position of the video.
#[derive(Debug, Clone)]
pub struct VodChatState {
	pub status: ChatStatus,
	/// What was written up to the position. It starts anew when the viewer seeks.
	pub history: ChatHistory,
}

/// The recorded chat of a video, which follows the playback.
///
/// Dropping it cancels what it loads.
#[must_use = "dropping the chat stops it"]
pub struct VodChat {
	state: watch::Receiver<VodChatState>,
	position: watch::Sender<Duration>,
	_worker: StopOnDrop,
}

impl Debug for VodChat {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("VodChat").finish_non_exhaustive()
	}
}

impl VodChat {
	/// Starts at `position` of the video.
	///
	/// # Errors
	///
	/// Returns an error if the system can't start a thread.
	pub fn start(
		video_id: String, position: Duration, source: Arc<dyn VodChatSource>,
	) -> io::Result<Self> {
		let (chat, work) = Self::prepare(video_id, position, source);
		worker::spawn("vod-chat", work)?;
		Ok(chat)
	}

	/// Returns a chat that is up to date for as long as the returned future is polled.
	fn prepare(
		video_id: String, position: Duration, source: Arc<dyn VodChatSource>,
	) -> (Self, impl Future<Output = ()> + Send + 'static) {
		let (position, positions) = watch::channel(position);
		let (state_sender, state) = watch::channel(VodChatState {
			status: ChatStatus::default(),
			history: ChatHistory::new(HISTORY_LIMIT),
		});
		let (worker, work) = worker::stoppable(async move {
			let replay = Replay::new(&video_id, &*source, positions, &state_sender);
			// It ends when `position` is dropped along with the chat.
			let Err(_) = replay.run().await;
		});
		let chat = Self {
			state,
			position,
			_worker: worker,
		};
		(chat, work)
	}

	/// Returns the state as it changes. The chat waits while the state is borrowed, so that should
	/// be brief.
	#[must_use]
	pub fn state(&self) -> watch::Receiver<VodChatState> {
		self.state.clone()
	}

	/// Tells where the video is now, which has to happen often while it plays. A position before
	/// the last one, or far after it, is taken for a seek.
	pub fn set_position(&self, position: Duration) {
		self.position.send_replace(position);
	}
}

type Loading = BoxFuture<'static, Result<VodCommentPage, FetchError>>;

struct Replay<'a> {
	video_id: &'a str,
	source: &'a dyn VodChatSource,
	positions: watch::Receiver<Duration>,
	state: &'a watch::Sender<VodChatState>,
	position: Duration,
	/// The loaded comments after the position.
	upcoming: VecDeque<VodComment>,
	/// Is `None` after the last page.
	next_page: Option<VodPageStart>,
	loading: Option<Loading>,
	retry_at: Option<Instant>,
	backoff: Backoff,
}

impl<'a> Replay<'a> {
	fn new(
		video_id: &'a str, source: &'a dyn VodChatSource, mut positions: watch::Receiver<Duration>,
		state: &'a watch::Sender<VodChatState>,
	) -> Self {
		let position = *positions.borrow_and_update();
		Self {
			video_id,
			source,
			positions,
			state,
			position,
			upcoming: VecDeque::new(),
			next_page: Some(VodPageStart::Offset(position)),
			loading: None,
			retry_at: None,
			backoff: Backoff::default(),
		}
	}

	async fn run(mut self) -> Result<Infallible, RecvError> {
		loop {
			self.show_due_comments();
			self.load_if_needed();
			select! {
				changed = self.positions.changed() => {
					changed?;
					let position = *self.positions.borrow_and_update();
					self.move_to(position);
				}
				Some(page) = OptionFuture::from(self.loading.as_mut()) => {
					self.loading = None;
					self.loaded(page);
				}
				Some(()) = OptionFuture::from(self.retry_at.map(sleep_until)) => {
					self.retry_at = None;
				}
			}
		}
	}

	fn show_due_comments(&mut self) {
		let Self {
			upcoming, position, ..
		} = self;
		self.state.send_if_modified(|state| {
			let mut is_changed = false;
			while let Some(comment) = upcoming.pop_front_if(|comment| comment.offset <= *position) {
				is_changed |= state.history.push(comment.message);
			}
			is_changed
		});
	}

	fn load_if_needed(&mut self) {
		let is_waiting = self.loading.is_some() || self.retry_at.is_some();
		let is_stocked = self
			.upcoming
			.back()
			.is_some_and(|last| last.offset > self.position + PRELOAD);
		if is_waiting || is_stocked {
			return;
		}
		if let Some(start) = self.next_page.clone() {
			let loading = self.source.comment_page(self.video_id, start);
			let loading = timeout(PAGE_LIMIT, loading)
				.map(|loaded| loaded.unwrap_or(Err(FetchError::Transient)));
			self.loading = Some(loading.boxed());
		}
	}

	fn loaded(&mut self, page: Result<VodCommentPage, FetchError>) {
		let status = match page {
			Ok(mut page) => {
				self.backoff.reset();
				page.comments.sort_by_key(|comment| comment.offset);
				self.upcoming.extend(page.comments);
				// A cursor that leads to its own page would never end.
				let next_page = page.next_cursor.map(VodPageStart::Cursor);
				self.next_page = next_page.filter(|next| self.next_page.as_ref() != Some(next));
				ChatStatus::Connected
			}
			Err(FetchError::Transient) => {
				self.retry_at = Some(Instant::now() + self.backoff.next_delay());
				ChatStatus::Reconnecting
			}
			Err(FetchError::Permanent) => {
				self.next_page = None;
				ChatStatus::Unavailable
			}
		};
		self.set_status(status);
	}

	fn move_to(&mut self, position: Duration) {
		let is_seek = position < self.position || position > self.position + MAX_STEP;
		self.position = position;
		if !is_seek {
			return;
		}
		self.upcoming.clear();
		self.next_page = Some(VodPageStart::Offset(position));
		self.loading = None;
		self.retry_at = None;
		self.backoff.reset();
		self.state.send_modify(|state| {
			state.status = ChatStatus::Connecting;
			state.history = ChatHistory::new(HISTORY_LIMIT);
		});
	}

	fn set_status(&self, status: ChatStatus) {
		self.state.send_if_modified(|state| {
			let is_new = state.status != status;
			state.status = status;
			is_new
		});
	}
}

#[cfg(test)]
mod tests;
