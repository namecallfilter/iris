use std::fmt::Write as _;
use std::future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::time;

use super::super::fetch::Timeouts;
use super::super::mock_twitch::{MockTwitch, Reply};
use super::*;

const MASTER: &str = "/master.m3u8?token=t";
const FRESH_MASTER: &str = "/fresh.m3u8?token=f";
const HIGH: &str = "/high.m3u8?token=h";
const LOW: &str = "/low.m3u8?token=l";
const NEW_HIGH: &str = "/new.m3u8?token=n";

struct Fixture {
	twitch: MockTwitch,
	playback: Playback,
	status: watch::Receiver<HlsStatus>,
	quality: watch::Sender<QualitySelection>,
	refreshes: Arc<AtomicUsize>,
}

impl Fixture {
	async fn new(proxies: usize, kind: impl FnOnce(FreshMasterUrl) -> StreamKind) -> Self {
		let twitch = MockTwitch::start(proxies).await;
		let refreshes = Arc::new(AtomicUsize::new(0));
		let (fresh_url, counter) = (twitch.url(FRESH_MASTER), Arc::clone(&refreshes));
		let stream = Stream {
			kind: kind(Box::new(move || {
				counter.fetch_add(1, Ordering::Relaxed);
				Box::pin(future::ready(Some(fresh_url.clone())))
			})),
			master_url: twitch.url(MASTER),
			codecs: SupportedCodecs::default(),
		};
		let fetcher = ManifestFetcher::new(&twitch.proxy_urls(), Timeouts::default()).unwrap();
		let (quality, selected_quality) = watch::channel(QualitySelection::Auto);
		let (status_sender, status) = watch::channel(HlsStatus::default());
		Self {
			playback: Playback::new(stream, fetcher, selected_quality, status_sender),
			twitch,
			status,
			quality,
			refreshes,
		}
	}

	/// A live stream whose master playlist, with the renditions `HIGH` (0) and `LOW` (1), was loaded.
	async fn live(proxies: usize) -> Self {
		let fixture = Self::new(proxies, |fresh_master_url| StreamKind::Live {
			low_latency: true,
			fresh_master_url,
		})
		.await;
		fixture
			.twitch
			.answer(|_, _| Reply::text(master(&[(HIGH, "1280x720"), (LOW, "640x360")])));
		fixture.load_master().await.unwrap();
		fixture.twitch.requests();
		fixture
	}

	async fn load_master(&self) -> Result<String, PlaybackError> {
		self.playback.master(|id| format!("id-{id}")).await
	}

	async fn load(&self, id: usize) -> String {
		self.playback.media(id, None).await.unwrap()
	}

	/// Loads a rendition with each playlist having no ads.
	async fn load_clean(&self, id: usize, times: usize) {
		self.twitch.answer(|_, _| Reply::text(clean("clean")));
		for _ in 0..times {
			self.load(id).await;
		}
		self.twitch.requests();
	}

	fn refreshes(&self) -> usize {
		self.refreshes.load(Ordering::Relaxed)
	}
}

fn master(renditions: &[(&str, &str)]) -> String {
	let mut text = "#EXTM3U\n".to_owned();
	for (path, size) in renditions {
		writeln!(
			text,
			"#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION={size},STABLE-VARIANT-ID=\"{size}\"\n{path}",
		)
		.unwrap();
	}
	text
}

fn fresh_master() -> String {
	master(&[(NEW_HIGH, "1280x720")])
}

/// A playlist without ads whose segments are named `name`.
fn clean(name: &str) -> String {
	format!(
		"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:100\n#EXT-X-DISCONTINUITY-SEQUENCE:1\n#EXTINF:2,\n{name}-1.ts\n#EXTINF:2,\n{name}-2.ts\n",
	)
}

fn with_ads(name: &str) -> String {
	format!(
		"{}#EXT-X-DATERANGE:ID=\"stitched-ad-1\",CLASS=\"twitch-stitched-ad\"\n",
		clean(name),
	)
}

fn ended(name: &str) -> String {
	format!("{}#EXT-X-ENDLIST\n", clean(name))
}

fn direct(path: &str) -> (Route, String) {
	(Route::Direct, path.to_owned())
}

fn proxied(path: &str) -> (Route, String) {
	(Route::Proxy(0), path.to_owned())
}

