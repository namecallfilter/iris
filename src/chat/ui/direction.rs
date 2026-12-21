//! Keeps what a chat shows from left to right, as Twitch does, whatever languages are in it.
//!
//! Text whose letters are all in ASCII stays as it is: none of them goes from right to left, and
//! Android lays out faster what has no marks.

use std::borrow::Cow;

/// The left-to-right mark, which is not seen. Android lays a paragraph out in the direction of the
/// first letter in it that is not in an isolate, and this counts as a left-to-right one.
const LEFT_TO_RIGHT_MARK: &str = "\u{200E}";
/// Starts a part of a text that has the direction of its own first letter, and that the text around
/// it takes for a single character without a direction.
const FIRST_STRONG_ISOLATE: char = '\u{2068}';
const POP_DIRECTIONAL_ISOLATE: char = '\u{2069}';

/// What goes before `text` for its paragraph to start at the left.
pub fn left_to_right_mark(text: &str) -> &'static str {
	if has_only_ascii_letters(text) {
		""
	} else {
		LEFT_TO_RIGHT_MARK
	}
}

/// `name` for the middle of a text, which stays in order around it.
pub fn isolated(name: &str) -> Cow<'_, str> {
	if has_only_ascii_letters(name) {
		Cow::Borrowed(name)
	} else {
		Cow::Owned(format!(
			"{FIRST_STRONG_ISOLATE}{name}{POP_DIRECTIONAL_ISOLATE}"
		))
	}
}

/// `name` for a paragraph of its own, which starts at the left.
#[must_use]
pub fn lone_name(name: &str) -> String {
	format!("{}{}", left_to_right_mark(name), isolated(name))
}

/// Whether every letter in `text` is in ASCII.
fn has_only_ascii_letters(text: &str) -> bool {
	text.chars().all(|c| c.is_ascii() || !c.is_alphabetic())
}
