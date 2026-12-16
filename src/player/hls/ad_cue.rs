//! The ads that Twitch stitches into a live stream.

use std::cmp::Reverse;
use std::ops::RangeInclusive;
use std::time::Duration;

use jiff::Timestamp;

use super::playlist::{parse_attributes, parse_seconds_as_ms};

const AD_COUNTS: RangeInclusive<u32> = 1..=100;
const AD_DURATIONS_MS: RangeInclusive<i64> = 1..=30 * 60 * 1000;

/// One ad that is stitched into a live stream. Times are in milliseconds since the Unix epoch, on
/// the stream's own timeline.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AdCue {
	pub id: String,
	pub start_ms: i64,
	pub duration_ms: i64,
	/// The place of the ad in its break, from 0.
	pub pod_position: u32,
	/// How many ads the break has.
	pub pod_length: u32,
	/// What the ads of one break have in common.
	pub pod_id: String,
	/// How long the whole break is, if Twitch stated it.
	pub pod_filled_duration_ms: Option<i64>,
}

impl AdCue {
	/// Reads the attributes of a date range, or returns `None` if it isn't an ad.
	pub(super) fn parse(date_range: &str) -> Option<Self> {
		let attributes = parse_attributes(date_range);
		let text = |name: &str| {
			attributes
				.get(name)
				.map(|value| value.trim())
				.filter(|value| !value.is_empty())
		};
		let id = text("ID")?;
		let class = text("CLASS").unwrap_or_default();
		// Twitch marks the quarters of an ad with short ranges of their own.
		if class.eq_ignore_ascii_case("twitch-ad-quartile")
			|| attributes.contains_key("X-TV-TWITCH-AD-QUARTILE")
		{
			return None;
		}
		let is_ad = class.eq_ignore_ascii_case("twitch-stitched-ad")
			|| id.to_ascii_lowercase().starts_with("stitched-ad-");
		if !is_ad {
			return None;
		}

		let start_ms = epoch_ms(text("START-DATE")?)?;
		let duration = |name: &str| {
			text(name)
				.and_then(parse_seconds_as_ms)
				.filter(|duration_ms| AD_DURATIONS_MS.contains(duration_ms))
		};
		let duration_ms = duration("DURATION")
			.or_else(|| duration("PLANNED-DURATION"))
			.or_else(|| duration("X-TV-TWITCH-AD-DURATION"))
			.or_else(|| {
				let duration_ms = epoch_ms(text("END-DATE")?)? - start_ms;
				AD_DURATIONS_MS
					.contains(&duration_ms)
					.then_some(duration_ms)
			})?;
		let number = |name: &str| text(name).and_then(|value| value.parse::<u32>().ok());
		let pod_length = number("X-TV-TWITCH-AD-POD-LENGTH")
			.filter(|length| AD_COUNTS.contains(length))
			.unwrap_or(1);
		let pod_position = number("X-TV-TWITCH-AD-POD-POSITION")
			.filter(|position| *position < pod_length)
			.unwrap_or(0);
		let pod_id = text("X-TV-TWITCH-AD-AD-SESSION-ID")
			.or_else(|| text("X-TV-TWITCH-AD-RADS-TOKEN"))
			.or_else(|| text("X-TV-TWITCH-AD-COMMERCIAL-ID"))
			.or_else(|| text("COMMERCIAL-ID"))
			.unwrap_or(id);
		Some(Self {
			id: id.to_owned(),
			start_ms,
			duration_ms,
			pod_position,
			pod_length,
			pod_id: pod_id.to_owned(),
			pod_filled_duration_ms: duration("X-TV-TWITCH-AD-POD-FILLED-DURATION"),
		})
	}

	#[must_use]
	pub fn end_ms(&self) -> i64 {
		self.start_ms + self.duration_ms
	}
}

fn epoch_ms(date: &str) -> Option<i64> {
	let time: Timestamp = date.parse().ok()?;
	Some(time.as_millisecond())
}

/// How far playback is through an ad break.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AdProgress {
	/// Which ad of the break plays, from 1.
	pub current: u32,
	pub total: u32,
	/// How much of the break is left, rounded up to whole seconds.
	pub remaining: Duration,
}

