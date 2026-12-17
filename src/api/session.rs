use std::collections::BTreeMap;
use std::fmt::{self, Debug, Formatter};
use std::pin::Pin;
use std::str;
use std::sync::Arc;

use parking_lot::Mutex;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;

/// The client ID of Twitch's website, which is who Twitch issues web session tokens to.
pub const WEB_CLIENT_ID: &str = "kimne78kx3ncx6brgo4mv6wki5h1ko";

pub const CLIENT_ID_HEADER: HeaderName = HeaderName::from_static("client-id");
pub const DEVICE_ID_HEADER: HeaderName = HeaderName::from_static("x-device-id");
const INTEGRITY_HEADER: HeaderName = HeaderName::from_static("client-integrity");

/// Obtains an [`IntegrityGrant`] for the session that it belongs to, or `None` if Twitch does not
/// issue one.
///
/// It is called when Twitch refuses a request for want of a valid grant. The request waits for
/// it, so it must give up on its own after a while.
pub type IntegrityLoader =
	Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<IntegrityGrant>> + Send>> + Send + Sync>;

/// The credentials of a user who signed in on Twitch's website.
#[derive(Clone)]
pub struct Session {
	authorization: HeaderValue,
	device_id: Option<HeaderValue>,
	integrity: Option<IntegrityGrant>,
	load_integrity: IntegrityLoader,
}

impl Session {
	/// Creates a session from the GraphQL token and, if known, the device ID of a Twitch web
	/// session.
	///
	/// # Errors
	///
	/// Returns an error if a credential is blank or has characters that HTTP does not allow.
	pub fn new(
		token: &str, device_id: Option<&str>, load_integrity: IntegrityLoader,
	) -> Result<Self, InvalidCredential> {
		let token = token.trim_start();
		let token = match token.split_at_checked(6) {
			Some((scheme, rest)) if scheme.eq_ignore_ascii_case("oauth ") => rest,
			_ => token,
		};
		let token = token.trim();
		if token.is_empty() {
			return Err(InvalidCredential);
		}
		Ok(Self {
			authorization: secret(&format!("OAuth {token}"))?,
			device_id: device_id.map(secret).transpose()?,
			integrity: None,
			load_integrity,
		})
	}

	/// Starts the session with a grant that it was given before.
	#[must_use]
	pub fn with_integrity(mut self, grant: Option<IntegrityGrant>) -> Self {
		self.integrity = grant;
		self
	}
}

impl Debug for Session {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("Session").finish_non_exhaustive()
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a Twitch credential is blank or has characters that HTTP does not allow")]
pub struct InvalidCredential;

fn secret(value: &str) -> Result<HeaderValue, InvalidCredential> {
	let value = value.trim();
	if value.is_empty() {
		return Err(InvalidCredential);
	}
	let mut value = HeaderValue::from_str(value).map_err(|_| InvalidCredential)?;
	value.set_sensitive(true);
	Ok(value)
}

/// Proof from Twitch that a session's requests come from its website, and the headers of the
/// browser that it was issued to.
#[derive(Debug, Clone)]
pub struct IntegrityGrant(HeaderMap);

impl IntegrityGrant {
	const OPTIONAL: [HeaderName; 3] = [
		HeaderName::from_static("user-agent"),
		HeaderName::from_static("origin"),
		HeaderName::from_static("referer"),
	];
	const REQUIRED: [HeaderName; 5] = [
		CLIENT_ID_HEADER,
		DEVICE_ID_HEADER,
		INTEGRITY_HEADER,
		HeaderName::from_static("client-session-id"),
		HeaderName::from_static("client-version"),
	];

	/// Creates a grant from the headers of a GraphQL request that Twitch's website sent.
	///
	/// Returns `None` if a required header is missing or the request is not from the website.
	/// Headers that do not belong to a grant, such as cookies, are left out.
	#[must_use]
	pub fn from_web_headers<'a>(
		headers: impl IntoIterator<Item = (&'a str, &'a str)>,
	) -> Option<Self> {
		let mut grant = HeaderMap::new();
		for (name, value) in headers {
			let wanted = Self::REQUIRED
				.into_iter()
				.chain(Self::OPTIONAL)
				.find(|wanted| name.eq_ignore_ascii_case(wanted.as_str()));
			if let (Some(name), Ok(value)) = (wanted, secret(value)) {
				grant.insert(name, value);
			}
		}
		let is_complete = Self::REQUIRED.iter().all(|name| grant.contains_key(name));
		let is_web = grant
			.get(CLIENT_ID_HEADER)
			.is_some_and(|id| id == WEB_CLIENT_ID);
		(is_complete && is_web).then_some(Self(grant))
	}
}

/// Writes the headers out, for storage that is encrypted.
impl Serialize for IntegrityGrant {
	fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
		serializer.collect_map(self.0.iter().map(|(name, value)| {
			let value = str::from_utf8(value.as_bytes()).expect("a grant is made of strings");
			(name.as_str(), value)
		}))
	}
}

