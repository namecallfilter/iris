use std::time::Duration;

/// A place in a video, as in `1:02:03` and `4:05`.
pub fn clock(position: Duration) -> String {
	match hours_minutes_seconds(position) {
		(0, minutes, seconds) => format!("{minutes}:{seconds:02}"),
		_ => long_clock(position),
	}
}

/// A time with its hours even if there are none, as in `1:02:03` and `0:04:05`, which is how long a
/// stream has been live.
pub fn long_clock(time: Duration) -> String {
	let (hours, minutes, seconds) = hours_minutes_seconds(time);
	format!("{hours}:{minutes:02}:{seconds:02}")
}

fn hours_minutes_seconds(time: Duration) -> (u64, u64, u64) {
	let seconds = time.as_secs();
	(seconds / 3600, seconds / 60 % 60, seconds % 60)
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

	#[test]
	fn a_long_clock_always_has_hours() {
		for (seconds, shown) in [
			(0, "0:00:00"),
			(252, "0:04:12"),
			(5_025, "1:23:45"),
			(172_800, "48:00:00"),
		] {
			assert_eq!(long_clock(Duration::from_secs(seconds)), shown);
		}
	}
}
