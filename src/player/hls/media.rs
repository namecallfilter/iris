//! Media playlists, which list the segments of one rendition.

use std::borrow::Cow;

use reqwest::Url;

use super::ad_cue::AdCue;
use super::playlist::{
	DATE_RANGE, PlaylistError, STREAM_INF, is_header, split_uri_attribute, tag_value,
};

const DISCONTINUITY_SEQUENCE: &str = "#EXT-X-DISCONTINUITY-SEQUENCE:";
const END_LIST: &str = "#EXT-X-ENDLIST";
const INDEPENDENT_SEGMENTS: &str = "#EXT-X-INDEPENDENT-SEGMENTS";
const MEDIA_SEQUENCE: &str = "#EXT-X-MEDIA-SEQUENCE:";
const SEGMENT: &str = "#EXTINF:";
const START: &str = "#EXT-X-START:";
const TARGET_DURATION: &str = "#EXT-X-TARGETDURATION:";
/// Twitch's own tag for a segment that the server is still receiving.
const TWITCH_PREFETCH: &str = "#EXT-X-TWITCH-PREFETCH:";

const TWITCH_SEGMENT_SECONDS: u32 = 2;
/// The target durations that Twitch states for low-latency streams are below this.
const STANDARD_TARGET_SECONDS: u32 = 10;

/// A media playlist that a player can play from.
#[derive(Debug)]
pub(super) struct MediaPlaylist {
	text: String,
	url: Url,
	has_media_sequence: bool,
	has_prefetch: bool,
	ended: bool,
}

impl MediaPlaylist {
	/// Reads the playlist that was loaded from `url`.
	pub(super) fn parse(text: String, url: Url) -> Result<Self, PlaylistError> {
		let mut lines = text.lines().map(str::trim);
		if !is_header(lines.next()) {
			return Err(PlaylistError::NotAPlaylist);
		}
		let mut has_media_sequence = false;
		let mut has_discontinuity_sequence = false;
		let mut has_prefetch = false;
		let mut ended = false;
		let mut has_segments = false;
		let mut awaits_address = false;
		for line in lines {
			if tag_value(line, STREAM_INF).is_some() {
				return Err(PlaylistError::NotAMediaPlaylist);
			} else if let Some(value) = tag_value(line, MEDIA_SEQUENCE) {
				read_sequence(value, &mut has_media_sequence)?;
			} else if let Some(value) = tag_value(line, DISCONTINUITY_SEQUENCE) {
				read_sequence(value, &mut has_discontinuity_sequence)?;
			} else if tag_value(line, END_LIST).is_some() {
				ended = true;
			} else if tag_value(line, SEGMENT).is_some() {
				if awaits_address {
					return Err(PlaylistError::MalformedSegment);
				}
				awaits_address = true;
			} else if prefetch_address(line).is_some() {
				if awaits_address {
					return Err(PlaylistError::MalformedSegment);
				}
				has_prefetch = true;
				has_segments = true;
			} else if is_address(line) {
				if !awaits_address {
					return Err(PlaylistError::MalformedSegment);
				}
				awaits_address = false;
				has_segments = true;
			}
		}
		if awaits_address {
			return Err(PlaylistError::MalformedSegment);
		}
		if !has_segments {
			return Err(PlaylistError::NoSegments);
		}
		Ok(Self {
			text,
			url,
			has_media_sequence,
			has_prefetch,
			ended,
		})
	}

	pub(super) fn text(&self) -> &str {
		&self.text
	}

	pub(super) fn has_media_sequence(&self) -> bool {
		self.has_media_sequence
	}

	/// Whether no segments will follow the listed ones.
	pub(super) fn ended(&self) -> bool {
		self.ended
	}

	pub(super) fn has_stitched_ad(&self) -> bool {
		self.text.to_ascii_lowercase().contains("stitched-ad")
	}

	pub(super) fn ad_cues(&self) -> impl Iterator<Item = AdCue> {
		self.text
			.lines()
			.filter_map(|line| AdCue::parse(tag_value(line, DATE_RANGE)?))
	}

	/// Writes the playlist for a player that loads it from another address.
	pub(super) fn render(&self) -> String {
		let mut rendered = String::with_capacity(self.text.len() * 2);
		for line in self.text.lines() {
			push_line(&mut rendered, &self.absolute(line));
		}
		rendered
	}

