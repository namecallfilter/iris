//! The server on the device that the player loads its playlists from.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::time::sleep;

use super::fetch::FetchError;
use super::playback::{Playback, PlaybackError};

const MASTER_FILE: &str = "master.m3u8";
const MEDIA_EXTENSION: &str = ".m3u8";

/// Returns the path of the master playlist. Other apps on the device can connect to the server too,
/// so its paths start with a secret.
pub(super) fn master_path(secret: &str) -> String {
	format!("/{secret}/{MASTER_FILE}")
}

/// Serves the playlists of `playback` until the future is dropped.
pub(super) async fn serve(listener: TcpListener, secret: String, playback: Playback) {
	let playback = Arc::new(playback);
	let prefix: Arc<str> = format!("/{secret}/").into();
	loop {
		let stream = match listener.accept().await {
			Ok((stream, _)) => stream,
			Err(error) => {
				log::warn!("the player could not connect: {error}");
				// Running out of file descriptors fails each attempt at once until some are closed.
				sleep(Duration::from_millis(100)).await;
				continue;
			}
		};
		let playback = Arc::clone(&playback);
		let prefix = Arc::clone(&prefix);
		tokio::spawn(async move {
			let service = service_fn(|request| respond(&playback, &prefix, request));
			let connection = http1::Builder::new().serve_connection(TokioIo::new(stream), service);
			if let Err(error) = connection.await {
				log::debug!("the player closed its connection: {error}");
			}
		});
	}
}

async fn respond(
	playback: &Playback, prefix: &str, request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
	let uri = request.uri();
	let Some(file) = uri.path().strip_prefix(prefix) else {
		return Ok(refuse(StatusCode::NOT_FOUND));
	};
	if request.method() != Method::GET {
		return Ok(refuse(StatusCode::METHOD_NOT_ALLOWED));
	}
	let playlist = if file == MASTER_FILE {
		playback.master(|id| format!("{id}{MEDIA_EXTENSION}")).await
	} else if let Some(id) = file
		.strip_suffix(MEDIA_EXTENSION)
		.and_then(|id| id.parse().ok())
	{
		playback.media(id, uri.query()).await
	} else {
		Err(PlaybackError::UnknownPlaylist)
	};
	Ok(match playlist {
		Ok(playlist) => {
			let mut response = Response::new(Full::from(playlist));
			let headers = response.headers_mut();
			headers.insert(
				CONTENT_TYPE,
				HeaderValue::from_static("application/vnd.apple.mpegurl"),
			);
			headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
			response
		}
		Err(error) => {
			log::warn!("the player got no playlist: {error}");
			refuse(status(&error))
		}
	})
}

fn refuse(status: StatusCode) -> Response<Full<Bytes>> {
	let mut response = Response::new(Full::default());
	*response.status_mut() = status;
	response
}

/// The status that lets the player tell a stream that is offline or restricted from a failure that
/// it can retry.
fn status(error: &PlaybackError) -> StatusCode {
	match error {
		PlaybackError::UnknownPlaylist => StatusCode::NOT_FOUND,
		PlaybackError::Fetch(FetchError::Status(status)) => *status,
		PlaybackError::Fetch(FetchError::Timeout) => StatusCode::GATEWAY_TIMEOUT,
		PlaybackError::Fetch(FetchError::Connection(_))
		| PlaybackError::Playlist(_)
		| PlaybackError::NoAccessToken
		| PlaybackError::MissingRendition => StatusCode::BAD_GATEWAY,
	}
}
