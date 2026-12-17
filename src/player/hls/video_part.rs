//! Videos that Twitch stitches ads into. Their playlists list only what plays soon, as those of a
//! live stream do.

use std::time::Duration;

use super::ad_cue::AdCue;

/// The part of a video that a playlist lists, which moves on with the time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoPart {
	/// When the part starts on the playlist's own timeline, in milliseconds since the Unix epoch.
	pub start_ms: i64,
	/// Where in the video the part starts, or the video goes on after an ad there.
	pub offset: Duration,
	/// How long the whole video is.
	pub duration: Duration,
}

impl VideoPart {
	/// Where in the video `playback_ms` is, a place on the playlist's timeline like `start_ms`,
	/// given the ads on that timeline. The video does not move on during an ad.
	#[must_use]
	pub fn position_at(&self, playback_ms: i64, ads: &[AdCue]) -> Duration {
		let ads_ms: i64 = ads
			.iter()
			.map(|ad| ad.end_ms().min(playback_ms) - ad.start_ms.max(self.start_ms))
			.filter(|ad_ms| *ad_ms > 0)
			.sum();
		let into_part_ms = (playback_ms - self.start_ms - ads_ms).max(0);
		self.offset + Duration::from_millis(into_part_ms.cast_unsigned())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn ad(start_ms: i64, duration_ms: i64) -> AdCue {
		AdCue {
			id: start_ms.to_string(),
			start_ms,
			duration_ms,
			pod_position: 0,
			pod_length: 1,
			pod_id: String::new(),
			pod_filled_duration_ms: None,
		}
	}

	#[test]
	fn the_video_waits_for_the_ads_in_it() {
		let part = VideoPart {
			start_ms: 100_000,
			offset: Duration::from_mins(10),
			duration: Duration::from_hours(1),
		};
		// One that began before the part, and one in it.
		let ads = [ad(90_000, 15_000), ad(125_000, 10_000)];
		for (playback_ms, seconds) in [
			(95_000, 600),
			(100_000, 600),
			(105_000, 600),
			(115_000, 610),
			(125_000, 620),
			(130_000, 620),
			(135_000, 620),
			(140_000, 625),
		] {
			assert_eq!(
				part.position_at(playback_ms, &ads),
				Duration::from_secs(seconds),
				"{playback_ms}"
			);
		}
	}
}
