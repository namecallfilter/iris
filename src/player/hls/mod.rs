//! The playlists of Twitch's live streams and videos.
//!
//! An [`HlsSession`] loads them from Twitch, through the viewer's ad proxies if there are any, and
//! serves them to Media3 from the device itself.

mod ad_cue;
mod codecs;
mod fetch;
mod master;
mod media;
mod playback;
mod playlist;
mod server;
mod server_time;
mod session;
mod usher;
mod video_part;

#[cfg(test)]
pub(super) mod mock_twitch;

use std::pin::Pin;

pub use ad_cue::{AdCue, AdProgress};
pub use codecs::SupportedCodecs;
pub(super) use fetch::client_builder;
pub use master::{Quality, QualitySelection};
pub use playback::HlsStatus;
pub use session::{HlsSession, HlsSessionConfig, HlsSource, RefreshAccessToken};
pub use usher::PlaybackAccessToken;
pub use video_part::VideoPart;

/// A future that the session's own thread runs.
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
