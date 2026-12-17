use std::time::Duration;

/// A place in a video, as in `1:02:03` and `4:05`.
pub fn clock(position: Duration) -> String {
	let seconds = position.as_secs();
	let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
	if hours > 0 {
		format!("{hours}:{minutes:02}:{seconds:02}")
	} else {
		format!("{minutes}:{seconds:02}")
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn hours_are_only_shown_if_there_are_any() {
		for (seconds, shown) in [
			(0, "0:00"),
			(245, "4:05"),
			(3_599, "59:59"),
			(3_723, "1:02:03"),
			(172_800, "48:00:00"),
		] {
			assert_eq!(clock(Duration::from_secs(seconds)), shown);
		}
	}
}
