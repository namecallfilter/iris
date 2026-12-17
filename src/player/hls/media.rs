//! Media playlists, which list the segments of one rendition.

use std::borrow::Cow;
use std::time::Duration;

use reqwest::Url;

use super::ad_cue::AdCue;
use super::playlist::{
	DATE_RANGE, PlaylistError, STREAM_INF, epoch_ms, is_header, split_uri_attribute, tag_value,
};
use super::video_part::VideoPart;

const DISCONTINUITY_SEQUENCE: &str = "#EXT-X-DISCONTINUITY-SEQUENCE:";
const END_LIST: &str = "#EXT-X-ENDLIST";
const INDEPENDENT_SEGMENTS: &str = "#EXT-X-INDEPENDENT-SEGMENTS";
const MEDIA_SEQUENCE: &str = "#EXT-X-MEDIA-SEQUENCE:";
const PROGRAM_DATE_TIME: &str = "#EXT-X-PROGRAM-DATE-TIME:";
const SEGMENT: &str = "#EXTINF:";
const START: &str = "#EXT-X-START:";
const TARGET_DURATION: &str = "#EXT-X-TARGETDURATION:";
/// Twitch's own tag for a segment that the server is still receiving.
const TWITCH_PREFETCH: &str = "#EXT-X-TWITCH-PREFETCH:";
/// The tags that Twitch adds to a playlist that lists only a part of a video.
const VIDEO_DURATION: &str = "#EXT-X-IVS-TOTALDURATION:";
const VIDEO_OFFSET: &str = "#EXT-X-IVS-CONTENT-OFFSET:";

/// The fragment that the addresses of those segments get, by which `PlayerPlugin.kt` tells them
/// apart. A fragment is never sent to a server.
const PREFETCH_FRAGMENT: &str = "prefetch";