	/// Writes the playlist like [`Self::render`], with the segments that the server is still
	/// receiving as ordinary ones, so that the player stays close to the live edge. Playback starts
	/// `start_seconds` into the playlist if that is given.
	pub(super) fn render_low_latency(&self, start_seconds: Option<f64>) -> String {
		if self.ended {
			return self.render();
		}
		let mut rendered = String::with_capacity(self.text.len() * 2);
		let mut lines = self.text.lines();
		push_line(&mut rendered, lines.next().unwrap_or_default());
		// Twitch's transcoder starts the segments of all renditions at the same IDR frames. A
		// player that knows so switches renditions without loading a segment twice.
		// https://blog.twitch.tv/en/2017/10/23/live-video-transmuxing-transcoding-f-fmpeg-vs-twitch-transcoder-part-ii-4973f475f8a3/
		let states_independence = self
			.text
			.lines()
			.any(|line| tag_value(line, INDEPENDENT_SEGMENTS).is_some());
		if self.has_prefetch && !states_independence {
			push_line(&mut rendered, INDEPENDENT_SEGMENTS);
		}
		if let Some(start) = start_seconds {
			push_line(
				&mut rendered,
				&format!("{START}TIME-OFFSET={start:.3},PRECISE=YES"),
			);
		}
		for line in lines {
			if let Some(address) = prefetch_address(line) {
				push_line(
					&mut rendered,
					&format!("{SEGMENT}{TWITCH_SEGMENT_SECONDS}.000,"),
				);
				push_line(&mut rendered, &self.absolute(address));
			} else if is_low_latency_target(line) {
				push_line(
					&mut rendered,
					&format!("{TARGET_DURATION}{TWITCH_SEGMENT_SECONDS}"),
				);
			} else if start_seconds.is_none() || tag_value(line, START).is_none() {
				push_line(&mut rendered, &self.absolute(line));
			}
		}
		rendered
	}

	/// Where the playback of a low-latency stream starts, in seconds into the playlist: in the last
	/// half second of the last complete segment.
	///
	/// Loading a complete segment first lets the player measure the bandwidth, which the segments
	/// that the server is still receiving would understate.
	pub(super) fn low_latency_start_seconds(&self) -> Option<f64> {
		if self.ended || !self.has_prefetch {
			return None;
		}
		let mut total = 0.0;
		let mut last_segment_start = None;
		let mut duration = None;
		for line in self.text.lines().map(str::trim) {
			if let Some(value) = tag_value(line, SEGMENT) {
				duration = value
					.split(',')
					.next()
					.and_then(|seconds| seconds.trim().parse::<f64>().ok())
					.filter(|seconds| seconds.is_finite() && *seconds > 0.0);
			} else if is_address(line)
				&& let Some(seconds) = duration.take()
			{
				last_segment_start = Some(total);
				total += seconds;
			}
		}
		last_segment_start.map(|start: f64| start.max(total - 0.5))
	}

	/// Resolves the addresses in `line`, which are relative to where this playlist was loaded.
	fn absolute<'a>(&self, line: &'a str) -> Cow<'a, str> {
		if is_address(line.trim()) {
			return self.resolve(line.trim());
		}
		let Some((before, address, after)) = split_uri_attribute(line) else {
			return Cow::Borrowed(line);
		};
		match self.resolve(address) {
			Cow::Borrowed(_) => Cow::Borrowed(line),
			Cow::Owned(address) => Cow::Owned(format!("{before}{address}{after}")),
		}
	}

	fn resolve<'a>(&self, address: &'a str) -> Cow<'a, str> {
		if Url::parse(address).is_ok() {
			return Cow::Borrowed(address);
		}
		match self.url.join(address) {
			Ok(url) => Cow::Owned(url.into()),
			Err(_) => Cow::Borrowed(address),
		}
	}
}

fn push_line(text: &mut String, line: &str) {
	text.push_str(line);
	text.push('\n');
}

fn is_address(line: &str) -> bool {
	!line.is_empty() && !line.starts_with('#')
}