#[tokio::test]
async fn the_master_playlist_goes_through_the_proxies_in_order() {
	let fixture = Fixture::new(2, |fresh_master_url| StreamKind::Live {
		low_latency: true,
		fresh_master_url,
	})
	.await;
	fixture.twitch.answer(|route, _| match route {
		Route::Proxy(_) => Reply::Status(502),
		Route::Direct => Reply::text(master(&[(HIGH, "1280x720")])),
	});

	let rendered = fixture.load_master().await.unwrap();

	assert!(rendered.ends_with("\nid-0\n"));
	assert_eq!(fixture.twitch.routes(), [
		Route::Proxy(0),
		Route::Proxy(1),
		Route::Direct
	],);
}

#[tokio::test]
async fn only_the_first_load_of_each_rendition_goes_through_the_proxies() {
	let fixture = Fixture::live(1).await;
	fixture.twitch.answer(|_, _| Reply::text(clean("a")));

	for id in [0, 0, 1, 1] {
		fixture.load(id).await;
	}

	assert_eq!(fixture.twitch.requests(), [
		proxied(HIGH),
		direct(HIGH),
		proxied(LOW),
		direct(LOW)
	],);
}

#[tokio::test]
async fn refuses_playlists_that_no_master_playlist_lists() {
	let fixture = Fixture::live(1).await;
	let error = fixture.playback.media(2, None).await.unwrap_err();
	assert!(matches!(error, PlaybackError::UnknownPlaylist));
	assert_eq!(fixture.twitch.requests(), []);
}

#[tokio::test]
async fn a_new_master_playlist_has_new_ids() {
	let fixture = Fixture::live(1).await;
	fixture
		.twitch
		.answer(|_, _| Reply::text(master(&[(NEW_HIGH, "1280x720")])));
	let rendered = fixture.load_master().await.unwrap();
	assert!(rendered.ends_with("\nid-2\n"));
	fixture.twitch.requests();

	fixture.twitch.answer(|_, _| Reply::text(clean("a")));
	assert!(fixture.playback.media(0, None).await.is_err());
	fixture.load(2).await;
	assert_eq!(fixture.twitch.requests(), [proxied(NEW_HIGH)]);
}

#[tokio::test]
async fn a_failed_reload_is_not_sent_through_the_proxies() {
	let fixture = Fixture::live(1).await;
	fixture.load_clean(0, 1).await;
	fixture.twitch.answer(|_, _| Reply::Status(500));
	assert!(fixture.playback.media(0, None).await.is_err());
	assert_eq!(fixture.twitch.requests(), [direct(HIGH)]);
}

#[tokio::test]
async fn unusable_playlists_are_errors_and_replace_nothing() {
	let fixture = Fixture::live(1).await;
	for text in [
		"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:1\n# stitched-ad",
		"#EXTM3U\n#EXTINF:2,\nno-sequence.ts",
	] {
		fixture.twitch.answer(move |_, _| Reply::text(text));
		let error = fixture.playback.media(0, None).await.unwrap_err();
		assert!(matches!(error, PlaybackError::Playlist(_)), "{error}");
	}
	assert_eq!(fixture.refreshes(), 0);
}

#[tokio::test]
async fn a_live_stream_may_end_only_after_it_started() {
	let fixture = Fixture::live(0).await;
	fixture.twitch.answer(|_, _| Reply::text(ended("a")));
	let error = fixture.playback.media(0, None).await.unwrap_err();
	assert!(matches!(
		error,
		PlaybackError::Playlist(PlaylistError::Ended)
	));

	fixture.load_clean(0, 1).await;
	fixture.twitch.answer(|_, _| Reply::text(ended("a")));
	assert!(fixture.load(0).await.contains("#EXT-X-ENDLIST"));
}

#[tokio::test]
async fn ads_stay_without_proxies() {
	let fixture = Fixture::live(0).await;
	fixture.twitch.answer(|_, _| Reply::text(with_ads("a")));
	assert!(fixture.load(0).await.contains("stitched-ad"));
	assert_eq!(fixture.refreshes(), 0);
	assert_eq!(fixture.twitch.requests(), [direct(HIGH)]);
}

