//! The time that Twitch's servers state in their playlists.

use std::ops::RangeInclusive;

use super::playlist::{DATE_RANGE, parse_attributes, parse_seconds_as_ms, tag_value};

const SESSION_DATA: &str = "#EXT-X-SESSION-DATA:";
/// From 2001 to 2286, outside of which a value is not a time in seconds.
const PLAUSIBLE_TIMES_MS: RangeInclusive<i64> = 1_000_000_000_000..=10_000_000_000_000;

/// The first server time in `playlist`, in milliseconds since the Unix epoch.
pub(super) fn find_server_time_ms(playlist: &str) -> Option<i64> {
	playlist.lines().find_map(server_time_ms)
}

fn server_time_ms(line: &str) -> Option<i64> {
	let seconds = if let Some(list) = tag_value(line, DATE_RANGE) {
		parse_attributes(list).remove("X-SERVER-TIME")
	} else {
		let mut attributes = parse_attributes(tag_value(line, SESSION_DATA)?);
		attributes
			.get("DATA-ID")
			.is_some_and(|id| id.eq_ignore_ascii_case("SERVER-TIME"))
			.then(|| attributes.remove("VALUE"))
			.flatten()
	}?;
	parse_seconds_as_ms(&seconds).filter(|time_ms| PLAUSIBLE_TIMES_MS.contains(time_ms))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reads_both_tags_that_twitch_states_the_time_in() {
		assert_eq!(
			find_server_time_ms(
				"#EXTM3U\n#EXT-X-SESSION-DATA:DATA-ID=\"SERVER-TIME\",VALUE=\"1783659939.38\"",
			),
			Some(1_783_659_939_380),
		);
		assert_eq!(
			find_server_time_ms(
				"#EXT-X-DATERANGE:ID=\"playlist-creation\",X-SERVER-TIME=\"1783659939.62\"",
			),
			Some(1_783_659_939_620),
		);
	}

	#[test]
	fn rejects_other_session_data_and_implausible_times() {
		for line in [
			"#EXT-X-SESSION-DATA:DATA-ID=\"REGION\",VALUE=\"1783659939.38\"",
			"#EXT-X-DATERANGE:ID=\"playlist-creation\",X-SERVER-TIME=\"12\"",
			"#EXT-X-DATERANGE:ID=\"playlist-creation\",X-SERVER-TIME=\"NaN\"",
			"#EXT-X-DATERANGE:ID=\"playlist-creation\",X-SERVER-TIME=\"1e300\"",
		] {
			assert_eq!(find_server_time_ms(line), None, "{line}");
		}
	}
}
