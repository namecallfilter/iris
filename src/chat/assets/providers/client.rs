use std::fmt::{self, Debug, Formatter};
use std::sync::Arc;
use std::time::Duration;
use std::{io, thread};

use reqwest::header::CONTENT_TYPE;
use reqwest::{Client, RequestBuilder, Url};
use thiserror::Error;
use tokio::runtime::{Builder, Handle};
use tokio::sync::{mpsc, oneshot};
use tokio_util::task::AbortOnDropHandle;

use super::super::super::account::Channel;
use super::super::super::socket::{Dial, dial_tls, tls_config};
use super::super::channel::BadgeImage;
use super::live::{self, LiveServer};
use super::seven_tv;
use super::source::{Source, SourceEmotes};
use super::user_badges::{BadgeList, UserBadges};

const TIMEOUT: Duration = Duration::from_secs(15);

/// Where the emotes and badges of 7TV, BetterTTV and FrankerFaceZ come from.
#[derive(Clone)]
pub struct Providers {
	origins: Origins,
	/// Connects to the servers that tell of changes to emotes.
	dial: Dial,
}

/// The addresses of the APIs of the providers.
#[derive(Debug, Clone)]
pub struct Origins {
	pub seven_tv: Url,
	pub bttv: Url,
	pub ffz: Url,
}

impl Providers {
	/// The providers themselves.
	#[must_use]
	pub(in crate::chat) fn online() -> Self {
		let origin = |url| Url::parse(url).expect("the origin is an address");
		Self {
			origins: Origins {
				seven_tv: origin("https://7tv.io"),
				bttv: origin("https://api.betterttv.net"),
				ffz: origin("https://api.frankerfacez.com"),
			},
			dial: dial_tls(),
		}
	}

	/// Servers that stand in for the providers: those of their APIs under `/7tv`, `/bttv` and
	/// `/ffz` of `origin`, and the others that `dial` reaches.
	#[cfg(test)]
	pub fn local(origin: &str, dial: Dial) -> Self {
		Self {
			origins: Origins::local(origin),
			dial,
		}
	}
}

impl Debug for Providers {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("Providers")
			.field("origins", &self.origins)
			.finish_non_exhaustive()
	}
}

impl Origins {
	#[cfg(test)]
	pub fn local(origin: &str) -> Self {
		let origin = |path| Url::parse(&format!("{origin}/{path}")).unwrap();
		Self {
			seven_tv: origin("7tv"),
			bttv: origin("bttv"),
			ffz: origin("ffz"),
		}
	}
}

/// Why a provider gave nothing.
#[derive(Debug, Error)]
pub enum ProviderError {
	#[error("the provider could not be reached")]
	Transport(#[source] reqwest::Error),
	#[error("the provider answered with HTTP status {0}")]
	Status(u16),
	// The text of a `serde_json` error can quote the value that it stopped at.
	#[error("the provider's answer is malformed at line {line}, column {column}")]
	Malformed { line: usize, column: usize },
	/// The answer lacks a part that the request asks for.
	#[error("the provider's answer is incomplete")]
	Incomplete,
}

impl ProviderError {
	/// Whether another attempt may do better.
	pub const fn is_transient(&self) -> bool {
		matches!(
			self,
			Self::Transport(_) | Self::Status(408 | 429 | 500..=599)
		)
	}
}

impl From<serde_json::Error> for ProviderError {
	fn from(error: serde_json::Error) -> Self {
		Self::Malformed {
			line: error.line(),
			column: error.column(),
		}
	}
}

/// Sends requests to the providers, and keeps the connections that tell of changes to emotes.
///
/// The requests, the reading of the answers and the connections run on a thread of the client.
/// Dropping a future aborts its request. Clones share the thread.
#[derive(Clone)]
pub struct ProviderClient(Arc<Inner>);

struct Inner {
	http: Client,
	providers: Providers,
	network: Handle,
	/// Ends the network thread when it is dropped.
	_stop_network: oneshot::Sender<()>,
}

impl ProviderClient {
	/// # Errors
	///
	/// Returns an error if the system cannot start the client's network thread.
	pub fn new(providers: Providers) -> io::Result<Self> {
		let runtime = Builder::new_current_thread().enable_all().build()?;
		let network = runtime.handle().clone();
		let (stop_network, stopped) = oneshot::channel::<()>();
		thread::Builder::new()
			.name("emote-providers".to_owned())
			.spawn(move || runtime.block_on(stopped))?;
		let http = Client::builder()
			.tls_backend_preconfigured(tls_config())
			.timeout(TIMEOUT)
			.build()
			.map_err(io::Error::other)?;
		Ok(Self(Arc::new(Inner {
			http,
			providers,
			network,
			_stop_network: stop_network,
		})))
	}