#[tokio::test]
async fn ads_from_a_proxy_are_replaced_directly() {
	let fixture = Fixture::live(1).await;
	fixture.twitch.answer(|route, path| match (route, path) {
		(Route::Direct, FRESH_MASTER) => Reply::text(fresh_master()),
		(Route::Direct, NEW_HIGH) => Reply::text(clean("new")),
		_ => Reply::text(with_ads("old")),
	});

	assert!(fixture.load(0).await.contains("/new-1.ts"));
	assert_eq!(fixture.twitch.requests(), [
		proxied(HIGH),
		direct(FRESH_MASTER),
		direct(NEW_HIGH)
	],);
	assert_eq!(fixture.refreshes(), 1);

	// Reloads stay with the new assignment, and ask for updates like the player does.
	fixture.twitch.answer(|_, _| Reply::text(clean("newer")));
	fixture
		.playback
		.media(0, Some("_HLS_msn=120&other=1&_HLS_skip=YES"))
		.await
		.unwrap();
	let update = format!("{NEW_HIGH}&_HLS_msn=120&_HLS_skip=YES");
	assert_eq!(fixture.twitch.requests(), [direct(&update)]);
}

#[tokio::test]
async fn ads_from_twitch_are_replaced_through_a_proxy() {
	let fixture = Fixture::live(1).await;
	fixture.load_clean(0, 1).await;
	fixture.twitch.answer(|route, path| match (route, path) {
		(Route::Proxy(0), FRESH_MASTER) => Reply::text(fresh_master()),
		(Route::Proxy(0), NEW_HIGH) => Reply::text(clean("new")),
		_ => Reply::text(with_ads("old")),
	});

	assert!(fixture.load(0).await.contains("/new-1.ts"));
	assert_eq!(fixture.twitch.requests(), [
		direct(HIGH),
		proxied(FRESH_MASTER),
		proxied(NEW_HIGH)
	],);
}

#[tokio::test]
async fn ads_play_when_they_cannot_be_replaced() {
	for fresh in [
		Reply::Status(500),
		Reply::text("<html>"),
		Reply::text(master(&[(NEW_HIGH, "640x480")])),
	] {
		let fixture = Fixture::live(1).await;
		let fresh = Mutex::new(Some(fresh));
		fixture.twitch.answer(move |_, path| match path {
			FRESH_MASTER => fresh.lock().unwrap().take().unwrap(),
			_ => Reply::text(with_ads("old")),
		});
		assert!(fixture.load(0).await.contains("/old-1.ts"));
		assert_eq!(fixture.twitch.requests(), [
			proxied(HIGH),
			direct(FRESH_MASTER)
		],);
	}
}

#[tokio::test]
async fn a_replacement_that_has_ended_is_not_kept() {
	let fixture = Fixture::live(1).await;
	fixture.twitch.answer(|_, path| match path {
		FRESH_MASTER => Reply::text(fresh_master()),
		NEW_HIGH => Reply::text(ended("new")),
		_ => Reply::text(with_ads("old")),
	});
	assert!(fixture.load(0).await.contains("/old-1.ts"));
	fixture.twitch.requests();

	fixture.twitch.answer(|_, _| Reply::text(clean("old")));
	fixture.load(0).await;
	assert_eq!(fixture.twitch.requests(), [direct(HIGH)]);
}

#[tokio::test]
async fn the_playlist_of_a_proxy_wins_when_both_have_ads() {
	let answer = |_, path: &str| match path {
		FRESH_MASTER => Reply::text(fresh_master()),
		NEW_HIGH => Reply::text(with_ads("new")),
		_ => Reply::text(with_ads("old")),
	};
	let proxied_first = Fixture::live(1).await;
	proxied_first.twitch.answer(answer);
	assert!(proxied_first.load(0).await.contains("/old-1.ts"));

	let direct_first = Fixture::live(1).await;
	direct_first.load_clean(0, 1).await;
	direct_first.twitch.answer(answer);
	assert!(direct_first.load(0).await.contains("/new-1.ts"));
	direct_first.twitch.requests();
	direct_first.load(0).await;
	assert_eq!(direct_first.twitch.requests(), [direct(NEW_HIGH)]);
}

#[tokio::test]
async fn one_series_of_ads_is_replaced_once_for_all_renditions() {
	let fixture = Fixture::live(1).await;
	let answer = |_, path: &str| match path {
		FRESH_MASTER => Reply::Status(500),
		_ => Reply::text(with_ads("old")),
	};
	fixture.twitch.answer(answer);
	for id in [0, 1, 0] {
		fixture.load(id).await;
	}
	assert_eq!(fixture.refreshes(), 1);

	fixture.load_clean(0, 15).await;
	fixture.twitch.answer(answer);
	fixture.load(0).await;
	assert_eq!(fixture.refreshes(), 1);

	fixture.load_clean(0, 16).await;
	fixture.twitch.answer(answer);
	fixture.load(0).await;
	assert_eq!(fixture.refreshes(), 2);
}

