//! The host's side of a window, for the tests of the panel.

use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};
use std::{iter, thread};

use gpui::android::{NodeId, Role, TestApp};
use gpui_android_wire::{
	Batch, Length, NodeKind, Op, Prop, PropChange, PropId, TextPaintKind, TextRun,
};

/// How long the panel has to show something.
const LIMIT: Duration = Duration::from_secs(20);

/// An image in the place of a part of a text.
#[derive(Debug, Clone, PartialEq)]
pub struct TextImage {
	pub source: String,
	/// In dp, or `None` for as wide as the image makes it.
	pub width: Option<f32>,
	/// In dp.
	pub height: f32,
	/// What is drawn behind it, as `0xRRGGBBAA`.
	pub background: Option<u32>,
	/// Whether it is drawn over the image before it.
	pub overlay: bool,
}

/// What fills the letters of a part of a text, and the shadows that they cast.
#[derive(Debug, Clone, PartialEq)]
pub struct Painted {
	pub paint: Option<TextPaintKind>,
	/// The address of the image that fills them, if one does.
	pub source: String,
	pub shadows: usize,
}

/// The color and weight of a part of a text, where either is not the text's own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Styled {
	/// As `0xRRGGBBAA`.
	pub color: Option<u32>,
	pub is_bold: bool,
}

#[derive(Debug, Default)]
pub struct View {
	kind: Option<NodeKind>,
	children: Vec<NodeId>,
	rows: Vec<Option<NodeId>>,
	/// The version of its rows, or of its text if the user edits it.
	version: u32,
	pub text: String,
	pub label: String,
	pub hint: String,
	pub role: Option<Role>,
	pub image: String,
	/// The path of the icon that it draws.
	pub icon: String,
	/// As `0xRRGGBBAA`.
	pub background: Option<u32>,
	/// As `0xRRGGBBAA`.
	pub border_color: Option<u32>,
	/// The height that it is set to have at least, in dp.
	pub height: Option<f32>,
	/// The parts of the text that are drawn as an image.
	images: Vec<(Range<u32>, TextImage)>,
	/// The parts of the text that are filled with a paint or cast shadows.
	painted: Vec<(Range<u32>, Painted)>,
	styled: Vec<(Range<u32>, Styled)>,
	links: Vec<Range<u32>>,
	on: Vec<PropId>,
}

impl View {
	/// Whether `prop`, such as `Clickable`, is on.
	pub fn is(&self, prop: PropId) -> bool {
		self.on.contains(&prop)
	}

	/// What is drawn as an image, each with the address of the image.
	pub fn images(&self) -> Vec<(String, &str)> {
		let images = self.images.iter();
		images
			.map(|(range, image)| (self.part(range), image.source.as_str()))
			.collect()
	}

	/// The images in the text, each with the part that it is drawn in the place of.
	pub fn text_images(&self) -> Vec<(String, &TextImage)> {
		let images = self.images.iter();
		images
			.map(|(range, image)| (self.part(range), image))
			.collect()
	}

	/// The parts of the text that are painted or cast shadows.
	pub fn painted(&self) -> Vec<(String, &Painted)> {
		let painted = self.painted.iter();
		painted
			.map(|(range, run)| (self.part(range), run))
			.collect()
	}

	/// The parts of the text that are in a color or weight of their own.
	pub fn styled(&self) -> Vec<(String, Styled)> {
		let styled = self.styled.iter();
		styled
			.map(|(range, styled)| (self.part(range), *styled))
			.collect()
	}

	/// The parts of the text that can be tapped.
	pub fn links(&self) -> Vec<String> {
		self.links.iter().map(|range| self.part(range)).collect()
	}

