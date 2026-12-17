//! Master playlists, which list the renditions of a stream, and the choice between them.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fmt;

use reqwest::Url;

use super::codecs::SupportedCodecs;
use super::playlist::{
	PlaylistError, STREAM_INF, is_header, parse_attributes, split_uri_attribute, tag_value,
};

const MEDIA: &str = "#EXT-X-MEDIA:";

/// A picture size and frame rate that a stream is offered in. It stays the same when Twitch
/// assigns the viewer new playlists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Quality {
	pub height: u32,
	/// The frames per second, rounded, if Twitch stated them.
	pub frame_rate: Option<u32>,
}

impl Quality {
	/// The quality of a picture that is `height` pixels high, with `frame_rate` as it is stated.
	#[must_use]
	pub fn new(height: u32, frame_rate: Option<f64>) -> Self {
		Self {
			height,
			frame_rate: frame_rate.and_then(round).filter(|rate| *rate > 0),
		}
	}
}

impl fmt::Display for Quality {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(formatter, "{}p", self.height)?;
		match self.frame_rate {
			Some(frame_rate) if frame_rate >= 50 => write!(formatter, "{frame_rate}"),
			_ => Ok(()),
		}
	}
}

/// Which variants of a stream the player is offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum QualitySelection {
	/// All of them, for the player to choose from by the bandwidth.
	#[default]
	Auto,
	/// The ones with this quality, or all if the stream doesn't have it.
	Fixed(Quality),
	/// The ones without a picture, or all if the stream has none.
	AudioOnly,
}

/// What identifies a variant besides its stable ID. The bitrate doesn't, since it differs between
/// the playlists that Twitch assigns.
#[derive(Debug, PartialEq)]
struct VariantKey {
	resolution: Option<String>,
	frame_rate_millis: Option<u32>,
	codecs: Option<String>,
	video_group: Option<String>,
	audio_group: Option<String>,
	subtitles_group: Option<String>,
	captions_group: Option<String>,
}

#[derive(Debug)]
struct Variant {
	tag: String,
	stable_id: Option<String>,
	key: VariantKey,
	/// `None` if the variant has only audio.
	quality: Option<Quality>,
	/// The index of its media playlist.
	media: usize,
}

#[derive(Debug)]
enum Entry {
	/// A line without an address.
	Line(String),
	/// A rendition outside of the variants, such as another audio track, as the parts of its tag
	/// around the address.
	Rendition {
		before: String,
		media: usize,
		after: String,
	},
	/// The index of a variant.
	Variant(usize),
}

/// The renditions of a stream that the device can decode.
#[derive(Debug)]
pub(super) struct MasterPlaylist {
	entries: Vec<Entry>,
	variants: Vec<Variant>,
	media: Vec<Url>,
}

impl MasterPlaylist {
	/// Reads the playlist that was loaded from `url`.
	pub(super) fn parse(
		text: &str, url: &Url, codecs: SupportedCodecs,
	) -> Result<Self, PlaylistError> {
		let mut lines = text
			.lines()
			.map(str::trim)
			.filter(|line| !line.is_empty())
			.peekable();
		if !is_header(lines.peek().copied()) {
			return Err(PlaylistError::NotAPlaylist);
		}
		let mut playlist = Self {
			entries: Vec::new(),
			variants: Vec::new(),
			media: Vec::new(),
		};
		while let Some(line) = lines.next() {
			if let Some(list) = tag_value(line, STREAM_INF) {
				let address = lines.next_if(|next| !next.starts_with('#'));
				if let Some(media_url) = address.and_then(|address| url.join(address).ok()) {
					let attributes = parse_attributes(list);
					if attributes
						.get("CODECS")
						.is_none_or(|required| codecs.decode(required))
					{
						let media = playlist.media_index(media_url);
						let variant = Variant::new(line.to_owned(), &attributes, media);
						playlist
							.entries
							.push(Entry::Variant(playlist.variants.len()));
						playlist.variants.push(variant);
					}
				}
			} else if tag_value(line, MEDIA).is_some()
				&& let Some((before, address, after)) = split_uri_attribute(line)
			{
				if let Ok(media_url) = url.join(address) {
					let media = playlist.media_index(media_url);
					playlist.entries.push(Entry::Rendition {
						before: before.to_owned(),
						media,
						after: after.to_owned(),
					});
				}
			} else {
				playlist.entries.push(Entry::Line(line.to_owned()));
			}
		}
		if playlist.variants.is_empty() {
			return Err(PlaylistError::NoVariants);
		}
		Ok(playlist)
	}