#[tokio::test]
async fn ads_in_the_replacement_bring_the_original_back() {
	let fixture = Fixture::live(1).await;
	fixture.twitch.answer(|_, path| match path {
		FRESH_MASTER => Reply::text(fresh_master()),
		NEW_HIGH => Reply::text(clean("new")),
		_ => Reply::text(with_ads("old")),
	});
	fixture.load(0).await;
	fixture.twitch.requests();

	fixture.twitch.answer(|_, path| match path {
		NEW_HIGH => Reply::text(with_ads("new")),
		_ => Reply::text(clean("old")),
	});
	assert!(fixture.load(0).await.contains("/old-1.ts"));
	assert_eq!(fixture.twitch.requests(), [direct(NEW_HIGH), direct(HIGH)],);
}

#[tokio::test]
async fn a_failed_replacement_is_dropped() {
	let fixture = Fixture::live(1).await;
	fixture.twitch.answer(|_, path| match path {
		FRESH_MASTER => Reply::text(fresh_master()),
		NEW_HIGH => Reply::text(clean("new")),
		_ => Reply::text(with_ads("old")),
	});
	fixture.load(0).await;
	fixture.twitch.answer(|_, _| Reply::Status(404));
	assert!(fixture.playback.media(0, None).await.is_err());
	fixture.twitch.requests();

	fixture.twitch.answer(|_, _| Reply::text(clean("old")));
	fixture.load(0).await;
	assert_eq!(fixture.twitch.requests(), [direct(HIGH)]);
}

#[tokio::test]
async fn a_replacement_that_hangs_is_dropped_before_the_player_gives_up() {
	let fixture = Fixture::live(1).await;
	fixture.twitch.answer(|_, path| match path {
		FRESH_MASTER => Reply::text(fresh_master()),
		NEW_HIGH => Reply::text(clean("new")),
		_ => Reply::text(with_ads("old")),
	});
	assert!(fixture.load(0).await.contains("/new-1.ts"));

	fixture.twitch.answer(|_, path| match path {
		NEW_HIGH => Reply::Hang,
		_ => Reply::text(clean("old")),
	});
	time::pause();
	let loading = timeout(Duration::from_secs(8), async {
		// The player's time runs before its request arrives.
		time::sleep(Duration::from_millis(100)).await;
		fixture.playback.media(0, None).await
	})
	.await;
	time::resume();
	assert!(matches!(
		loading,
		Ok(Err(PlaybackError::Fetch(FetchError::Timeout)))
	));
	assert!(fixture.load(0).await.contains("/old-1.ts"));
}

#[tokio::test]
async fn simultaneous_loads_share_one_replacement() {
	let fixture = Fixture::live(1).await;
	fixture.twitch.answer(|_, path| match path {
		FRESH_MASTER => Reply::Slow(fresh_master()),
		NEW_HIGH => Reply::text(clean("new")),
		_ => Reply::text(with_ads("old")),
	});
	let (first, second) = tokio::join!(fixture.load(0), fixture.load(0));
	assert!(first.contains("/new-1.ts"));
	assert!(second.contains("/new-1.ts"));
	assert_eq!(fixture.refreshes(), 1);
}

#[tokio::test]
async fn every_load_of_a_low_latency_stream_tells_the_live_edge() {
	let fixture = Fixture::live(0).await;
	fixture
		.twitch
		.answer(|_, _| Reply::text(format!("{}#EXT-X-TWITCH-PREFETCH:a-3.ts\n", clean("a"))));
	for _ in 0..2 {
		let playlist = fixture.load(0).await;
		assert!(playlist.contains("#EXT-X-START:TIME-OFFSET=3.500,PRECISE=YES\n"));
		assert!(playlist.contains("#EXTINF:2.000,\nhttp://"));
	}
}

#[tokio::test]
async fn without_low_latency_the_player_gets_only_complete_segments() {
	let fixture = Fixture::new(0, |fresh_master_url| StreamKind::Live {
		low_latency: false,
		fresh_master_url,
	})
	.await;
	fixture
		.twitch
		.answer(|_, _| Reply::text(master(&[(HIGH, "1280x720")])));
	fixture.load_master().await.unwrap();
	fixture
		.twitch
		.answer(|_, _| Reply::text(format!("{}#EXT-X-TWITCH-PREFETCH:a-3.ts\n", clean("a"))));
	let playlist = fixture.load(0).await;
	assert_eq!(playlist.matches("#EXTINF:").count(), 2);
	assert!(!playlist.contains("#EXT-X-START:"));
}