	fn part(&self, range: &Range<u32>) -> String {
		let units = self.text.encode_utf16();
		let start = usize::try_from(range.start).unwrap();
		let units: Vec<_> = units.skip(start).take(range.len()).collect();
		String::from_utf16(&units).unwrap()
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
			PropChange::Set(Prop::AccessibilityLabel(label)) => label.clone_into(&mut self.label),
			PropChange::Set(Prop::Hint(hint)) => hint.clone_into(&mut self.hint),
			PropChange::Set(Prop::AccessibilityRole(role)) => self.role = role,
			PropChange::Set(Prop::Selected(selected)) => {
				self.turn(PropId::Selected, selected == Some(true));
			}
			PropChange::Set(Prop::ImageSource(source)) => source.clone_into(&mut self.image),
			PropChange::Set(Prop::SvgPath(path)) => {
				self.icon = path.map_or_else(String::new, |path| path.data.to_owned());
			}
			PropChange::Set(Prop::Background(color)) => self.background = Some(color.0),
			PropChange::Set(Prop::BorderColor(color)) => self.border_color = Some(color.0),
			PropChange::Set(Prop::Opacity(opacity)) => self.turn(PropId::Opacity, opacity < 1.),
			PropChange::Set(
				Prop::Height(Length::Dp(height)) | Prop::MinHeight(Length::Dp(height)),
			) => {
				self.height = Some(height);
			}
			PropChange::Set(Prop::TextRuns(runs)) => {
				let images = runs.iter().filter_map(|run| {
					let image = run.image?;
					let image = TextImage {
						source: image.source.to_owned(),
						width: image.width,
						height: image.height,
						background: image.background.map(|color| color.0),
						overlay: image.overlay,
					};
					Some((run.start..run.end, image))
				});
				self.images = images.collect();
				self.painted = runs.iter().filter_map(painted).collect();
				self.styled = runs.iter().filter_map(styled).collect();
			}
			PropChange::Set(Prop::ClickableRanges(ranges)) => {
				self.links = ranges.iter().map(|range| range.start..range.end).collect();
			}
			PropChange::Set(Prop::Clickable(on)) => self.turn(PropId::Clickable, on),
			PropChange::Set(Prop::BorderLeftWidth(width)) => {
				self.turn(PropId::BorderLeftWidth, width > 0.);
			}
			PropChange::Set(Prop::LongPressable(on)) => self.turn(PropId::LongPressable, on),
			PropChange::Set(Prop::Disabled(on)) => self.turn(PropId::Disabled, on),
			PropChange::Set(Prop::InputDisabled(on)) => self.turn(PropId::InputDisabled, on),
			PropChange::Reset(PropId::Text) => self.text.clear(),
			PropChange::Reset(PropId::SvgPath) => self.icon.clear(),
			PropChange::Reset(PropId::Background) => self.background = None,
			PropChange::Reset(PropId::BorderColor) => self.border_color = None,
			PropChange::Reset(PropId::AccessibilityLabel) => self.label.clear(),
			PropChange::Reset(PropId::TextRuns) => {
				self.images.clear();
				self.painted.clear();
				self.styled.clear();
			}
			PropChange::Reset(PropId::ClickableRanges) => self.links.clear(),
			PropChange::Reset(prop) => self.turn(prop, false),
			PropChange::Set(_) | PropChange::Bind(_) => {}
		}
	}
}

fn painted(run: TextRun<'_>) -> Option<(Range<u32>, Painted)> {
	let shadows = run.shadows.iter().len();
	if run.paint.is_none() && shadows == 0 {
		return None;
	}
	let painted = Painted {
		paint: run.paint.map(|paint| paint.kind),
		source: run
			.paint
			.map_or_else(String::new, |paint| paint.source.to_owned()),
		shadows,
	};
	Some((run.start..run.end, painted))
}

fn styled(run: TextRun<'_>) -> Option<(Range<u32>, Styled)> {
	if run.text_color.is_none() && run.font_weight.is_none() {
		return None;
	}
	let styled = Styled {
		color: run.text_color.map(|color| color.0),
		is_bold: run.font_weight.is_some_and(|weight| weight >= 700.),
	};
	Some((run.start..run.end, styled))
}

/// A window as the host has it. The host asks for every row of its lists.
pub struct Screen {
	pub app: TestApp,
	views: HashMap<NodeId, View>,
	root: Option<NodeId>,
	/// How often a list was scrolled to its end, a frame at a time.
	pub jumps: usize,
}

impl Screen {
	pub fn new(app: TestApp) -> Self {
		let mut screen = Self {
			app,
			views: HashMap::new(),
			root: None,
			jumps: 0,
		};
		screen.sync();
		screen
	}

	/// Takes in what the app has told the host since the last call, and asks for what is missing.
	pub fn sync(&mut self) {
		self.app.run_until_parked();
		loop {
			let batches = self.app.take_batches();
			for bytes in &batches {
				for op in Batch::parse(bytes).unwrap().ops() {
					self.apply(op);
				}
			}
			let wants_rows = |view: &View| view.rows.iter().any(Option::is_none);
			let list = self.views.iter().find(|(_, view)| wants_rows(view));
			let Some((&list, view)) = list else {
				break;
			};
			let rows = u32::try_from(view.rows.len()).unwrap();
			self.app.list_range(list, view.version, 0..rows);
		}
	}

