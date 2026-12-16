//! How many are watching.

use gpui::prelude::*;
use gpui::{Div, Pixels, div};

use super::live_red;

/// `count` in at most four digits and a letter, as in `1.2K` and `34M`.
#[must_use]
pub fn compact_count(count: u64) -> String {
	let (unit, letter) = match count {
		0..1_000 => return count.to_string(),
		1_000..999_950 => (1_000, 'K'),
		999_950.. => (1_000_000, 'M'),
	};
	let tenths = (count / (unit / 100) + 5) / 10;
	match (tenths / 10, tenths % 10) {
		(whole, 0) => format!("{whole}{letter}"),
		(whole, tenth) => format!("{whole}.{tenth}{letter}"),
	}
}

/// The dot that says that something is live, `size` across.
#[must_use]
pub fn live_dot(size: Pixels) -> Div {
	div().flex_none().size(size).rounded_full().bg(live_red())
}

#[cfg(test)]
mod tests {
	use super::compact_count;

	#[test]
	fn counts_are_rounded_to_a_tenth_of_their_unit() {
		for (count, shown) in [
			(0, "0"),
			(999, "999"),
			(1_000, "1K"),
			(1_249, "1.2K"),
			(1_250, "1.3K"),
			(999_949, "999.9K"),
			(999_950, "1M"),
			(34_560_000, "34.6M"),
		] {
			assert_eq!(compact_count(count), shown);
		}
	}
}
