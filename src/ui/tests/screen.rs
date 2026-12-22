//! What the host is told to show, for the tests of the widgets and of the screens.

use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};
use std::{iter, mem, thread};

use gpui::android::{Environment, HostRequest, NodeId, Role, Settled, TestApp, ValueId};
use gpui::components::Theme;
use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, Window, WindowAppearance, WindowOptions, point, px, size};
use gpui_android_layout::{Constraint, Frame, LayoutTree, Size};
use gpui_android_wire::{
	AttachmentId, Axis, Batch, Binding, DefiniteLength, HitSlop, Length, LiveRegion, Mapping,
	NodeKind, Op, Prop, PropChange, PropId, Stops, SystemBarIcons, Toggled, ValueSource,
};

use crate::ui::tests::fit::{Area, Font, Placement, overlaps};
use crate::ui::theme;

type Draw = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// A host's view in `appearance`, as [`Environment::default`] has it otherwise.
pub fn appearing(appearance: WindowAppearance) -> Environment {
	let mut environment = Environment::default();
	environment.appearance = appearance;
	environment
}

/// A phone's screen, `width` by `height`, with its text at `font_scale` times its own size.
pub fn phone_screen(width: f32, height: f32, font_scale: f32) -> Environment {
	let mut environment = Environment::default();
	environment.viewport_size = size(px(width), px(height));
	environment.font_scale = font_scale;
	environment
}

struct Scene(Draw);

impl Render for Scene {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		(self.0)(window, cx)
	}
}

#[derive(Debug, Default)]
pub(crate) struct View {
	pub kind: Option<NodeKind>,
	children: Vec<NodeId>,
	/// Whether the host has taken it out of the window to put another view in its place, and back.
	was_detached: bool,
	rows: Vec<Option<NodeId>>,
	/// Whether it is a list that lays its rows out side by side.
	horizontal: bool,
	/// How many lanes a list lays its rows out in, if it lays them out in more than one.
	pub lanes: Option<u16>,
	/// The room in dp between neighboring lanes of a list.
	lane_gap: f32,
	/// The room in dp across a list before its first lane and after its last.
	padding_start: f32,
	padding_end: f32,
	/// The rows of a list that each take a line of its lanes to themselves.
	pub full_span_rows: Vec<u32>,
	/// The version of the rows.
	pub version: u32,
	/// The first row in sight of the list, as the app or the user last scrolled it.
	pub first_row: u32,
	/// The row that the app last scrolled the list to a frame at a time.
	pub animated_to: Option<u32>,
	/// How far down, in dp, what is in the view is scrolled, unless it is a list.
	pub scrolled: f32,
	/// Where the view's back handler comes among those of the window.
	pub back: Option<u32>,
	/// The value that a predictive back gesture moves as it takes back for the view.
	pub back_value: Option<ValueId>,
	pub text: String,
	font: Font,
	pub label: String,
	/// What a screen reader says of the view's state.
	pub state: String,
	pub role: Option<Role>,
	pub image: String,
	on: Vec<PropId>,
	pub text_color: u32,
	pub drags: Option<ValueId>,
	/// How far the finger moves in dp to take the value that it drags from its least to its most.
	pub drag_travel: Option<f32>,
	/// The value that slides it up and down, and how far down it is at the last stop.
	pub slides: Option<(ValueId, DefiniteLength)>,
	/// The number of the value at the last stop of what slides it.
	pub slides_until: Option<f32>,
	/// How far below the top of the list, in dp, the indicator that it refreshes comes down from.
	pub refresh_offset: f32,
	/// What accessibility services are told as the list starts to refresh, if not the host's own.
	pub refresh_label: String,
	/// The value that hides it, and the number of the value that it is hidden at.
	hidden_at: Option<(ValueId, f32)>,
	/// How wide and tall the box that it takes touches in is at least.
	touch_target: f32,
	hit_slop: Option<HitSlop>,
	/// The props that a value moves, each with the value and what the prop is at its stops.
	pub moved: HashMap<PropId, (ValueId, Vec<(f32, f32)>)>,
}