const TWITCH_SEGMENT_SECONDS: u32 = 2;
/// The target durations that Twitch states for low-latency streams are below this.
const STANDARD_TARGET_SECONDS: u32 = 10;
/// How many target durations before the end Media3 starts a live playlist by default.
const MEDIA3_LIVE_TARGETS: f64 = 3.;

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

	fn value(&self, tag: &str) -> Option<&str> {
		self.text.lines().find_map(|line| tag_value(line, tag))
	}

	/// When the first segment starts, in milliseconds since the Unix epoch.
	fn start_ms(&self) -> Option<i64> {
		epoch_ms(self.value(PROGRAM_DATE_TIME)?)
	}

	/// When the place was recorded that Media3 starts at with [`Self::render_low_latency`], in
	/// milliseconds since the Unix epoch.
	pub(super) fn live_start_ms(&self) -> Option<i64> {
		let start_seconds = self
			.low_latency_start_seconds()
			.or_else(|| self.default_start_seconds())?;
		let into_playlist = Duration::try_from_secs_f64(start_seconds).ok()?;
		Some(self.start_ms()? + i64::try_from(into_playlist.as_millis()).ok()?)
	}

	/// The part of a video that the playlist lists, or `None` if it lists the whole.
	pub(super) fn video_part(&self) -> Option<VideoPart> {
		let seconds = |tag| Duration::try_from_secs_f64(self.value(tag)?.trim().parse().ok()?).ok();
		Some(VideoPart {
			start_ms: self.start_ms()?,
			offset: seconds(VIDEO_OFFSET)?,
			duration: seconds(VIDEO_DURATION)?,
		})
	}

	/// Writes the playlist for a player that loads it from another address.
	pub(super) fn render(&self) -> String {
		let mut rendered = String::with_capacity(self.text.len() * 2);
		for line in self.text.lines() {
			push_line(&mut rendered, &self.absolute(line));
		}
		rendered
	}

	/// Writes the playlist of a video like [`Self::render`], for a player that starts `start` into
	/// the video.
	pub(super) fn render_video(&self, start: Duration) -> String {
		let start_seconds = match self.video_part() {
			// What is before the video in the part plays in full.
			Some(_) if self.has_stitched_ad() => 0.,
			Some(part) => start.saturating_sub(part.offset).as_secs_f64(),
			None => start.as_secs_f64(),
		};
		let mut rendered = String::with_capacity(self.text.len() * 2);
		let mut lines = self.text.lines();
		push_line(&mut rendered, lines.next().unwrap_or_default());
		push_start(&mut rendered, start_seconds);
		for line in lines.filter(|line| tag_value(line, START).is_none()) {
			push_line(&mut rendered, &self.absolute(line));
		}
		rendered
	}

	/// Writes the playlist like [`Self::render`], with the segments that the server is still
	/// receiving as ordinary ones, so that the player stays close to the live edge.
	pub(super) fn render_low_latency(&self) -> String {
		if self.ended {
			return self.render();
		}
		let start_seconds = self.low_latency_start_seconds();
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
			push_start(&mut rendered, start);
		}
		for line in lines {
			if let Some(address) = prefetch_address(line) {
				push_line(
					&mut rendered,
					&format!("{SEGMENT}{TWITCH_SEGMENT_SECONDS}.000,"),
				);
				push_line(
					&mut rendered,
					&format!("{}#{PREFETCH_FRAGMENT}", self.resolve(address)),
				);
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

	/// The live edge of a low-latency stream, in seconds into the playlist: in the last half second
	/// of the last complete segment.
	///
	/// Loading a complete segment first lets the player measure the bandwidth, which the segments
	/// that the server is still receiving would understate.
	fn low_latency_start_seconds(&self) -> Option<f64> {
		if self.ended || !self.has_prefetch {
			return None;
		}
		let (last_segment_start, total) = self.complete_seconds();
		last_segment_start.map(|start| start.max(total - 0.5))
	}

	/// Where Media3 starts a live stream whose playlist does not state that, in seconds into the
	/// playlist.
	fn default_start_seconds(&self) -> Option<f64> {
		if self.ended {
			return None;
		}
		let target_seconds = if self.text.lines().any(is_low_latency_target) {
			f64::from(TWITCH_SEGMENT_SECONDS)
		} else {
			self.value(TARGET_DURATION)?.trim().parse().ok()?
		};
		let (_, total) = self.complete_seconds();
		Some((total - MEDIA3_LIVE_TARGETS * target_seconds).max(0.))
	}

	/// Where the last complete segment starts and ends, in seconds into the playlist.
	fn complete_seconds(&self) -> (Option<f64>, f64) {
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
		(last_segment_start, total)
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

/// States where a player starts, in seconds into the playlist.
fn push_start(text: &mut String, seconds: f64) {
	push_line(
		text,
		&format!("{START}TIME-OFFSET={seconds:.3},PRECISE=YES"),
	);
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
	use jiff::Timestamp;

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

	const VIDEO_PART: &str = "\
#EXTM3U
#EXT-X-TARGETDURATION:10
#EXT-X-MEDIA-SEQUENCE:60
#EXT-X-IVS-TOTALDURATION:15598.134
#EXT-X-IVS-CONTENT-OFFSET:600.000
#EXT-X-PROGRAM-DATE-TIME:2026-07-28T12:00:00.500Z
#EXTINF:10.000,live
segment-60.ts
#EXT-X-PROGRAM-DATE-TIME:2026-07-28T12:00:10.500Z
#EXTINF:10.000,live
segment-61.ts
";

	fn parse(text: &str) -> Result<MediaPlaylist, PlaylistError> {
		let url = Url::parse("https://weaver.example.com/v1/playlist/live.m3u8?token=a").unwrap();
		MediaPlaylist::parse(text.to_owned(), url)
	}

	#[test]
	fn promotes_the_segments_that_are_still_arriving() {
		assert_eq!(
			parse(LIVE).unwrap().render_low_latency(),
			"\
#EXTM3U
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-START:TIME-OFFSET=3.500,PRECISE=YES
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
https://weaver.example.com/v1/playlist/segment-42.ts#prefetch
#EXTINF:2.000,
https://cdn.example.com/segment-43.ts#prefetch
",
		);
	}

	#[test]
	fn states_independent_segments_once_and_only_for_promoted_ones() {
		let count = |text: &str| {
			parse(text)
				.unwrap()
				.render_low_latency()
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
		let rendered = parse(&standard).unwrap().render_low_latency();
		assert!(rendered.contains("#EXT-X-TARGETDURATION:10\n"));
	}

	#[test]
	fn leaves_the_timing_of_ended_playlists() {
		let playlist = parse(&format!("{LIVE}#EXT-X-ENDLIST\n")).unwrap();
		assert!(playlist.ended());
		let rendered = playlist.render_low_latency();
		assert!(rendered.contains("#EXT-X-TARGETDURATION:6\n"));
		assert!(!rendered.contains(START));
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
		let stated = LIVE.replace(
			"#EXT-X-MEDIA-SEQUENCE",
			"#EXT-X-START:TIME-OFFSET=-1.65,PRECISE=NO\n#EXT-X-MEDIA-SEQUENCE",
		);
		let rendered = parse(&stated).unwrap().render_low_latency();
		assert!(rendered.contains("#EXT-X-START:TIME-OFFSET=3.500,PRECISE=YES\n"));
		assert_eq!(rendered.matches(START).count(), 1);
		let start: Timestamp = "2026-07-28T12:00:03.5Z".parse().unwrap();
		let start_ms = parse(&stated).unwrap().live_start_ms();
		assert_eq!(start_ms, Some(start.as_millisecond()));
	}

	#[test]
	fn a_stream_without_low_latency_starts_where_media3_does_by_default() {
		let start = |target: u32, end: &str| {
			let segments = "#EXTINF:2,\na.ts\n".repeat(10);
			let text = format!(
				"#EXTM3U\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-PROGRAM-DATE-TIME:1970-01-01T00:00:00Z\n{segments}{end}"
			);
			parse(&text).unwrap().live_start_ms()
		};
		// The player gets a target of 2 seconds for the first.
		assert_eq!(start(6, ""), Some(14_000));
		assert_eq!(start(10, ""), Some(0));
		assert_eq!(start(6, "#EXT-X-ENDLIST"), None);
	}

	#[test]
	fn does_not_start_before_a_short_last_segment() {
		let short = "#EXTM3U\n#EXTINF:2.0,\nfirst.ts\n#EXTINF:0.25,\nlast.ts\n#EXT-X-TWITCH-PREFETCH:next.ts";
		assert_eq!(parse(short).unwrap().low_latency_start_seconds(), Some(2.0));
		let complete = short.replace("#EXT-X-TWITCH-PREFETCH:", "#");
		assert_eq!(parse(&complete).unwrap().low_latency_start_seconds(), None);
	}

	#[test]
	fn reads_which_part_of_a_video_is_listed() {
		assert_eq!(
			parse(VIDEO_PART).unwrap().video_part(),
			Some(VideoPart {
				start_ms: 1_785_240_000_500,
				offset: Duration::from_mins(10),
				duration: Duration::from_millis(15_598_134),
			})
		);
		assert_eq!(parse(LIVE).unwrap().video_part(), None);
	}

	#[test]
	fn states_where_a_video_starts() {
		let start = |text: &str, start: u64| {
			let rendered = parse(text)
				.unwrap()
				.render_video(Duration::from_millis(start));
			let mut starts = rendered
				.lines()
				.filter_map(|line| tag_value(line, START).map(str::to_owned));
			let stated = starts.next().unwrap();
			assert_eq!(starts.next(), None);
			stated
		};
		let whole = "#EXTM3U\n#EXT-X-START:TIME-OFFSET=1\n#EXTINF:10,\n0.ts\n#EXT-X-ENDLIST\n";
		assert_eq!(start(whole, 0), "TIME-OFFSET=0.000,PRECISE=YES");
		assert_eq!(start(whole, 605_500), "TIME-OFFSET=605.500,PRECISE=YES");
		assert_eq!(start(VIDEO_PART, 605_500), "TIME-OFFSET=5.500,PRECISE=YES");
		let ad = "#EXT-X-DATERANGE:ID=\"stitched-ad-1\"\n#EXT-X-TARGETDURATION";
		let with_ad = VIDEO_PART.replace("#EXT-X-TARGETDURATION", ad);
		assert_eq!(start(&with_ad, 605_500), "TIME-OFFSET=0.000,PRECISE=YES");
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
