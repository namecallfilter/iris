//! Loading of playlists from Twitch, directly or through the viewer's ad proxies.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::{Client, ClientBuilder, Proxy, StatusCode, Url};
use rustls::{ClientConfig, RootCertStore};
use thiserror::Error;
use tokio::time::{Instant, timeout_at};

const USER_AGENT: &str = concat!("Iris/", env!("CARGO_PKG_VERSION"), " (Android Media3)");

/// How long a proxy that could not be used is left out.
const PROXY_COOLDOWN: Duration = Duration::from_secs(60);

/// How long loading a playlist may take. Media3 gives up on a playlist after 8 seconds.
#[derive(Clone, Copy, Debug)]
pub(super) struct Timeouts {
	/// Shorter than the player's, which cancels the request and with it the handling of a failure.
	pub direct: Duration,
	pub proxy: Duration,
	/// The limit for all proxies together, before the playlist is loaded directly.
	pub all_proxies: Duration,
}

impl Default for Timeouts {
	fn default() -> Self {
		Self {
			direct: Duration::from_secs(6),
			proxy: Duration::from_secs(3),
			all_proxies: Duration::from_secs(6),
		}
	}
}

/// How a playlist was loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
	Direct,
	/// Through the proxy with this index.
	Proxy(usize),
}

impl fmt::Display for Route {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Direct => formatter.write_str("directly"),
			Self::Proxy(index) => write!(formatter, "through ad proxy {}", index + 1),
		}
	}
}

pub(super) struct Manifest {
	pub route: Route,
	/// Where the playlist was after redirects.
	pub url: Url,
	pub text: String,
}

/// Why a playlist could not be loaded. Its messages don't name the address, which holds tokens.
#[derive(Debug, Error)]
pub(super) enum FetchError {
	#[error("the server answered {0}")]
	Status(StatusCode),
	#[error("the server did not answer in time")]
	Timeout,
	#[error("{0}")]
	Connection(reqwest::Error),
}

impl From<reqwest::Error> for FetchError {
	fn from(error: reqwest::Error) -> Self {
		if let Some(status) = error.status() {
			Self::Status(status)
		} else if error.is_timeout() {
			Self::Timeout
		} else {
			Self::Connection(error.without_url())
		}
	}
}

impl FetchError {
	/// Whether the proxy itself failed, rather than Twitch refusing the request.
	fn is_proxy_failure(&self) -> bool {
		!matches!(self, Self::Status(status) if *status != StatusCode::PROXY_AUTHENTICATION_REQUIRED)
	}
}

struct ProxyEndpoint {
	client: Client,
	unusable_until: Mutex<Option<Instant>>,
}

impl ProxyEndpoint {
	fn is_usable(&self, now: Instant) -> bool {
		self.unusable_until
			.lock()
			.expect("nothing panics while it holds the lock")
			.is_none_or(|until| until <= now)
	}

	fn leave_out(&self, now: Instant) {
		*self
			.unusable_until
			.lock()
			.expect("nothing panics while it holds the lock") = Some(now + PROXY_COOLDOWN);
	}
}

pub(super) struct ManifestFetcher {
	direct: Client,
	proxies: Vec<ProxyEndpoint>,
	timeouts: Timeouts,
}

impl ManifestFetcher {
	/// Uses the proxies in the order of `proxy_urls`, without those that aren't HTTP proxies.
	pub(super) fn new(proxy_urls: &[String], timeouts: Timeouts) -> reqwest::Result<Self> {
		let mut proxies = Vec::new();
		for (index, proxy_url) in proxy_urls.iter().enumerate() {
			if let Some(proxy) = parse_proxy(proxy_url) {
				proxies.push(ProxyEndpoint {
					client: client_builder()
						.timeout(timeouts.proxy)
						.proxy(proxy)
						.build()?,
					unusable_until: Mutex::new(None),
				});
			} else {
				log::warn!("ad proxy setting {} is not an HTTP proxy", index + 1);
			}
		}
		Ok(Self {
			direct: client_builder().timeout(timeouts.direct).build()?,
			proxies,
			timeouts,
		})
	}

	pub(super) fn has_proxies(&self) -> bool {
		!self.proxies.is_empty()
	}

	pub(super) async fn fetch_directly(&self, url: &Url) -> Result<Manifest, FetchError> {
		fetch(&self.direct, Route::Direct, url).await
	}