impl View {
	/// The rows of the list that the host has a view for, each with where the host lays it out in
	/// `area`, given `lay_out_row`, which lays a row out as wide as it is given, or as tall if the
	/// list is horizontal, and tells how long the row is.
	fn lay_out_rows(
		&self, area: Area, mut lay_out_row: impl FnMut(NodeId, f32) -> f32,
	) -> Vec<(NodeId, (f32, f32))> {
		let lanes = self.lanes.unwrap_or(1);
		let (start, end) = if self.horizontal {
			(area.top, area.bottom)
		} else {
			(area.left, area.right)
		};
		let start = start + self.padding_start;
		let breadth = end - self.padding_end - start;
		let gaps = self.lane_gap * f32::from(lanes - 1);
		let lane_breadth = (breadth - gaps) / f32::from(lanes);
		// Where the line of lanes that the next row goes in starts, how long its longest row is so
		// far, and the lane of it that the row goes in.
		let (mut along, mut longest, mut lane) = (0., 0_f32, 0);
		let mut rows = Vec::new();
		for (index, &row) in self.rows.iter().enumerate() {
			let spans = lanes == 1 || self.full_span_rows.contains(&u32::try_from(index).unwrap());
			if spans && lane > 0 {
				along += longest;
				(longest, lane) = (0., 0);
			}
			let across = if spans { breadth } else { lane_breadth };
			let into = start + (lane_breadth + self.lane_gap) * f32::from(lane);
			if let Some(row) = row {
				longest = longest.max(lay_out_row(row, across));
				let origin = if self.horizontal {
					(area.left + along, into)
				} else {
					(into, area.top + along)
				};
				rows.push((row, origin));
			}
			lane += 1;
			if spans || lane == lanes {
				along += longest;
				(longest, lane) = (0., 0);
			}
		}
		rows
	}

	/// Whether `prop`, such as `Clickable`, is set to something else than off.
	pub fn is(&self, prop: PropId) -> bool {
		self.on.contains(&prop)
	}

	/// Whether it is hidden, while the values are at `numbers`.
	fn is_hidden(&self, numbers: &HashMap<ValueId, f32>) -> bool {
		let is_at = |(value, number)| numbers[&value].total_cmp(&number).is_eq();
		self.is(PropId::Hidden) || self.hidden_at.is_some_and(is_at)
	}

	/// What the value that moves `prop` has it at, while the values are at `numbers`.
	fn moved(&self, prop: PropId, numbers: &HashMap<ValueId, f32>) -> Option<f32> {
		let (value, stops) = self.moved.get(&prop)?;
		let number = numbers[value];
		let after = stops.iter().position(|&(at, _)| at >= number);
		Some(match after {
			Some(0) => stops[0].1,
			Some(after) => {
				let ((from, start), (to, end)) = (stops[after - 1], stops[after]);
				start + (end - start) * (number - from) / (to - from)
			}
			None => stops[stops.len() - 1].1,
		})
	}

	fn bind(&mut self, value: ValueId, stops: Stops<'_>) {
		if let Some((at, Prop::TranslateY(y))) = stops.iter().last() {
			self.slides = Some((value, y));
			self.slides_until = Some(at);
		}
		let moved = stops
			.iter()
			.map(|(at, prop)| amount(prop).map(|amount| (at, amount)));
		if let Some(moved) = moved.collect() {
			self.moved.insert(stops.prop(), (value, moved));
		}
	}

	fn turn(&mut self, prop: PropId, on: bool) {
		self.on.retain(|&other| other != prop);
		if on {
			self.on.push(prop);
		}
	}

