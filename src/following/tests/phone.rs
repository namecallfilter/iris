use std::collections::HashMap;
use std::iter;
use std::ops::Range;

use gpui::components::Theme;
use gpui::material_symbols::MaterialSymbols;
use gpui::native::{DragEnded, NodeId, TestApp, ValueId};
use gpui::prelude::*;
use gpui::{App, Entity, WindowOptions};
use gpui_native_wire::{Batch, Op, Prop, PropChange, PropId};

use crate::ui::theme;

/// A phone that shows the app, tall enough to have a view for every row of a list.
pub struct Phone {
	pub app: TestApp,
	root: Option<NodeId>,
	views: HashMap<NodeId, View>,
}

#[derive(Debug, Default)]
pub struct View {
	children: Vec<NodeId>,
	list: Option<List>,
	pub text: String,
	pub label: String,
	pub image: String,
	pub has_gradient: bool,
	takes_taps: bool,
	pulls: Option<ValueId>,
}

#[derive(Debug, Default)]
struct List {
	version: u32,
	rows: Vec<Option<NodeId>>,
	/// The row that the app last scrolled the list to.
	first: u32,
}

impl View {
	fn set(&mut self, change: PropChange<'_>) {
		match change {
			PropChange::Set(Prop::Text(text)) => text.clone_into(&mut self.text),
			PropChange::Set(Prop::AccessibilityLabel(label)) => label.clone_into(&mut self.label),
			PropChange::Set(Prop::ImageSource(source)) => source.clone_into(&mut self.image),
			PropChange::Set(Prop::BackgroundGradient(gradient)) => {
				self.has_gradient = gradient.is_some();
			}
			PropChange::Set(Prop::Clickable(clickable)) => self.takes_taps = clickable,
			PropChange::Set(Prop::Drag(drag)) => self.pulls = drag.map(|drag| drag.value),
			PropChange::Reset(PropId::Text) => self.text.clear(),
			PropChange::Reset(PropId::AccessibilityLabel) => self.label.clear(),
			PropChange::Reset(PropId::ImageSource) => self.image.clear(),
			PropChange::Reset(PropId::BackgroundGradient) => self.has_gradient = false,
			PropChange::Reset(PropId::Clickable) => self.takes_taps = false,
			PropChange::Reset(PropId::Drag) => self.pulls = None,
			_ => {}
		}
	}
}

impl Phone {
	/// Opens the app with the view that `view` makes.
	pub fn new<V: Render>(view: impl FnOnce(&mut App) -> Entity<V>) -> Self {
		let mut app = TestApp::with_assets(MaterialSymbols);
		app.update(|cx| {
			Theme::set(theme(), cx);
			let view = view(cx);
			cx.open_window(WindowOptions::default(), |_, _| view)
		})
		.unwrap();
		let mut phone = Self {
			app,
			root: None,
			views: HashMap::new(),
		};
		phone.sync();
		phone
	}

	/// Shows what the app has sent, and asks for the rows that are missing.
	pub fn sync(&mut self) {
		loop {
			for bytes in self.app.take_batches() {
				for op in Batch::parse(&bytes).unwrap().ops() {
					self.apply(op);
				}
			}
			let mut lists = self.views.iter().filter_map(|(&node, view)| {
				let list = view.list.as_ref()?;
				list.rows.contains(&None).then_some((node, list))
			});
			let Some((node, list)) = lists.next() else {
				return;
			};
			let rows = 0..u32::try_from(list.rows.len()).unwrap();
			self.app.list_range(node, list.version, rows);
		}
	}

