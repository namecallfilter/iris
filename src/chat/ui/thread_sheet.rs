//! The sheet of a thread of replies, which the quote of a reply opens.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::android::{AccessibleElement, GestureElement, LongPressEvent, Role};
use gpui::components::{Button, ModalBottomSheet, SheetState, Theme, TypeStyleExt};
use gpui::material_symbols::{REFRESH, REPLY};
use gpui::prelude::*;
use gpui::{AnyElement, App, Div, Entity, Pixels, ReadGlobal, Rgba, Task, Window, div, px};

use super::super::live::can_be_replied_to;
use super::super::message::ChatMessage;
use super::handlers::Handler;
use super::message_row::MessageLook;
use crate::api::{ApiError, ChatReplies, ReplyThread, TwitchClient};
use crate::ui::{EmptyMessage, ErrorBanner, LoadState, color_scheme, loading_row, spacing};

/// How far a reply is moved in from the message that it answers.
const INDENT: Pixels = px(20.);
/// How many times a reply is moved in at most, so that a deep thread leaves its messages room on a
/// narrow screen.
const MAX_DEPTH: usize = 4;
const RAIL_WIDTH: Pixels = px(2.);
const BRANCH_CORNER: Pixels = px(8.);
/// How much of the window's height the replies take at most. More of them scroll.
const MAX_HEIGHT: f32 = 0.6;

/// Called with a message that the user wants to answer.
pub type ReplyHandler = Rc<dyn Fn(&Arc<ChatMessage>, &mut Window, &mut App)>;

/// A thread of replies, which the user opened from the quote of one of them, and what Twitch says
/// of it.
pub struct Thread {
	client: TwitchClient,
	/// The reply whose quote the user tapped.
	opened: Arc<ChatMessage>,
	/// The ID of the first message of the thread.
	root_id: String,
	state: LoadState,
	/// What Twitch said of the thread at the last load, which stays if another fails. It is empty
	/// if Twitch no longer has the thread.
	fetched: Vec<Arc<ChatMessage>>,
	request: Task<()>,
	sheet: Entity<SheetState>,
}

impl Thread {
	/// The thread that `opened` belongs to, which starts to load.
	pub fn new(opened: Arc<ChatMessage>, client: TwitchClient, cx: &mut Context<Self>) -> Self {
		let reply = opened.reply.as_ref();
		let root_id = reply.map_or_else(|| opened.id.clone(), |reply| reply.thread_id.clone());
		let mut thread = Self {
			client,
			opened,
			root_id,
			state: LoadState::Loading,
			fetched: Vec::new(),
			request: Task::ready(()),
			sheet: cx.new(|cx| SheetState::new(cx).skip_partially_expanded()),
		};
		thread.load(cx);
		thread
	}

	fn load(&mut self, cx: &mut Context<Self>) {
		self.state = LoadState::Loading;
		let client = self.client.clone();
		let message_id = self.root_id.clone();
		self.request = cx.spawn(async move |thread, cx| {
			let loaded = client.send(ChatReplies { message_id }).await;
			// The request goes with the thread.
			let _ = thread.update(cx, |thread, cx| thread.loaded(loaded, cx));
		});
		cx.notify();
	}

	fn loaded(&mut self, loaded: Result<Option<ReplyThread>, ApiError>, cx: &mut Context<Self>) {
		match loaded {
			Ok(thread) => {
				self.state = LoadState::Loaded;
				let messages = thread
					.into_iter()
					.flat_map(|thread| [thread.root].into_iter().chain(thread.replies));
				self.fetched = messages.map(|message| Arc::new(message.into())).collect();
			}
			Err(error) => {
				log::warn!("loading the replies failed: {error}");
				self.state = LoadState::Failed("Couldn't load the replies.".into());
			}
		}
		cx.notify();
	}