	fn set(&mut self, change: PropChange<'_>) {
		match change {
			PropChange::Set(Prop::Text(text)) => text.clone_into(&mut self.text),
			PropChange::Set(
				prop @ (Prop::TextSize(_)
				| Prop::LineHeight(_)
				| Prop::TextWrap(_)
				| Prop::LineClamp(_)),
			) => self.font.set(prop),
			PropChange::Set(Prop::ListAxis(axis)) => self.horizontal = axis == Axis::Horizontal,
			PropChange::Set(Prop::ListLanes(lanes)) => self.lanes = Some(lanes),
			PropChange::Set(Prop::ListLaneGap(gap)) => self.lane_gap = gap,
			PropChange::Set(Prop::ListContentPaddingStart(padding)) => self.padding_start = padding,
			PropChange::Set(Prop::ListContentPaddingEnd(padding)) => self.padding_end = padding,
			PropChange::Set(Prop::ListFullSpanRows(rows)) => {
				self.full_span_rows = rows.iter().collect();
			}
			PropChange::Set(Prop::AccessibilityLabel(label)) => label.clone_into(&mut self.label),
			PropChange::Set(Prop::StateDescription(state)) => state.clone_into(&mut self.state),
			PropChange::Set(Prop::AccessibilityRole(role)) => self.role = role,
			PropChange::Set(Prop::ImageSource(source)) => source.clone_into(&mut self.image),
			PropChange::Set(Prop::Selected(selected)) => {
				self.turn(PropId::Selected, selected == Some(true));
			}
			PropChange::Set(Prop::Checked(checked)) => {
				self.turn(PropId::Checked, checked == Some(Toggled::True));
			}
			PropChange::Set(Prop::Hidden(hidden)) => self.turn(PropId::Hidden, hidden),
			PropChange::Set(Prop::Clickable(clickable)) => {
				self.turn(PropId::Clickable, clickable);
			}
			PropChange::Set(Prop::LongPressable(pressable)) => {
				self.turn(PropId::LongPressable, pressable);
			}
			PropChange::Set(Prop::AccessibilityHidden(hidden)) => {
				self.turn(PropId::AccessibilityHidden, hidden);
			}
			PropChange::Set(Prop::OverlayModal(modal)) => {
				self.turn(PropId::OverlayModal, modal);
			}
			PropChange::Set(Prop::LiveRegion(region)) => {
				self.turn(PropId::LiveRegion, region == LiveRegion::Polite);
			}
			PropChange::Set(Prop::ReportsLayout(reports)) => {
				self.turn(PropId::ReportsLayout, reports);
			}
			PropChange::Set(Prop::BackgroundGradient(gradient)) => {
				self.turn(PropId::BackgroundGradient, gradient.is_some());
			}
			PropChange::Set(Prop::TextColor(color)) => self.text_color = color.0,
			PropChange::Set(Prop::Drag(drag)) => {
				self.drags = drag.map(|drag| drag.value);
				self.drag_travel = drag.map(|drag| drag.travel);
			}
			PropChange::Set(Prop::TrackedFrame(frame)) => {
				self.turn(PropId::TrackedFrame, frame.is_some());
			}
			PropChange::Set(Prop::ListRefreshable(refreshable)) => {
				self.turn(PropId::ListRefreshable, refreshable);
			}
			PropChange::Set(Prop::ListRefreshing(refreshing)) => {
				self.turn(PropId::ListRefreshing, refreshing);
			}
			PropChange::Set(Prop::ListRefreshOffset(offset)) => self.refresh_offset = offset,
			PropChange::Set(Prop::ListRefreshLabel(label)) => {
				label.clone_into(&mut self.refresh_label);
			}
			PropChange::Set(Prop::BackHandler(back)) => self.back = back,
			PropChange::Set(Prop::BackValue(value)) => self.back_value = value,
			PropChange::Set(Prop::TouchTarget(size)) => self.touch_target = size,
			PropChange::Set(Prop::HitSlop(slop)) => self.hit_slop = Some(slop),
			PropChange::Bind(Binding {
				value,
				mapping: Mapping::HiddenAt(number),
				..
			}) => self.hidden_at = Some((value, number)),
			PropChange::Bind(Binding {
				value,
				mapping: Mapping::Stops(stops),
			}) => self.bind(value, stops),
			PropChange::Reset(prop) => self.reset(prop),
			PropChange::Set(_) | PropChange::Bind(_) => {}
		}
	}

	fn reset(&mut self, prop: PropId) {
		match prop {
			PropId::TextSize | PropId::LineHeight | PropId::TextWrap | PropId::LineClamp => {
				self.font.set(prop.default_value());
			}
			PropId::ListAxis => self.horizontal = false,
			PropId::Drag => self.drags = None,
			PropId::BackHandler => self.back = None,
			PropId::BackValue => self.back_value = None,
			PropId::TouchTarget => self.touch_target = 0.,
			PropId::HitSlop => self.hit_slop = None,
			PropId::Text => self.text.clear(),
			PropId::Hidden => {
				self.turn(PropId::Hidden, false);
				self.hidden_at = None;
			}
			_ => {
				self.turn(prop, false);
				self.moved.remove(&prop);
			}
		}
	}
}

/// What `prop` draws a view at: how wide or how far from its place in dp, how many times its size,
/// how round in dp its corner is, or how opaque it or its background is.
fn amount(prop: Prop<'_>) -> Option<f32> {
	match prop {
		Prop::Width(Length::Dp(amount))
		| Prop::TranslateX(DefiniteLength::Dp(amount))
		| Prop::TranslateY(DefiniteLength::Dp(amount))
		| Prop::ScaleX(amount)
		| Prop::ScaleY(amount)
		| Prop::TopLeftRadius(amount)
		| Prop::Opacity(amount) => Some(amount),
		Prop::Background(color) => {
			let [.., alpha] = color.0.to_be_bytes();
			Some(f32::from(alpha) / 255.)
		}
		_ => None,
	}
}

/// What a host lays out: what does not fit of each text apart from what overlaps it, where each text
/// is, and where each view is.
struct LaidOut<'a> {
	misfits: Vec<String>,
	texts: Vec<Placement<'a>>,
	areas: HashMap<NodeId, Area>,
}

