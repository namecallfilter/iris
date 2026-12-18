//! How far the playback of a live stream is behind the broadcast.

use std::time::{Duration, Instant};

use gpui_android_video::{Id3Frame, LivePosition, TimedMetadata};
use serde::Deserialize;
use serde_json::Value;

/// The scheme of Twitch's event messages with ID3 tags, besides the standard ones.
pub(super) const EMSG_SCHEMES: &[&str] = &["urn:twitch:id3"];

/// How long a measurement holds. Twitch sends one with each segment of about two seconds.
const MEASUREMENT_LIFETIME: Duration = Duration::from_secs(6);
/// More than this is not a latency but a wrong clock.
const MAX_LATENCY: Duration = Duration::from_mins(10);

/// A latency that the stream itself told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Measurement {
	latency: Duration,
	at: Instant,
}

impl Measurement {
	pub(super) fn new(latency: Duration, at: Instant) -> Self {
		Self { latency, at }
	}

	/// Reads when Twitch's transcoder received what plays at `now` from `metadata`, or returns
	/// `None` if that does not tell. `server_ms` is Twitch's time at `now`, in milliseconds since
	/// the Unix epoch.
	pub(super) fn read(metadata: &TimedMetadata, server_ms: i64, now: Instant) -> Option<Self> {
		let received = metadata.frames.iter().find_map(received_at)?;
		Some(Self::new(latency(server_ms, received)?, now))
	}

	pub(super) fn latency(self, now: Instant) -> Option<Duration> {
		(now.saturating_duration_since(self.at) <= MEASUREMENT_LIFETIME).then_some(self.latency)
	}
}

#[derive(Deserialize)]
struct SegmentMetadata {
	transc_r: Value,
}

/// When Twitch's transcoder received the segment of `frame`, as the time since the Unix epoch.
fn received_at(frame: &Id3Frame) -> Option<Duration> {
	let Id3Frame::Text {
		id,
		description: Some(description),
		values,
	} = frame
	else {
		return None;
	};
	if id != "TXXX" || description != "segmentmetadata" {
		return None;
	}
	let SegmentMetadata { transc_r } = serde_json::from_str(values.first()?).ok()?;
	let millis: f64 = match transc_r {
		Value::Number(millis) => millis.as_f64()?,
		Value::String(millis) => millis.trim().parse().ok()?,
		_ => return None,
	};
	Duration::try_from_secs_f64(millis / 1000.)
		.ok()
		.filter(|received| !received.is_zero())
}

/// When the moment `position` into the stream's window was recorded, in milliseconds since the
/// Unix epoch.
pub(super) fn recorded_at_ms(live: LivePosition, position: Duration) -> Option<i64> {
	i64::try_from((live.window_start_epoch? + position).as_millis()).ok()
}

/// The latency by the times that the playlist gives its segments, for a stream that does not tell
/// it itself. `recorded_ms` is when what plays was recorded.
pub(super) fn estimate(server_ms: i64, recorded_ms: i64) -> Option<Duration> {
	latency(
		server_ms,
		Duration::from_millis(u64::try_from(recorded_ms).ok()?),
	)
}

fn latency(server_ms: i64, recorded: Duration) -> Option<Duration> {
	Duration::from_millis(u64::try_from(server_ms).ok()?)
		.checked_sub(recorded)
		.filter(|latency| *latency <= MAX_LATENCY)
}

#[cfg(test)]
mod tests {
	use super::*;

	const SERVER_MS: i64 = 1_785_000_010_000;

	fn text(id: &str, description: Option<&str>, value: &str) -> TimedMetadata {
		TimedMetadata {
			position: Duration::ZERO,
			frames: vec![
				Id3Frame::Private {
					owner: "com.apple.streaming.transportStreamTimestamp".to_owned(),
					data: vec![0; 8],
				},
				Id3Frame::Text {
					id: id.to_owned(),
					description: description.map(str::to_owned),
					values: vec![value.to_owned()],
				},
			],
		}
	}

	fn measured(metadata: &TimedMetadata) -> Option<Duration> {
		let now = Instant::now();
		Measurement::read(metadata, SERVER_MS, now)?.latency(now)
	}

	#[test]
	fn reads_when_the_transcoder_received_the_segment() {
		for value in [
			r#"{"transc_r":1785000008250,"transc_s":1785000008300}"#,
			r#"{"transc_r":1785000008250.0}"#,
			r#"{"transc_r":" 1785000008250 "}"#,
		] {
			let metadata = text("TXXX", Some("segmentmetadata"), value);
			assert_eq!(
				measured(&metadata),
				Some(Duration::from_millis(1750)),
				"{value}"
			);
		}
	}

	#[test]
	fn other_metadata_tells_no_latency() {
		let valid = r#"{"transc_r":1785000008250}"#;
		for metadata in [
			text("TIT2", Some("segmentmetadata"), valid),
			text("TXXX", Some("content"), valid),
			text("TXXX", None, valid),
			text("TXXX", Some("segmentmetadata"), "{"),
			text("TXXX", Some("segmentmetadata"), r#"{"cmd":"commercial"}"#),
			text("TXXX", Some("segmentmetadata"), r#"{"transc_r":null}"#),
			text("TXXX", Some("segmentmetadata"), r#"{"transc_r":"soon"}"#),
			text("TXXX", Some("segmentmetadata"), r#"{"transc_r":"NaN"}"#),
			text("TXXX", Some("segmentmetadata"), r#"{"transc_r":0}"#),
			text("TXXX", Some("segmentmetadata"), r#"{"transc_r":-5}"#),
			// After the server's time, and an hour before it.
			text(
				"TXXX",
				Some("segmentmetadata"),
				r#"{"transc_r":1785000010001}"#,
			),
			text(
				"TXXX",
				Some("segmentmetadata"),
				r#"{"transc_r":1784996410000}"#,
			),
		] {
			assert_eq!(measured(&metadata), None, "{metadata:?}");
		}
	}

	#[test]
	fn a_measurement_does_not_hold_for_long() {
		let metadata = text(
			"TXXX",
			Some("segmentmetadata"),
			r#"{"transc_r":1785000008250}"#,
		);
		let now = Instant::now();
		let measurement = Measurement::read(&metadata, SERVER_MS, now).unwrap();
		assert!(measurement.latency(now + MEASUREMENT_LIFETIME).is_some());
		let later = now + MEASUREMENT_LIFETIME + Duration::from_millis(1);
		assert_eq!(measurement.latency(later), None);
	}

	#[test]
	fn estimates_the_latency_from_the_playlists_times() {
		let live = LivePosition {
			offset: Duration::ZERO,
			window_start_epoch: Some(Duration::from_mins(29_750_000)),
		};
		let recorded = recorded_at_ms(live, Duration::from_millis(7_500)).unwrap();
		assert_eq!(recorded, 1_785_000_007_500);
		assert_eq!(
			estimate(SERVER_MS, recorded),
			Some(Duration::from_millis(2500))
		);
		assert_eq!(estimate(recorded - 1, recorded), None);

		let undated = LivePosition {
			window_start_epoch: None,
			..live
		};
		assert_eq!(recorded_at_ms(undated, Duration::ZERO), None);
	}
}
