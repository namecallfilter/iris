//! Playback of Twitch's live streams and videos.
//!
//! A [`PlayerController`] plays a [`Program`]: an [`HlsSession`](hls::HlsSession) serves its
//! playlists to Media3, which `gpui-native-video` runs in the app's Android host.

mod controller;
mod engine;
mod error;
pub mod hls;
mod host;
mod latency;
mod program;
mod speed;
mod watch_time;

#[cfg(test)]
mod tests;

pub use controller::{PlayerController, PlayerEvent, PlayerState};
pub use error::PlayerError;
pub use program::{Program, ProgramSource};