	/// The messages of the thread that the chat `shows` and Twitch sent, each once, as the chat
	/// shows it if it does. Twitch's leave out what `is_hidden`, and what the chat doesn't show yet.
	fn messages(
		&self, shown: &[Arc<ChatMessage>], is_hidden: impl Fn(&ChatMessage) -> bool,
	) -> Vec<Arc<ChatMessage>> {
		let latest = shown.last().map(|message| message.sent_at);
		let fetched = self.fetched.iter().filter(|message| {
			!is_hidden(message) && latest.is_none_or(|latest| message.sent_at <= latest)
		});
		let is_in_thread = |message: &&Arc<ChatMessage>| {
			let reply = message.reply.as_ref();
			message.id == self.root_id || reply.is_some_and(|reply| reply.thread_id == self.root_id)
		};
		let shown = shown.iter().filter(is_in_thread);
		let mut messages: Vec<Arc<ChatMessage>> = Vec::new();
		let mut at: HashMap<&str, usize> = HashMap::new();
		for message in fetched.chain([&self.opened]).chain(shown) {
			if let Some(&index) = at.get(message.id.as_str()) {
				messages[index] = Arc::clone(message);
			} else {
				at.insert(&message.id, messages.len());
				messages.push(Arc::clone(message));
			}
		}
		messages.sort_by_key(|message| message.sent_at);
		messages
	}
}

/// The sheet of `thread`, whose messages `look` draws among those that the chat `shown`. The user
/// can answer them, or the first message of the thread, with `on_reply` if there is one.
pub fn thread_sheet(
	thread: &Entity<Thread>, look: &MessageLook<'_>, shown: &[Arc<ChatMessage>],
	on_reply: Option<&ReplyHandler>, on_close: Handler, window: &Window, cx: &App,
) -> ModalBottomSheet {
	let shown_thread = thread.read(cx);
	let is_hidden = |message: &ChatMessage| {
		let blocked = look.blocked;
		blocked.is_some_and(|blocked| blocked.hides(message))
	};
	let messages = shown_thread.messages(shown, is_hidden);
	let tree = tree(&shown_thread.root_id, messages);
	let mut messages = tree.iter().map(|(message, _)| message);
	let root = messages.find(|message| message.id == shown_thread.root_id);
	let answered = root.unwrap_or(&shown_thread.opened);
	let reply = on_reply
		.filter(|_| can_be_replied_to(answered))
		.map(|on_reply| {
			let (on_reply, answered) = (Rc::clone(on_reply), Arc::clone(answered));
			Button::tonal("reply-to-thread", "Reply")
				.icon(REPLY.svg())
				.on_click(move |_, window, cx| on_reply(&answered, window, cx))
		});
	let is_gone = shown_thread.state == LoadState::Loaded && shown_thread.fetched.is_empty();
	let gone = is_gone.then(|| EmptyMessage::new("This thread is no longer available."));
	ModalBottomSheet::new(&shown_thread.sheet, move |_, window, cx| {
		on_close(window, cx);
	})
	.pane_title("Replies")
	.child(
		div()
			.test_tag("thread")
			.flex()
			.flex_col()
			.min_h_0()
			.gap(spacing::SM)
			.pb(spacing::LG)
			.child(header(reply, window, cx))
			.children(status(thread, &shown_thread.state))
			.children(gone)
			.child(
				div()
					.id("replies")
					.flex()
					.flex_col()
					.max_h(window.viewport_size().height * MAX_HEIGHT)
					.overflow_y_scroll()
					.px(spacing::SM)
					.children(rows(&tree, look, on_reply)),
			),
	)
}

/// The title of the sheet, beside the button that answers the thread if there is one.
fn header(reply: Option<Button>, window: &Window, cx: &App) -> Div {
	let scheme = color_scheme(window, cx);
	div()
		.flex()
		.items_center()
		.gap(spacing::MD)
		.px(spacing::XXL)
		.child(
			div()
				.flex_1()
				.min_w_0()
				.type_style(Theme::global(cx).typography.title_large)
				.text_color(scheme.on_surface)
				.accessibility(|title| title.role(Role::Heading))
				.child("Replies"),
		)
		.children(reply)
}