impl AdProgress {
	/// Returns the progress at `playback_ms`, the place of the playback on the stream's timeline in
	/// milliseconds since the Unix epoch, or `None` while no ad plays.
	#[must_use]
	pub fn at(cues: &[AdCue], playback_ms: i64) -> Option<Self> {
		let active = cues
			.iter()
			.filter(|cue| (cue.start_ms..cue.end_ms()).contains(&playback_ms))
			.max_by_key(|cue| (cue.start_ms, Reverse(cue.pod_position)))?;
		let pod = || cues.iter().filter(|cue| cue.pod_id == active.pod_id);
		let pod_start_ms = pod()
			.filter(|cue| cue.pod_position == 0)
			.map(|cue| cue.start_ms)
			.min()
			.or_else(|| pod().map(|cue| cue.start_ms).min())?;
		let pod_end_ms = match pod().filter_map(|cue| cue.pod_filled_duration_ms).max() {
			Some(filled_ms) => pod_start_ms + filled_ms,
			None => pod().map(AdCue::end_ms).max()?,
		};
		let total = pod()
			.map(|cue| cue.pod_length.max(cue.pod_position + 1))
			.max()?;
		// The ads can run a fraction of a segment past the stated end of the break.
		let remaining_ms = (pod_end_ms - playback_ms).max(1).cast_unsigned();
		Some(Self {
			current: active.pod_position + 1,
			total,
			remaining: Duration::from_secs(remaining_ms.div_ceil(1000)),
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn cue(id: &str, start_ms: i64, duration_ms: i64, pod_position: u32) -> AdCue {
		AdCue {
			id: id.to_owned(),
			start_ms,
			duration_ms,
			pod_position,
			pod_length: 2,
			pod_id: "pod".to_owned(),
			pod_filled_duration_ms: None,
		}
	}

	#[test]
	fn reads_stitched_ads() {
		let parsed = AdCue::parse(
			r#"ID="stitched-ad-123",CLASS="twitch-stitched-ad",START-DATE="2026-07-10T05:05:39.621Z",DURATION=15.164,X-TV-TWITCH-AD-POD-FILLED-DURATION=45,X-TV-TWITCH-AD-POD-LENGTH="3",X-TV-TWITCH-AD-POD-POSITION="1",X-TV-TWITCH-AD-AD-SESSION-ID="pod-abc",X-TV-TWITCH-AD-URL="https://example.com/a,b""#,
		);
		assert_eq!(
			parsed,
			Some(AdCue {
				id: "stitched-ad-123".to_owned(),
				start_ms: 1_783_659_939_621,
				duration_ms: 15_164,
				pod_position: 1,
				pod_length: 3,
				pod_id: "pod-abc".to_owned(),
				pod_filled_duration_ms: Some(45_000),
			}),
		);
	}

	#[test]
	fn falls_back_to_the_end_date_and_shared_tokens() {
		let parsed = AdCue::parse(
			r#"ID="ad-1",CLASS="twitch-stitched-ad",START-DATE="2026-07-10T05:05:00+00:00",END-DATE="2026-07-10T05:05:20Z",X-TV-TWITCH-AD-RADS-TOKEN="shared""#,
		)
		.unwrap();
		assert_eq!(parsed.duration_ms, 20_000);
		assert_eq!(parsed.pod_id, "shared");
		assert_eq!((parsed.pod_position, parsed.pod_length), (0, 1));
	}

	#[test]
	fn rejects_other_ranges_and_missing_times() {
		for date_range in [
			r#"ID="chapter-1",START-DATE="2026-07-10T05:05:39Z",DURATION=10"#,
			r#"ID="stitched-ad-1",START-DATE="bad",DURATION=10"#,
			r#"ID="stitched-ad-1",START-DATE="2026-07-10T05:05:39Z""#,
			r#"ID="stitched-ad-1",START-DATE="2026-07-10T05:05:39Z",DURATION=1e300"#,
			r#"ID="stitched-ad-q",CLASS="twitch-ad-quartile",START-DATE="2026-07-10T05:05:39Z",DURATION=2"#,
			r#"ID="stitched-ad-q",CLASS="twitch-stitched-ad",START-DATE="2026-07-10T05:05:39Z",DURATION=2,X-TV-TWITCH-AD-QUARTILE=1"#,
			r#"ID="tracking-1",START-DATE="2026-07-10T05:05:39Z",DURATION=2,X-TV-TWITCH-AD-TRACKING=1"#,
		] {
			assert_eq!(AdCue::parse(date_range), None, "{date_range}");
		}
	}

	#[test]
	fn reports_the_progress_through_the_stated_break() {
		let mut cues = [
			cue("first", 10_000, 20_000, 0),
			cue("second", 30_000, 25_250, 1),
		];
		for cue in &mut cues {
			cue.pod_filled_duration_ms = Some(45_000);
		}
		let progress = |playback_ms| {
			AdProgress::at(&cues, playback_ms)
				.map(|ad| (ad.current, ad.total, ad.remaining.as_secs()))
		};
		assert_eq!(progress(9_999), None);
		assert_eq!(progress(15_000), Some((1, 2, 40)));
		assert_eq!(progress(29_999), Some((1, 2, 26)));
		assert_eq!(progress(30_000), Some((2, 2, 25)));
		assert_eq!(progress(55_100), Some((2, 2, 1)));
		assert_eq!(progress(55_250), None);
	}

	#[test]
	fn measures_a_break_without_a_stated_length_by_its_ads() {
		let cues = [
			cue("first", 10_000, 15_000, 0),
			cue("second", 25_000, 30_000, 1),
		];
		let progress = AdProgress::at(&cues, 24_999).unwrap();
		assert_eq!(progress.current, 1);
		assert_eq!(progress.remaining, Duration::from_secs(31));
	}
}