	fn apply(&mut self, op: Op<'_>) {
		match op {
			Op::Create { node, kind } => {
				let view = View {
					kind: Some(kind),
					..View::default()
				};
				self.views.insert(node, view);
			}
			Op::Delete { node } => {
				self.views.remove(&node);
			}
			Op::SetRoot { node } => self.root = Some(node),
			Op::SetChildren { node, children } => {
				self.view_mut(node).children = children.collect();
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
			Op::ListAnimateScrollTo {
				node, version, row, ..
			} => {
				let view = self.view_mut(node);
				view.version = version;
				if usize::try_from(row).unwrap() == view.rows.len() {
					self.jumps += 1;
				}
			}
			Op::ListScrollToStart { node, version } => self.view_mut(node).version = version,
			Op::SetText {
				node, base, text, ..
			} => {
				let view = self.view_mut(node);
				view.version = base;
				text.clone_into(&mut view.text);
			}
			_ => {}
		}
	}

	fn view_mut(&mut self, node: NodeId) -> &mut View {
		self.views.get_mut(&node).unwrap()
	}

	/// The views within `top`, from the top of the screen, each with those that it is in.
	fn within(&self, top: NodeId) -> Vec<(NodeId, Vec<NodeId>)> {
		let mut found = Vec::new();
		let mut waiting = vec![(top, Vec::new())];
		while let Some((node, around)) = waiting.pop() {
			let view = &self.views[&node];
			let mut path = around.clone();
			path.push(node);
			let inside = view.children.iter().chain(view.rows.iter().flatten());
			waiting.extend(inside.rev().map(|&child| (child, path.clone())));
			found.push((node, around));
		}
		found
	}

	fn shown(&self) -> Vec<(NodeId, Vec<NodeId>)> {
		self.root.map_or_else(Vec::new, |root| self.within(root))
	}

	pub fn view(&self, node: NodeId) -> &View {
		&self.views[&node]
	}

	/// The one view shown that `matches`.
	pub fn only(&self, matches: impl Fn(&View) -> bool) -> NodeId {
		let shown = self.shown().into_iter().map(|(node, _)| node);
		let found: Vec<_> = shown.filter(|node| matches(self.view(*node))).collect();
		assert_eq!(found.len(), 1, "one view matches among {:?}", self.texts());
		found[0]
	}

	/// The views shown, from the top.
	pub fn views(&self) -> Vec<&View> {
		self.shown()
			.into_iter()
			.map(|(node, _)| self.view(node))
			.collect()
	}

	/// The texts shown, from the top.
	pub fn texts(&self) -> Vec<&str> {
		self.texts_of(self.shown())
	}

	/// The views shown within the one that has the test tag `tag`.
	pub fn views_in(&self, tag: &str) -> Vec<&View> {
		let top = self.app.find_tag(tag);
		let nodes = top.map_or_else(Vec::new, |top| self.within(top));
		nodes.into_iter().map(|(node, _)| self.view(node)).collect()
	}

	/// The texts shown within the view that has the test tag `tag`.
	pub fn texts_in(&self, tag: &str) -> Vec<&str> {
		let top = self.app.find_tag(tag);
		self.texts_of(top.map_or_else(Vec::new, |top| self.within(top)))
	}

	fn texts_of(&self, nodes: Vec<(NodeId, Vec<NodeId>)>) -> Vec<&str> {
		let texts = nodes
			.into_iter()
			.map(|(node, _)| self.view(node).text.as_str());
		texts.filter(|text| !text.is_empty()).collect()
	}

	/// Whether a view has the test tag `tag`.
	pub fn has(&self, tag: &str) -> bool {
		self.app.find_tag(tag).is_some()
	}

	/// The first view shown with this text.
	pub fn view_that_says(&self, text: &str) -> Option<&View> {
		let mut shown = self.shown().into_iter().map(|(node, _)| self.view(node));
		shown.find(|view| view.text == text)
	}

	/// Whether a view says `text` or is labelled so.
	pub fn says(&self, text: &str) -> bool {
		let mut shown = self.shown().into_iter();
		shown.any(|(node, _)| {
			let view = self.view(node);
			view.text == text || view.label == text
		})
	}

	/// The innermost view that says `text` or is in one that does, and for which `prop` is on.
	fn target(&self, text: &str, prop: PropId) -> NodeId {
		let mut targets = self.shown().into_iter().filter_map(|(node, around)| {
			let view = self.view(node);
			let says = view.text == text || view.label == text;
			let path = iter::once(node).chain(around.into_iter().rev());
			says.then_some(path)?
				.into_iter()
				.find(|&node| self.view(node).is(prop))
		});
		let target = targets.next();
		target.unwrap_or_else(|| panic!("{text:?} has {prop:?} among {:?}", self.texts()))
	}

	/// Whether the view that says `text`, or one that it is in, has `prop` on.
	pub fn is_within(&self, text: &str, prop: PropId) -> bool {
		let mut shown = self.shown().into_iter();
		shown.any(|(node, around)| {
			self.view(node).text == text
				&& iter::once(node)
					.chain(around)
					.any(|node| self.view(node).is(prop))
		})
	}

	/// The views in the innermost one with `prop` on that `text` is in, from that one on.
	pub fn views_around(&self, text: &str, prop: PropId) -> Vec<&View> {
		let around = self.within(self.target(text, prop));
		around
			.into_iter()
			.map(|(node, _)| self.view(node))
			.collect()
	}

	/// Whether the button that says `text` can't be used.
	pub fn is_disabled(&self, text: &str) -> bool {
		self.view(self.only(|view| view.label == text))
			.is(PropId::Disabled)
	}

	/// The view that takes a tap on the one that says `text` or is labelled so.
	pub fn taps(&self, text: &str) -> NodeId {
		self.target(text, PropId::Clickable)
	}

	/// Taps the view that says `text` or is labelled so.
	pub fn tap(&mut self, text: &str) {
		self.app.click(self.taps(text));
		self.sync();
	}

	/// Taps the part `link` of the text that has it.
	pub fn tap_link(&mut self, link: &str) {
		let node = self.only(|view| view.links().iter().any(|part| part == link));
		let links = self.view(node).links();
		let index = links.iter().position(|part| part == link).unwrap();
		self.app.click_text(node, u32::try_from(index).unwrap());
		self.sync();
	}

	pub fn long_press(&mut self, text: &str) {
		let target = self.target(text, PropId::LongPressable);
		self.app.long_press(target, 0., 0.);
		self.sync();
	}

	/// Whether nothing that says `text` takes a long press.
	pub fn ignores_long_press(&self, text: &str) -> bool {
		let mut shown = self.shown().into_iter();
		!shown.any(|(node, around)| {
			self.view(node).text == text
				&& iter::once(node)
					.chain(around)
					.any(|node| self.view(node).is(PropId::LongPressable))
		})
	}

	/// The input that the user writes in.
	pub fn composer(&self) -> &View {
		self.view(self.app.find_tag("composer").unwrap())
	}

	/// Has the user change what they write to `text`.
	pub fn write(&mut self, text: &str) {
		let input = self.app.find_tag("composer").unwrap();
		let view = self.view_mut(input);
		view.version += 1;
		text.clone_into(&mut view.text);
		let revision = view.version;
		self.app.edit_text(input, revision, text);
		self.sync();
	}

	/// Has the user send what they wrote with the keyboard.
	pub fn submit(&mut self) {
		let input = self.app.find_tag("composer").unwrap();
		let view = self.view(input);
		let (revision, text) = (view.version, view.text.clone());
		self.app.submit_text(input, revision, &text);
		self.sync();
	}

	/// Scrolls the messages to their start, or to their end if `is_at_end`.
	pub fn scroll(&mut self, is_at_end: bool) {
		let shown = self.shown().into_iter().map(|(node, _)| node);
		let mut lists = shown.filter(|&node| self.view(node).kind == Some(NodeKind::List));
		let list = lists.next().unwrap();
		let version = self.view(list).version;
		if is_at_end {
			self.app.list_at_start(list, version, 0..1);
		} else {
			self.app.list_scroll(list, version, 0..1, 0.);
		}
		self.sync();
	}

	/// Waits until what is shown meets `condition`.
	#[track_caller]
	pub fn until(&mut self, condition: impl Fn(&Self) -> bool) {
		let started = Instant::now();
		loop {
			self.sync();
			if condition(self) {
				return;
			}
			assert!(
				started.elapsed() < LIMIT,
				"still shown: {:#?}",
				self.texts()
			);
			thread::sleep(Duration::from_millis(5));
		}
	}
}
