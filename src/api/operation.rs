use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{ApiError, GraphQlError};

/// A GraphQL query or mutation together with its variables.
pub trait Operation: Send + Sync + 'static {
	/// The name that [`Self::DOCUMENT`] gives the operation.
	const NAME: &'static str;
	const DOCUMENT: &'static str;

	/// The `data` of Twitch's answer.
	type Data: DeserializeOwned;
	/// What the caller gets.
	type Output: Send + Sync + 'static;

	fn auth(&self) -> Auth;

	fn variables(&self) -> Value;

	/// Takes the output from an answer without errors.
	///
	/// # Errors
	///
	/// Returns an error if the answer lacks something the output needs, or if it says that
	/// Twitch did not do what a mutation asked for.
	fn output(&self, data: Self::Data) -> Result<Self::Output, ApiError>;

	/// Takes the output from an answer that has both data and errors.
	///
	/// # Errors
	///
	/// Returns [`ApiError::GraphQl`] unless the operation can use incomplete data.
	fn partial_output(
		&self, _data: Self::Data, errors: Vec<GraphQlError>,
	) -> Result<Self::Output, ApiError> {
		Err(ApiError::GraphQl {
			operation: Self::NAME,
			errors,
		})
	}
}

/// An [`Operation`] whose output may be reused for a while.
pub trait Cacheable: Operation {
	/// How long an output stays fresh.
	const TTL: Duration;
}

/// Whether an [`Operation`] is sent with the user's credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
	/// Never.
	Anonymous,
	/// If the user is signed in.
	Optional,
	/// If the user is signed in, and once more without credentials if that fails.
	Preferred,
	/// Always. Fails with [`ApiError::SignedOut`] if the user is not signed in.
	Required,
}