	fn apply(&mut self, op: Op<'_>) {
		match op {
			Op::Create { node, .. } => {
				self.views.insert(node, View::default());
			}
			Op::Delete { node } => {
				self.views.remove(&node);
			}
			Op::SetRoot { node } => self.root = Some(node),
			Op::SetChildren { node, children } => self.view(node).children = children.collect(),
			Op::SetProps { node, props } => {
				let view = self.view(node);
				props.into_iter().for_each(|change| view.set(change));
			}
			Op::ListSplice {
				node,
				version,
				start,
				removed,
				inserted,
			} => {
				let list = self.view(node).list.get_or_insert_default();
				list.version = version;
				let start = usize::try_from(start).unwrap();
				let end = start + usize::try_from(removed).unwrap();
				let inserted = iter::repeat_n(None, usize::try_from(inserted).unwrap());
				list.rows.splice(start..end, inserted);
			}
			Op::ListRows { node, start, rows } => {
				let list = self.view(node).list.get_or_insert_default();
				for (at, row) in (usize::try_from(start).unwrap()..).zip(rows) {
					list.rows[at] = Some(row);
				}
			}
			Op::ListScrollTo {
				node, version, row, ..
			} => self.scrolled(node, version, row),
			Op::ListScrollToStart { node, version } => self.scrolled(node, version, 0),
			_ => {}
		}
	}

	fn scrolled(&mut self, node: NodeId, version: u32, first: u32) {
		let list = self.view(node).list.get_or_insert_default();
		list.version = version;
		list.first = first;
	}

	fn view(&mut self, node: NodeId) -> &mut View {
		self.views.get_mut(&node).unwrap()
	}

	/// The views shown from the top, each before those in it, with the innermost that takes a
	/// tap on it.
	fn shown(&self) -> Vec<(&View, Option<NodeId>)> {
		let mut shown = Vec::new();
		let mut waiting = vec![(self.root.unwrap(), None)];
		while let Some((node, taken_by)) = waiting.pop() {
			let view = &self.views[&node];
			let taken_by = if view.takes_taps {
				Some(node)
			} else {
				taken_by
			};
			shown.push((view, taken_by));
			let rows = view.list.iter().flat_map(|list| list.rows.iter().flatten());
			let inside = view.children.iter().chain(rows).copied();
			let mut inside: Vec<_> = inside.map(|node| (node, taken_by)).collect();
			inside.reverse();
			waiting.append(&mut inside);
		}
		shown
	}

	/// How many of the views shown `matches`.
	pub fn count(&self, matches: impl Fn(&View) -> bool) -> usize {
		let shown = self.shown();
		shown.iter().filter(|(view, _)| matches(view)).count()
	}

	/// Whether a view is shown that a screen reader calls `label`.
	pub fn has_label(&self, label: &str) -> bool {
		self.count(|view| view.label == label) > 0
	}

	/// The texts shown, from the top.
	pub fn texts(&self) -> Vec<&str> {
		let shown = self.shown().into_iter();
		shown
			.map(|(view, _)| view.text.as_str())
			.filter(|text| !text.is_empty())
			.collect()
	}

	pub fn has_text(&self, text: &str) -> bool {
		self.texts().contains(&text)
	}

	/// Taps the first view that says `text`.
	pub fn tap(&mut self, text: &str) {
		let shown = self.shown();
		let (_, taken_by) = shown.iter().find(|(view, _)| view.text == text).unwrap();
		let node = taken_by.unwrap();
		self.app.click(node);
		self.sync();
	}

	/// Pulls the content all the way down.
	pub fn pull(&mut self) {
		let pulled = self.shown().iter().find_map(|(view, _)| view.pulls);
		let ended = DragEnded::Settled {
			snap: None,
			number: 1.,
		};
		self.app.drag_ended(pulled.unwrap(), ended);
		self.sync();
	}

	/// Scrolls the list until its rows `in_sight` are.
	pub fn scroll(&mut self, in_sight: Range<u32>) {
		let (node, &List { version, .. }) = self.list();
		self.app.list_scroll(node, version, in_sight, 0.);
		self.sync();
	}

	/// The row that the app last scrolled the list to.
	pub fn first_row(&self) -> u32 {
		self.list().1.first
	}

	fn list(&self) -> (NodeId, &List) {
		let mut views = self.views.iter();
		let list = views.find_map(|(&node, view)| Some((node, view.list.as_ref()?)));
		list.unwrap()
	}
}
