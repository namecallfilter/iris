use std::ops::RangeInclusive;
use std::sync::Mutex;

use futures_util::future::{pending, ready};
use tokio::time::sleep;

use super::super::mock_twitch::message;
use super::*;

type Page = Result<VodCommentPage, FetchError>;

/// A video with a comment every second, on pages of ten that overlap by one.
#[derive(Default)]
struct FakeVideo {
	seconds: u64,
	requests: Mutex<Vec<VodPageStart>>,
	/// What the next requests get instead of their page, last one first.
	failures: Mutex<Vec<BoxFuture<'static, Page>>>,
}

const PAGE: u64 = 10;

impl VodChatSource for FakeVideo {
	fn comment_page(&self, video_id: &str, start: VodPageStart) -> BoxFuture<'static, Page> {
		assert_eq!(video_id, "video");
		self.requests.lock().unwrap().push(start.clone());
		if let Some(failure) = self.failures.lock().unwrap().pop() {
			return failure;
		}
		let start = match start {
			// Twitch's pages begin before the position that was asked for.
			VodPageStart::Offset(offset) => offset.as_secs().saturating_sub(2),
			VodPageStart::Cursor(cursor) => cursor.parse().unwrap(),
		};
		let end = (start + PAGE).min(self.seconds);
		let comments = (start..end).map(comment).collect();
		let next_cursor = (end < self.seconds).then(|| (end - 1).to_string());
		let page = VodCommentPage {
			comments,
			next_cursor,
		};
		async {
			sleep(Duration::from_millis(100)).await;
			Ok(page)
		}
		.boxed()
	}
}

fn comment(second: u64) -> VodComment {
	VodComment {
		offset: Duration::from_secs(second),
		message: message(&second.to_string(), 0),
	}
}

impl FakeVideo {
	fn lasting(seconds: u64) -> Arc<Self> {
		Arc::new(Self {
			seconds,
			..Self::default()
		})
	}

	fn answer_first(&self, answer: BoxFuture<'static, Page>) {
		self.failures.lock().unwrap().push(answer);
	}

	fn requests(&self) -> Vec<VodPageStart> {
		self.requests.lock().unwrap().clone()
	}
}

fn offset(second: u64) -> VodPageStart {
	VodPageStart::Offset(Duration::from_secs(second))
}

fn cursor(second: u64) -> VodPageStart {
	VodPageStart::Cursor(second.to_string())
}

/// Starts a chat that runs along with the test.
fn start(second: u64, video: &Arc<FakeVideo>) -> VodChat {
	let source = Arc::clone(video) as Arc<dyn VodChatSource>;
	let position = Duration::from_secs(second);
	let (chat, work) = VodChat::prepare("video".to_owned(), position, source);
	tokio::spawn(work);
	chat
}

/// Moves the video to `second`, and returns the comments that show once everything is loaded.
async fn at(chat: &VodChat, second: u64) -> Vec<u64> {
	chat.set_position(Duration::from_secs(second));
	sleep(Duration::from_secs(1)).await;
	shown(chat)
}

fn shown(chat: &VodChat) -> Vec<u64> {
	let state = chat.state();
	let state = state.borrow();
	let seconds = state
		.history
		.iter()
		.map(|message| message.id.parse().unwrap());
	seconds.collect()
}

fn status(chat: &VodChat) -> ChatStatus {
	chat.state().borrow().status
}

fn range(range: RangeInclusive<u64>) -> Vec<u64> {
	range.collect()
}

#[tokio::test(start_paused = true)]
async fn comments_appear_at_their_position_once() {
	let video = FakeVideo::lasting(25);
	let chat = start(0, &video);
	assert_eq!(status(&chat), ChatStatus::Connecting);
	for second in 0..30 {
		assert_eq!(
			at(&chat, second).await,
			range(0..=second.min(24)),
			"at {second}"
		);
	}
	assert_eq!(status(&chat), ChatStatus::Connected);
	assert_eq!(video.requests(), [offset(0), cursor(9), cursor(18)]);
}

#[tokio::test(start_paused = true)]
async fn pages_are_loaded_only_when_they_are_needed() {
	let video = FakeVideo::lasting(1000);
	let chat = start(0, &video);
	at(&chat, 0).await;
	at(&chat, 6).await;
	assert_eq!(video.requests(), [offset(0)]);
	at(&chat, 7).await;
	assert_eq!(video.requests(), [offset(0), cursor(9)]);
}