	/// Loads a playlist through the first proxy that answers, or directly if none does in time.
	pub(super) async fn fetch_through_proxies(&self, url: &Url) -> Result<Manifest, FetchError> {
		let deadline = Instant::now() + self.timeouts.all_proxies;
		for (index, proxy) in self.proxies.iter().enumerate() {
			if !proxy.is_usable(Instant::now()) {
				continue;
			}
			let route = Route::Proxy(index);
			let Ok(result) = timeout_at(deadline, fetch(&proxy.client, route, url)).await else {
				log::warn!("the ad proxies did not answer in time");
				break;
			};
			match result {
				Ok(manifest) => return Ok(manifest),
				Err(error) => {
					log::warn!("loading a playlist {route} failed: {error}");
					if error.is_proxy_failure() {
						proxy.leave_out(Instant::now());
					}
				}
			}
		}
		self.fetch_directly(url).await
	}
}

pub(super) fn client_builder() -> ClientBuilder {
	// Unlike the usual providers, this one needs no C compiler for Android.
	let provider = Arc::new(rustls_graviola::default_provider());
	let roots = RootCertStore {
		roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
	};
	let tls = ClientConfig::builder_with_provider(provider)
		.with_safe_default_protocol_versions()
		.expect("the provider has cipher suites for TLS 1.2 and 1.3")
		.with_root_certificates(roots)
		.with_no_client_auth();
	Client::builder()
		.user_agent(USER_AGENT)
		.no_proxy()
		.tls_backend_preconfigured(tls)
}

async fn fetch(client: &Client, route: Route, url: &Url) -> Result<Manifest, FetchError> {
	let response = client.get(url.clone()).send().await?.error_for_status()?;
	Ok(Manifest {
		route,
		url: response.url().clone(),
		text: response.text().await?,
	})
}

/// Reads the address of an HTTP proxy, such as `http://user:password@proxy.example:8080`.
fn parse_proxy(value: &str) -> Option<Proxy> {
	let url = Url::parse(value).ok()?;
	let has_only_a_password = url.username().is_empty() && url.password().is_some();
	if url.scheme() != "http"
		|| url.port() == Some(0)
		|| url.path() != "/"
		|| url.query().is_some()
		|| url.fragment().is_some()
		|| has_only_a_password
	{
		return None;
	}
	Proxy::all(url).ok()
}

#[cfg(test)]
mod tests {
	use std::net::TcpListener;

	use tokio::time::timeout;

	use super::super::mock_twitch::{MockTwitch, Reply};
	use super::*;

	const PATH: &str = "/live.m3u8";

	fn fetcher(proxy_urls: &[String]) -> ManifestFetcher {
		ManifestFetcher::new(proxy_urls, Timeouts::default()).unwrap()
	}

	/// The address of a proxy that refuses connections.
	fn closed_proxy() -> String {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		format!("http://{}", listener.local_addr().unwrap())
	}

	#[test]
	fn accepts_only_http_proxies() {
		for valid in [
			"http://proxy.example:8080",
			"http://proxy.example/",
			"http://user:pass@proxy.example:8080",
		] {
			assert!(parse_proxy(valid).is_some(), "{valid}");
		}
		for invalid in [
			"",
			"not a proxy",
			"https://proxy.example:8080",
			"socks5://proxy.example:8080",
			"http://proxy.example:8080/path",
			"http://proxy.example:8080/?query",
			"http://:pass@proxy.example:8080",
			"http://proxy.example:99999",
			"http://proxy.example:0",
		] {
			assert!(parse_proxy(invalid).is_none(), "{invalid}");
		}
	}

	#[tokio::test]
	async fn uses_the_first_proxy_that_answers() {
		let twitch = MockTwitch::start(2).await;
		let fetcher = fetcher(&twitch.proxy_urls());
		twitch.answer(|route, _| match route {
			Route::Proxy(0) => Reply::Status(502),
			_ => Reply::text("playlist"),
		});

		let manifest = fetcher
			.fetch_through_proxies(&twitch.url(PATH))
			.await
			.unwrap();

		assert_eq!(manifest.route, Route::Proxy(1));
		assert_eq!(manifest.text, "playlist");
		assert_eq!(twitch.routes(), [Route::Proxy(0), Route::Proxy(1)]);
	}

