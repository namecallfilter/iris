//! How numbers and failures are told to the user.

use gpui::SharedString;

use crate::api::ApiError;

/// `number` with its thousands apart, as in `1,234,567`.
pub(super) fn grouped(number: u64) -> String {
	let digits = number.to_string();
	let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
	for (at, digit) in digits.char_indices() {
		if at > 0 && (digits.len() - at).is_multiple_of(3) {
			grouped.push(',');
		}
		grouped.push(digit);
	}
	grouped
}

/// The percentage that `part` is of `total`, rounded. It is 0 if there is no total.
pub(super) fn percent(part: u64, total: u64) -> u8 {
	let Some(thousandths) = u128::from(part)
		.saturating_mul(1000)
		.checked_div(total.into())
	else {
		return 0;
	};
	u8::try_from((thousandths + 5) / 10).map_or(100, |percent| percent.min(100))
}

/// What a point on an outcome with `points` of the `total` pays back if it wins, as in `1:2.50`.
pub(super) fn return_ratio(points: u64, total: u64) -> String {
	let hundredths = u128::from(total)
		.saturating_mul(100)
		.checked_div(points.into());
	match hundredths {
		None => "–".to_owned(),
		Some(hundredths) => format!("1:{}.{:02}", hundredths / 100, hundredths % 100),
	}
}

/// Says that `what` failed and, as far as that helps the user, why. The log has the rest of
/// `error`.
pub(super) fn failure(what: &str, error: &ApiError) -> SharedString {
	log::warn!("{what} {error}");
	let why = match error {
		ApiError::Transport(_) => "Twitch could not be reached.",
		ApiError::Rejected {
			code: Some(code), ..
		} => return format!("{what} Twitch refused it ({code}).").into(),
		_ => "Twitch answered with an error.",
	};
	format!("{what} {why}").into()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn thousands_are_apart() {
		for (number, shown) in [
			(0, "0"),
			(999, "999"),
			(1_000, "1,000"),
			(250_000, "250,000"),
			(1_234_567, "1,234,567"),
		] {
			assert_eq!(grouped(number), shown);
		}
	}

	#[test]
	fn percentages_are_rounded_and_never_over_a_hundred() {
		for (part, total, shown) in [
			(0, 0, 0),
			(3, 0, 0),
			(1, 3, 33),
			(2, 3, 67),
			(3, 3, 100),
			(4, 3, 100),
			(u64::MAX, u64::MAX, 100),
		] {
			assert_eq!(percent(part, total), shown, "{part} of {total}");
		}
	}

	#[test]
	fn an_outcome_without_points_has_no_ratio() {
		assert_eq!(return_ratio(0, 100), "–");
		assert_eq!(return_ratio(40, 100), "1:2.50");
		assert_eq!(return_ratio(100, 100), "1:1.00");
	}
}
