//! What the user watches, and its playlists.

use std::time::Duration;

use gpui::SharedString;

use super::error::PlayerError;
use super::hls::{
	HlsSession, HlsSessionConfig, HlsSource, PlaybackAccessToken as HlsAccessToken,
	QualitySelection, SupportedCodecs,
};
use crate::api::{PlaybackAccessToken, PlaybackTarget, PlaybackToken, TwitchClient};
use crate::settings::AdProxyPreferences;

/// What the user watches, as Android's media controls name it too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
	pub source: ProgramSource,
	pub title: SharedString,
	/// The name of the channel.
	pub channel: SharedString,
	/// The address of the channel's picture.
	pub artwork: Option<SharedString>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramSource {
	/// The stream of the channel with this login.
	Live { login: String },
	/// The video with this ID, such as a past broadcast, which plays from `start`.
	Video { id: String, start: Duration },
}

/// What a program's playlists are loaded with.
#[derive(Debug)]
pub(super) struct Access {
	/// Where a video starts now.
	pub position: Duration,
	pub client: TwitchClient,
	pub codecs: SupportedCodecs,
	pub low_latency: bool,
	pub ad_proxy: AdProxyPreferences,
}

impl ProgramSource {
	/// Gets Twitch's permission to play the program, and starts to serve its playlists.
	pub(super) async fn open(self, access: Access) -> Result<HlsSession, PlayerError> {
		let Access {
			position,
			client,
			codecs,
			low_latency,
			ad_proxy,
		} = access;
		let target = match &self {
			Self::Live { login } => PlaybackTarget::Live(login.clone()),
			Self::Video { id, .. } => PlaybackTarget::Vod(id.clone()),
		};
		let request = PlaybackAccessToken(target);
		let access_token = client.send(request.clone()).await?;
		let source = match self {
			Self::Live { login } => HlsSource::Live {
				login,
				low_latency,
				ad_proxy,
				refresh_access_token: Box::new(move || {
					let (client, request) = (client.clone(), request.clone());
					Box::pin(async move {
						match client.send(request).await {
							Ok(token) => Some(hls_token(&token)),
							Err(error) => {
								log::warn!("Twitch gave no new access token: {error}");
								None
							}
						}
					})
				}),
			},
			Self::Video { id, .. } => HlsSource::Vod {
				video_id: id,
				start: position,
			},
		};
		Ok(HlsSession::start(HlsSessionConfig {
			source,
			access_token: hls_token(&access_token),
			supported_codecs: codecs,
			quality: QualitySelection::Auto,
		})?)
	}
}

fn hls_token(token: &PlaybackToken) -> HlsAccessToken {
	HlsAccessToken {
		value: token.value.expose().to_owned(),
		signature: token.signature.expose().to_owned(),
	}
}
