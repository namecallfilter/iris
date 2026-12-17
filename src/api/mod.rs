//! Twitch's GraphQL API: typed operations, the client that sends them and its response cache. The
//! client also reports the time that the user watches.
//!
//! ```no_run
//! use iris::api::{TopStreams, TwitchClient};
//!
//! # async fn show() -> Result<(), Box<dyn std::error::Error>> {
//! let twitch = TwitchClient::new()?;
//! let page = twitch.cached(TopStreams::default()).await?;
//! for stream in &page.items {
//! 	println!(
//! 		"{} has {:?} viewers",
//! 		stream.broadcaster.login, stream.viewers_count
//! 	);
//! }
//! # Ok(())
//! # }
//! ```

mod cache;
mod client;
mod error;
mod operation;
mod operations;
mod page;
mod session;
mod watch_time;

pub use client::TwitchClient;
#[cfg(test)]
pub(crate) use client::tests::server as test_server;
pub use error::{ApiError, GraphQlError};
pub use operation::{Auth, Cacheable, Operation};
pub use operations::*;
pub use page::{Page, Paginated};
pub use session::{IntegrityGrant, IntegrityLoader, InvalidCredential, Session, WEB_CLIENT_ID};