#[tokio::test(start_paused = true)]
async fn seeking_starts_anew_in_both_directions() {
	let video = FakeVideo::lasting(1000);
	let chat = start(5, &video);
	assert_eq!(at(&chat, 5).await, range(3..=5));
	assert_eq!(at(&chat, 8).await, range(3..=8));
	assert_eq!(at(&chat, 500).await, range(498..=500));
	assert_eq!(at(&chat, 510).await, range(498..=510));
	assert_eq!(at(&chat, 100).await, range(98..=100));
	assert_eq!(at(&chat, 99).await, range(97..=99));
	assert_eq!(status(&chat), ChatStatus::Connected);
}

#[tokio::test(start_paused = true)]
async fn seeking_cancels_the_page_that_is_loading() {
	let video = FakeVideo::lasting(1000);
	let is_loading = Arc::new(());
	let held = Arc::clone(&is_loading);
	let late_page = async move {
		sleep(Duration::from_millis(500)).await;
		drop(held);
		Ok(VodCommentPage {
			comments: vec![comment(1)],
			next_cursor: None,
		})
	};
	video.answer_first(late_page.boxed());
	let chat = start(0, &video);
	sleep(Duration::from_millis(100)).await;
	assert_eq!(Arc::strong_count(&is_loading), 2);
	assert_eq!(at(&chat, 500).await, range(498..=500));
	assert_eq!(Arc::strong_count(&is_loading), 1);
	assert_eq!(video.requests(), [offset(0), offset(500)]);
}

#[tokio::test(start_paused = true)]
async fn failed_and_hung_pages_are_tried_again() {
	let video = FakeVideo::lasting(1000);
	video.answer_first(pending().boxed());
	video.answer_first(ready(Err(FetchError::Transient)).boxed());
	let chat = start(0, &video);
	sleep(Duration::from_millis(500)).await;
	assert_eq!(status(&chat), ChatStatus::Reconnecting);
	assert_eq!(video.requests().len(), 1);
	// One second until the second attempt, its limit, and two until the third one.
	sleep(Duration::from_secs(1) + PAGE_LIMIT).await;
	assert_eq!(video.requests().len(), 2);
	sleep(Duration::from_secs(3)).await;
	assert_eq!(status(&chat), ChatStatus::Connected);
	assert_eq!(video.requests(), [offset(0), offset(0), offset(0)]);
}

#[tokio::test(start_paused = true)]
async fn a_missing_chat_is_asked_for_again_only_after_seeking() {
	let video = FakeVideo::lasting(1000);
	video.answer_first(ready(Err(FetchError::Permanent)).boxed());
	let chat = start(0, &video);
	assert_eq!(at(&chat, 5).await.len(), 0);
	assert_eq!(status(&chat), ChatStatus::Unavailable);
	assert_eq!(video.requests().len(), 1);
	assert_eq!(at(&chat, 2).await, range(0..=2));
	assert_eq!(status(&chat), ChatStatus::Connected);
}

#[tokio::test(start_paused = true)]
async fn cursors_that_do_not_advance_end_the_chat() {
	let video = FakeVideo::lasting(0);
	for _ in 0..3 {
		let page = VodCommentPage {
			comments: Vec::new(),
			next_cursor: Some("same".to_owned()),
		};
		video.answer_first(ready(Ok(page)).boxed());
	}
	let _chat = start(0, &video);
	sleep(Duration::from_secs(1)).await;
	let same = VodPageStart::Cursor("same".to_owned());
	assert_eq!(video.requests(), [offset(0), same]);
}

#[tokio::test(start_paused = true)]
async fn the_shown_comments_are_bounded() {
	let video = FakeVideo::lasting(1000);
	let chat = start(0, &video);
	for second in (0..400).step_by(5) {
		at(&chat, second).await;
	}
	assert_eq!(shown(&chat), range(96..=395));
}

#[tokio::test(start_paused = true)]
async fn dropping_the_chat_cancels_what_it_loads() {
	let video = FakeVideo::lasting(1000);
	video.answer_first(pending().boxed());
	let chat = start(0, &video);
	let mut state = chat.state();
	sleep(Duration::from_secs(1)).await;
	assert_eq!(Arc::strong_count(&video), 2);
	drop(chat);
	while state.changed().await.is_ok() {}
	assert_eq!(Arc::strong_count(&video), 1);
}