fn prefetch_address(line: &str) -> Option<&str> {
	let address = tag_value(line, TWITCH_PREFETCH)?.trim();
	(!address.is_empty()).then_some(address)
}

fn is_low_latency_target(line: &str) -> bool {
	tag_value(line, TARGET_DURATION)
		.and_then(|seconds| seconds.trim().parse::<u32>().ok())
		.is_some_and(|seconds| (1..STANDARD_TARGET_SECONDS).contains(&seconds))
}

/// Checks a sequence number, which a playlist may state only once.
fn read_sequence(value: &str, is_stated: &mut bool) -> Result<(), PlaylistError> {
	if *is_stated || value.trim().parse::<u64>().is_err() {
		return Err(PlaylistError::InvalidSequence);
	}
	*is_stated = true;
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	const LIVE: &str = "\
#EXTM3U
#EXT-X-TARGETDURATION:6
#EXT-X-MEDIA-SEQUENCE:40
#EXT-X-DISCONTINUITY-SEQUENCE:3
#EXT-X-PROGRAM-DATE-TIME:2026-07-28T12:00:00.000Z
#EXTINF:2.010,live
segment-40.ts
#EXT-X-DISCONTINUITY
#EXT-X-DATERANGE:ID=\"stitched-ad-1\",CLASS=\"twitch-stitched-ad\",START-DATE=\"2026-07-28T12:00:02Z\",DURATION=2
#EXTINF:1.990,Amazon
https://cdn.example.com/segment-41.ts?sig=a%2Bb
#EXT-X-TWITCH-PREFETCH:segment-42.ts
#EXT-X-TWITCH-PREFETCH:https://cdn.example.com/segment-43.ts
";

	fn parse(text: &str) -> Result<MediaPlaylist, PlaylistError> {
		let url = Url::parse("https://weaver.example.com/v1/playlist/live.m3u8?token=a").unwrap();
		MediaPlaylist::parse(text.to_owned(), url)
	}

	#[test]
	fn promotes_the_segments_that_are_still_arriving() {
		assert_eq!(
			parse(LIVE).unwrap().render_low_latency(None),
			"\
#EXTM3U
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-TARGETDURATION:2
#EXT-X-MEDIA-SEQUENCE:40
#EXT-X-DISCONTINUITY-SEQUENCE:3
#EXT-X-PROGRAM-DATE-TIME:2026-07-28T12:00:00.000Z
#EXTINF:2.010,live
https://weaver.example.com/v1/playlist/segment-40.ts
#EXT-X-DISCONTINUITY
#EXT-X-DATERANGE:ID=\"stitched-ad-1\",CLASS=\"twitch-stitched-ad\",START-DATE=\"2026-07-28T12:00:02Z\",DURATION=2
#EXTINF:1.990,Amazon
https://cdn.example.com/segment-41.ts?sig=a%2Bb
#EXTINF:2.000,
https://weaver.example.com/v1/playlist/segment-42.ts
#EXTINF:2.000,
https://cdn.example.com/segment-43.ts
",
		);
	}

	#[test]
	fn states_independent_segments_once_and_only_for_promoted_ones() {
		let count = |text: &str| {
			parse(text)
				.unwrap()
				.render_low_latency(None)
				.matches(INDEPENDENT_SEGMENTS)
				.count()
		};
		let stated = LIVE.replace("#EXTM3U", "#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS");
		assert_eq!(count(&stated), 1);
		let complete = "#EXTM3U\n#EXTINF:2,\na.ts\n#EXT-X-TWITCH-PREFETCH:  ";
		assert_eq!(count(complete), 0);
	}

	#[test]
	fn keeps_the_target_duration_of_standard_streams() {
		let standard = LIVE.replace("TARGETDURATION:6", "TARGETDURATION:10");
		let rendered = parse(&standard).unwrap().render_low_latency(None);
		assert!(rendered.contains("#EXT-X-TARGETDURATION:10\n"));
	}

	#[test]
	fn leaves_the_timing_of_ended_playlists() {
		let playlist = parse(&format!("{LIVE}#EXT-X-ENDLIST\n")).unwrap();
		assert!(playlist.ended());
		assert_eq!(playlist.low_latency_start_seconds(), None);
		let rendered = playlist.render_low_latency(None);
		assert!(rendered.contains("#EXT-X-TARGETDURATION:6\n"));
		assert!(rendered.contains("#EXT-X-TWITCH-PREFETCH:segment-42.ts\n"));
	}

	#[test]
	fn resolves_the_addresses_inside_tags() {
		let playlist = parse(
			"#EXTM3U\n#EXT-X-MAP:URI=\"../init.mp4\",BYTERANGE=\"1@0\"\n#EXT-X-KEY:METHOD=NONE\n#EXT-X-DATERANGE:ID=\"a\",X-CLICK-URI=\"b\"\n#EXTINF:2,\n/a.mp4\n",
		)
		.unwrap();
		assert_eq!(
			playlist.render(),
			"#EXTM3U\n#EXT-X-MAP:URI=\"https://weaver.example.com/v1/init.mp4\",BYTERANGE=\"1@0\"\n#EXT-X-KEY:METHOD=NONE\n#EXT-X-DATERANGE:ID=\"a\",X-CLICK-URI=\"b\"\n#EXTINF:2,\nhttps://weaver.example.com/a.mp4\n",
		);
	}

	#[test]
	fn starts_in_the_last_half_second_of_the_last_complete_segment() {
		let start = parse(LIVE).unwrap().low_latency_start_seconds().unwrap();
		assert!((start - 3.5).abs() < 1e-9, "{start}");

		let stated = LIVE.replace(
			"#EXT-X-MEDIA-SEQUENCE",
			"#EXT-X-START:TIME-OFFSET=-1.65,PRECISE=NO\n#EXT-X-MEDIA-SEQUENCE",
		);
		let rendered = parse(&stated).unwrap().render_low_latency(Some(start));
		assert!(rendered.contains("#EXT-X-START:TIME-OFFSET=3.500,PRECISE=YES\n"));
		assert_eq!(rendered.matches(START).count(), 1);
	}

	#[test]
	fn does_not_start_before_a_short_last_segment() {
		let short = "#EXTM3U\n#EXTINF:2.0,\nfirst.ts\n#EXTINF:0.25,\nlast.ts\n#EXT-X-TWITCH-PREFETCH:next.ts";
		assert_eq!(parse(short).unwrap().low_latency_start_seconds(), Some(2.0));
		let complete = short.replace("#EXT-X-TWITCH-PREFETCH:", "#");
		assert_eq!(parse(&complete).unwrap().low_latency_start_seconds(), None);
	}

	#[test]
	fn finds_stitched_ads() {
		let playlist = parse(LIVE).unwrap();
		assert!(playlist.has_stitched_ad());
		let ids: Vec<String> = playlist.ad_cues().map(|cue| cue.id).collect();
		assert_eq!(ids, ["stitched-ad-1"]);
		let clean = parse(&LIVE.replace("stitched-ad", "chapter")).unwrap();
		assert!(!clean.has_stitched_ad());
	}

	#[test]
	fn rejects_playlists_that_cannot_be_played() {
		for (text, error) in [
			("<html>", PlaylistError::NotAPlaylist),
			("", PlaylistError::NotAPlaylist),
			(
				"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\na.m3u8",
				PlaylistError::NotAMediaPlaylist,
			),
			(
				"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:1",
				PlaylistError::NoSegments,
			),
			(
				"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:-1\n#EXTINF:2,\na.ts",
				PlaylistError::InvalidSequence,
			),
			(
				"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:1\n#EXT-X-MEDIA-SEQUENCE:2\n#EXTINF:2,\na.ts",
				PlaylistError::InvalidSequence,
			),
			(
				"#EXTM3U\n#EXT-X-DISCONTINUITY-SEQUENCE:x\n#EXTINF:2,\na.ts",
				PlaylistError::InvalidSequence,
			),
			("#EXTM3U\na.ts", PlaylistError::MalformedSegment),
			(
				"#EXTM3U\n#EXTINF:2,\n#EXTINF:2,\na.ts",
				PlaylistError::MalformedSegment,
			),
			(
				"#EXTM3U\n#EXTINF:2,\na.ts\n#EXTINF:2,",
				PlaylistError::MalformedSegment,
			),
		] {
			assert_eq!(parse(text).unwrap_err(), error, "{text}");
		}
	}
}