	/// Loads the emotes of `source` for the chat of `channel`. A channel that the provider doesn't
	/// know has none.
	pub async fn emotes(
		&self, source: Source, channel: &Channel,
	) -> Result<SourceEmotes, ProviderError> {
		let url = source.url(&self.0.providers.origins, channel);
		match self.get(url, move |body| source.read(body)).await {
			Err(ProviderError::Status(404)) if !source.is_global() => Ok(SourceEmotes::default()),
			loaded => loaded,
		}
	}

	pub async fn user_badges(&self, list: BadgeList) -> Result<UserBadges, ProviderError> {
		let url = list.url(&self.0.providers.origins);
		self.get(url, move |body| list.read(body)).await
	}

	/// Loads the 7TV badges of the Twitch users `user_ids`, in their order, with `None` for those
	/// who wear none.
	pub async fn seven_tv_badges(
		&self, user_ids: &[String],
	) -> Result<Vec<Option<BadgeImage>>, ProviderError> {
		let url = seven_tv::badge_url(&self.0.providers.origins);
		let count = user_ids.len();
		let body = seven_tv::badge_request(user_ids);
		self.post(url, body, move |body| seven_tv::read_badges(body, count))
			.await
	}

	/// Loads `url` and reads the answer with `read`.
	async fn get<T: Send + 'static>(
		&self, url: Url, read: impl FnOnce(&str) -> Result<T, ProviderError> + Send + 'static,
	) -> Result<T, ProviderError> {
		let request = self.0.http.get(url);
		self.run(async move { read(&send(request).await?) }).await
	}

	/// Sends `body`, which is JSON, to `url` and reads the answer with `read`.
	async fn post<T: Send + 'static>(
		&self, url: Url, body: String,
		read: impl FnOnce(&str) -> Result<T, ProviderError> + Send + 'static,
	) -> Result<T, ProviderError> {
		let request = (self.0.http.post(url))
			.header(CONTENT_TYPE, "application/json")
			.body(body);
		self.run(async move { read(&send(request).await?) }).await
	}

	/// Follows `server` until the returned handle is dropped, and sends the sources that it says
	/// changed to `changed`.
	pub fn follow(
		&self, server: LiveServer, changed: mpsc::UnboundedSender<Source>,
	) -> AbortOnDropHandle<()> {
		let dial = Arc::clone(&self.0.providers.dial);
		AbortOnDropHandle::new(self.0.network.spawn(live::follow(dial, server, changed)))
	}

	async fn run<T: Send + 'static>(
		&self, work: impl Future<Output = Result<T, ProviderError>> + Send + 'static,
	) -> Result<T, ProviderError> {
		let task = AbortOnDropHandle::new(self.0.network.spawn(work));
		task.await
			.expect("the network thread outlives the client, and no work panics on it")
	}
}

async fn send(request: RequestBuilder) -> Result<String, ProviderError> {
	let response = request.send().await.map_err(ProviderError::Transport)?;
	let status = response.status();
	if !status.is_success() {
		return Err(ProviderError::Status(status.as_u16()));
	}
	response.text().await.map_err(ProviderError::Transport)
}
