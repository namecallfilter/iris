//! Where a screen's list is scrolled to, which the chrome around it follows.

use gpui::native::DrivenValue;
use gpui::{AppContext, Context, Entity, EventEmitter, ListOffset, ListScrollEvent, ListState};

/// How far, in dp, a list scrolls from its top to take the header over it away: as tall as a
/// header, and shorter than the list's first item, since the host measures the way only while that
/// item is in sight.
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
	offset: Entity<DrivenValue>,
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
			offset: cx.new(|cx| DrivenValue::list_offset(list, cx)),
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

	/// How far, in dp, the list is scrolled from its top, while its first item is in sight.
	pub(super) fn offset(&self) -> &Entity<DrivenValue> {
		&self.offset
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