/// Measures the views that the host itself measures, as a host in which fonts are `font_scale`
/// times their size does.
fn measure(
	views: &HashMap<NodeId, View>, font_scale: f32,
) -> impl FnMut(NodeId, Size<Constraint>) -> Size<f32> {
	move |node, constraints| {
		let view = &views[&node];
		match view.kind {
			Some(NodeKind::Text | NodeKind::TextInput) => {
				view.font.measure(&view.text, font_scale, constraints)
			}
			_ => Size::default(),
		}
	}
}

/// Lays out the views in `window` as a host in which fonts are `font_scale` times their size does,
/// with the lengths that follow the frames that it lays out.
fn compute(
	views: &mut HashMap<NodeId, View>, layout: &mut LayoutTree, window: Size<Option<f32>>,
	font_scale: f32,
) {
	layout.compute(window, measure(views, font_scale));
	// A host lays out again once it shows the lengths that follow the frames it laid out.
	loop {
		let mut followed = Vec::new();
		layout.resolve_frame_lengths(|node, prop| followed.push((node, prop)));
		if followed.is_empty() {
			return;
		}
		for (node, prop) in followed {
			show_followed(views, layout, node, prop);
		}
		layout.compute(window, measure(views, font_scale));
	}
}

/// Shows `prop` of `node` at the length that it takes from a frame, or at its own, as a host does.
fn show_followed(
	views: &mut HashMap<NodeId, View>, layout: &mut LayoutTree, node: NodeId, prop: Prop<'static>,
) {
	layout.show(node, prop);
	// A host can show a prop of a node that a batch deletes.
	if let Some(view) = views.get_mut(&node) {
		view.set(PropChange::Set(prop));
	}
}

/// A view to lay out, where the view that it is in starts in the window, and what of the window
/// the views around it leave it.
#[derive(Debug, Clone, Copy)]
struct Placed {
	node: NodeId,
	origin: (f32, f32),
	/// What of the window the views around it show of it.
	clip: Option<Area>,
	/// What of the window the views around it that do not scroll have room for.
	bounds: Option<Area>,
	/// The overlay that it is in, or the root.
	layer: NodeId,
}

/// A window that shows one element, and the host's side of it.
pub(crate) struct Screen {
	pub app: TestApp,
	views: HashMap<NodeId, View>,
	/// The host's layout of the views, and the host whose layout it is.
	layout: (AttachmentId, LayoutTree),
	root: Option<NodeId>,
	/// What moves each value.
	pub sources: HashMap<ValueId, ValueSource>,
	/// The number that each value is at, as long as it is not animated.
	numbers: HashMap<ValueId, f32>,
	/// The animations that the host was given since they were last taken, each with its token and
	/// its target.
	animated: Vec<(ValueId, u32, f32)>,
	/// The icons that the status bar was last given.
	pub status_bar_icons: Option<SystemBarIcons>,
	/// The icons that the navigation bar was last given.
	pub navigation_bar_icons: Option<SystemBarIcons>,
}

impl Screen {
	/// Shows what `draw` gives, in dark mode.
	pub fn new<E: IntoElement>(draw: impl Fn(&mut Window, &mut App) -> E + 'static) -> Self {
		Self::with_state(
			WindowAppearance::Dark,
			|_| (),
			move |(), window, cx| draw(window, cx),
		)
	}