	#[tokio::test]
	async fn loads_directly_when_every_proxy_fails() {
		let twitch = MockTwitch::start(1).await;
		let mut proxy_urls = vec![closed_proxy(), "https://unsupported.example".to_owned()];
		proxy_urls.extend(twitch.proxy_urls());
		let fetcher = fetcher(&proxy_urls);
		twitch.answer(|route, _| match route {
			Route::Proxy(_) => Reply::Status(500),
			Route::Direct => Reply::text("playlist"),
		});

		let manifest = fetcher
			.fetch_through_proxies(&twitch.url(PATH))
			.await
			.unwrap();

		assert_eq!(manifest.route, Route::Direct);
	}

	#[tokio::test]
	async fn a_proxy_that_hangs_is_left_out_afterwards() {
		let twitch = MockTwitch::start(2).await;
		let timeouts = Timeouts {
			proxy: Duration::from_millis(500),
			..Timeouts::default()
		};
		let fetcher = ManifestFetcher::new(&twitch.proxy_urls(), timeouts).unwrap();
		twitch.answer(|route, _| match route {
			Route::Proxy(0) => Reply::Hang,
			_ => Reply::text("playlist"),
		});

		let url = twitch.url(PATH);
		let first = fetcher.fetch_through_proxies(&url).await.unwrap();
		assert_eq!(first.route, Route::Proxy(1));
		twitch.requests();
		fetcher.fetch_through_proxies(&url).await.unwrap();
		assert_eq!(twitch.routes(), [Route::Proxy(1)]);
	}

	#[tokio::test]
	async fn all_proxies_together_have_a_limit() {
		let twitch = MockTwitch::start(3).await;
		let timeouts = Timeouts {
			proxy: Duration::from_secs(60),
			all_proxies: Duration::from_millis(200),
			..Timeouts::default()
		};
		let fetcher = ManifestFetcher::new(&twitch.proxy_urls(), timeouts).unwrap();
		twitch.answer(|route, _| match route {
			Route::Proxy(_) => Reply::Hang,
			Route::Direct => Reply::text("playlist"),
		});

		let url = twitch.url(PATH);
		let loading = timeout(Duration::from_secs(30), fetcher.fetch_through_proxies(&url));
		let manifest = loading.await.expect("the limit applies").unwrap();
		assert_eq!(manifest.route, Route::Direct);
	}

	#[tokio::test]
	async fn a_refusal_by_twitch_does_not_leave_the_proxy_out() {
		let twitch = MockTwitch::start(1).await;
		let fetcher = fetcher(&twitch.proxy_urls());
		twitch.answer(|_, _| Reply::Status(404));

		for _ in 0..2 {
			let error = fetcher.fetch_through_proxies(&twitch.url(PATH)).await.err();
			assert!(matches!(
				error,
				Some(FetchError::Status(StatusCode::NOT_FOUND))
			));
		}

		let both = [Route::Proxy(0), Route::Direct];
		assert_eq!(twitch.routes(), [both, both].concat());
	}

	#[test]
	fn a_proxy_is_usable_again_after_the_cooldown() {
		let proxy = ProxyEndpoint {
			client: client_builder().build().unwrap(),
			unusable_until: Mutex::new(None),
		};
		let now = Instant::now();
		assert!(proxy.is_usable(now));
		proxy.leave_out(now);
		assert!(!proxy.is_usable(now));
		assert!(proxy.is_usable(now + PROXY_COOLDOWN));
	}

	#[tokio::test]
	async fn signs_in_to_the_proxy() {
		let twitch = MockTwitch::start(1).await;
		let proxy_url = twitch.proxy_urls()[0].replace("http://", "http://user:p%40ss@");
		let fetcher = fetcher(&[proxy_url]);
		twitch.answer(|_, _| Reply::text("playlist"));

		fetcher
			.fetch_through_proxies(&twitch.url(PATH))
			.await
			.unwrap();

		// "user:p@ss" in Base64.
		assert_eq!(
			twitch.proxy_authorization().as_deref(),
			Some("Basic dXNlcjpwQHNz"),
		);
	}

	#[tokio::test]
	async fn errors_do_not_name_the_address() {
		let mut url = Url::parse(&closed_proxy()).unwrap();
		url.set_query(Some("token=secret"));
		let error = fetcher(&[]).fetch_directly(&url).await.err().unwrap();
		assert!(matches!(error, FetchError::Connection(_)));
		assert!(!format!("{error} {error:?}").contains("secret"));
	}
}
