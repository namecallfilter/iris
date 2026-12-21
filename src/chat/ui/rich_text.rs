use std::ops::Range;
use std::rc::Rc;

use gpui::android::{InlineImage, StyledTextExt};
use gpui::{ElementId, HighlightStyle, InteractiveText, StyledText};

use super::super::assets::AssetInfo;
use super::direction::left_to_right_mark;
use super::handlers::{AssetHandler, Handlers, TextHandler};

/// A text with pictures, styles and parts that can be tapped, which goes from left to right.
#[derive(Default)]
pub struct RichText {
	text: String,
	highlights: Vec<(Range<usize>, HighlightStyle)>,
	images: Vec<(Range<usize>, InlineImage)>,
	targets: Vec<(Range<usize>, Target)>,
}

/// What a tap on a part of a text leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
	/// The user who has this login.
	User(String),
	Url(String),
	/// A badge or an emote, which its sheet tells of.
	Asset(AssetInfo),
}

/// A target, and what a tap on it calls.
enum Tap {
	Text(TextHandler, String),
	Asset(AssetHandler, AssetInfo),
}

impl RichText {
	pub fn push(&mut self, text: &str) {
		self.text.push_str(text);
	}

	pub fn push_styled(&mut self, text: &str, style: HighlightStyle) {
		let range = self.append(text);
		if !range.is_empty() && style != HighlightStyle::default() {
			self.highlights.push((range, style));
		}
	}

	/// Adds `text` in `style`, which leads to `target`.
	pub fn push_target(&mut self, text: &str, style: HighlightStyle, target: Target) {
		let start = self.text.len();
		self.push_styled(text, style);
		self.targets.push((start..self.text.len(), target));
	}

	/// Adds `image`, which a screen reader reads as `description`.
	pub fn push_image(&mut self, description: &str, image: InlineImage) {
		let range = self.append(description);
		if !range.is_empty() {
			self.images.push((range, image));
		}
	}

	/// Adds `image`, which a screen reader reads as `description`, and which leads to `target`.
	pub fn push_image_target(&mut self, description: &str, image: InlineImage, target: Target) {
		let start = self.text.len();
		self.push_image(description, image);
		self.targets.push((start..self.text.len(), target));
	}

	/// Adds `overlay`, which is drawn over the image before it and takes no room, as
	/// [`push_image_target`](Self::push_image_target) does. A tap on the pictures of a stack leads
	/// to the target of the one on top, as the others are under it.
	pub fn push_overlay_target(&mut self, description: &str, overlay: InlineImage, target: Target) {
		let start = self.text.len();
		self.push_image(description, overlay);
		let end = self.text.len();
		match self.targets.last_mut() {
			Some((range, under)) if range.end == start => {
				range.end = end;
				*under = target;
			}
			_ => self.targets.push((start..end, target)),
		}
	}

	/// Whether a picture is the last thing in the text.
	pub fn ends_with_image(&self) -> bool {
		let last = self.images.last();
		last.is_some_and(|(range, _)| range.end == self.text.len())
	}

	fn append(&mut self, text: &str) -> Range<usize> {
		let start = self.text.len();
		self.text.push_str(text);
		start..self.text.len()
	}

	/// The text, whose targets can be tapped if `handlers` has something for them.
	pub fn into_element(self, id: impl Into<ElementId>, handlers: &Handlers) -> InteractiveText {
		let mark = left_to_right_mark(&self.text);
		let marked = |range: Range<usize>| range.start + mark.len()..range.end + mark.len();
		let highlights = self.highlights.into_iter();
		let images = self.images.into_iter();
		let text = StyledText::new(format!("{mark}{}", self.text))
			.with_highlights(highlights.map(|(range, style)| (marked(range), style)))
			.with_inline_images(images.map(|(range, image)| (marked(range), image)));
		let mut ranges = Vec::new();
		let mut taps = Vec::new();
		for (range, target) in self.targets {
			let text = |handler: &Option<TextHandler>, argument| {
				let handler = handler.as_ref()?;
				Some(Tap::Text(Rc::clone(handler), argument))
			};
			let tap = match target {
				Target::User(login) => text(&handlers.tap_username, login),
				Target::Url(url) => text(&handlers.open_url, url),
				Target::Asset(asset) => (handlers.open_asset.as_ref())
					.map(|handler| Tap::Asset(Rc::clone(handler), asset)),
			};
			if let Some(tap) = tap {
				ranges.push(marked(range));
				taps.push(tap);
			}
		}
		InteractiveText::new(id, text).on_click(ranges, move |index, window, cx| {
			match &taps[index] {
				Tap::Text(handler, argument) => handler(argument, window, cx),
				Tap::Asset(handler, asset) => handler(asset, window, cx),
			}
		})
	}
}