	/// Shows what `draw` gives for the state that `init` makes, in `appearance`.
	pub fn with_state<S: 'static, E: IntoElement>(
		appearance: WindowAppearance, init: impl FnOnce(&mut App) -> S,
		draw: impl Fn(&S, &mut Window, &mut App) -> E + 'static,
	) -> Self {
		let mut app = TestApp::new();
		app.environment_changed(appearing(appearance));
		app.update(|cx| {
			Theme::set(theme(), cx);
			let state = init(cx);
			let draw: Draw =
				Box::new(move |window, cx| draw(&state, window, cx).into_any_element());
			cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| Scene(draw)))
		})
		.unwrap();
		Self::of(app)
	}

	/// Shows what `app` does.
	pub fn of(app: TestApp) -> Self {
		let mut screen = Self {
			app,
			views: HashMap::new(),
			layout: (AttachmentId(0), LayoutTree::new(1.)),
			root: None,
			sources: HashMap::new(),
			numbers: HashMap::new(),
			animated: Vec::new(),
			status_bar_icons: None,
			navigation_bar_icons: None,
		};
		screen.sync();
		screen
	}

	/// Runs the app until `is_so` holds for what it shows.
	pub fn until(&mut self, mut is_so: impl FnMut(&mut Self) -> bool) {
		let started = Instant::now();
		loop {
			self.app.run_until_parked();
			self.sync();
			if is_so(self) {
				return;
			}
			let shown = self.texts();
			assert!(
				started.elapsed() < Duration::from_secs(10),
				"the app still shows {shown:?}"
			);
			thread::sleep(Duration::from_millis(1));
		}
	}

	/// Takes in what the app has told the host since the last call.
	pub fn sync(&mut self) {
		for bytes in self.app.take_batches() {
			let batch = Batch::parse(&bytes).unwrap();
			let attachment = batch.header().attachment;
			// A host that attaches is sent all that is shown, from its first batch on.
			if self.layout.0 != attachment {
				self.layout = (attachment, LayoutTree::new(1.));
			}
			self.layout.1.apply(&batch).unwrap();
			for op in batch.ops() {
				self.apply(op);
			}
			let mut restored = Vec::new();
			(self.layout.1).unfollow_frame_lengths(|node, prop| restored.push((node, prop)));
			for (node, prop) in restored {
				show_followed(&mut self.views, &mut self.layout.1, node, prop);
			}
		}
	}

	fn apply(&mut self, op: Op<'_>) {
		match op {
			Op::Create { node, kind } => {
				self.views.insert(node, View {
					kind: Some(kind),
					..View::default()
				});
			}
			Op::Delete { node } => {
				self.views.remove(&node);
			}
			Op::SetRoot { node } => self.root = Some(node),
			Op::SetChildren { node, children } => {
				let children = children.collect();
				let attached = mem::replace(&mut self.view_mut(node).children, children);
				self.reach_children(node, attached);
			}
			Op::SetProps { node, props } => {
				let view = self.view_mut(node);
				for change in props {
					view.set(change);
				}
			}
			Op::ListSplice {
				node,
				version,
				start,
				removed,
				inserted,
			} => {
				let start = usize::try_from(start).unwrap();
				let end = start + usize::try_from(removed).unwrap();
				let inserted = iter::repeat_n(None, usize::try_from(inserted).unwrap());
				let view = self.view_mut(node);
				view.version = version;
				view.rows.splice(start..end, inserted);
			}
			Op::ListRows { node, start, rows } => {
				let view = self.view_mut(node);
				for (at, row) in (usize::try_from(start).unwrap()..).zip(rows) {
					view.rows[at] = Some(row);
				}
			}
			Op::ScrollTo { node, y, .. } => self.view_mut(node).scrolled = y,
			Op::ListScrollTo {
				node, version, row, ..
			} => self.scrolled(node, version, row),
			Op::ListScrollToStart { node, version } => self.scrolled(node, version, 0),
			Op::ListAnimateScrollTo {
				node, version, row, ..
			} => {
				let list = self.view_mut(node);
				list.version = version;
				list.animated_to = Some(row);
			}
			Op::CreateValue {
				value,
				number,
				source,
			} => {
				self.sources.insert(value, source);
				self.numbers.insert(value, number);
			}
			Op::SetValue { value, number } => {
				self.animated.retain(|&(animated, ..)| animated != value);
				self.numbers.insert(value, number);
			}
			Op::AnimateValue {
				value,
				token,
				target,
				..
			} => self.animated.push((value, token, target)),
			Op::SetText { node, text, .. } => text.clone_into(&mut self.view_mut(node).text),
			Op::SetSystemBarIcons {
				status, navigation, ..
			} => {
				self.status_bar_icons = status.or(self.status_bar_icons);
				self.navigation_bar_icons = navigation.or(self.navigation_bar_icons);
			}
			_ => {}
		}
	}

	fn scrolled(&mut self, node: NodeId, version: u32, first_row: u32) {
		let list = self.view_mut(node);
		list.version = version;
		list.first_row = first_row;
	}

	fn view_mut(&mut self, node: NodeId) -> &mut View {
		self.views.get_mut(&node).unwrap()
	}

	/// The views shown, each before those in it, with the innermost that takes a tap on it.
	fn shown(&self) -> Vec<(NodeId, Option<NodeId>)> {
		let mut shown = Vec::new();
		let mut waiting = vec![(self.root.unwrap(), None)];
		while let Some((node, takes_taps)) = waiting.pop() {
			let view = &self.views[&node];
			if view.is_hidden(&self.numbers) {
				continue;
			}
			let takes_taps = if view.is(PropId::Clickable) {
				Some(node)
			} else {
				takes_taps
			};
			shown.push((node, takes_taps));
			let inside = view.children.iter().chain(view.rows.iter().flatten());
			waiting.extend(inside.rev().map(|&child| (child, takes_taps)));
		}
		shown
	}

	/// The views shown that `matches`, from the top.
	pub fn all(&self, matches: impl Fn(&View) -> bool) -> Vec<NodeId> {
		let shown = self.shown().into_iter().map(|(node, _)| node);
		shown.filter(|node| matches(&self.views[node])).collect()
	}

	/// The one view shown that `matches`.
	pub fn only(&self, matches: impl Fn(&View) -> bool) -> NodeId {
		let found = self.all(matches);
		assert_eq!(found.len(), 1, "one view matches {:?}", self.texts());
		found[0]
	}

	pub fn has(&self, matches: impl Fn(&View) -> bool) -> bool {
		!self.all(matches).is_empty()
	}

	pub fn view(&self, node: NodeId) -> &View {
		&self.views[&node]
	}

	/// Has the host put the children of `node` in place, of which it has `attached`: to reach one
	/// that it has, it takes out the views before it, also those that it needs again.
	fn reach_children(&mut self, node: NodeId, mut attached: Vec<NodeId>) {
		for (index, child) in self.views[&node].children.clone().into_iter().enumerate() {
			if !attached.contains(&child) {
				attached.insert(index, child);
			}
			while attached[index] != child {
				let taken_out = attached.remove(index);
				if let Some(view) = self.views.get_mut(&taken_out) {
					view.was_detached = true;
				}
			}
		}
	}

	/// Whether the host has taken `node`, or what it is in, out of the window and put it back.
	pub fn was_detached(&self, node: NodeId) -> bool {
		self.views[&node].was_detached
			|| self.root != Some(node) && self.was_detached(self.parent(node))
	}

	/// The view that `node` is in.
	pub fn parent(&self, node: NodeId) -> NodeId {
		self.only(|view| view.children.contains(&node))
	}

	/// Whether a view says `text`.
	pub fn says(&self, text: &str) -> bool {
		self.has(|view| view.text == text)
	}

	/// Whether a screen reader calls a view `label`.
	pub fn has_label(&self, label: &str) -> bool {
		self.has(|view| view.label == label)
	}

	/// The texts shown, from the top.
	pub fn texts(&self) -> Vec<&str> {
		let shown = self.shown().into_iter();
		shown
			.map(|(node, _)| self.views[&node].text.as_str())
			.filter(|text| !text.is_empty())
			.collect()
	}

	/// The texts shown that a screen reader reads, from the top.
	pub fn spoken(&self) -> Vec<&str> {
		let mut spoken = Vec::new();
		let mut waiting = vec![self.root.unwrap()];
		while let Some(node) = waiting.pop() {
			let view = &self.views[&node];
			if !view.is(PropId::AccessibilityHidden) {
				spoken.push(view.text.as_str());
				waiting.extend(view.children.iter().rev());
			}
		}
		spoken.retain(|text| !text.is_empty());
		spoken
	}

	/// The view that takes a tap on the one that says `text` or is labelled so, if one does.
	pub fn taps(&self, text: &str) -> Option<NodeId> {
		let node = self.only(|view| view.text == text || view.label == text);
		let shown = self.shown();
		shown.into_iter().find(|&(at, _)| at == node).unwrap().1
	}

	/// The innermost view around `node` that takes taps.
	pub fn taps_around(&self, node: NodeId) -> NodeId {
		let mut around = self.parent(node);
		while !self.views[&around].is(PropId::Clickable) {
			around = self.parent(around);
		}
		around
	}

	/// Taps the view that says `text` or is labelled so.
	pub fn tap(&mut self, text: &str) {
		let takes_taps = self.taps(text);
		self.app.click(takes_taps.expect("the view takes taps"));
		self.sync();
	}

	/// Presses the view that says `text` or is labelled so for as long as a long press takes, which
	/// the innermost view around it that takes long presses takes.
	pub fn long_press(&mut self, text: &str) {
		let mut pressed = self.only(|view| view.text == text || view.label == text);
		while !self.views[&pressed].is(PropId::LongPressable) {
			pressed = self.parent(pressed);
		}
		self.app.long_press(pressed, 0., 0.);
		self.sync();
	}

	/// Pulls the one list shown that loads again when it is pulled far enough down.
	pub fn pull(&mut self) {
		let pulled = self.only(|view| view.is(PropId::ListRefreshable));
		self.app.refresh_list(pulled);
		self.sync();
	}

	/// Whether a list shows that it loads again.
	pub fn refreshes(&self) -> bool {
		self.has(|view| view.is(PropId::ListRefreshing))
	}

	/// The one list shown.
	pub fn list(&self) -> NodeId {
		self.only(|view| view.kind == Some(NodeKind::List))
	}

	/// Scrolls the one list shown until its rows `in_sight` are.
	pub fn scroll(&mut self, in_sight: Range<u32>) {
		let list = self.list();
		let version = self.views[&list].version;
		self.view_mut(list).first_row = in_sight.start;
		self.app.list_scroll(list, version, in_sight, 0.);
		self.sync();
	}

	/// Scrolls what is in the view `node` to `y` dp down.
	pub fn scroll_down(&mut self, node: NodeId, y: f32) {
		self.view_mut(node).scrolled = y;
		self.app.scroll(node, 0., y);
		self.sync();
	}

	/// Asks for the rows that the host has no view for, as a phone that has room for them all
	/// does.
	pub fn fill_lists(&mut self) {
		while let Some((&node, view)) = self
			.views
			.iter()
			.find(|(_, view)| view.rows.contains(&None))
		{
			let rows = 0..u32::try_from(view.rows.len()).unwrap();
			self.app.list_range(node, view.version, rows);
			self.sync();
		}
	}

	/// Moves the app to a [`phone_screen`], and returns it.
	pub fn move_to_phone(&mut self, width: f32, height: f32, font_scale: f32) -> Environment {
		let phone = phone_screen(width, height, font_scale);
		self.app.environment_changed(phone.clone());
		self.sync();
		phone
	}

	/// The texts shown that do not fit where a host in `environment` lays them out: each that is
	/// cut short, that runs out of a view around it that does not scroll, that has to break up a
	/// word, or that overlaps another, with every list scrolled to its start.
	pub fn misfits(&mut self, environment: &Environment) -> Vec<String> {
		let LaidOut {
			mut misfits, texts, ..
		} = self.lay_out(environment);
		misfits.extend(overlaps(&texts));
		misfits
	}

	/// Whether the one text shown that says `text` shows whole where a host in `environment` lays
	/// it out, with every list and every view that scrolls at its start.
	pub fn shows_whole(&mut self, environment: &Environment, text: &str) -> bool {
		let texts = self.lay_out(environment).texts;
		let says = texts.iter().filter(|placement| placement.text == text);
		let [placement] = says.collect::<Vec<_>>()[..] else {
			panic!("one text shown says {text:?}");
		};
		placement.shows.holds(placement.area)
	}

	/// Where the view `node` is in the window, where a host in `environment` lays it out, with every
	/// list and every view that scrolls at its start.
	pub fn area(&mut self, environment: &Environment, node: NodeId) -> Area {
		self.lay_out(environment).areas[&node]
	}

	/// Where the view `node` takes touches that land on no other view, where a host in `environment`
	/// lays it out.
	pub fn touch_area(&mut self, environment: &Environment, node: NodeId) -> Area {
		let area = self.area(environment, node);
		let view = &self.views[&node];
		let beyond = |length: f32| ((view.touch_target - length) / 2.).max(0.);
		let (x, y) = (
			beyond(area.right - area.left),
			beyond(area.bottom - area.top),
		);
		let slop = view.hit_slop.unwrap_or(HitSlop::NONE);
		Area {
			left: area.left - x.max(slop.left),
			top: area.top - y.max(slop.top),
			right: area.right + x.max(slop.right),
			bottom: area.bottom + y.max(slop.bottom),
		}
	}

	/// Tells the app where the view with the tag `tag` is, if it is shown, as a host in
	/// `environment` does once it has laid it out.
	pub fn lay_out_tagged(&mut self, environment: &Environment, tag: &str) {
		let node = self.app.find_tag(tag);
		let area = node.and_then(|node| self.lay_out(environment).areas.remove(&node));
		if let (Some(node), Some(area)) = (node, area) {
			let origin = point(px(area.left), px(area.top));
			let size = size(px(area.right - area.left), px(area.bottom - area.top));
			(self.app).laid_out_in_window(node, Bounds::new(origin, size));
			self.sync();
		}
	}

	/// Tells the app how large the host in `environment` lays out each view whose size it asked for.
	pub fn report_sizes(&mut self, environment: &Environment) {
		for node in self.all(|view| view.is(PropId::ReportsLayout)) {
			let area = self.area(environment, node);
			let size = size(px(area.right - area.left), px(area.bottom - area.top));
			(self.app).laid_out(node, Bounds::new(point(px(0.), px(0.)), size));
		}
		self.sync();
	}

	/// Where the view `node` is drawn, with it and what it is in where their values move them.
	pub fn drawn(&mut self, environment: &Environment, node: NodeId) -> Area {
		let areas = self.lay_out(environment).areas;
		let mut drawn = areas[&node];
		let mut around = Some(node);
		while let Some(node) = around {
			let view = &self.views[&node];
			let at = |prop, still| view.moved(prop, &self.numbers).unwrap_or(still);
			drawn = drawn.drawn_in(
				areas[&node],
				(at(PropId::ScaleX, 1.), at(PropId::ScaleY, 1.)),
				(at(PropId::TranslateX, 0.), at(PropId::TranslateY, 0.)),
			);
			let mut views = self.views.iter();
			around = views
				.find(|(_, view)| view.children.contains(&node))
				.map(|(&around, _)| around);
		}
		drawn
	}

	/// What the value that moves `prop` of the view `node` has it at, if one does.
	pub fn moved(&self, node: NodeId, prop: PropId) -> Option<f32> {
		self.views[&node].moved(prop, &self.numbers)
	}

	/// Lays out what is shown as a host in `environment` does.
	fn lay_out(&mut self, environment: &Environment) -> LaidOut<'_> {
		let font_scale = environment.font_scale;
		let Self {
			views,
			layout: (_, layout),
			numbers,
			root,
			..
		} = self;
		// A text's size follows the font scale, which no batch tells the layout of.
		let texts = views
			.iter()
			.filter(|(_, view)| matches!(view.kind, Some(NodeKind::Text | NodeKind::TextInput)));
		for (&node, _) in texts {
			layout.measure_again(node);
		}
		for (&node, view) in views.iter() {
			if let Some(width) = view.moved(PropId::Width, numbers) {
				layout.show(node, Prop::Width(Length::Dp(width)));
			}
		}
		let window = Size {
			width: Some(f32::from(environment.viewport_size.width)),
			height: Some(f32::from(environment.viewport_size.height)),
		};
		compute(views, layout, window, font_scale);
		let mut measure = measure(views, font_scale);
		let mut frames: HashMap<NodeId, Frame> = layout.frames().collect();

		let mut misfits = Vec::new();
		let mut texts = Vec::new();
		let mut areas = HashMap::new();
		let root = root.expect("the app shows a window");
		let mut waiting = vec![Placed {
			node: root,
			origin: (0., 0.),
			clip: None,
			bounds: None,
			layer: root,
		}];
		while let Some(placed) = waiting.pop() {
			let view = &views[&placed.node];
			let Some(&frame) = frames.get(&placed.node) else {
				continue;
			};
			let is_displayed = frame.width > 0. || frame.height > 0.;
			if view.is_hidden(numbers) || !is_displayed {
				continue;
			}
			let placed = match view.kind {
				Some(NodeKind::Overlay) => Placed {
					origin: (0., 0.),
					clip: None,
					bounds: None,
					layer: placed.node,
					..placed
				},
				_ => placed,
			};
			let area = Area::of(frame, placed.origin);
			areas.insert(placed.node, area);
			let shows = placed.clip.map_or(area, |clip| clip.and(area));
			if view.kind == Some(NodeKind::Text) {
				let text = view.text.as_str();
				misfits.extend(view.font.misfits(text, frame, font_scale));
				if placed.bounds.is_some_and(|bounds| !bounds.holds(area)) {
					misfits.push(format!("{text:?} runs out of a view around it"));
				}
				texts.push(Placement {
					text,
					layer: placed.layer,
					area,
					shows,
				});
			}
			let scrolls = view.kind.is_some_and(NodeKind::scrolls);
			let inside = Placed {
				origin: (area.left, area.top),
				clip: Some(shows),
				bounds: (!scrolls).then(|| placed.bounds.map_or(area, |bounds| bounds.and(area))),
				..placed
			};
			let children = view.children.iter().rev();
			waiting.extend(children.map(|&node| Placed { node, ..inside }));
			let rows = view.lay_out_rows(area, |row, across| {
				let length = layout.compute_row(row, across, &mut measure);
				frames.extend(layout.frames());
				length
			});
			waiting.extend(rows.into_iter().map(|(node, origin)| Placed {
				node,
				origin,
				bounds: None,
				..inside
			}));
		}
		LaidOut {
			misfits,
			texts,
			areas,
		}
	}

	/// Has the host move `value` to `number`, as a gesture does, and tell the app.
	pub fn move_value(&mut self, value: ValueId, number: f32) {
		self.numbers.insert(value, number);
		self.app.value_changed(value, number);
		self.sync();
	}

	/// Ends each animation that the host was given at its target.
	pub fn finish_animations(&mut self) {
		for (value, token, target) in mem::take(&mut self.animated) {
			self.numbers.insert(value, target);
			let settled = Settled::Completed(target);
			self.app.value_settled(value, token, settled);
		}
		self.sync();
	}

	/// How often the phone was asked to tap back since the last call.
	pub fn take_haptics(&mut self) -> usize {
		let requests = self.app.take_host_requests().into_iter();
		requests
			.filter(
				|request| matches!(request, HostRequest::Call { name, .. } if name.contains("haptic")),
			)
			.count()
	}
}
