//! A stand-in for Twitch and the ad proxies that runs on the device itself.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{future, mem};

use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::header::PROXY_AUTHORIZATION;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use reqwest::Url;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

use super::fetch::{Route, client_builder};
use super::{
	HlsSession, HlsSessionConfig, HlsSource, PlaybackAccessToken, QualitySelection, SupportedCodecs,
};
use crate::settings::{AdProxyPreferences, ProxyUrl};

pub(super) enum Reply {
	Text(String),
	/// The text, after long enough for another request to arrive.
	Slow(String),
	Status(u16),
	/// Nothing, for as long as the connection is open.
	Hang,
}

impl Reply {
	pub(super) fn text(text: impl Into<String>) -> Self {
		Self::Text(text.into())
	}
}

/// The session of a low-latency stream, whose player has loaded the media playlist `media`.
pub(in crate::player) async fn live_session(media: &str) -> HlsSession {
	let source = HlsSource::Live {
		login: "channel".to_owned(),
		low_latency: true,
		ad_proxy: AdProxyPreferences::default(),
		refresh_access_token: Box::new(|| Box::pin(future::ready(None))),
	};
	session(source, media).await
}

/// The session of a video, whose player has loaded the media playlist `media`.
pub(in crate::player) async fn video_session(media: &str) -> HlsSession {
	let source = HlsSource::Vod {
		video_id: "123".to_owned(),
		start: Duration::ZERO,
	};
	session(source, media).await
}

async fn session(source: HlsSource, media: &str) -> HlsSession {
	let twitch = MockTwitch::start(0).await;
	let media = media.to_owned();
	twitch.answer(move |_, path| {
		Reply::text(if path == "/media.m3u8" {
			&media
		} else {
			"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n/media.m3u8\n"
		})
	});
	let token = PlaybackAccessToken {
		value: String::new(),
		signature: String::new(),
	};
	let config = HlsSessionConfig {
		source,
		access_token: token,
		supported_codecs: SupportedCodecs::default(),
		quality: QualitySelection::Auto,
	};
	let session = HlsSession::start_with(twitch.url("/"), config).unwrap();
	let player = client_builder().build().unwrap();
	for playlist in ["master.m3u8", "0.m3u8"] {
		let url = session.master_url().replace("master.m3u8", playlist);
		let response = player.get(url).send().await.unwrap();
		response.error_for_status().unwrap();
	}
	session
}

type Answer = Box<dyn Fn(Route, &str) -> Reply + Send>;

struct Shared {
	answer: Mutex<Answer>,
	requests: Mutex<Vec<(Route, String)>>,
	proxy_authorization: Mutex<Option<String>>,
	/// How many requests hang.
	hanging: watch::Sender<usize>,
}

pub(super) struct MockTwitch {
	origin: SocketAddr,
	proxies: Vec<SocketAddr>,
	shared: Arc<Shared>,
}

impl MockTwitch {
	/// Starts the server, which answers 404 until [`Self::answer`] is called.
	pub(super) async fn start(proxy_count: usize) -> Self {
		let shared = Arc::new(Shared {
			answer: Mutex::new(Box::new(|_, _| Reply::Status(404))),
			requests: Mutex::default(),
			proxy_authorization: Mutex::default(),
			hanging: watch::Sender::new(0),
		});
		let origin = listen(Route::Direct, &shared).await;
		let mut proxies = Vec::new();
		for index in 0..proxy_count {
			proxies.push(listen(Route::Proxy(index), &shared).await);
		}
		Self {
			origin,
			proxies,
			shared,
		}
	}

	/// Answers each request from now on with what `answer` returns for its route and path.
	pub(super) fn answer(&self, answer: impl Fn(Route, &str) -> Reply + Send + 'static) {
		*self.shared.answer.lock().unwrap() = Box::new(answer);
	}

	pub(super) fn url(&self, path: &str) -> Url {
		Url::parse(&format!("http://{}{path}", self.origin)).unwrap()
	}

	pub(super) fn proxy_urls(&self) -> Vec<ProxyUrl> {
		self.proxies
			.iter()
			.map(|address| format!("http://{address}").parse().unwrap())
			.collect()
	}

	/// Returns the route and the path of each request since the last call.
	pub(super) fn requests(&self) -> Vec<(Route, String)> {
		mem::take(&mut self.shared.requests.lock().unwrap())
	}

	pub(super) fn routes(&self) -> Vec<Route> {
		self.requests()
			.into_iter()
			.map(|(route, _)| route)
			.collect()
	}

	pub(super) fn proxy_authorization(&self) -> Option<String> {
		self.shared.proxy_authorization.lock().unwrap().clone()
	}

	/// Waits until `count` requests hang.
	pub(super) async fn wait_for_hanging(&self, count: usize) {
		let mut hanging = self.shared.hanging.subscribe();
		timeout(
			Duration::from_secs(5),
			hanging.wait_for(|hanging| *hanging == count),
		)
		.await
		.expect("the number of open requests changes in time")
		.unwrap();
	}
}

async fn listen(route: Route, shared: &Arc<Shared>) -> SocketAddr {
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let shared = Arc::clone(shared);
	tokio::spawn(async move {
		loop {
			let (stream, _) = listener.accept().await.unwrap();
			let shared = Arc::clone(&shared);
			tokio::spawn(async move {
				let service = service_fn(|request| reply(route, &shared, request));
				// Fails when the client leaves, which some tests are about.
				let _ = http1::Builder::new()
					.serve_connection(TokioIo::new(stream), service)
					.await;
			});
		}
	});
	address
}

async fn reply(
	route: Route, shared: &Shared, request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
	let path = request.uri().path_and_query().unwrap().to_string();
	if let Some(authorization) = request.headers().get(PROXY_AUTHORIZATION) {
		*shared.proxy_authorization.lock().unwrap() =
			Some(authorization.to_str().unwrap().to_owned());
	}
	let reply = (shared.answer.lock().unwrap())(route, &path);
	shared.requests.lock().unwrap().push((route, path));
	let text = match reply {
		Reply::Text(text) => text,
		Reply::Slow(text) => {
			sleep(Duration::from_millis(100)).await;
			text
		}
		Reply::Status(status) => {
			let mut response = Response::new(Full::default());
			*response.status_mut() = status.try_into().unwrap();
			return Ok(response);
		}
		Reply::Hang => {
			let _hanging = Hanging::start(&shared.hanging);
			future::pending().await
		}
	};
	Ok(Response::new(Full::from(text)))
}

struct Hanging<'a>(&'a watch::Sender<usize>);

impl<'a> Hanging<'a> {
	fn start(count: &'a watch::Sender<usize>) -> Self {
		count.send_modify(|count| *count += 1);
		Self(count)
	}
}

impl Drop for Hanging<'_> {
	fn drop(&mut self) {
		self.0.send_modify(|count| *count -= 1);
	}
}
