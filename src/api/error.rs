use serde::Deserialize;
use thiserror::Error;

/// Why a Twitch operation failed.
///
/// Neither the messages nor the `Debug` output contain request headers, variables or response
/// bodies, apart from Twitch's own words in [`Self::GraphQl`] and the code in [`Self::Rejected`].
#[derive(Debug, Error)]
pub enum ApiError {
	#[error("{0} needs a signed-in Twitch session")]
	SignedOut(&'static str),
	/// The user signed out or switched accounts while the request was running.
	#[error("the Twitch session ended during the request")]
	SessionEnded,
	#[error("Twitch could not be reached")]
	Transport(#[source] reqwest::Error),
	#[error("Twitch answered with HTTP status {0}")]
	Status(u16),
	#[error("Twitch refused {operation}: {}", messages(errors))]
	GraphQl {
		operation: &'static str,
		errors: Vec<GraphQlError>,
	},
	// The text of a `serde_json` error can quote the value that it stopped at.
	#[error("Twitch's answer to {operation} is malformed at line {line}, column {column}")]
	Malformed {
		operation: &'static str,
		line: usize,
		column: usize,
	},
	/// The answer lacks a part that the operation cannot do without.
	#[error("Twitch's answer to {0} is incomplete")]
	Incomplete(&'static str),
	/// The channel, category or video does not exist.
	#[error("Twitch found nothing for {0}")]
	NotFound(&'static str),
	/// Twitch ran the operation but did not do, or allow, what it asks for.
	#[error("Twitch did not confirm {operation} ({})", code.as_deref().unwrap_or("no reason given"))]
	Rejected {
		operation: &'static str,
		code: Option<String>,
	},
	/// Twitch announced another page without a way to reach it.
	#[error("Twitch's pages for {0} do not advance")]
	StalledPagination(&'static str),
}

impl ApiError {
	/// Whether the same request may succeed if it is sent again later.
	#[must_use]
	pub const fn is_transient(&self) -> bool {
		matches!(
			self,
			Self::Transport(_) | Self::Status(408 | 429 | 500..=599)
		)
	}

	pub(super) fn malformed(operation: &'static str, error: &serde_json::Error) -> Self {
		Self::Malformed {
			operation,
			line: error.line(),
			column: error.column(),
		}
	}
}

/// One entry of the `errors` of a GraphQL answer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GraphQlError {
	pub message: String,
}

fn messages(errors: &[GraphQlError]) -> String {
	let messages: Vec<&str> = errors.iter().map(|error| error.message.as_str()).collect();
	messages.join("; ")
}
