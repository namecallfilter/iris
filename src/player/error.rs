use std::io;

use gpui::android::HostError;
use gpui_android_video::PlaybackError;
use thiserror::Error;

use crate::api::ApiError;

/// Why a stream or video does not play. Neither the messages nor the `Debug` output contain an
/// address or a token.
#[derive(Debug, Error)]
pub enum PlayerError {
	/// Twitch did not let the user watch it.
	#[error("Twitch gave no access to the playback: {0}")]
	Access(#[from] ApiError),
	#[error("the playlist server did not start: {0}")]
	Server(#[from] io::Error),
	/// Media3 stopped, such as for a stream that is offline or as the connection was lost.
	#[error("the playback stopped with {} ({})", .0.message, .0.code)]
	Playback(PlaybackError),
	#[error(transparent)]
	Host(#[from] HostError),
}