	/// Returns the index of `media_url` in [`Self::media`], where it is added if it's new.
	fn media_index(&mut self, media_url: Url) -> usize {
		if let Some(index) = self.media.iter().position(|known| *known == media_url) {
			return index;
		}
		self.media.push(media_url);
		self.media.len() - 1
	}

	/// Where the media playlists are.
	pub(super) fn media(&self) -> &[Url] {
		&self.media
	}

	/// The qualities that a viewer can choose from, best first.
	pub(super) fn qualities(&self) -> Vec<Quality> {
		let mut qualities: Vec<Quality> = self
			.variants
			.iter()
			.filter_map(|variant| variant.quality)
			.collect();
		qualities.sort_unstable_by_key(|quality| Reverse(*quality));
		qualities.dedup();
		qualities
	}

	/// Writes the playlist with the selected variants only, and with the address that
	/// `media_address` returns for the index of each media playlist.
	pub(super) fn render(
		&self, selection: QualitySelection, media_address: impl Fn(usize) -> String,
	) -> String {
		let is_selected = |variant: &Variant| match selection {
			QualitySelection::Auto => true,
			QualitySelection::Fixed(quality) => variant.quality == Some(quality),
			QualitySelection::AudioOnly => variant.quality.is_none(),
		};
		let offers_all = !self.variants.iter().any(is_selected);
		let mut rendered = String::new();
		let mut push_line = |parts: &[&str]| {
			rendered.extend(parts.iter().copied());
			rendered.push('\n');
		};
		for entry in &self.entries {
			match entry {
				Entry::Line(line) => push_line(&[line]),
				Entry::Rendition {
					before,
					media,
					after,
				} => push_line(&[before, &media_address(*media), after]),
				Entry::Variant(index) => {
					let variant = &self.variants[*index];
					if offers_all || is_selected(variant) {
						push_line(&[&variant.tag]);
						push_line(&[&media_address(variant.media)]);
					}
				}
			}
		}
		rendered
	}

	/// Pairs the variants with those of `fresh`, another master playlist of the same stream.
	/// Returns the index of each media playlist of this one with the address of its counterpart.
	///
	/// A variant that could have several counterparts, or that would share one, is left out, so
	/// that the picture size and the audio of what plays never change unasked.
	pub(super) fn counterparts(&self, fresh: &Self) -> Vec<(usize, Url)> {
		let pairs: Vec<(usize, usize)> = self
			.variants
			.iter()
			.filter(|variant| {
				single(self.variants.iter().filter(|v| v.media == variant.media)).is_some()
			})
			.filter_map(|variant| Some((variant.media, fresh.counterpart_of(variant)?.media)))
			.collect();
		pairs
			.iter()
			.filter(|(_, theirs)| single(pairs.iter().filter(|(_, t)| t == theirs)).is_some())
			.map(|&(ours, theirs)| (ours, fresh.media[theirs].clone()))
			.collect()
	}

	fn counterpart_of(&self, requested: &Variant) -> Option<&Variant> {
		let has_same_id = |variant: &&Variant| {
			requested.stable_id.is_some() && variant.stable_id == requested.stable_id
		};
		if self.variants.iter().any(|variant| has_same_id(&variant)) {
			return single(self.variants.iter().filter(has_same_id));
		}
		single(
			self.variants
				.iter()
				.filter(|variant| variant.key == requested.key),
		)
	}
}

