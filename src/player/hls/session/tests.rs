use std::future;
use std::time::Duration;

use hyper::StatusCode;
use reqwest::Client;
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};

use super::super::fetch::{Route, client_builder};
use super::super::mock_twitch::{MockTwitch, Reply};
use super::*;

const MASTER: &str = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=1280x720\n/live.m3u8?token=upstream\n#EXT-X-STREAM-INF:BANDWIDTH=1,CODECS=\"mp4a.40.2\"\n/audio.m3u8\n";
const MEDIA: &str = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:1\n#EXTINF:2,\nsegment.ts\n";

fn token(value: &str) -> PlaybackAccessToken {
	PlaybackAccessToken {
		value: value.to_owned(),
		signature: format!("{value}-signature"),
	}
}

fn config(source: HlsSource) -> HlsSessionConfig {
	HlsSessionConfig {
		source,
		access_token: token("first"),
		supported_codecs: SupportedCodecs::default(),
		quality: QualitySelection::Auto,
	}
}

fn live(ad_proxy: AdProxyPreferences) -> HlsSource {
	HlsSource::Live {
		login: "channel".to_owned(),
		low_latency: true,
		ad_proxy,
		refresh_access_token: Box::new(|| Box::pin(future::ready(Some(token("second"))))),
	}
}

fn start(twitch: &MockTwitch, source: HlsSource) -> HlsSession {
	HlsSession::start_with(twitch.url("/"), config(source)).unwrap()
}

fn player() -> Client {
	client_builder().build().unwrap()
}

/// Loads a playlist as the player does.
async fn load(url: &str) -> (StatusCode, String) {
	let response = player().get(url).send().await.unwrap();
	(response.status(), response.text().await.unwrap())
}

fn first_address(playlist: &str) -> &str {
	playlist
		.lines()
		.find(|line| !line.starts_with('#'))
		.unwrap()
}

#[tokio::test]
async fn serves_a_live_stream_to_the_player() {
	let twitch = MockTwitch::start(0).await;
	twitch.answer(|_, path| {
		if path.starts_with("/api/v2/channel/hls/channel.m3u8?") {
			Reply::text(MASTER)
		} else {
			Reply::text(MEDIA)
		}
	});
	let session = start(&twitch, live(AdProxyPreferences::default()));
	assert!(session.master_url().starts_with("http://127.0.0.1:"));
	assert_eq!(twitch.requests(), []);

	let (status, master) = load(session.master_url()).await;
	assert_eq!(status, StatusCode::OK);
	assert!(!master.contains("token="));
	let media_url = Url::parse(session.master_url())
		.unwrap()
		.join(first_address(&master))
		.unwrap();
	assert!(media_url.as_str().starts_with("http://127.0.0.1:"));

	let (status, media) = load(media_url.as_str()).await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(first_address(&media), twitch.url("/segment.ts").as_str());

	let requests = twitch.requests();
	assert_eq!(requests.len(), 2);
	assert!(requests[0].1.contains("sig=first-signature&token=first"));
	assert_eq!(requests[1].1, "/live.m3u8?token=upstream");
	assert_eq!(session.status().borrow().qualities.len(), 1);
}

#[tokio::test]
async fn serves_a_video_to_the_player() {
	let twitch = MockTwitch::start(0).await;
	twitch.answer(|_, _| Reply::text(MASTER));
	let session = start(&twitch, HlsSource::Vod {
		video_id: "123".to_owned(),
		start: Duration::from_secs(90),
	});
	session.set_quality(QualitySelection::AudioOnly);
	let (_, master) = load(session.master_url()).await;
	assert_eq!(master.matches("#EXT-X-STREAM-INF:").count(), 1);
	let requests = twitch.requests();
	assert!(requests[0].1.starts_with("/vod/v2/123.m3u8?"));
	assert!(requests[0].1.contains("&start=90&"));
	assert!(
		requests[0]
			.1
			.contains("nauthsig=first-signature&nauth=first")
	);
}