#[tokio::test]
async fn a_video_is_served_with_its_start_and_the_part_that_is_listed() {
	let start = Duration::from_secs(4);
	let fixture = Fixture::new(0, |_| StreamKind::Vod { start }).await;
	fixture
		.twitch
		.answer(|_, _| Reply::text(master(&[(HIGH, "1280x720")])));
	fixture.load_master().await.unwrap();
	fixture.twitch.answer(|_, _| {
		Reply::text("#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\n0.ts\n#EXT-X-ENDLIST\n")
	});
	assert_eq!(
		fixture.load(0).await,
		format!(
			"#EXTM3U\n#EXT-X-START:TIME-OFFSET=4.000,PRECISE=YES\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\n{}\n#EXT-X-ENDLIST\n",
			fixture.twitch.url("/0.ts"),
		),
	);
	assert_eq!(fixture.status.borrow().video_part, None);

	fixture.twitch.answer(|_, _| {
		Reply::text(
			"#EXTM3U\n#EXT-X-IVS-TOTALDURATION:60\n#EXT-X-IVS-CONTENT-OFFSET:0\n#EXT-X-PROGRAM-DATE-TIME:2026-07-28T12:00:00Z\n#EXTINF:6,\n0.ts\n",
		)
	});
	fixture.load(0).await;
	let part = fixture.status.borrow().video_part.unwrap();
	assert_eq!(part.duration, Duration::from_mins(1));
}

#[tokio::test]
async fn the_status_tells_the_qualities_the_server_time_and_the_ads() {
	let fixture = Fixture::live(0).await;
	let server_time = Timestamp::now() + Duration::from_secs(90);
	let cue = |id: &str, age: u64| {
		format!(
			"#EXT-X-DATERANGE:ID=\"stitched-ad-{id}\",START-DATE=\"{}\",DURATION=15\n",
			server_time - Duration::from_secs(age),
		)
	};
	let first = format!(
		"{}#EXT-X-DATERANGE:ID=\"playlist\",X-SERVER-TIME=\"{}\"\n{}{}",
		clean("a"),
		server_time.as_second(),
		cue("old", 2 * 60 * 60),
		cue("first", 20),
	);
	fixture
		.twitch
		.answer(move |_, _| Reply::text(first.clone()));
	fixture.load(0).await;
	let second = format!("{}{}{}", clean("a"), cue("first", 20), cue("second", 5));
	fixture
		.twitch
		.answer(move |_, _| Reply::text(second.clone()));
	fixture.load(0).await;
	fixture.load_clean(0, 1).await;

	let status = fixture.status.borrow();
	let labels: Vec<String> = status.qualities.iter().map(Quality::to_string).collect();
	assert_eq!(labels, ["720p", "360p"]);
	let offset = status.server_clock_offset_ms.unwrap();
	assert!((88_000..=90_000).contains(&offset), "{offset}");
	let ads: Vec<&str> = status.ad_cues.iter().map(|cue| cue.id.as_str()).collect();
	assert_eq!(
		ads,
		["stitched-ad-old", "stitched-ad-first", "stitched-ad-second"][1..]
	);
}

#[tokio::test]
async fn the_selected_quality_applies_to_the_next_master_playlist() {
	let fixture = Fixture::live(0).await;
	let low = fixture.status.borrow().qualities[1];
	fixture.quality.send_replace(QualitySelection::Fixed(low));
	let rendered = fixture.load_master().await.unwrap();
	assert_eq!(rendered.matches("#EXT-X-STREAM-INF:").count(), 1);
	assert!(rendered.contains("RESOLUTION=640x360"));
	assert_eq!(fixture.status.borrow().qualities.len(), 2);
}

#[test]
fn update_parameters_replace_only_their_kind() {
	let url = Url::parse("https://proxy.test/v.m3u8?token=p&_HLS_msn=old&tag=a%2Bb#x").unwrap();
	let update = with_update_parameters(&url, Some("keep=no&_HLS_msn=7&_HLS_part=1&_HLS_part=2"));
	assert_eq!(
		update.as_str(),
		"https://proxy.test/v.m3u8?token=p&tag=a%2Bb&_HLS_msn=7&_HLS_part=1&_HLS_part=2",
	);
	let plain = Url::parse("https://proxy.test/v.m3u8").unwrap();
	assert_eq!(with_update_parameters(&plain, None), plain);
}
