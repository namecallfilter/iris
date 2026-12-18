//! Where a screen's list is scrolled to, which the chrome around it follows.

use gpui::android::{DrivenValue, ListStateExt};
use gpui::{AppContext, Context, Entity, EventEmitter, ListOffset, ListScrollEvent, ListState};

/// How far, in dp, a list scrolls to take the header over it away or to bring it back, which is as
/// tall as a header.
pub(super) const HEADER_TRAVEL: f32 = 64.;
/// The first item in sight from which the way back to the top is worth a button.
const DEEP_ITEM: usize = 6;

/// Where a list is scrolled to, for the [`ScrollChrome`](super::ScrollChrome) and the
/// [`PullToRefresh`](super::PullToRefresh) around it.
///
/// It takes the list's [scroll handler](ListState::set_scroll_handler), and emits each
/// [`ListScrollEvent`], such as for a screen that loads more items near the list's end.
#[derive(Debug)]
pub struct ListScroll {
	list: ListState,
	header: Entity<DrivenValue>,
	at_top: bool,
	deep: bool,
}

impl EventEmitter<ListScrollEvent> for ListScroll {}

impl ListScroll {
	/// Follows `list`, which is at its top.
	pub fn new(list: &ListState, cx: &mut Context<Self>) -> Self {
		let this = cx.weak_entity();
		list.set_scroll_handler(move |event, _, cx| {
			// The list can outlive what follows it, which then has nothing to be told.
			let _ = this.update(cx, |this, cx| this.scrolled(event, cx));
		});
		Self {
			header: cx.new(|cx| DrivenValue::list_movement(list, 0.0..=HEADER_TRAVEL, cx)),
			list: list.clone(),
			at_top: true,
			deep: false,
		}
	}

	/// Whether the list is at its top.
	#[must_use]
	pub fn is_at_top(&self) -> bool {
		self.at_top
	}

	/// Whether the list is so far down that the way back to its top is worth a button.
	#[must_use]
	pub fn is_deep(&self) -> bool {
		self.deep
	}

	/// Jumps to the top of the list.
	pub fn scroll_to_top(&mut self, cx: &mut Context<Self>) {
		self.list.scroll_to(ListOffset::default());
		self.at_top = true;
		self.deep = false;
		cx.notify();
	}

	/// Scrolls up to the top of the list a frame at a time, for the user who asks to go there. The
	/// list tells where it is as it goes, as it does when the user scrolls it.
	pub fn animate_to_top(&self) {
		self.list.animate_scroll_to(ListOffset::default());
	}

	/// How far the header is out of sight, from 0 to [`HEADER_TRAVEL`].
	pub(super) fn header(&self) -> &Entity<DrivenValue> {
		&self.header
	}

	fn scrolled(&mut self, event: &ListScrollEvent, cx: &mut Context<Self>) {
		let first = event.visible_range.start;
		let at_top = !event.is_scrolled;
		let deep = if self.deep {
			first > 0
		} else {
			first >= DEEP_ITEM
		};
		if (at_top, deep) != (self.at_top, self.deep) {
			self.at_top = at_top;
			self.deep = deep;
			cx.notify();
		}
		cx.emit(event.clone());
	}
}
