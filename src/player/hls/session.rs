//! The lifetime of one stream's playlists.

use std::convert::Infallible;
use std::fmt::{self, Write as _};
use std::net::{Ipv4Addr, TcpListener as StdTcpListener};
use std::{io, thread};

use reqwest::Url;
use tokio::net::TcpListener;
use tokio::runtime;
use tokio::sync::{oneshot, watch};

use super::BoxFuture;
use super::codecs::SupportedCodecs;
use super::fetch::{ManifestFetcher, Timeouts};
use super::master::QualitySelection;
use super::playback::{HlsStatus, Playback, Stream, StreamKind};
use super::server::{master_path, serve};
use super::usher::{PlaybackAccessToken, live_master_url, vod_master_url};

const USHER: &str = "https://usher.ttvnw.net";

/// Gets a new access token for the live stream, or `None` if Twitch doesn't give one.
pub type RefreshAccessToken = Box<dyn Fn() -> BoxFuture<Option<PlaybackAccessToken>> + Send + Sync>;

/// The proxies that a live stream's playlists are loaded through to avoid ads.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AdProxySettings {
	pub enabled: bool,
	/// The addresses of HTTP proxies, such as `http://user:password@proxy.example:8080`, in the
	/// order in which they are tried. Others are left out.
	pub urls: Vec<String>,
}

impl fmt::Debug for AdProxySettings {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("AdProxySettings")
			.field("enabled", &self.enabled)
			.finish_non_exhaustive()
	}
}

/// What an [`HlsSession`] plays.
pub enum HlsSource {
	Live {
		login: String,
		ad_proxy: AdProxySettings,
		refresh_access_token: RefreshAccessToken,
	},
	Vod {
		video_id: String,
	},
}

impl fmt::Debug for HlsSource {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Live {
				login,
				ad_proxy,
				refresh_access_token: _,
			} => formatter
				.debug_struct("Live")
				.field("login", login)
				.field("ad_proxy", ad_proxy)
				.finish_non_exhaustive(),
			Self::Vod { video_id } => formatter
				.debug_struct("Vod")
				.field("video_id", video_id)
				.finish(),
		}
	}
}

#[derive(Debug)]
pub struct HlsSessionConfig {
	pub source: HlsSource,
	pub access_token: PlaybackAccessToken,
	pub supported_codecs: SupportedCodecs,
	pub quality: QualitySelection,
}

/// The playlists of one stream, which a server on the device has for one player.
///
/// Dropping the session closes the server and its connections, and cancels what it loads. The
/// segments of the stream aren't loaded through the server, since the playlists name Twitch's
/// addresses for them.
#[must_use = "dropping the session stops the playback"]
pub struct HlsSession {
	master_url: String,
	quality: watch::Sender<QualitySelection>,
	status: watch::Receiver<HlsStatus>,
	_stop_on_drop: oneshot::Sender<Infallible>,
}

impl fmt::Debug for HlsSession {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.debug_struct("HlsSession").finish_non_exhaustive()
	}
}

impl HlsSession {
	/// Starts the server. Nothing is loaded until the player asks for the master playlist.
	///
	/// # Errors
	///
	/// Returns an error if the system has no port, thread or random numbers left to give.
	pub fn start(config: HlsSessionConfig) -> io::Result<Self> {
		let usher = Url::parse(USHER).map_err(io::Error::other)?;
		Self::start_with(usher, config)
	}

	fn start_with(usher: Url, config: HlsSessionConfig) -> io::Result<Self> {
		let HlsSessionConfig {
			source,
			access_token,
			supported_codecs: codecs,
			quality,
		} = config;
		let (stream, proxy_urls) = match source {
			HlsSource::Live {
				login,
				ad_proxy,
				refresh_access_token,
			} => {
				let master_url = live_master_url(&usher, &login, &access_token, codecs);
				let fresh_master_url = Box::new(move || -> BoxFuture<Option<Url>> {
					let refreshing = refresh_access_token();
					let (usher, login) = (usher.clone(), login.clone());
					Box::pin(async move {
						let access_token = refreshing.await?;
						Some(live_master_url(&usher, &login, &access_token, codecs))
					})
				});
				let stream = Stream {
					kind: StreamKind::Live { fresh_master_url },
					master_url,
					codecs,
				};
				let proxy_urls = if ad_proxy.enabled {
					ad_proxy.urls
				} else {
					Vec::new()
				};
				(stream, proxy_urls)
			}
			HlsSource::Vod { video_id } => {
				let stream = Stream {
					kind: StreamKind::Vod,
					master_url: vod_master_url(&usher, &video_id, &access_token, codecs),
					codecs,
				};
				(stream, Vec::new())
			}
		};
		let fetcher =
			ManifestFetcher::new(&proxy_urls, Timeouts::default()).map_err(io::Error::other)?;
		let (quality, selected_quality) = watch::channel(quality);
		let (status_sender, status) = watch::channel(HlsStatus::default());
		let playback = Playback::new(stream, fetcher, selected_quality, status_sender);

		let secret = random_secret()?;
		let listener = StdTcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
		listener.set_nonblocking(true)?;
		let master_url = format!("http://{}{}", listener.local_addr()?, master_path(&secret));
		let runtime = runtime::Builder::new_current_thread()
			.enable_all()
			.build()?;
		let (stop_on_drop, stopped) = oneshot::channel::<Infallible>();
		thread::Builder::new()
			.name("hls-session".to_owned())
			.spawn(move || {
				runtime.block_on(async {
					let listener = match TcpListener::from_std(listener) {
						Ok(listener) => listener,
						Err(error) => {
							log::error!("the playlist server could not start: {error}");
							return;
						}
					};
					tokio::select! {
						_ = stopped => {}
						() = serve(listener, secret, playback) => {}
					}
				});
				// Doesn't wait for a lookup of a host name, which can't be cancelled.
				runtime.shutdown_background();
			})?;
		Ok(Self {
			master_url,
			quality,
			status,
			_stop_on_drop: stop_on_drop,
		})
	}

	/// The address of the master playlist for the player. It holds the secret of the session, so it
	/// must not be logged.
	#[must_use]
	pub fn master_url(&self) -> &str {
		&self.master_url
	}

	/// What the playlists told about the stream, as it changes.
	#[must_use]
	pub fn status(&self) -> watch::Receiver<HlsStatus> {
		self.status.clone()
	}

	/// Selects the variants that the player is offered when it next loads the master playlist.
	pub fn set_quality(&self, quality: QualitySelection) {
		self.quality.send_replace(quality);
	}
}

fn random_secret() -> io::Result<String> {
	let mut bytes = [0; 16];
	getrandom::fill(&mut bytes)?;
	let mut secret = String::with_capacity(bytes.len() * 2);
	for byte in bytes {
		write!(secret, "{byte:02x}").expect("writing to a string can't fail");
	}
	Ok(secret)
}

#[cfg(test)]
mod tests;