impl Variant {
	fn new(tag: String, attributes: &HashMap<String, String>, media: usize) -> Self {
		let text = |name: &str| {
			attributes
				.get(name)
				.map(|value| value.trim().to_owned())
				.filter(|value| !value.is_empty())
		};
		let resolution = text("RESOLUTION").map(|size| size.to_ascii_lowercase());
		let frame_rate = text("FRAME-RATE").and_then(|rate| rate.parse::<f64>().ok());
		let height = resolution
			.as_deref()
			.and_then(|size| size.split_once('x')?.1.parse().ok());
		Self {
			tag,
			stable_id: text("STABLE-VARIANT-ID"),
			quality: height.map(|height| Quality::new(height, frame_rate)),
			key: VariantKey {
				resolution,
				frame_rate_millis: frame_rate.and_then(|rate| round(rate * 1000.0)),
				codecs: text("CODECS").map(|codecs| codecs.to_ascii_lowercase().replace(' ', "")),
				video_group: text("VIDEO"),
				audio_group: text("AUDIO"),
				subtitles_group: text("SUBTITLES"),
				captions_group: text("CLOSED-CAPTIONS"),
			},
			media,
		}
	}
}

fn round(value: f64) -> Option<u32> {
	let rounded = value.round();
	if !(0.0..=f64::from(u32::MAX)).contains(&rounded) {
		return None;
	}
	#[expect(
		clippy::cast_possible_truncation,
		clippy::cast_sign_loss,
		reason = "the check above leaves only whole numbers that fit"
	)]
	let whole = rounded as u32;
	Some(whole)
}

fn single<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
	let first = items.next()?;
	items.next().is_none().then_some(first)
}

#[cfg(test)]
mod tests {
	use super::*;

	const HEVC: SupportedCodecs = SupportedCodecs {
		hevc: true,
		av1: false,
	};
	const HD60: Quality = Quality {
		height: 1080,
		frame_rate: Some(60),
	};

	const MASTER: &str = r#"#EXTM3U
#EXT-X-SESSION-DATA:DATA-ID="SERVER-TIME",VALUE="1783659939.38"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="aud",NAME="English",URI="audio/en.m3u8"
#EXT-X-MEDIA:TYPE=VIDEO,GROUP-ID="chunked",NAME="1080p60 (source)"
#EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1280x720,FRAME-RATE=30,CODECS="avc1.4D401F,mp4a.40.2",VIDEO="720p30"
https://weaver.example.com/720.m3u8?token=a

#EXT-X-STREAM-INF:BANDWIDTH=8000000,RESOLUTION=1920x1080,FRAME-RATE=59.94,CODECS="hvc1.1.6.L120,mp4a.40.2",VIDEO="chunked"
https://weaver.example.com/1080-hevc.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=6000000,RESOLUTION=1920x1080,FRAME-RATE=60,CODECS="avc1.64002A,mp4a.40.2",VIDEO="chunked"
1080.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=160000,CODECS="mp4a.40.2",VIDEO="audio_only"
https://weaver.example.com/audio.m3u8
"#;

	fn parse_for(text: &str, codecs: SupportedCodecs) -> Result<MasterPlaylist, PlaylistError> {
		let url = Url::parse("https://usher.example.com/hls/master.m3u8?token=b").unwrap();
		MasterPlaylist::parse(text, &url, codecs)
	}

	fn parse(text: &str) -> MasterPlaylist {
		parse_for(text, SupportedCodecs::default()).unwrap()
	}

	fn offered_paths(playlist: &MasterPlaylist, selection: QualitySelection) -> Vec<String> {
		playlist
			.render(selection, |media| playlist.media[media].path().to_owned())
			.lines()
			.filter(|line| !line.starts_with('#'))
			.map(str::to_owned)
			.collect()
	}

	#[test]
	fn offers_only_variants_that_the_device_decodes() {
		assert_eq!(offered_paths(&parse(MASTER), QualitySelection::Auto), [
			"/720.m3u8",
			"/hls/1080.m3u8",
			"/audio.m3u8"
		],);
		let hevc = parse_for(MASTER, HEVC).unwrap();
		assert_eq!(offered_paths(&hevc, QualitySelection::Auto).len(), 4);
		let av1 = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,CODECS=\"av01.0.08M.08\"\na.m3u8";
		assert_eq!(parse_for(av1, HEVC).unwrap_err(), PlaylistError::NoVariants);
	}

