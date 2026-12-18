//! WebSocket connections to Twitch, and to the servers that tell of changes to emotes.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::{FutureExt, SinkExt, StreamExt};
use reqwest::Url;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};
use tokio_tungstenite::{WebSocketStream, client_async_with_config};
use webpki_roots::TLS_SERVER_ROOTS;

const CONNECT_LIMIT: Duration = Duration::from_secs(15);
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
	Irc,
	/// Where Twitch's website gets pins, raids and private notices from.
	Hermes,
	/// A server of 7TV, BetterTTV or FrankerFaceZ that tells of changes to their emotes.
	Emotes(Url),
}

impl Endpoint {
	fn host(&self) -> &str {
		match self {
			Self::Irc => "irc-ws.chat.twitch.tv",
			Self::Hermes => "hermes.twitch.tv",
			Self::Emotes(url) => url.host_str().expect("a WebSocket address has a host"),
		}
	}

	fn url(&self) -> &str {
		match self {
			Self::Irc => "wss://irc-ws.chat.twitch.tv/",
			Self::Hermes => "wss://hermes.twitch.tv/v1?clientId=kimne78kx3ncx6brgo4mv6wki5h1ko",
			Self::Emotes(url) => url.as_str(),
		}
	}
}

pub trait ByteStream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<S: AsyncRead + AsyncWrite + Send + Unpin> ByteStream for S {}

/// Connects to the host of an endpoint. Tests connect to a server in the same process instead.
pub type Dial =
	Arc<dyn Fn(&Endpoint) -> BoxFuture<'static, io::Result<Box<dyn ByteStream>>> + Send + Sync>;

/// Connects to the host of an endpoint over TLS.
pub fn dial_tls() -> Dial {
	let tls = TlsConnector::from(Arc::new(tls_config()));
	Arc::new(move |endpoint| {
		let tls = tls.clone();
		let host = endpoint.host().to_owned();
		async move {
			let tcp = TcpStream::connect((host.as_str(), 443)).await?;
			tcp.set_nodelay(true)?;
			let name = ServerName::try_from(host).map_err(io::Error::other)?;
			let stream = tls.connect(name, tcp).await?;
			Ok(Box::new(stream) as Box<dyn ByteStream>)
		}
		.boxed()
	})
}

/// How the chat's connections check the servers they reach, which trust the usual authorities.
pub fn tls_config() -> ClientConfig {
	ClientConfig::builder_with_provider(Arc::new(rustls_graviola::default_provider()))
		.with_safe_default_protocol_versions()
		.expect("the provider supports the default TLS versions")
		.with_root_certificates(RootCertStore::from_iter(TLS_SERVER_ROOTS.iter().cloned()))
		.with_no_client_auth()
}

/// The connection is closed, or useless.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionLost;

pub struct Socket(WebSocketStream<Box<dyn ByteStream>>);

impl Socket {
	pub async fn open(dial: &Dial, endpoint: Endpoint) -> Result<Self, ConnectionLost> {
		let opening = async {
			let stream = dial(&endpoint).await.map_err(|_| ConnectionLost)?;
			let config = WebSocketConfig::default()
				.max_message_size(Some(MAX_MESSAGE_BYTES))
				.max_frame_size(Some(MAX_MESSAGE_BYTES));
			client_async_with_config(endpoint.url(), stream, Some(config))
				.await
				.map_err(|_| ConnectionLost)
		};
		let opened = timeout(CONNECT_LIMIT, opening).await;
		let (socket, _response) = opened.map_err(|_| ConnectionLost)??;
		Ok(Self(socket))
	}

	/// Waits for the next text. Cancelling it loses nothing.
	pub async fn next(&mut self) -> Result<Utf8Bytes, ConnectionLost> {
		loop {
			match self.0.next().await {
				Some(Ok(Message::Text(text))) => return Ok(text),
				Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(ConnectionLost),
				Some(Ok(_)) => {}
			}
		}
	}

	pub async fn send(&mut self, text: String) -> Result<(), ConnectionLost> {
		let sent = self.0.send(Message::text(text)).await;
		sent.map_err(|_| ConnectionLost)
	}
}