/// What the sheet says while the replies of `thread` load, or once they failed to.
fn status(thread: &Entity<Thread>, state: &LoadState) -> Option<Div> {
	match state {
		LoadState::Loading => Some(loading_row("loading-replies", "Loading replies")),
		LoadState::Failed(message) => {
			let thread = thread.clone();
			let retry = Button::tonal("retry-replies", "Try again")
				.icon(REFRESH.svg())
				.on_click(move |_, _, cx| thread.update(cx, Thread::load));
			let failure = div()
				.flex()
				.flex_col()
				.items_center()
				.gap(spacing::SM)
				.child(ErrorBanner::new(message.clone()))
				.child(retry);
			Some(failure)
		}
		LoadState::Loaded => None,
	}
}

/// The rows of the messages of `tree`, each moved in as deep as it is, which the user can answer
/// with `on_reply` if there is one.
fn rows(
	tree: &[(Arc<ChatMessage>, usize)], look: &MessageLook<'_>, on_reply: Option<&ReplyHandler>,
) -> Vec<Div> {
	let depths: Vec<usize> = tree
		.iter()
		.map(|(_, depth)| (*depth).min(MAX_DEPTH))
		.collect();
	let rails = rails(&depths);
	let rows = tree.iter().zip(depths).zip(rails);
	rows.map(|(((message, _), depth), rails)| {
		let row = look.row(message);
		let row = match on_reply {
			Some(on_reply) if can_be_replied_to(message) => {
				let (on_reply, message) = (Rc::clone(on_reply), Arc::clone(message));
				row.accessibility(|row| row.long_press_label("Reply"))
					.on_long_press(move |_: &LongPressEvent, window, cx| {
						on_reply(&message, window, cx);
					})
					.into_any_element()
			}
			_ => row.into_any_element(),
		};
		let line = look.scheme.outline_variant;
		threaded(row, depth, rails, look.first_line_middle(), line)
	})
	.collect()
}

/// `row` moved in `depth` times, with a branch from the message that it answers and the `rails`
/// that go past it to later replies, in `color`. The branch turns at `branch_y`.
fn threaded(row: AnyElement, depth: usize, rails: u8, branch_y: Pixels, color: Rgba) -> Div {
	let levels = (1..=depth).filter(|level| rails & (1 << level) != 0);
	let rails = levels.map(|level| {
		div()
			.absolute()
			.top_0()
			.bottom_0()
			.left(rail_x(level))
			.w(RAIL_WIDTH)
			.bg(color)
	});
	let branch = (depth > 0).then(|| {
		div()
			.absolute()
			.top_0()
			.left(rail_x(depth))
			.w(INDENT - spacing::XS)
			.h(branch_y)
			.border_l(RAIL_WIDTH)
			.border_b(RAIL_WIDTH)
			.rounded_bl(BRANCH_CORNER)
			.border_color(color)
	});
	div()
		.relative()
		.pl(INDENT * depth_factor(depth))
		.children(rails)
		.children(branch)
		.child(row)
}

/// Where the rail of `level` is: under the start of the text of the messages one less deep.
fn rail_x(level: usize) -> Pixels {
	INDENT * depth_factor(level - 1) + spacing::MD
}

fn depth_factor(depth: usize) -> f32 {
	f32::from(u8::try_from(depth).expect("a depth is at most MAX_DEPTH"))
}