	#[test]
	fn lists_each_quality_once_from_the_best() {
		let qualities = parse_for(MASTER, HEVC).unwrap().qualities();
		let hd30 = Quality {
			height: 720,
			frame_rate: Some(30),
		};
		assert_eq!(qualities, [HD60, hd30]);
		assert_eq!(HD60.to_string(), "1080p60");
		assert_eq!(hd30.to_string(), "720p");
	}

	#[test]
	fn offers_the_selected_quality_or_all() {
		let playlist = parse(MASTER);
		let offered = |selection| offered_paths(&playlist, selection);
		assert_eq!(offered(QualitySelection::Fixed(HD60)), ["/hls/1080.m3u8"]);
		assert_eq!(offered(QualitySelection::AudioOnly), ["/audio.m3u8"]);
		let missing = Quality {
			height: 480,
			frame_rate: Some(30),
		};
		assert_eq!(offered(QualitySelection::Fixed(missing)).len(), 3);
	}

	#[test]
	fn keeps_other_tags_and_replaces_the_addresses_inside_them() {
		let rendered =
			parse(MASTER).render(QualitySelection::Auto, |media| format!("media/{media}"));
		assert!(rendered.starts_with("#EXTM3U\n#EXT-X-SESSION-DATA:"));
		assert!(rendered.contains("NAME=\"English\",URI=\"media/0\"\n"));
		assert!(rendered.contains("NAME=\"1080p60 (source)\"\n"));
		assert!(!rendered.contains("token="));
	}

	#[test]
	fn rejects_responses_without_variants() {
		for (text, error) in [
			("<html>", PlaylistError::NotAPlaylist),
			("#EXTM3U\n#EXTINF:2,\na.ts", PlaylistError::NoVariants),
			(
				"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n#EXT-X-X\na",
				PlaylistError::NoVariants,
			),
		] {
			assert_eq!(
				parse_for(text, SupportedCodecs::default()).unwrap_err(),
				error,
			);
		}
	}

	/// Writes a variant that is at `{name}.m3u8`.
	fn variant(name: &str, attributes: &str) -> String {
		format!("#EXT-X-STREAM-INF:BANDWIDTH=1,{attributes}\n{name}.m3u8\n")
	}

	fn counterparts(ours: &[&str], theirs: &[&str]) -> Vec<(usize, String)> {
		let [ours, theirs] =
			[ours, theirs].map(|variants| parse(&format!("#EXTM3U\n{}", variants.concat())));
		ours.counterparts(&theirs)
			.into_iter()
			.map(|(media, url)| (media, url.path().to_owned()))
			.collect()
	}

	#[test]
	fn pairs_variants_by_stable_id_then_by_their_properties() {
		const HD: &str = r#"RESOLUTION=1280x720,FRAME-RATE=59.940,CODECS="AVC1.640020,mp4a.40.2""#;
		let ours = variant("a", &format!(r#"{HD},STABLE-VARIANT-ID="one""#));
		let new = [(0, "/hls/new.m3u8".to_owned())];

		let same_id = variant("new", r#"RESOLUTION=640x360,STABLE-VARIANT-ID="one""#);
		assert_eq!(counterparts(&[&ours], &[&same_id]), new);
		let same_properties = variant(
			"new",
			r#"RESOLUTION=1280x720,FRAME-RATE=59.94,CODECS="avc1.640020, MP4A.40.2",STABLE-VARIANT-ID="two""#,
		);
		assert_eq!(counterparts(&[&ours], &[&same_properties]), new);
		let other = variant("new", &HD.replace("1280x720", "854x480"));
		assert_eq!(counterparts(&[&ours], &[&other]), []);
	}

	#[test]
	fn leaves_ambiguous_variants_out() {
		const HD: &str = "RESOLUTION=1280x720,FRAME-RATE=60";
		let one = variant("a", &format!(r#"{HD},STABLE-VARIANT-ID="one""#));
		let other_one = variant("b", r#"RESOLUTION=640x360,STABLE-VARIANT-ID="one""#);
		assert_eq!(counterparts(&[&one], &[&one, &other_one]), []);
		assert_eq!(counterparts(&[&one, &other_one], &[&one]), []);
		let [unnamed, other_unnamed] = ["a", "b"].map(|name| variant(name, HD));
		assert_eq!(counterparts(&[&unnamed], &[&unnamed, &other_unnamed]), []);
	}
}
