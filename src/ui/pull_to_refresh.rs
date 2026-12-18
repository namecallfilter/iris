//! The pull that loads a screen's content again.

use std::fmt;
use std::time::Duration;

use gpui::android::{
	AppExt, Bound, CubicBezier, Drag, DragBound, DragEnded, DrawingStops, DrivenElement,
	DrivenValue, HapticFeedback, SafeAreaElement, Sides, StrokeTrim, StyledExt, Timing,
	driven_canvas,
};
use gpui::components::LoadingIndicator;
use gpui::prelude::*;
use gpui::{
	AnyElement, App, Axis, Bounds, Context, Entity, LineCap, Path, PathBuilder, PathStyle, Pixels,
	StrokeOptions, Subscription, Task, Window, div, point, px,
};

use super::{ListScroll, PageHeaderLayout, color_scheme};

/// How far the finger pulls to refresh.
const PULL: Pixels = px(175.);
/// How far the indicator comes down in that pull.
const TRAVEL: Pixels = px(60.);
const SETTLE: Duration = Duration::from_millis(150);
const EASE_OUT_CUBIC: CubicBezier = CubicBezier::new(0.215, 0.61, 0.355, 1.);
const DISC: Pixels = px(40.);
const RING: Pixels = px(24.);
/// The stroke of the ring that the pull draws, before it turns into a [`LoadingIndicator`].
const STROKE: Pixels = px(4.);

type RefreshHandler = Box<dyn Fn(&mut App) -> Task<()>>;

/// Whether a screen's content is being pulled, or is loading again because it was.
///
/// A screen keeps one, and shows it with a [`PullToRefreshArea`] around its list.
pub struct PullToRefresh {
	scroll: Entity<ListScroll>,
	on_refresh: RefreshHandler,
	pull: Entity<DrivenValue>,
	refreshing: Option<Task<()>>,
	_pull_ended: Subscription,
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
		scroll: &Entity<ListScroll>, on_refresh: impl Fn(&mut App) -> Task<()> + 'static,
		cx: &mut Context<Self>,
	) -> Self {
		let pull = cx.new(|cx| DrivenValue::free(0., cx));
		Self {
			scroll: scroll.clone(),
			on_refresh: Box::new(on_refresh),
			refreshing: None,
			_pull_ended: cx.subscribe(&pull, |this, _, ended, cx| this.pull_ended(*ended, cx)),
			pull,
		}
	}

	/// Whether the content is loading again because it was pulled.
	#[must_use]
	pub fn is_refreshing(&self) -> bool {
		self.refreshing.is_some()
	}

	fn pull_ended(&mut self, ended: DragEnded, cx: &mut Context<Self>) {
		let DragEnded::Settled { number, .. } = ended else {
			return;
		};
		if number < 1. {
			self.let_go(cx);
			return;
		}
		cx.perform_haptic_feedback(HapticFeedback::Confirm);
		let refresh = (self.on_refresh)(cx);
		self.refreshing = Some(cx.spawn(async move |this, cx| {
			refresh.await;
			// A screen that is gone has no indicator to put away.
			let _ = this.update(cx, |this, cx| {
				this.refreshing = None;
				this.let_go(cx);
				cx.notify();
			});
		}));
		cx.notify();
	}

	fn let_go(&self, cx: &mut Context<Self>) {
		let settle = Timing::tween(SETTLE, EASE_OUT_CUBIC);
		self.pull
			.update(cx, |pull, cx| pull.animate_to(0., settle, cx))
			.detach();
	}
}

/// The area around a list that the user pulls down from its top to refresh it, with the indicator
/// that comes out from under the screen's header.
#[derive(IntoElement)]
#[must_use]
pub struct PullToRefreshArea {
	refresh: Entity<PullToRefresh>,
	layout: PageHeaderLayout,
	children: Vec<AnyElement>,
}

impl fmt::Debug for PullToRefreshArea {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("PullToRefreshArea")
			.field("refresh", &self.refresh)
			.field("layout", &self.layout)
			.finish_non_exhaustive()
	}
}

impl PullToRefreshArea {
	/// The area that `refresh` is pulled in, under a header with `layout`. Its child is the list.
	pub fn new(refresh: &Entity<PullToRefresh>, layout: PageHeaderLayout) -> Self {
		Self {
			refresh: refresh.clone(),
			layout,
			children: Vec::new(),
		}
	}
}

impl ParentElement for PullToRefreshArea {
	fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
		self.children.extend(elements);
	}
}

impl RenderOnce for PullToRefreshArea {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = color_scheme(window, cx);
		let ring_color = scheme.on_primary_container;
		let refresh = self.refresh.read(cx);
		let pull = &refresh.pull;
		let refreshing = refresh.is_refreshing();
		// The fling of a list moves a drag's value with what is left of it at the list's top, so a
		// list that is on its way there has no drag for it to move.
		let pulls = !refreshing && refresh.scroll.read(cx).is_at_top();
		let top = self.layout.refresh_top(window);

		let ring = if refreshing {
			LoadingIndicator::indeterminate("refreshing", "Refreshing")
				.contained()
				.size(DISC)
				.into_any_element()
		} else {
			driven_canvas(
				pull,
				|_| DrawingStops::new((0., 0.), (1., 1.), CubicBezier::LINEAR),
				|_, end, _, _| *end.stop,
				move |bounds, sweep, window, _| {
					window.paint_path(arc(bounds, sweep), ring_color);
				},
			)
			.size(RING)
			.into_any_element()
		};
		let indicator = div()
			.absolute()
			.top_0()
			.left_0()
			.right_0()
			.safe_area_padding_at(Sides::TOP)
			.child(
				div().flex().justify_center().pt(top).child(
					div()
						.flex()
						.items_center()
						.justify_center()
						.size(DISC)
						.rounded_full()
						.bg(scheme.primary_container)
						.elevation(px(2.))
						.bind(pull, Bound::translate_y([(0., px(0.)), (1., TRAVEL)]))
						.bind(pull, Bound::opacity([(0., 0.), (0.1, 1.)]))
						.child(ring),
				),
			);
		div()
			.relative()
			.size_full()
			.when(pulls, |area| {
				area.drag(
					Drag::new(Axis::Vertical, pull)
						.travel(PULL)
						.scrolls_content_at(DragBound::Start),
				)
			})
			.children(self.children)
			.child(indicator)
	}
}

/// The part of the circle in `bounds` from its top to `end` of the way around it, clockwise.
fn arc(bounds: Bounds<Pixels>, end: f32) -> Path {
	let options = StrokeOptions {
		line_width: STROKE.into(),
		line_cap: LineCap::Round,
		..StrokeOptions::default()
	};
	let radius = (bounds.size.width - STROKE) / 2.;
	let at = |x: f32, y: f32| bounds.center() + point(radius * x, radius * y);
	let mut circle = PathBuilder::default()
		.with_style(PathStyle::Stroke(options))
		.trim(0., end);
	circle.move_to(at(0., -1.));
	for to in [at(0., 1.), at(0., -1.)] {
		circle.arc_to(point(radius, radius), px(0.), false, true, to);
	}
	circle
		.build()
		.expect("a circle in finite bounds can be drawn")
}