/// The messages of the thread whose first message is `root_id`, in the order of a tree, each with
/// its depth in it: a message is followed by the replies to it, which are one deeper, in the order
/// in which they were sent. A reply to a message that isn't there answers the first message, or
/// starts the tree if that isn't there either.
fn tree(root_id: &str, messages: Vec<Arc<ChatMessage>>) -> Vec<(Arc<ChatMessage>, usize)> {
	let at: HashMap<&str, usize> = messages
		.iter()
		.enumerate()
		.map(|(index, message)| (message.id.as_str(), index))
		.collect();
	let root = at.get(root_id).copied();
	let parents: Vec<Option<usize>> = messages
		.iter()
		.enumerate()
		.map(|(index, message)| {
			if Some(index) == root {
				return None;
			}
			let parent = message
				.reply
				.as_ref()
				.and_then(|reply| at.get(reply.parent_id.as_str()));
			parent.copied().filter(|&parent| parent != index).or(root)
		})
		.collect();
	let mut children = vec![Vec::new(); messages.len()];
	let mut tops = Vec::new();
	for (index, parent) in parents.into_iter().enumerate() {
		match parent {
			Some(parent) => children[parent].push(index),
			None => tops.push(index),
		}
	}
	let mut messages: Vec<Option<Arc<ChatMessage>>> = messages.into_iter().map(Some).collect();
	let mut tree = Vec::with_capacity(messages.len());
	let mut waiting: Vec<(usize, usize)> = tops.into_iter().rev().map(|top| (top, 0)).collect();
	while let Some((index, depth)) = waiting.pop() {
		let Some(message) = messages[index].take() else {
			continue;
		};
		tree.push((message, depth));
		let replies = children[index].iter().rev();
		waiting.extend(replies.map(|&reply| (reply, depth + 1)));
	}
	tree
}

/// The rails that go past each message of a tree whose messages are `depths` deep, at most
/// [`MAX_DEPTH`]: the bit of each level whose rail goes on past the message to a later reply.
fn rails(depths: &[usize]) -> Vec<u8> {
	let mut rails = vec![0; depths.len()];
	let mut pending: u8 = 0;
	for (index, &depth) in depths.iter().enumerate().rev() {
		let level = 1_u8 << depth;
		rails[index] = pending & (level | (level - 1));
		pending &= level - 1;
		if depth > 0 {
			pending |= level;
		}
	}
	rails
}

#[cfg(test)]
mod tests {
	use super::super::super::message::{MessageBody, Reply};
	use super::super::super::mock_twitch::message;
	use super::*;

	/// The message `id`, which answers `parent` in the thread of `root` if it is a reply.
	fn sent(id: &str, parent: Option<&str>) -> Arc<ChatMessage> {
		let reply = parent.map(|parent_id| Reply {
			parent_id: parent_id.to_owned(),
			parent_sender: None,
			parent_body: MessageBody::default(),
			is_parent_moderated: false,
			thread_id: "root".to_owned(),
			thread_login: None,
		});
		Arc::new(ChatMessage {
			reply,
			..message(id, 0)
		})
	}

	fn depths(tree: &[(Arc<ChatMessage>, usize)]) -> Vec<(&str, usize)> {
		tree.iter()
			.map(|(message, depth)| (message.id.as_str(), *depth))
			.collect()
	}

	#[test]
	fn replies_follow_what_they_answer_one_deeper() {
		let messages = vec![
			sent("root", None),
			sent("a", Some("root")),
			sent("b", Some("root")),
			sent("a1", Some("a")),
			sent("lost", Some("gone")),
			sent("a1x", Some("a1")),
		];
		assert_eq!(depths(&tree("root", messages)), [
			("root", 0),
			("a", 1),
			("a1", 2),
			("a1x", 3),
			("b", 1),
			("lost", 1),
		]);

		let without_root = vec![sent("a", Some("root")), sent("a1", Some("a"))];
		assert_eq!(depths(&tree("root", without_root)), [("a", 0), ("a1", 1)]);
	}

	#[test]
	fn a_rail_goes_on_past_a_message_to_a_later_reply_at_its_level() {
		assert_eq!(rails(&[0, 1, 2, 3, 1, 1]), [0, 0b10, 0b10, 0b10, 0b10, 0]);
		assert_eq!(rails(&[0, 1, 2, 2]), [0, 0, 0b100, 0]);
	}
}
