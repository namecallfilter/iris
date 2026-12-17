//! What master and media playlists have in common.

use std::collections::HashMap;
use std::time::Duration;

use jiff::Timestamp;
use thiserror::Error;

pub(super) const DATE_RANGE: &str = "#EXT-X-DATERANGE:";
pub(super) const STREAM_INF: &str = "#EXT-X-STREAM-INF:";

/// Why a response can't be played as the playlist that was asked for.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub(super) enum PlaylistError {
	#[error("the response is not an HLS playlist")]
	NotAPlaylist,
	#[error("the master playlist has no variant that this device can decode")]
	NoVariants,
	#[error("the response is a master playlist instead of a media playlist")]
	NotAMediaPlaylist,
	#[error("the media playlist has a missing, repeated or malformed sequence number")]
	InvalidSequence,
	#[error("the media playlist has a segment without a duration or an address")]
	MalformedSegment,
	#[error("the media playlist has no segments")]
	NoSegments,
	#[error("the live stream has already ended")]
	Ended,
}

pub(super) fn is_header(line: Option<&str>) -> bool {
	line.is_some_and(|line| line.trim().eq_ignore_ascii_case("#EXTM3U"))
}

/// What follows `tag` on a line that starts with it.
pub(super) fn tag_value<'a>(line: &'a str, tag: &str) -> Option<&'a str> {
	let (start, value) = line.split_at_checked(tag.len())?;
	start.eq_ignore_ascii_case(tag).then_some(value)
}

/// Reads an attribute list, such as `ID="ad",DURATION=15`, with the names in upper case.
pub(super) fn parse_attributes(list: &str) -> HashMap<String, String> {
	let mut attributes = HashMap::new();
	let mut rest = list;
	loop {
		rest = rest.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
		let Some(name_end) = rest.find(['=', ',']) else {
			return attributes;
		};
		let (name, after_name) = rest.split_at(name_end);
		let Some(value) = after_name.strip_prefix('=') else {
			rest = after_name;
			continue;
		};
		let value = value.trim_start();
		let (value, after_value) = if let Some(quoted) = value.strip_prefix('"') {
			split_quoted(quoted)
		} else {
			let (value, after) = value.split_at(value.find(',').unwrap_or(value.len()));
			(value.trim_end().to_owned(), after)
		};
		let name = name.trim();
		if !name.is_empty() {
			attributes.insert(name.to_ascii_uppercase(), value);
		}
		rest = after_value
			.find(',')
			.map_or("", |comma| &after_value[comma..]);
	}
}

/// Reads a decimal number of seconds, rounded to milliseconds.
pub(super) fn parse_seconds_as_ms(seconds: &str) -> Option<i64> {
	let duration = Duration::try_from_secs_f64(seconds.trim().parse().ok()?).ok()?;
	let rounded = duration.saturating_add(Duration::from_micros(500));
	i64::try_from(rounded.as_millis()).ok()
}

/// Reads a date, as milliseconds since the Unix epoch.
pub(super) fn epoch_ms(date: &str) -> Option<i64> {
	let time: Timestamp = date.trim().parse().ok()?;
	Some(time.as_millisecond())
}

/// Splits a tag around the value of its `URI` attribute.
pub(super) fn split_uri_attribute(tag: &str) -> Option<(&str, &str, &str)> {
	const NAME: &str = "URI=\"";
	let start = tag.match_indices(NAME).find_map(|(index, _)| {
		tag[..index]
			.ends_with([':', ',', ' '])
			.then_some(index + NAME.len())
	})?;
	let end = start + tag[start..].find('"')?;
	Some((&tag[..start], &tag[start..end], &tag[end..]))
}

/// Splits text that follows an opening quote into the quoted value and what is after it.
fn split_quoted(text: &str) -> (String, &str) {
	let mut value = String::new();
	let mut characters = text.char_indices();
	while let Some((index, character)) = characters.next() {
		match character {
			'"' => return (value, &text[index + 1..]),
			'\\' => value.extend(characters.next().map(|(_, escaped)| escaped)),
			_ => value.push(character),
		}
	}
	(value, "")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reads_quoted_commas_escapes_and_bare_values() {
		let attributes = parse_attributes(
			r#"id="stitched-ad-1", X-URL="https://example.com/a,b" ,FLAG,NOTE="a \"b\"",DURATION=15.164 ,="x",OPEN="end"#,
		);
		assert_eq!(attributes["ID"], "stitched-ad-1");
		assert_eq!(attributes["X-URL"], "https://example.com/a,b");
		assert_eq!(attributes["NOTE"], r#"a "b""#);
		assert_eq!(attributes["DURATION"], "15.164");
		assert_eq!(attributes["OPEN"], "end");
		assert_eq!(attributes.len(), 5);
	}

	#[test]
	fn rounds_seconds_to_milliseconds() {
		assert_eq!(parse_seconds_as_ms(" 15.164 "), Some(15_164));
		assert_eq!(
			parse_seconds_as_ms("1783659939.62"),
			Some(1_783_659_939_620),
		);
		for invalid in ["", "x", "NaN", "-1", "1e300"] {
			assert_eq!(parse_seconds_as_ms(invalid), None, "{invalid}");
		}
	}

	#[test]
	fn matches_tags_at_the_start_of_a_line_only() {
		assert_eq!(tag_value("#extinf:2.0,live", "#EXTINF:"), Some("2.0,live"));
		assert_eq!(tag_value("#EXTIN", "#EXTINF:"), None);
		assert_eq!(tag_value("é#EXTINF:", "#EXTINF:"), None);
	}
}
