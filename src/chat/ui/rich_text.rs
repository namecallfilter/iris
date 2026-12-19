use std::ops::Range;
use std::rc::Rc;

use gpui::android::{InlineImage, StyledTextExt};
use gpui::{ElementId, HighlightStyle, InteractiveText, StyledText};

use super::handlers::Handlers;

/// A text with pictures, styles and parts that can be tapped.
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
		let text = StyledText::new(self.text)
			.with_highlights(self.highlights)
			.with_inline_images(self.images);
		let mut ranges = Vec::new();
		let mut taps = Vec::new();
		for (range, target) in self.targets {
			let (handler, argument) = match target {
				Target::User(login) => (&handlers.tap_username, login),
				Target::Url(url) => (&handlers.open_url, url),
			};
			if let Some(handler) = handler {
				ranges.push(range);
				taps.push((Rc::clone(handler), argument));
			}
		}
		InteractiveText::new(id, text).on_click(ranges, move |index, window, cx| {
			let (handler, argument) = &taps[index];
			handler(argument, window, cx);
		})
	}
}
