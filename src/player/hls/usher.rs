//! The addresses of the master playlists that Twitch's Usher service serves.

use std::fmt;
use std::time::Duration;

use reqwest::Url;

use super::codecs::SupportedCodecs;

/// What Twitch signed to let this viewer load the playlists of one channel or video.
#[derive(Clone, PartialEq, Eq)]
pub struct PlaybackAccessToken {
	pub value: String,
	pub signature: String,
}

impl fmt::Debug for PlaybackAccessToken {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("PlaybackAccessToken")
			.finish_non_exhaustive()
	}
}

/// Returns where the live stream of the channel `login` has its master playlist.
pub(super) fn live_master_url(
	usher: &Url, login: &str, token: &PlaybackAccessToken, codecs: SupportedCodecs,
) -> Url {
	let file = format!("{}.m3u8", login.trim().to_lowercase());
	let mut url = master_url(usher, &["api", "v2", "channel", "hls", &file], codecs);
	url.query_pairs_mut()
		.append_pair("fast_bread", "true")
		.append_pair("sig", &token.signature)
		.append_pair("token", &token.value);
	url
}

/// Returns where the video `video_id` has its master playlist. If Twitch stitches ads into the
/// video, the media playlists list the part that plays from `start` on, and else the whole video.
pub(super) fn vod_master_url(
	usher: &Url, video_id: &str, start: Duration, token: &PlaybackAccessToken,
	codecs: SupportedCodecs,
) -> Url {
	let file = format!("{}.m3u8", video_id.trim());
	let mut url = master_url(usher, &["vod", "v2", &file], codecs);
	url.query_pairs_mut()
		.append_pair("start", &start.as_secs().to_string())
		.append_pair("nauthsig", &token.signature)
		.append_pair("nauth", &token.value);
	url
}

fn master_url(usher: &Url, path: &[&str], codecs: SupportedCodecs) -> Url {
	let mut url = usher.clone();
	url.path_segments_mut()
		.expect("Usher has an http address, which has a path")
		.clear()
		.extend(path);
	// Keeps caches between the viewer and Usher from answering with an earlier playlist.
	let unique = jiff::Timestamp::now().as_millisecond() % 10_000_000;
	url.query_pairs_mut()
		.append_pair("allow_audio_only", "true")
		.append_pair("allow_source", "true")
		.append_pair("playlist_include_framerate", "true")
		.append_pair("player", "twitchweb")
		.append_pair("type", "any")
		.append_pair("supported_codecs", codecs.usher_parameter())
		.append_pair("p", &unique.to_string());
	url
}

#[cfg(test)]
mod tests {
	use std::collections::HashMap;

	use super::*;

	fn token() -> PlaybackAccessToken {
		PlaybackAccessToken {
			value: r#"{"channel":"a+b&c"}"#.to_owned(),
			signature: "signature".to_owned(),
		}
	}

	fn usher() -> Url {
		Url::parse("https://usher.ttvnw.net").unwrap()
	}

	#[test]
	fn builds_live_addresses() {
		let codecs = SupportedCodecs {
			hevc: true,
			av1: false,
		};
		let url = live_master_url(&usher(), " SomeChannel ", &token(), codecs);
		assert_eq!(url.host_str(), Some("usher.ttvnw.net"));
		assert_eq!(url.path(), "/api/v2/channel/hls/somechannel.m3u8");
		let query: HashMap<_, _> = url.query_pairs().collect();
		assert_eq!(query["sig"], "signature");
		assert_eq!(query["token"], r#"{"channel":"a+b&c"}"#);
		assert_eq!(query["supported_codecs"], "h264,h265");
		assert_eq!(query["fast_bread"], "true");
		assert_eq!(query["allow_source"], "true");
	}

	#[test]
	fn builds_vod_addresses() {
		let start = Duration::from_millis(605_500);
		let url = vod_master_url(&usher(), "123", start, &token(), SupportedCodecs::default());
		assert_eq!(url.path(), "/vod/v2/123.m3u8");
		let query: HashMap<_, _> = url.query_pairs().collect();
		assert_eq!(query["start"], "605");
		assert_eq!(query["nauthsig"], "signature");
		assert_eq!(query["nauth"], r#"{"channel":"a+b&c"}"#);
		assert!(!query.contains_key("fast_bread"));
	}

	#[test]
	fn a_login_cannot_leave_its_path_segment() {
		let url = live_master_url(
			&usher(),
			"../x?token=y",
			&token(),
			SupportedCodecs::default(),
		);
		assert_eq!(url.path(), "/api/v2/channel/hls/..%2Fx%3Ftoken=y.m3u8");
	}

	#[test]
	fn debug_output_hides_the_token() {
		assert_eq!(format!("{:?}", token()), "PlaybackAccessToken { .. }");
	}
}
