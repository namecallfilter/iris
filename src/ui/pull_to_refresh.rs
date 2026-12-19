//! The pull that loads a screen's content again.

use std::fmt;

use gpui::android::{AppExt, FrameHandle, HapticFeedback, ListElement, WindowExt};
use gpui::{App, Context, Entity, List, Task, Window};

use super::{ListScroll, color_scheme};

type RefreshHandler = Box<dyn Fn(&mut App) -> Task<()>>;

/// Whether a screen's content is loading again because its list was pulled.
///
/// A screen keeps one, and has its list pulled with [`refreshable`].
pub struct PullToRefresh {
	header: FrameHandle,
	on_refresh: RefreshHandler,
	refreshing: Option<Task<()>>,
}

impl fmt::Debug for PullToRefresh {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("PullToRefresh")
			.field("refreshing", &self.is_refreshing())
			.finish_non_exhaustive()
	}
}

impl PullToRefresh {
	/// The pull of the list that `scroll` follows, which calls `on_refresh` to load the content
	/// again, and shows that it loads until the task is done.
	pub fn new(
		scroll: &Entity<ListScroll>, on_refresh: impl Fn(&mut App) -> Task<()> + 'static, cx: &App,
	) -> Self {
		Self {
			header: scroll.read(cx).header_frame(),
			on_refresh: Box::new(on_refresh),
			refreshing: None,
		}
	}

	/// Whether the content is loading again because it was pulled.
	#[must_use]
	pub fn is_refreshing(&self) -> bool {
		self.refreshing.is_some()
	}

	fn pulled(&mut self, cx: &mut Context<Self>) {
		cx.perform_haptic_feedback(HapticFeedback::Confirm);
		let refresh = (self.on_refresh)(cx);
		self.refreshing = Some(cx.spawn(async move |this, cx| {
			refresh.await;
			// A screen that is gone has no indicator to put away.
			let _ = this.update(cx, |this, cx| {
				this.refreshing = None;
				cx.notify();
			});
		}));
		cx.notify();
	}
}

/// `rows`, which the user pulls down from their top to load the content of `refresh` again, with
/// the indicator coming out from under the screen's header.
pub fn refreshable(rows: List, refresh: &Entity<PullToRefresh>, window: &Window, cx: &App) -> List {
	let scheme = color_scheme(window, cx);
	let pull = refresh.read(cx);
	let offset = pull.header.height() + window.safe_area_insets().top;
	let refreshing = pull.is_refreshing();
	let refresh = refresh.clone();
	rows.on_refresh(move |_, _, cx| refresh.update(cx, PullToRefresh::pulled))
		.refreshing(refreshing)
		.refresh_label("Refreshing")
		.refresh_offset_frame(offset)
		.refresh_color(scheme.on_primary_container)
		.refresh_container_color(scheme.primary_container)
}
