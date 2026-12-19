//! Where a screen's list is scrolled to, which the chrome around it follows.

use gpui::android::{DrivenValue, FrameHandle, ListStateExt};
use gpui::{AppContext, Context, Entity, EventEmitter, ListOffset, ListScrollEvent, ListState};

/// Where a list is scrolled to, and the frame of the header over it, for the
/// [`ScrollChrome`](super::ScrollChrome) and the [`PullToRefresh`](super::PullToRefresh) around it.
///
/// It takes the list's [scroll handler](ListState::set_scroll_handler), and emits each
/// [`ListScrollEvent`], such as for a screen that loads more items near the list's end.
#[derive(Debug)]
pub struct ListScroll {
	list: ListState,
	header: Entity<DrivenValue>,
	header_frame: FrameHandle,
}

impl EventEmitter<ListScrollEvent> for ListScroll {}

impl ListScroll {
	/// Follows `list`, which is at its top.
	pub fn new(list: &ListState, cx: &mut Context<Self>) -> Self {
		let this = cx.weak_entity();
		list.set_scroll_handler(move |event, _, cx| {
			// The list can outlive what follows it, which then has nothing to be told.
			let _ = this.update(cx, |_, cx| cx.emit(event.clone()));
		});
		let header_frame = FrameHandle::new(cx);
		Self {
			header: cx.new(|cx| DrivenValue::list_movement(list, header_frame.height(), cx)),
			header_frame,
			list: list.clone(),
		}
	}

	/// The frame that the [`ScrollChrome`](super::ScrollChrome) lays the header over the list out
	/// in, whose height the list's first item leaves room for.
	#[must_use]
	pub fn header_frame(&self) -> FrameHandle {
		self.header_frame
	}

	/// Jumps to the top of the list.
	pub fn scroll_to_top(&self) {
		self.list.scroll_to(ListOffset::default());
	}

	/// Scrolls up to the top of the list a frame at a time, for the user who asks to go there. The
	/// list tells where it is as it goes, as it does when the user scrolls it.
	pub fn animate_to_top(&self) {
		self.list.animate_scroll_to(ListOffset::default());
	}

	/// How far, in dp, the header is out of sight, from 0 to its height.
	pub(super) fn header(&self) -> &Entity<DrivenValue> {
		&self.header
	}
}