#[tokio::test]
async fn ads_are_replaced_with_a_new_access_token() {
	let twitch = MockTwitch::start(1).await;
	twitch.answer(|_, path| {
		if path.contains("token=first") {
			Reply::text(MASTER)
		} else if path.contains("token=second") {
			Reply::text(MASTER.replace("/live.m3u8", "/new.m3u8"))
		} else if path.starts_with("/live.m3u8") {
			Reply::text(format!("{MEDIA}#EXT-X-DATERANGE:ID=\"stitched-ad-1\"\n"))
		} else {
			Reply::text(MEDIA)
		}
	});
	let session = start(
		&twitch,
		live(AdProxyPreferences {
			enabled: true,
			urls: twitch.proxy_urls(),
		}),
	);
	let (_, master) = load(session.master_url()).await;
	let media_url = session
		.master_url()
		.replace("master.m3u8", first_address(&master));
	let (_, media) = load(&media_url).await;
	assert!(!media.contains("stitched-ad"));
	assert_eq!(twitch.routes(), [
		Route::Proxy(0),
		Route::Proxy(0),
		Route::Direct,
		Route::Direct,
	],);
}

#[tokio::test]
async fn proxies_are_used_only_if_they_are_enabled() {
	let twitch = MockTwitch::start(1).await;
	twitch.answer(|_, _| Reply::text(MASTER));
	let session = start(
		&twitch,
		live(AdProxyPreferences {
			enabled: false,
			urls: twitch.proxy_urls(),
		}),
	);
	load(session.master_url()).await;
	assert_eq!(twitch.routes(), [Route::Direct]);
}

#[tokio::test]
async fn refuses_requests_without_the_secret_or_for_unknown_files() {
	let twitch = MockTwitch::start(0).await;
	let session = start(&twitch, live(AdProxyPreferences::default()));
	let origin = Url::parse(session.master_url()).unwrap();
	for path in ["/", "/master.m3u8", "/0123456789abcdef/master.m3u8"] {
		let url = origin.join(path).unwrap();
		assert_eq!(load(url.as_str()).await.0, StatusCode::NOT_FOUND, "{path}");
	}
	for file in ["0.m3u8", "x.m3u8", "other", ""] {
		let url = session.master_url().replace("master.m3u8", file);
		assert_eq!(load(&url).await.0, StatusCode::NOT_FOUND, "{file}");
	}
	let posted = player().post(session.master_url()).send().await;
	assert_eq!(posted.unwrap().status(), StatusCode::METHOD_NOT_ALLOWED);
	assert_eq!(twitch.requests(), []);
}

#[tokio::test]
async fn tells_the_player_why_a_playlist_failed() {
	let twitch = MockTwitch::start(0).await;
	let session = start(&twitch, live(AdProxyPreferences::default()));
	twitch.answer(|_, _| Reply::Status(404));
	assert_eq!(load(session.master_url()).await.0, StatusCode::NOT_FOUND);
	twitch.answer(|_, _| Reply::text("<html>"));
	assert_eq!(load(session.master_url()).await.0, StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn dropping_the_session_closes_the_server_and_cancels_loading() {
	let twitch = MockTwitch::start(0).await;
	twitch.answer(|_, _| Reply::Hang);
	let session = start(&twitch, live(AdProxyPreferences::default()));
	let url = Url::parse(session.master_url()).unwrap();
	let address = (Ipv4Addr::LOCALHOST, url.port().unwrap());
	let player = tokio::spawn(player().get(url).send());
	twitch.wait_for_hanging(1).await;

	drop(session);

	twitch.wait_for_hanging(0).await;
	let response = timeout(Duration::from_secs(5), player).await.unwrap();
	assert!(response.unwrap().is_err());
	timeout(Duration::from_secs(5), async {
		while TcpStream::connect(address).await.is_ok() {
			sleep(Duration::from_millis(5)).await;
		}
	})
	.await
	.expect("the server stops listening");
}

#[tokio::test]
async fn a_player_that_leaves_cancels_loading() {
	let twitch = MockTwitch::start(0).await;
	twitch.answer(|_, _| Reply::Hang);
	let session = start(&twitch, live(AdProxyPreferences::default()));
	let player = tokio::spawn(player().get(session.master_url()).send());
	twitch.wait_for_hanging(1).await;
	player.abort();
	twitch.wait_for_hanging(0).await;
}

#[test]
fn debug_output_hides_tokens_and_proxy_passwords() {
	let source = live(AdProxyPreferences {
		enabled: true,
		urls: vec!["http://user:password@proxy.example".parse().unwrap()],
	});
	let config = config(source);
	let shown = format!("{config:?}");
	assert!(shown.contains("channel"));
	for secret in ["first", "signature", "password", "proxy.example"] {
		assert!(!shown.contains(secret), "{shown}");
	}
	let session = HlsSession::start(config).unwrap();
	assert_eq!(format!("{session:?}"), "HlsSession { .. }");
}