impl<'de> Deserialize<'de> for IntegrityGrant {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		let headers = BTreeMap::<String, String>::deserialize(deserializer)?;
		let headers = headers.iter().map(|(name, value)| (&**name, &**value));
		Self::from_web_headers(headers).ok_or_else(|| D::Error::custom("the grant is incomplete"))
	}
}

/// A [`Session`] in use.
pub struct ActiveSession {
	session: Session,
	integrity: Mutex<Integrity>,
	renewal: AsyncMutex<()>,
	/// Cancelled when the user signs out or switches accounts.
	pub ended: CancellationToken,
	/// Cancelled when Twitch refuses the credentials.
	pub rejected: CancellationToken,
}

struct Integrity {
	grant: Option<IntegrityGrant>,
	renewals: u64,
}

/// How often the grant of a session had been renewed when a request was made.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Renewals(u64);

impl ActiveSession {
	pub fn new(mut session: Session) -> Self {
		Self {
			integrity: Mutex::new(Integrity {
				grant: session.integrity.take(),
				renewals: 0,
			}),
			session,
			renewal: AsyncMutex::default(),
			ended: CancellationToken::new(),
			rejected: CancellationToken::new(),
		}
	}

	/// Puts the credentials into `headers`, which already have the device ID of the app.
	pub fn sign(&self, headers: &mut HeaderMap) -> Renewals {
		headers.insert(CLIENT_ID_HEADER, HeaderValue::from_static(WEB_CLIENT_ID));
		headers.insert(AUTHORIZATION, self.session.authorization.clone());
		if let Some(device_id) = &self.session.device_id {
			headers.insert(DEVICE_ID_HEADER, device_id.clone());
		}
		let integrity = self.integrity.lock();
		if let Some(IntegrityGrant(grant)) = &integrity.grant {
			headers.extend(grant.clone());
		}
		Renewals(integrity.renewals)
	}

	/// Replaces the grant of a request that Twitch refused, and returns whether there is a new
	/// one to send the request again with.
	///
	/// Requests that were refused together share one renewal, whether it succeeds or not.
	pub async fn renew_integrity(&self, refused: Renewals) -> bool {
		let _renewing = self.renewal.lock().await;
		if self.integrity.lock().renewals == refused.0 {
			let grant = (self.session.load_integrity)().await;
			let mut integrity = self.integrity.lock();
			integrity.grant = grant;
			integrity.renewals += 1;
		}
		self.integrity.lock().grant.is_some()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn session(token: &str, device_id: Option<&str>) -> Result<Session, InvalidCredential> {
		Session::new(token, device_id, Arc::new(|| Box::pin(async { None })))
	}

	#[test]
	fn tokens_are_accepted_with_or_without_their_scheme() {
		for token in ["token", " token\n", "OAuth token", "oauth  token"] {
			assert_eq!(session(token, None).unwrap().authorization, "OAuth token");
		}
	}

	#[test]
	fn credentials_that_cannot_be_sent_are_refused() {
		for token in ["", "  ", "OAuth  ", "to\nken"] {
			assert!(session(token, None).is_err(), "{token:?}");
		}
		assert!(session("token", Some("")).is_err());
	}

	const WEB_HEADERS: [(&str, &str); 5] = [
		("Client-ID", WEB_CLIENT_ID),
		("X-Device-Id", "device"),
		("Client-Integrity", "integrity"),
		("Client-Session-Id", "session"),
		("Client-Version", "version"),
	];

	#[test]
	fn grants_keep_only_the_headers_they_need() {
		let others = [
			("Cookie", "auth-token=cookie"),
			("Authorization", "OAuth token"),
			("Origin", "https://www.twitch.tv"),
		];
		let grant = IntegrityGrant::from_web_headers(WEB_HEADERS.into_iter().chain(others));
		let IntegrityGrant(headers) = grant.unwrap();
		assert_eq!(headers.len(), WEB_HEADERS.len() + 1);
		assert_eq!(headers["origin"], "https://www.twitch.tv");
	}

	#[test]
	fn grants_are_still_secret_once_they_were_stored() {
		let grant = IntegrityGrant::from_web_headers(WEB_HEADERS).unwrap();
		let stored = serde_json::to_string(&grant).unwrap();
		let read: IntegrityGrant = serde_json::from_str(&stored).unwrap();
		assert_eq!(read.0, grant.0);
		assert!(read.0.values().all(HeaderValue::is_sensitive));

		let incomplete = stored.replace("client-integrity", "other");
		assert!(serde_json::from_str::<IntegrityGrant>(&incomplete).is_err());
	}

	#[test]
	fn incomplete_or_foreign_headers_are_no_grant() {
		for missing in 0..WEB_HEADERS.len() {
			let mut headers = WEB_HEADERS.to_vec();
			headers.remove(missing);
			assert!(IntegrityGrant::from_web_headers(headers).is_none());
		}
		let mut headers = WEB_HEADERS;
		headers[0].1 = "another-client";
		assert!(IntegrityGrant::from_web_headers(headers).is_none());
	}
}
